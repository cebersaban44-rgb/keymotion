//! The measurement itself: what the owner is asked to do, what came, and
//! the way back, which is taken however the rest ends.
//!
//! It knows no keyboard, no window and no clock: [`World`] is those, so the
//! tests (tests.rs) run the whole measurement, stop it at every step, and
//! look at what was written last.

use super::events::{Seen, Way, What};
use super::store::Backup;
use anyhow::Result;
use kb_core::keymap::LayerMap;
use kb_protocol::sonix::keymap::KeyAction;
use serde::Serialize;
use std::collections::BTreeSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Duration;

/// A key of the number pad and what it sends during the measurement.
#[derive(Debug, Clone, Copy)]
pub struct TestKey {
    /// Its id in the model file.
    pub id: &'static str,
    /// Its cap, as the owner is told.
    pub cap: &'static str,
    /// As `kb keymap` takes it.
    pub sends: &'static str,
}

/// The keys of the measurement. The first is the way the app would use, the
/// second the far end of the same codes, the third another range no one
/// uses, then a shortcut Windows can register, and F20.
pub const KEYS: [TestKey; 5] = [
    TestKey { id: "kp-plus", cap: "Num +", sends: "media:0x1d0" },
    TestKey { id: "kp-dot", cap: "Num .", sends: "media:0x1ef" },
    TestKey { id: "kp-minus", cap: "Num -", sends: "media:0x2e0" },
    TestKey { id: "kp-star", cap: "Num *", sends: "ctrl+alt+shift+f8" },
    TestKey { id: "kp-slash", cap: "Num /", sends: "f20" },
];
pub const CODE: &TestKey = &KEYS[0];
pub const SHORTCUT: &TestKey = &KEYS[3];

/// Shortcuts the probe registers with Windows.
pub fn shortcuts() -> impl Iterator<Item = &'static str> {
    KEYS.iter().filter(|k| !matches!(k.expects(), Expect::Code(_))).map(|k| k.sends)
}

/// How a press of a key shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expect {
    Code(u16),
    /// A registered shortcut, and the key in it as the probe names it.
    Shortcut(&'static str, &'static str),
}

impl TestKey {
    pub fn action(&self) -> Result<KeyAction> {
        crate::parse_key_action(self.sends)
    }

    fn expects(&self) -> Expect {
        match self.action() {
            Ok(KeyAction::Consumer(code)) => Expect::Code(code),
            _ => Expect::Shortcut(self.sends, self.sends.rsplit('+').next().unwrap_or(self.sends)),
        }
    }
}

/// How the keyboard is connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Link {
    Cable,
    Receiver,
    Bluetooth,
}

impl Link {
    pub const ALL: [Self; 3] = [Self::Cable, Self::Receiver, Self::Bluetooth];

    fn name(self) -> &'static str {
        match self {
            Self::Cable => "Kablo",
            Self::Receiver => "2.4 GHz",
            Self::Bluetooth => "Bluetooth",
        }
    }
}

/// Something the owner, the keyboard or Windows did.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// A line typed at the terminal.
    Line(String),
    Seen(Seen),
    /// The probe ended by itself.
    ProbeGone,
    /// Ctrl+C.
    Stop,
    /// The window is being closed: a few seconds are left.
    Closing,
}

pub trait World {
    /// The next thing that happens, waiting at most `wait` for it.
    fn next(&mut self, wait: Duration) -> Option<Heard>;
    /// Time since the start.
    fn clock(&self) -> Duration;
    fn say(&mut self, text: &str);
    /// Write the whole base layer over the cable; the keyboard answers with
    /// the sum of the bytes it took, which has to match.
    fn write_base(&mut self, layer: &LayerMap) -> Result<()>;
    fn connected(&mut self, link: Link) -> bool;
    /// The last key and media key code of the keyboard's reports there.
    fn reach(&mut self, link: Link) -> (Option<u16>, Option<u16>);
    /// Which connection a report came by ([`What::Media`]'s `from`).
    fn link_of(&self, from: &str) -> Option<Link>;
    fn start_probe(&mut self) -> Result<()>;
    fn stop_probe(&mut self);
    fn ask_probe(&mut self, order: &str);
    /// Keep what is known so far.
    fn save(&mut self, outcome: &Outcome);
}

/// The result file.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub version: u32,
    pub tool: &'static str,
    pub started: String,
    pub keyboard: String,
    /// `bcdDevice`, as Windows reports it on the cable.
    pub firmware: String,
    pub keys: Vec<Sent>,
    pub reach: Vec<Reached>,
    /// Shortcuts another program held, so the probe could not get them.
    pub shortcuts_taken: Vec<String>,
    pub steps: Vec<StepRecord>,
    /// `done`, `stopped`, `closed`, or what went wrong.
    pub ended: String,
    pub restored: Restored,
    pub verdict: Vec<String>,
}

