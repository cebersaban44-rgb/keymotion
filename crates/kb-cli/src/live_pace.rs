//! `kb live-pace`: how many live frames a second reach an "04 xx" keyboard,
//! with three ways of counting the 50 ms between two of them (pull request
//! 463), and with `--typing` whether typing suffers from it.
//!
//! The two loops are the app's, side by side as there: the device loop (the
//! actor's `run` in device.rs) sends the newest picture and wakes for the next
//! turn or for a new one, and looks for keyboards every two seconds on the
//! same thread; a producer (the agents' worker) makes a new picture every 50
//! ms. Live frames are kept nowhere on the keyboard; some seconds after the
//! last one it shows its own light again.

use crate::raw_keys::Listener;
use crate::typing::Counts;
use anyhow::{Context, Result};
use kb_core::sonix::{DriverError, SonixFf13};
use kb_protocol::sonix::Rgb;
use kb_transport::hid::{Hid, HidChannel};
use std::fmt::Write as _;
use std::io::BufRead;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The app's own numbers (device.rs `LIVE_EVERY` and `ENUMERATE_EVERY`,
/// agent/mod.rs `TICK`).
const LIVE_EVERY: Duration = Duration::from_millis(50);
const TICK: Duration = Duration::from_millis(50);
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// Given up after so many frames in a row that failed.
const GIVE_UP: u32 = 60;

/// One way of counting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// 1.4.2: both loops count from the end of their work.
    Today,
    /// Pull request 463 as it came.
    YaxOff,
    /// The same with a longer rest, and from the end while frames fail.
    Ours,
}

impl Way {
    const ALL: [Self; 3] = [Self::Today, Self::YaxOff, Self::Ours];
    /// Those somebody types with.
    const TYPED: [Self; 2] = [Self::Today, Self::Ours];

    fn name(self) -> &'static str {
        match self {
            Self::Today => "bugünkü",
            Self::YaxOff => "YaxOFF (5 ms)",
            Self::Ours => "bizim (20 ms)",
        }
    }

    /// When the turn of a frame is up that was `due`, and went out from
    /// `start` to `end`. `fails`: it or the one before it didn't arrive.
    fn live_turn(self, due: Instant, start: Instant, end: Instant, fails: bool) -> Instant {
        let beat = next_turn(due, start, LIVE_EVERY);
        match self {
            Self::Today => end + LIVE_EVERY,
            Self::YaxOff => beat.max(end + Duration::from_millis(5)),
            Self::Ours if fails => end + LIVE_EVERY,
            Self::Ours => beat.max(end + Duration::from_millis(20)),
        }
    }

    /// How long the producer rests after the work it began at `start`.
    fn rest(self, due: &mut Instant, start: Instant) -> Duration {
        if self == Self::Today {
            return TICK;
        }
        *due = next_turn(*due, start, TICK);
        let left = due.saturating_duration_since(Instant::now());
        if self == Self::Ours {
            left.max(Duration::from_millis(5))
        } else {
            left
        }
    }
}

/// As in pull request 463: the turn after the one that was `due`.
fn next_turn(due: Instant, start: Instant, every: Duration) -> Instant {
    if start < due {
        due
    } else if start < due + every {
        due + every
    } else {
        start + every
    }
}

/// What a frame came to.
enum Sent {
    Arrived,
    /// The keyboard said `FF`.
    Refused,
    Failed,
}

/// The keyboard, or a stand-in for it in the tests.
trait Lights {
    fn leds(&self) -> Vec<u8>;
    fn frame(&mut self, picture: &[(u8, Rgb)]) -> Sent;
    /// What the actor does every [`LOOK_EVERY`]: the keyboards listed again.
    fn look(&mut self);
}

struct Keyboard {
    drv: SonixFf13<HidChannel>,
    hid: Hid,
    leds: Vec<u8>,
}

impl Lights for Keyboard {
    fn leds(&self) -> Vec<u8> {
        self.leds.clone()
    }
    fn frame(&mut self, picture: &[(u8, Rgb)]) -> Sent {
        match self.drv.realtime_frame(picture.iter().copied()) {
            Ok(()) => Sent::Arrived,
            Err(DriverError::Refused { .. }) => Sent::Refused,
            Err(_) => Sent::Failed,
        }
    }
    fn look(&mut self) {
        let _ = self.hid.refresh();
        let _ = self.hid.interfaces();
    }
}

/// A picture of its own each time: a slow wave of colour.
fn picture(n: u64, leds: &[u8]) -> Vec<(u8, Rgb)> {
    let hue = |i: usize| n as f32 * 1.5 + i as f32 * 3.0;
    leds.iter().enumerate().map(|(i, &led)| (led, crate::hsv(hue(i), 1.0, 0.8))).collect()
}

/// What was measured in one run.
#[derive(Debug, Default)]
struct Pace {
    frames: u32,
    pictures: u32,
    refused: u32,
    failed: u32,
    /// Failed or refused ones in a row, now.
    in_a_row: u32,
    longest_gap: Duration,
    on_cable: Duration,
    took: Duration,
    cpu: Duration,
}

impl Pace {
    fn note(&mut self, sent: &Sent, start: Instant, end: Instant, last: &mut Option<Instant>) {
        match sent {
            Sent::Arrived => {
                self.frames += 1;
                self.in_a_row = 0;
                self.on_cable += end - start;
                if let Some(last) = last.replace(end) {
                    self.longest_gap = self.longest_gap.max(end - last);
                }
            }
            Sent::Refused => self.refused += 1,
            Sent::Failed => self.failed += 1,
        }
        if !matches!(sent, Sent::Arrived) {
            self.in_a_row += 1;
        }
    }

    fn a_second(&self, n: u32) -> f32 {
        n as f32 / self.took.as_secs_f32().max(0.001)
    }

    fn refused_percent(&self) -> f32 {
        100.0 * self.refused as f32 / (self.frames + self.refused + self.failed).max(1) as f32
    }

    const HEAD: &'static str =
        "yöntem         | kare/sn | farklı resim/sn | en uzun ara | kabloda ort. | FF     | başka hata | CPU (bir çekirdek)";

    fn row(&self, way: Way) -> String {
        let cable = self.on_cable.as_secs_f32() * 1000.0 / self.frames.max(1) as f32;
        let cpu = 100.0 * self.cpu.as_secs_f32() / self.took.as_secs_f32().max(0.001);
        format!(
            "{:<14} | {:>7.1} | {:>15.1} | {:>8} ms | {cable:>9.1} ms | {:>4.1} % | {:>10} | {cpu:.1} %",
            way.name(),
            self.a_second(self.frames),
            self.a_second(self.pictures),
            self.longest_gap.as_millis(),
            self.refused_percent(),
            self.failed,
        )
    }
}