impl Outcome {
    pub fn new(started: String, keyboard: String, firmware: String) -> Self {
        Self {
            version: 1,
            tool: env!("CARGO_PKG_VERSION"),
            started,
            keyboard,
            firmware,
            keys: KEYS.iter().map(|k| Sent { key: k.id, sends: k.sends }).collect(),
            reach: Vec::new(),
            shortcuts_taken: Vec::new(),
            steps: Vec::new(),
            ended: "running".into(),
            restored: Restored::default(),
            verdict: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Sent {
    pub key: &'static str,
    pub sends: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reached {
    pub link: Link,
    pub top_key: Option<u16>,
    pub top_media: Option<u16>,
}

/// The way back.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Restored {
    /// The owner's layer was written and the keyboard confirmed its sum.
    pub written: bool,
    pub tries: u32,
    /// The keys were pressed after it: none sent a test code any more, and
    /// they did arrive. `None`: not pressed.
    pub checked_by_presses: Option<bool>,
}

/// One thing the owner was asked to do.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepRecord {
    /// M1–M7, `look` (the owner looks at the keyboard) or `back`.
    pub measure: &'static str,
    pub what: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    pub skipped: bool,
    pub keys: Vec<Tally>,
    /// Programs in front while presses arrived.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub in_front: BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opened: Option<What>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    pub events: Vec<Seen>,
}

/// What came of one key.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tally {
    pub key: &'static str,
    pub asked: u32,
    /// The code or the registered shortcut arrived.
    pub presses: u32,
    pub releases: u32,
    /// Reports of the same press while it was held.
    pub repeats: u32,
    /// Raw presses of the shortcut's key (F8, F20): it left the keyboard,
    /// whether or not Windows gave the shortcut.
    pub raw_presses: u32,
    pub longest_hold_ms: u64,
    /// Presses that arrived while Windows was locked.
    pub while_locked: u32,
    #[serde(skip)]
    expect: Expect,
    #[serde(skip)]
    held_since: Option<u64>,
}

impl Tally {
    pub fn new(key: &TestKey, asked: u32) -> Self {
        Self {
            key: key.id,
            asked,
            presses: 0,
            releases: 0,
            repeats: 0,
            raw_presses: 0,
            longest_hold_ms: 0,
            while_locked: 0,
            expect: key.expects(),
            held_since: None,
        }
    }

    /// The key went down; `false` when it already was (a repeat).
    fn down(&mut self, ms: u64) -> bool {
        if self.held_since.is_some() {
            self.repeats += 1;
            return false;
        }
        self.held_since = Some(ms);
        true
    }

    fn up(&mut self, ms: u64) {
        if let Some(since) = self.held_since.take() {
            self.releases += 1;
            self.longest_hold_ms = self.longest_hold_ms.max(ms.saturating_sub(since));
        }
    }

    /// Count `seen`; `true` when it is a press of this key.
    pub fn take(&mut self, seen: &Seen, locked: bool) -> bool {
        let press = match (&seen.what, self.expect) {
            (What::Media { codes: Some(codes), .. }, Expect::Code(code)) if codes.contains(&code) => self.down(seen.ms),
            (What::Media { codes: Some(_), .. }, Expect::Code(_)) => {
                self.up(seen.ms);
                false
            }
            (What::Shortcut { shortcut }, Expect::Shortcut(name, _)) => shortcut == name,
            (What::Key { key, down, .. }, Expect::Shortcut(_, base)) if key == base => {
                if !down {
                    self.up(seen.ms);
                } else if self.down(seen.ms) {
                    self.raw_presses += 1;
                }
                false
            }
            _ => false,
        };
        if press {
            self.presses += 1;
            self.while_locked += u32::from(locked);
        }
        press
    }

    fn arrived(&self) -> bool {
        self.presses >= self.asked
    }
}

/// Why the measurement does not go on. The way back is taken in every case.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Halt {
    Stopped,
    Closing,
    Failed(String),
}

type Go<T> = std::result::Result<T, Halt>;

/// How long a look at the world takes at most.
const LOOK: Duration = Duration::from_millis(150);
/// After the last press asked for: nothing more for this long ends the step.
const SETTLED: Duration = Duration::from_millis(900);
/// Nothing came for this long: say so and ask.
const PATIENCE: Duration = Duration::from_secs(9);
/// Lines typed before a question is on screen do not answer it.
const DRAIN: Duration = Duration::from_millis(300);
/// How many of a step's events the result keeps.
const KEPT_EVENTS: usize = 400;

/// Windows' own terminals: the owner has not gone to the other program yet.
const TERMINALS: [&str; 6] =
    ["WindowsTerminal.exe", "OpenConsole.exe", "conhost.exe", "cmd.exe", "powershell.exe", "pwsh.exe"];

fn is_skip(line: &str) -> bool {
    matches!(line.trim().to_lowercase().as_str(), "g" | "geç" | "gec")
}

fn is_yes(line: &str) -> bool {
    matches!(line.trim().to_lowercase().as_str(), "e" | "evet")
}

fn is_no(line: &str) -> bool {
    matches!(line.trim().to_lowercase().as_str(), "h" | "hayır" | "hayir")
}

pub struct Run<'a, W: World> {
    w: &'a mut W,
    out: &'a mut Outcome,
    /// The program in front and whether Windows is locked, as last heard.
    front: String,
    locked: bool,
    /// Which of [`LOOKS`] the owner sees on the cable: only those are asked
    /// about again elsewhere.
    seen_on_cable: [bool; 2],
}

/// Two things saved over the cable that may or may not show on the other
/// connections. Only looked at, nothing is written for them: its name in
/// the result, the question on the cable, and the one elsewhere.
const LOOKS: [(&str, &str, &str); 2] = [
    (
        "key colours",
        "\n► Tuşlara bakın: Keymotion'da tek tek seçip klavyeye kaydettiğiniz renkler mi yanıyor? (e/h)",
        "\n► Tuşlara bakın: kablodayken yanan aynı renkler mi yanıyor? (e/h)",
    ),
    (
        "screen picture",
        "► Klavyenin ekranına bakın: sizin yüklediğiniz resim görünüyor mu? (e/h)",
        "► Klavyenin ekranına bakın: kablodayken görünen aynı resim mi görünüyor? (e/h)",
    ),
];

impl<'a, W: World> Run<'a, W> {
    pub fn new(w: &'a mut W, out: &'a mut Outcome) -> Self {
        Self { w, out, front: String::new(), locked: false, seen_on_cable: [false; 2] }
    }

    /// The next event, with what ends the run taken out.
    fn hear(&mut self, wait: Duration) -> Go<Option<Heard>> {
        let heard = self.w.next(wait);
        match &heard {
            Some(Heard::Stop) => return Err(Halt::Stopped),
            Some(Heard::Closing) => return Err(Halt::Closing),
            Some(Heard::ProbeGone) => return Err(Halt::Failed("dinleyici (input_probe) kendiliğinden kapandı".into())),
            Some(Heard::Seen(Seen { what: What::Front { program }, .. })) => self.front.clone_from(program),
            Some(Heard::Seen(Seen { what: What::Lock { locked }, .. })) => self.locked = *locked,
            _ => {}
        }
        Ok(heard)
    }

    /// Drop what came before the question that follows.
    fn drain(&mut self) -> Go<()> {
        let until = self.w.clock() + DRAIN;
        while self.w.clock() < until {
            self.hear(DRAIN)?;
        }
        Ok(())
    }

    fn line(&mut self) -> Go<String> {
        loop {
            if let Some(Heard::Line(l)) = self.hear(LOOK)? {
                return Ok(l);
            }
        }
    }

    /// Wait for Enter; `false` for "skip".
    fn enter(&mut self, text: &str) -> Go<bool> {
        self.drain()?;
        self.w.say(text);
        Ok(!is_skip(&self.line()?))
    }

    fn yes_no(&mut self, text: &str) -> Go<bool> {
        self.drain()?;
        loop {
            self.w.say(text);
            let l = self.line()?;
            if is_yes(&l) || is_no(&l) {
                return Ok(is_yes(&l));
            }
        }
    }

    fn keep(&mut self, step: StepRecord) {
        self.out.steps.push(step);
        self.w.save(&*self.out);
    }