/// Both loops for `span`, counting the way of `way`.
fn run_loops(way: Way, span: Duration, lights: &mut dyn Lights) -> Pace {
    let (pictures, new) = mpsc::channel::<(u64, Vec<(u8, Rgb)>)>();
    let (stop, stopped) = mpsc::channel::<()>();
    let leds = lights.leds();
    let producer = std::thread::spawn(move || {
        let (mut due, mut n) = (Instant::now(), 0u64);
        loop {
            let start = Instant::now();
            n += 1;
            if pictures.send((n, picture(n, &leds))).is_err() {
                return;
            }
            match stopped.recv_timeout(way.rest(&mut due, start)) {
                Ok(()) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    let mut pace = Pace::default();
    let (began, cpu) = (Instant::now(), crate::raw_keys::cpu_time());
    let (mut next_live, mut turn, mut next_look) = (began, None::<Instant>, began + LOOK_EVERY);
    let (mut shown, mut went, mut last) = (None::<(u64, Vec<(u8, Rgb)>)>, 0u64, None);
    while began.elapsed() < span && pace.in_a_row < GIVE_UP {
        let now = Instant::now();
        if now >= next_look {
            lights.look();
            next_look = Instant::now() + LOOK_EVERY;
        }
        if let Some((n, colors)) = shown.as_ref().filter(|_| now >= next_live) {
            let start = Instant::now();
            let sent = lights.frame(colors);
            let end = Instant::now();
            pace.note(&sent, start, end, &mut last);
            if matches!(sent, Sent::Arrived) && *n != went {
                went = *n;
                pace.pictures += 1;
            }
            next_live = way.live_turn(next_live, start, end, pace.in_a_row > 0);
            turn = Some(next_live);
        }
        let wake = if shown.is_some() { next_live.min(next_look) } else { next_look };
        match new.recv_timeout(wake.saturating_duration_since(Instant::now())) {
            Ok(first) => {
                // Only the newest of those waiting is ever shown.
                shown = Some(new.try_iter().last().unwrap_or(first));
                let now = Instant::now();
                next_live = turn.map_or(now, |t| now.max(t));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    pace.took = began.elapsed();
    pace.cpu = crate::raw_keys::cpu_time().saturating_sub(cpu);
    drop(stop);
    let _ = producer.join();
    pace
}

/// Plain Turkish without i and ı, which sit elsewhere on a Turkish layout,
/// and without a letter twice in a row.
const SENTENCE: &str = "uzun yolda kervan durur kamp kurar ve sabah erkenden kalkar";

pub struct Plan {
    pub typing: bool,
    pub seconds: Option<u64>,
    pub yes: bool,
}

/// Enter in this window. What is typed into it before that is read and
/// dropped.
struct Enter(mpsc::Receiver<()>);

impl Enter {
    fn listen() -> Self {
        let (enter, pressed) = mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                if line.is_err() || enter.send(()).is_err() {
                    return;
                }
            }
        });
        Self(pressed)
    }

    fn wait(&self) -> Result<()> {
        while self.0.try_recv().is_ok() {}
        self.0.recv().context("bu pencereye yazılamıyor; olcum.cmd dosyasına çift tıklayarak başlatın")
    }
}

type Found = (Keyboard, &'static kb_devices::Model, (u16, u16));

/// The keyboard on the cable, opened; nothing is sent yet.
fn keyboard() -> Result<Found> {
    let (drv, model) = crate::open_command()?;
    let geo = model.geometry.as_ref().context("modelde geometri yok")?;
    let mode = model
        .modes_of(kb_devices::ConnectionKind::Usb)
        .find(|m| model.protocol_of(m) == kb_devices::Protocol::SonixFf13)
        .context("kablo kipi yok")?;
    let leds = geo.keys.iter().map(|k| k.led).collect();
    Ok((Keyboard { drv, hid: Hid::new()?, leds }, model, (mode.vid, mode.pid)))
}

pub fn run(plan: Plan) -> Result<()> {
    let span = Duration::from_secs(plan.seconds.unwrap_or(if plan.typing { 60 } else { 20 }).clamp(5, 120));
    let found = keyboard()?;
    let ways = if plan.typing { &Way::TYPED[..] } else { &Way::ALL[..] };
    if !plan.yes {
        let names = ways.iter().map(|w| w.name()).collect::<Vec<_>>().join(", ");
        println!("{}: {} kez {} sn canlı ışık ({names}).", found.1.name, ways.len(), span.as_secs());
        if plan.typing {
            println!("Bu sırada yazılanlar yalnız bu klavyeden dinlenir; yalnız sayılar tutulur, yazılan tutulmaz.");
        }
        println!(
            "Klavyeye hiçbir şey kaydedilmez, sonda kendi ışığına döner. Hiçbir şey gönderilmedi; başlatmak için --yes."
        );
        return Ok(());
    }
    if plan.typing {
        typing(found, span, &Enter::listen())
    } else {
        pace(found, span)
    }
}

/// Both parts one after another, for the owner of the keyboard: the whole
/// screen is theirs, and nothing starts before they press Enter.
pub fn guided() -> Result<()> {
    let enter = Enter::listen();
    println!("\n  Canlı ışık ölçümü, yaklaşık 4 dakika. Klavyeye hiçbir şey kaydedilmez.\n");
    println!("  - Klavye kabloda olsun, arkadaki anahtar ortada (USB).");
    println!("  - Keymotion kapalı olsun: saatin yanındaki simgesine sağ tıklayın, Çık'ı seçin.");
    println!("  - Önce yalnız bekleyeceğiniz bir bölüm var, sonra bir cümle yazacaksınız.");
    let ready = || loop {
        println!("\n  Hazır olunca Enter'a basın.");
        enter.wait()?;
        match keyboard() {
            Ok(found) => return Ok::<_, anyhow::Error>(found),
            Err(e) => println!("\n  {e}"),
        }
    };
    let both = ready().and_then(|found| {
        pace(found, Duration::from_secs(20))?;
        typing(keyboard()?, Duration::from_secs(60), &enter)
    });
    match &both {
        Ok(()) => {
            println!("\n  Hepsi bu kadar, teşekkürler. Sonuçlar bu klasörde.");
            println!("  Klavye birkaç saniye içinde kendi ışığına döner. Keymotion'ı açabilirsiniz.");
        }
        Err(e) => {
            println!("\n  Ölçüm yarıda kaldı: {e}");
            println!("  Klavyede hiçbir şey değişmedi. olcum.cmd dosyasına yeniden çift tıklayabilirsiniz.");
        }
    }
    println!("\n  Pencereyi kapatmak için Enter'a basın.");
    let _ = enter.wait();
    Ok(())
}

/// Show `out` and keep it in a file of its own beside the tool.
fn keep(name: &str, out: &str) -> Result<()> {
    println!("\n{out}");
    let file = format!("canli-isik-{name}-{}.txt", now());
    std::fs::write(&file, out).with_context(|| format!("{file} yazılamadı"))?;
    println!("Sonuç dosyası: {file}");
    Ok(())
}

/// The keyboard may have been pulled, or another program took it.
fn ensure_it_went(pace: &Pace) -> Result<()> {
    anyhow::ensure!(
        pace.in_a_row < GIVE_UP && pace.frames > 0,
        "Klavye ışığı almıyor. Kabloyu ve arkadaki anahtarı (USB) denetleyin, sonra yeniden başlatın."
    );
    Ok(())
}

fn pace((mut keyboard, model, _): Found, span: Duration) -> Result<()> {
    let ways = Way::ALL;
    println!("\n1. bölüm: klavyede {} kez {} saniye renkli ışık akacak.", ways.len(), span.as_secs());
    println!("Bu sırada hiçbir şeye basmayın, yalnız bekleyin.\n");
    let mut out = format!("{} {}, her biri {} sn\n{}\n", model.name, now(), span.as_secs(), Pace::HEAD);
    for (i, way) in ways.into_iter().enumerate() {
        println!("  {}/{} ...", i + 1, ways.len());
        let pace = run_loops(way, span, &mut keyboard);
        ensure_it_went(&pace)?;
        writeln!(out, "{}", pace.row(way))?;
        sleep(Duration::from_secs(2));
    }
    keep("hiz", &out)
}

fn typing((mut keyboard, model, ids): Found, span: Duration, enter: &Enter) -> Result<()> {
    let ways = Way::TYPED;
    println!("\n2. bölüm: yazma denemesi, {} kez {} saniye.", ways.len(), span.as_secs());
    println!("Klavyede ışık akarken bu cümleyi tekrar tekrar, her zamanki hızınızla yazacaksınız:\n");
    println!("    {SENTENCE}\n");
    println!("- Bu klavyeyle yazın. Cümle bitince Enter'a basıp baştan başlayın.");
    println!("- Yanlış yazarsanız silmeyin, devam edin. Büyük harf ve noktalama yok.");
    println!("- Yazdıklarınız saklanmaz, yalnız sayılar tutulur.");
    let mut out = format!("{} {}, her biri {} sn\n{}\n", model.name, now(), span.as_secs(), Counts::HEAD);
    let mut paces = String::new();
    for (i, way) in ways.into_iter().enumerate() {
        println!("\n{}. deneme. Hazır olunca Enter'a basın.", i + 1);
        enter.wait()?;
        let counts = Arc::new(Mutex::new(Counts::new(SENTENCE)));
        let listener = Listener::start(ids, counts.clone()).map_err(|e| anyhow::anyhow!(e))?;
        println!("Işık açılıyor, 3 saniye bekleyin...");
        ensure_it_went(&run_loops(way, Duration::from_secs(3), &mut keyboard))?;
        let count = |on: bool| counts.lock().unwrap_or_else(|e| e.into_inner()).counting(on);
        println!("\n  >>> YAZIN:  {SENTENCE}\n");
        count(true);
        let pace = run_loops(way, span, &mut keyboard);
        count(false);
        println!("\n\n  >>> DURUN. Ellerinizi klavyeden çekin.");
        // What is down now has this long to come up.
        sleep(Duration::from_secs(2));
        drop(listener);
        ensure_it_went(&pace)?;
        let mut counts = counts.lock().unwrap_or_else(|e| e.into_inner());
        counts.finish();
        anyhow::ensure!(counts.letters > 0, "Bu klavyeden hiç harf gelmedi. Denemeyi ışığı yanan klavyeyle yapın.");
        writeln!(out, "{}", counts.row(way.name()))?;
        writeln!(paces, "{}", pace.row(way))?;
    }
    writeln!(out, "\nYazarken ışığın hızı:\n{}\n{}", Pace::HEAD, paces.trim_end())?;
    // Takes what was typed last, without its Enter, out of the window too.
    println!("\nYazma denemesi bitti. Enter'a basın.");
    enter.wait()?;
    keep("yazma", &out)
}

/// The time now, for a file's name.
fn now() -> String {
    let t = kb_core::clock::now();
    format!("{}{:02}{:02}-{:02}{:02}{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A keyboard whose frames take `cable`.
    struct Slow {
        cable: Duration,
        fails: bool,
    }

    impl Lights for Slow {
        fn leds(&self) -> Vec<u8> {
            (1..=97).collect()
        }
        fn frame(&mut self, picture: &[(u8, Rgb)]) -> Sent {
            assert_eq!(picture.len(), 97);
            sleep(self.cable);
            if self.fails {
                Sent::Refused
            } else {
                Sent::Arrived
            }
        }
        fn look(&mut self) {}
    }

    #[test]
    fn a_frames_time_on_the_cable_counts_only_today() {
        let ms = Duration::from_millis;
        let at = Instant::now();
        for (way, quick, slow) in [(Way::Today, 76, 130), (Way::YaxOff, 50, 85), (Way::Ours, 50, 100)] {
            assert_eq!(way.live_turn(at, at, at + ms(26), false), at + ms(quick), "{way:?}");
            assert_eq!(way.live_turn(at, at, at + ms(80), false), at + ms(slow), "{way:?}");
        }
        assert_eq!(Way::Ours.live_turn(at, at, at + ms(5), true), at + ms(55), "a keyboard that refuses gets rest");
        assert_eq!(Way::YaxOff.live_turn(at, at, at + ms(5), true), at + ms(50));
        // The producer: one that is late never rests less than 5 ms with ours.
        let late = at.checked_sub(ms(500)).unwrap();
        assert!(Way::YaxOff.rest(&mut { late }, late).is_zero());
        assert_eq!(Way::Ours.rest(&mut { late }, late), ms(5));
        assert_eq!(Way::Today.rest(&mut { late }, late), TICK);
    }

    #[test]
    fn the_loops_run_and_ours_sends_more() {
        let run =
            |way| run_loops(way, Duration::from_secs(3), &mut Slow { cable: Duration::from_millis(26), fails: false });
        let (today, ours) = (run(Way::Today), run(Way::Ours));
        println!("{}\n{}\n{}", Pace::HEAD, today.row(Way::Today), ours.row(Way::Ours));
        assert!(today.frames > 20 && ours.frames > today.frames, "{} and {}", today.frames, ours.frames);
        assert!(ours.pictures > 20 && ours.pictures <= ours.frames && ours.refused == 0);
        assert!(ours.a_second(ours.frames) < 21.0, "never more than 20 a second");
        let none =
            run_loops(Way::Ours, Duration::from_secs(1), &mut Slow { cable: Duration::from_millis(1), fails: true });
        assert!(none.frames == 0 && none.refused_percent() == 100.0 && ensure_it_went(&none).is_err());
    }
}