    /// Take an event into a step's record; the key it was a press of.
    pub fn note(&mut self, step: &mut StepRecord, seen: Seen) -> Option<&'static str> {
        // By another connection than the one being measured: not counted.
        let from = match &seen.what {
            What::Media { from, .. } | What::Key { from, .. } => self.w.link_of(from),
            _ => None,
        };
        let elsewhere = from.is_some() && step.link.is_some() && from != step.link;
        let mut pressed = None;
        if !elsewhere {
            for t in &mut step.keys {
                if t.take(&seen, self.locked) {
                    pressed = Some(t.key);
                }
            }
        }
        if pressed.is_some() && !self.front.is_empty() {
            step.in_front.insert(self.front.clone());
        }
        if !matches!(seen.what, What::OtherKey { .. }) && step.events.len() < KEPT_EVENTS {
            step.events.push(seen);
        }
        pressed
    }

    /// Ask for presses of one key (`hold`: one, held) and count them. Ends
    /// by itself once they came; when they do not, the owner has to say
    /// that they pressed.
    fn presses(&mut self, link: Link, key: &TestKey, hold: bool) -> Go<()> {
        let asked = if hold { 1 } else { 3 };
        let mut step = StepRecord {
            measure: if hold { "M2" } else { "M1" },
            what: if hold { "held for two seconds" } else { "three presses" },
            link: Some(link),
            keys: vec![Tally::new(key, asked)],
            ..Default::default()
        };
        self.drain()?;
        self.w.say(&if hold {
            format!("\n► {} tuşunu 2 saniye basılı tutun, sonra bırakın.", key.cap)
        } else {
            format!("\n► Şimdi {} tuşuna {asked} kez basın.", key.cap)
        });
        let mut last = self.w.clock();
        let mut asked_again = false;
        loop {
            match self.hear(LOOK)? {
                Some(Heard::Seen(seen)) => {
                    if self.note(&mut step, seen).is_some() {
                        self.w.say(&format!("    {}. basış geldi", step.keys[0].presses));
                    }
                    last = self.w.clock();
                }
                Some(Heard::Line(l)) if is_skip(&l) => {
                    step.skipped = true;
                    break;
                }
                Some(Heard::Line(l)) if is_yes(&l) => {
                    step.answer = Some("bastım".into());
                    break;
                }
                _ => {}
            }
            let quiet = self.w.clock().saturating_sub(last);
            let t = &step.keys[0];
            if t.arrived() && t.held_since.is_none() && quiet >= SETTLED {
                break;
            }
            if !asked_again && quiet >= PATIENCE {
                asked_again = true;
                let so_far = match t.presses {
                    0 => "Hiçbir şey gelmedi.".to_owned(),
                    n => format!("{asked} basıştan {n} tanesi geldi."),
                };
                self.w.say(&format!(
                    "    {so_far} Bastıysanız e yazıp Enter'a basın; basmadıysanız şimdi basın. (Atlamak için g)"
                ));
            }
        }
        let t = &step.keys[0];
        let text = if step.skipped {
            "    – Atlandı.".to_owned()
        } else if t.arrived() {
            let held = format!(", {} ms basılı kaldı, {} tekrar", t.longest_hold_ms, t.repeats);
            let held = if hold { held.as_str() } else { "" };
            format!("    ✓ Geldi: {} basış, {} bırakış{held}.", t.presses, t.releases)
        } else if t.raw_presses > 0 {
            format!("    ✗ Tuş geldi ({}), ama Windows kısayolu vermedi.", t.raw_presses)
        } else {
            "    ✗ Gelmedi.".to_owned()
        };
        self.w.say(&text);
        self.keep(step);
        Ok(())
    }

    /// Ask for something done outside this window, and collect until Enter.
    fn watch(&mut self, mut step: StepRecord, text: &str) -> Go<StepRecord> {
        self.drain()?;
        self.w.say(text);
        loop {
            match self.hear(LOOK)? {
                Some(Heard::Seen(seen)) => {
                    if matches!(seen.what, What::Opened { .. } | What::Failed { .. }) {
                        step.opened = Some(seen.what.clone());
                    }
                    self.note(&mut step, seen);
                }
                Some(Heard::Line(l)) => {
                    step.skipped = is_skip(&l);
                    return Ok(step);
                }
                _ => {}
            }
        }
    }

    /// M4, M6 and M7: the two ways the app could use, three presses each.
    fn both(&mut self, measure: &'static str, what: &'static str, link: Option<Link>, text: &str) -> Go<()> {
        let keys = vec![Tally::new(CODE, 3), Tally::new(SHORTCUT, 3)];
        let step = self.watch(StepRecord { measure, what, link, keys, ..Default::default() }, text)?;
        if step.skipped {
            self.w.say("    – Atlandı.");
        } else {
            for (t, key) in step.keys.iter().zip([CODE, SHORTCUT]) {
                let locked = match t.while_locked {
                    0 => String::new(),
                    n => format!(", {n} tanesi ekran kilitliyken"),
                };
                self.w.say(&format!("    {}: {} basış geldi{locked}.", key.cap, t.presses));
            }
        }
        self.keep(step);
        Ok(())
    }

    /// M5: open a program for a key, with another program in front.
    fn opens(&mut self, what: &'static str, way: Way, program: &str, key: &TestKey) -> Go<()> {
        let name = if program == "notepad" { "Not Defteri" } else { "Karakter Eşlem" };
        for last_try in [false, false, true] {
            self.w.ask_probe(&format!("open {} {program}", way.id()));
            let step = StepRecord { measure: "M5", what, keys: vec![Tally::new(key, 1)], ..Default::default() };
            let step = self.watch(
                step,
                &format!(
                    "\n► İnternet tarayıcınızı açın ve sayfanın içine tıklayın. Sonra {} tuşuna bir kez basın.\n  \
                     {name} açılacak. Sonra bu pencereye dönüp Enter'a basın. (Atlamak için g)",
                    key.cap
                ),
            )?;
            self.w.ask_probe("open off");
            let at_terminal = step.in_front.iter().any(|p| TERMINALS.iter().any(|t| p.eq_ignore_ascii_case(t)));
            let again = !step.skipped && !last_try && (at_terminal || step.opened.is_none());
            self.w.say(&match &step.opened {
                _ if step.skipped => "    – Atlandı.".to_owned(),
                _ if again && at_terminal => {
                    "    Basarken öndeki pencere yine buydu. Önce tarayıcının içine tıklayın; bir daha deneyelim."
                        .to_owned()
                }
                _ if again => "    Tuş gelmedi, program açılmadı. Bir daha deneyelim.".to_owned(),
                Some(What::Opened { in_front: true, after_ms, .. }) => format!("    ✓ Öne geldi ({after_ms} ms)."),
                Some(What::Opened { front, .. }) => format!("    ✗ Açıldı ama arkada kaldı (önde: {front})."),
                Some(What::Failed { error }) => format!("    ✗ {error}"),
                _ => "    ✗ Açılmadı.".to_owned(),
            });
            self.keep(step);
            if !again {
                break;
            }
        }
        Ok(())
    }

    /// M3: nothing listens; does Windows or the program in front do
    /// anything with the keys?
    fn leaks(&mut self, what: &'static str, text: &str) -> Go<()> {
        let mut step = StepRecord { measure: "M3", what, ..Default::default() };
        if !self.enter(text)? {
            step.skipped = true;
            self.w.say("    – Atlandı.");
            self.keep(step);
            return Ok(());
        }
        let leaked = self.yes_no(
            "  Bir şey oldu mu: yazı yazıldı, menü ya da program açıldı, ses değişti? \
             (olduysa e, hiçbir şey olmadıysa h yazıp Enter)",
        )?;
        step.answer = Some(if leaked {
            self.w.say("  Hangi tuşta ne oldu? Kısaca yazıp Enter'a basın.");
            format!("oldu: {}", self.line()?.trim())
        } else {
            "hiçbir şey olmadı".into()
        });
        self.keep(step);
        Ok(())
    }

    fn start_probe(&mut self) -> Go<()> {
        self.w.start_probe().map_err(|e| Halt::Failed(format!("dinleyici başlatılamadı: {e:#}")))?;
        let until = self.w.clock() + Duration::from_secs(10);
        while self.w.clock() < until {
            let Some(Heard::Seen(Seen { what: What::Ready { shortcuts, own }, .. })) = self.hear(LOOK)? else {
                continue;
            };
            let mut taken: Vec<String> = shortcuts.into_iter().filter(|s| !s.taken).map(|s| s.shortcut).collect();
            if !own {
                taken.push("f24".into());
            }
            if !taken.is_empty() && taken != self.out.shortcuts_taken {
                self.w.say(&format!(
                    "  Not: şu kısayolu başka bir program kullanıyor, onun ölçümü eksik kalır: {}",
                    taken.join(", ")
                ));
            }
            self.out.shortcuts_taken = taken;
            return Ok(());
        }
        Err(Halt::Failed("dinleyici cevap vermedi".into()))
    }

    /// M8 and M1 on one connection.
    fn all_keys(&mut self, link: Link) -> Go<()> {
        self.w.say(&format!("\n── {}: beş tuş ──", link.name()));
        let (top_key, top_media) = self.w.reach(link);
        self.out.reach.push(Reached { link, top_key, top_media });
        let show = |v: Option<u16>| v.map_or("okunamadı".to_owned(), |v| format!("0x{v:03X}"));
        self.w.say(&format!(
            "  Klavyenin Windows'a söylediği sınır: tuşlar {}, medya kodları {}.",
            show(top_key),
            show(top_media)
        ));
        for key in &KEYS {
            self.presses(link, key, false)?;
        }
        Ok(())
    }

    /// Do the colours and the picture saved over the cable show here?
    fn looks(&mut self, link: Link) -> Go<()> {
        for (i, (what, on_cable, elsewhere)) in LOOKS.into_iter().enumerate() {
            let cable = link == Link::Cable;
            if !cable && !self.seen_on_cable[i] {
                continue;
            }
            let shows = self.yes_no(if cable { on_cable } else { elsewhere })?;
            if cable {
                self.seen_on_cable[i] = shows;
            }
            let answer = Some(if shows { "evet" } else { "hayır" }.to_owned());
            self.keep(StepRecord { measure: "look", what, link: Some(link), answer, ..Default::default() });
        }
        Ok(())
    }

    /// Move the keyboard to `link`; `false`: skipped.
    fn switch_to(&mut self, link: Link, text: &str) -> Go<bool> {
        loop {
            if !self.enter(text)? {
                self.w.say("    – Atlandı.");
                return Ok(false);
            }
            if self.w.connected(link) {
                return Ok(true);
            }
            self.w.say("  Windows klavyeyi bu bağlantıda henüz görmüyor. Bir tuşa basıp birkaç saniye bekleyin.");
        }
    }

    /// Everything but the way back.
    fn steps(&mut self, test: &LayerMap) -> Go<()> {
        self.w.say("\nDeneme atamaları klavyeye yazılıyor…");
        self.w.write_base(test).map_err(|e| Halt::Failed(format!("deneme atamaları yazılamadı: {e:#}")))?;
        self.w.say("  Yazıldı, klavye onayladı.");
        self.start_probe()?;

        self.all_keys(Link::Cable)?;
        self.w.say("\n── Kablo: basılı tutma ──");
        self.presses(Link::Cable, CODE, true)?;
        self.presses(Link::Cable, SHORTCUT, true)?;

        self.w.say("\n── Renkler ve ekran ──");
        self.looks(Link::Cable)?;

        self.w.say("\n── Başka bir pencere öndeyken ──");
        self.both(
            "M4",
            "Task Manager in front",
            None,
            "► Ctrl + Shift + Esc ile Görev Yöneticisi'ni açın ve penceresinin içine tıklayın.\n  \
             Num + tuşuna 3 kez, Num * tuşuna 3 kez basın.\n  \
             Sonra bu pencereye dönüp Enter'a basın. (Atlamak için g)",
        )?;
        self.both(
            "M4",
            "a full-screen game in front",
            None,
            "\n► Tam ekran bir oyununuz varsa açın; oyundayken Num + tuşuna 3 kez, Num * tuşuna 3 kez basın.\n  \
             Sonra bu pencereye dönüp Enter'a basın. (Oyun yoksa g yazıp Enter)",
        )?;

        self.w.say("\n── Tuşla program açma ──");
        self.opens("a Store app by the code", Way::Code, "notepad", CODE)?;
        self.opens("a classic program by the code", Way::Code, "charmap", CODE)?;
        self.opens("a Store app by the shortcut", Way::Shortcut, "notepad", SHORTCUT)?;
        self.opens("a Store app by the code and a shortcut to itself", Way::Own, "notepad", CODE)?;

        self.w.say("\n── Ekran kilitliyken ──");
        self.both(
            "M6",
            "locked",
            None,
            "► Win + L ile ekranı kilitleyin. Kilit ekranında Num + tuşuna 3 kez, Num * tuşuna 3 kez basın.\n  \
             Ekranı açıp bu pencereye dönün ve Enter'a basın. (Atlamak için g)",
        )?;

        self.w.say("\n── Hiçbir şey dinlemezken ──");
        self.w.stop_probe();
        self.leaks(
            "Notepad in front",
            "► Not Defteri'ni açıp içine tıklayın. Beş tuşa birer kez basın: Num +  Num .  Num -  Num *  Num /\n  \
             Ne olduğuna bakın, sonra bu pencereye dönüp Enter'a basın. (Atlamak için g)",
        )?;
        self.leaks(
            "a browser in front",
            "\n► Şimdi aynısını internet tarayıcısı öndeyken yapın: beş tuşa birer kez basın.\n  \
             Sonra bu pencereye dönüp Enter'a basın. (Atlamak için g)",
        )?;
        self.start_probe()?;

        self.w.say("\n── Uykudan sonra ──");
        self.both(
            "M7",
            "after sleep",
            None,
            "► Bilgisayarı uykuya alın (Başlat › Güç › Uyku), sonra uyandırın.\n  \
             Num + tuşuna 3 kez, Num * tuşuna 3 kez basın, sonra Enter'a basın. (Atlamak için g)",
        )?;

        if self.switch_to(
            Link::Receiver,
            "\n── 2.4 GHz ──\n\
             ► Alıcıyı bilgisayara takın, klavyenin arkasındaki anahtarı 2.4G konumuna getirin ve kabloyu çekin.\n  \
             Klavye yazmaya başlayınca Enter'a basın. (Alıcı yoksa g yazıp Enter)",
        )? {
            self.all_keys(Link::Receiver)?;
            self.looks(Link::Receiver)?;
            self.both(
                "M7",
                "receiver out and in again",
                Some(Link::Receiver),
                "\n► Alıcıyı çıkarın, 3 saniye sonra yeniden takın.\n  \
                 Num + tuşuna 3 kez, Num * tuşuna 3 kez basın, sonra Enter'a basın. (Atlamak için g)",
            )?;
        }
        if self.switch_to(
            Link::Bluetooth,
            "\n── Bluetooth ──\n\
             ► Klavyenin arkasındaki anahtarı BT konumuna getirin.\n  \
             Klavye bağlanıp yazmaya başlayınca Enter'a basın. (Eşleşmiş değilse g yazıp Enter)",
        )? {
            self.all_keys(Link::Bluetooth)?;
            self.looks(Link::Bluetooth)?;
        }
        Ok(())
    }
}

/// Write the owner's layer back, waiting for the cable when it is out.
/// `closing`: no time to wait.
pub fn put_back(w: &mut impl World, layer: &LayerMap, mut closing: bool) -> Restored {
    let mut done = Restored::default();
    let (mut said, mut leaving) = (String::new(), false);
    loop {
        let problem = if w.connected(Link::Cable) {
            done.tries += 1;
            match w.write_base(layer) {
                Ok(()) => {
                    done.written = true;
                    return done;
                }
                Err(e) => format!("  Henüz geri yazılamadı: {e:#}\n  Yeniden deneniyor…"),
            }
        } else {
            "► Tuşlarınızı eski hâline getirmek için kabloyu takın ve arkadaki anahtarı ortaya (USB) getirin. Bekliyorum…"
                .to_owned()
        };
        if closing {
            return done;
        }
        // Once, not every second.
        if problem != said {
            w.say(&problem);
            said = problem;
        }
        let next = w.clock() + Duration::from_secs(1);
        while !closing && w.clock() < next {
            match w.next(Duration::from_millis(250)) {
                Some(Heard::Stop) if leaving => return done,
                Some(Heard::Stop) => {
                    leaving = true;
                    w.say("  Tuşlarınız henüz geri yüklenmedi. Yine de çıkmak için bir daha Ctrl + C'ye basın.");
                }
                Some(Heard::Closing) => closing = true,
                _ => {}
            }
        }
    }
}

/// The test assignments on top of the owner's own: writing replaces the
/// whole layer, so theirs go along.
pub fn test_layer(own: &LayerMap, led_of: impl Fn(&str) -> Option<u8>) -> Result<LayerMap> {
    let mut layer = own.clone();
    for key in &KEYS {
        let led = led_of(key.id).ok_or_else(|| anyhow::anyhow!("bu klavyede {} tuşu yok", key.cap))?;
        layer.insert(led, key.action()?);
    }
    Ok(layer)
}

/// Measure, then put the owner's keys back, whatever happened between.
pub fn measure(w: &mut impl World, out: &mut Outcome, backup: &Backup, test: &LayerMap) -> Result<()> {
    let own = backup.layer()?;
    let mut run = Run::new(&mut *w, &mut *out);
    let ended = catch_unwind(AssertUnwindSafe(|| run.steps(test)))
        .unwrap_or_else(|_| Err(Halt::Failed("programda beklenmeyen bir hata oldu".into())));
    out.ended = match &ended {
        Ok(()) => "done".into(),
        Err(Halt::Stopped) => "stopped".into(),
        Err(Halt::Closing) => "closed".into(),
        Err(Halt::Failed(why)) => why.clone(),
    };
    match &ended {
        Ok(()) => w.say("\n── Bitti, tuşlarınız geri yükleniyor ──"),
        Err(Halt::Failed(why)) => w.say(&format!("\nÖlçüm durdu: {why}\nTuşlarınız geri yükleniyor…")),
        Err(_) => w.say("\nÖlçüm durduruldu. Tuşlarınız geri yükleniyor…"),
    }
    out.restored = put_back(w, &own, ended == Err(Halt::Closing));
    if out.restored.written {
        w.say("  ✓ Geri yüklendi, klavye onayladı.");
    }
    out.verdict = verdict(out);
    w.save(out);
    if ended.is_ok() && out.restored.written {
        check_back(w, out, &own);
        w.save(out);
    }
    Ok(())
}

/// The keys are back: have them pressed once. A test code that still
/// arrives means they are not, and the layer is written once more.
pub fn check_back(w: &mut impl World, out: &mut Outcome, own: &LayerMap) {
    for _ in 0..2 {
        let mut run = Run::new(&mut *w, &mut *out);
        let step = StepRecord {
            measure: "back",
            what: "the owner's keys again",
            keys: KEYS.iter().map(|k| Tally::new(k, 0)).collect(),
            ..Default::default()
        };
        let Ok(step) = run.watch(
            step,
            "\n► Son denetim: beş tuşa birer kez basın (Num +  Num .  Num -  Num *  Num /), sonra Enter'a basın.\n  \
             Hepsi eski işini yapmalı.",
        ) else {
            return;
        };
        let test_codes = step.keys.iter().any(|t| t.presses + t.raw_presses > 0);
        let arrived = step.events.iter().any(|e| matches!(e.what, What::Key { down: true, .. } | What::Media { .. }));
        run.keep(step);
        out.restored.checked_by_presses = if test_codes { Some(false) } else { arrived.then_some(true) };
        if !test_codes {
            w.say(if arrived {
                "  ✓ Deneme kodları artık gelmiyor."
            } else {
                "  Tuş görülmedi; klavyenin onayı yeterli sayıldı."
            });
            return;
        }
        w.say("  Bir tuş hâlâ deneme kodunu gönderiyor. Yeniden yazılıyor…");
        let again = put_back(w, own, false);
        out.restored.tries += again.tries;
        out.restored.written = again.written;
        if !again.written {
            return;
        }
    }
}

/// What the numbers say, by the rule written down before measuring
/// (03-tus-eylemleri.md §8).
fn verdict(out: &Outcome) -> Vec<String> {
    let on = |key: &TestKey, link: Link| {
        let step = out.steps.iter().find(|s| s.measure == "M1" && s.link == Some(link) && s.keys[0].key == key.id)?;
        (!step.skipped).then(|| step.keys[0].arrived())
    };
    let word = |came: Option<bool>| match came {
        Some(true) => "geldi",
        Some(false) => "GELMEDİ",
        None => "ölçülmedi",
    };
    let mut lines: Vec<String> = KEYS
        .iter()
        .map(|key| {
            let links = Link::ALL.map(|l| format!("{} {}", l.name(), word(on(key, l))));
            format!("{} ({}): {}", key.cap, key.sends, links.join(" · "))
        })
        .collect();
    for step in out.steps.iter().filter(|s| s.measure == "M5") {
        if let Some(What::Opened { way, program, in_front, .. }) = &step.opened {
            let result = if *in_front { "öne geldi" } else { "arkada kaldı" };
            lines.push(format!("Program açma, {} yolu, {program}: {result}", way.id()));
        }
    }
    for (name, what) in [("Tuş tuş renkler", LOOKS[0].0), ("Yüklenen ekran resmi", LOOKS[1].0)] {
        let shows = Link::ALL.map(|l| {
            let step = out.steps.iter().find(|s| s.measure == "look" && s.what == what && s.link == Some(l));
            let word = match step.and_then(|s| s.answer.as_deref()) {
                Some("evet") => "görünüyor",
                Some(_) => "GÖRÜNMÜYOR",
                None => "bakılmadı",
            };
            format!("{} {word}", l.name())
        });
        lines.push(format!("{name}: {}", shows.join(" · ")));
    }
    let code = Link::ALL.map(|l| on(CODE, l));
    let shortcut = Link::ALL.map(|l| on(SHORTCUT, l));
    let decision = if code[0].is_none() {
        "ölçüm yarım, bir şey söylemez."
    } else if code.contains(&Some(false)) && shortcut.contains(&Some(false)) {
        "iki yol da her bağlantıda gelmedi, yeniden konuşulur."
    } else if code.contains(&Some(false)) {
        "ikinci yol (Ctrl+Alt+Shift+F8 gibi kısayollar)."
    } else if code.contains(&None) {
        "birinci yol (boş medya kodu), ölçülen bağlantılarda geldi."
    } else {
        "birinci yol (boş medya kodu), üç bağlantıda da geldi."
    };
    lines.push(format!("Karar: {decision}"));
    lines
}
