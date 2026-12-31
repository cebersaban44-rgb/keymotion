//! `kb measure`: which presses of the keyboard reach Windows, and how
//! (keymotion-notes: surum-1-4-3/03-tus-eylemleri.md §8, M1–M8).
//!
//! It puts five test assignments on the number pad, asks the owner to press
//! them, and puts the owner's own assignments back, also after Ctrl+C, a
//! failure or a closed window. What even that can't cover (the power, a
//! crash of the PC) `kb measure-restore` does from the backup file, which
//! is there from before the first write until the keys are back.
//!
//! "Read back" means here what this keyboard can do: it cannot report its
//! keymap, so the proof of a write is the byte sum it answers with
//! (`kb_core::sonix`, `commit_verified`), and at the end the keys are
//! pressed once more. The owner's assignments come from the app's record of
//! them (store.rs).
//!
//! The listening is a program of its own beside `kb.exe`, `input_probe.exe`
//! (crates/kb-winsys/examples/input_probe): `kb` holds no keyboard
//! listener, and a fault in one leaves the way back to the other.

#[path = "../../../kb-winsys/examples/input_probe/events.rs"]
mod events;
mod plan;
mod store;
#[cfg(test)]
mod tests;

use anyhow::{bail, ensure, Context, Result};
use events::Seen;
use kb_core::detect::{detect, wired_count, DetectedKeyboard};
use kb_core::keymap::LayerMap;
use kb_devices::{ConnectionKind, Model, Protocol};
use kb_protocol::sonix::keymap::Layer;
use kb_transport::hid::Hid;
use plan::{Heard, Link, Outcome, World};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use store::{Backup, Lock, Store};

/// Nothing is left to put back: a closing window need not wait.
static SAFE: AtomicBool = AtomicBool::new(true);

/// A line for the owner. Not `println!`: that panics when the window is
/// gone, and between the first write and the way back nothing may.
fn show(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{text}").and_then(|()| out.flush());
}

/// What arrives, with the run of the probe it is from (0: not the probe).
type Mail = (u32, Heard);

struct Real {
    model: &'static Model,
    started: Instant,
    rx: Receiver<Mail>,
    tx: Sender<Mail>,
    probe_exe: PathBuf,
    probe: Option<(Child, ChildStdin)>,
    /// The probe's runs so far: lines of an earlier one are dropped.
    runs: u32,
    store: Store,
    stamp: String,
}

fn kind_of(link: Link) -> ConnectionKind {
    match link {
        Link::Cable => ConnectionKind::Usb,
        Link::Receiver => ConnectionKind::Dongle,
        Link::Bluetooth => ConnectionKind::Bluetooth,
    }
}

fn found() -> Result<(Hid, Vec<DetectedKeyboard>)> {
    let hid = Hid::new().context("HID alt sistemi açılamadı")?;
    let found = detect(&hid.interfaces(), &[]);
    Ok((hid, found))
}

impl Real {
    /// Listen to the terminal and to Windows ending the program.
    fn new(model: &'static Model, store: Store, stamp: String) -> Result<Self> {
        let probe_exe = std::env::current_exe()?.with_file_name("input_probe.exe");
        let (tx, rx) = channel();
        let lines = tx.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(std::result::Result::ok) {
                if lines.send((0, Heard::Line(line))).is_err() {
                    return;
                }
            }
        });
        let ending = tx.clone();
        kb_winsys::console::on_ending(move |how| match how {
            kb_winsys::console::Ending::Interrupt => {
                let _ = ending.send((0, Heard::Stop));
            }
            kb_winsys::console::Ending::Closing => {
                let _ = ending.send((0, Heard::Closing));
                // Windows ends the program when this returns; it gives five
                // seconds, and one write takes well under one.
                let until = Instant::now() + Duration::from_millis(4_700);
                while !SAFE.load(Ordering::SeqCst) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        })
        .map_err(|e| anyhow::anyhow!("Ctrl+C dinlenemiyor: {e}"))?;
        Ok(Self { model, started: Instant::now(), rx, tx, probe_exe, probe: None, runs: 0, store, stamp })
    }

    /// A question before anything is written; `None`: the owner leaves.
    fn yes_no(&mut self, text: &str) -> Option<bool> {
        show(text);
        loop {
            match self.next(Duration::from_millis(200)) {
                Some(Heard::Line(l)) if plan::is_yes(&l) => return Some(true),
                Some(Heard::Line(l)) if plan::is_no(&l) => return Some(false),
                Some(Heard::Line(_)) => show("e ya da h yazıp Enter'a basın."),
                Some(Heard::Stop | Heard::Closing) => return None,
                _ => {}
            }
        }
    }

    fn keyboard(&self, link: Link) -> Option<(Hid, DetectedKeyboard)> {
        let (hid, found) = found().ok()?;
        let k = found.into_iter().find(|k| k.model.id == self.model.id && k.connection == kind_of(link))?;
        Some((hid, k))
    }

    /// The keyboard's ids on every connection, as `0C45:8009`.
    fn ids(&self) -> Vec<(String, ConnectionKind)> {
        self.model.modes.iter().map(|m| (format!("{:04X}:{:04X}", m.vid, m.pid), m.kind)).collect()
    }
}

impl World for Real {
    fn next(&mut self, wait: Duration) -> Option<Heard> {
        let until = Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok((0, heard)) => return Some(heard),
                Ok((run, heard)) if run == self.runs && self.probe.is_some() => return Some(heard),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    }

    fn clock(&self) -> Duration {
        self.started.elapsed()
    }

    fn say(&mut self, text: &str) {
        show(text);
    }

    fn write_base(&mut self, layer: &LayerMap) -> Result<()> {
        // Looks again for other programs (Keymotion opened meanwhile).
        let (mut drv, model) = crate::open_command()?;
        ensure!(model.id == self.model.id, "kabloda başka bir klavye var: {}", model.name);
        drv.apply_keymap(Layer::Base, layer.iter().map(|(&led, &action)| (led, action)))?;
        Ok(())
    }

    fn connected(&mut self, link: Link) -> bool {
        self.keyboard(link).is_some_and(|(_, k)| link != Link::Cable || k.command.is_some())
    }

    fn reach(&mut self, link: Link) -> (Option<u16>, Option<u16>) {
        let Some((hid, k)) = self.keyboard(link) else { return (None, None) };
        let reach = k.reach(|i| hid.report_descriptor_at(&i.path).ok());
        (reach.key, reach.media)
    }

    fn link_of(&self, from: &str) -> Option<Link> {
        // The receiver and Bluetooth share their ids; the path tells.
        if from.ends_with(" BT") {
            return Some(Link::Bluetooth);
        }
        let name = from.split(' ').next()?;
        let ids = self.ids();
        let (_, kind) = ids.iter().find(|(id, kind)| id == name && *kind != ConnectionKind::Bluetooth)?;
        Link::ALL.into_iter().find(|&l| kind_of(l) == *kind)
    }

    fn start_probe(&mut self) -> Result<()> {
        self.stop_probe();
        let mut cmd = Command::new(&self.probe_exe);
        cmd.arg("--json").stdin(Stdio::piped()).stdout(Stdio::piped());
        for (ids, _) in self.ids() {
            cmd.args(["--device", &ids]);
        }
        for s in plan::shortcuts() {
            cmd.args(["--shortcut", s]);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: a console of its own, so Ctrl+C here is not
            // its business. It ends when its input does.
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn().with_context(|| self.probe_exe.display().to_string())?;
        let input = child.stdin.take().context("dinleyicinin girişi yok")?;
        let output = child.stdout.take().context("dinleyicinin çıkışı yok")?;
        self.runs += 1;
        let (run, tx) = (self.runs, self.tx.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(std::result::Result::ok) {
                if let Ok(seen) = serde_json::from_str::<Seen>(&line) {
                    let _ = tx.send((run, Heard::Seen(seen)));
                }
            }
            let _ = tx.send((run, Heard::ProbeGone));
        });
        self.probe = Some((child, input));
        Ok(())
    }

    fn stop_probe(&mut self) {
        let Some((mut child, input)) = self.probe.take() else { return };
        // Its input ends, and so does it; a moment for that.
        drop(input);
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
    }

    fn ask_probe(&mut self, order: &str) {
        if let Some((_, input)) = &mut self.probe {
            let _ = writeln!(input, "{order}").and_then(|()| input.flush());
        }
    }

    fn save(&mut self, outcome: &Outcome) {
        if let Err(e) = self.store.save_result(&self.stamp, outcome) {
            show(&format!("  Sonuç dosyası yazılamadı: {e:#}"));
        }
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        self.stop_probe();
    }
}

/// `kb` runs under this process id. The name too: Windows gives the id of
/// a program that is gone to another one.
fn running(pid: u32) -> bool {
    kb_winsys::running_programs().iter().any(|p| p.pid == pid && p.name.eq_ignore_ascii_case("kb.exe"))
}

/// The keyboard on the cable that may be measured: one the project has
/// tried, on firmware it has tried, alone on the cable.
fn on_the_cable() -> Result<(&'static Model, u16)> {
    let (_, found) = found()?;
    ensure!(wired_count(&found) <= 1, "Kabloda birden çok klavye var. Yalnız ölçülecek olanı takılı bırakın.");
    let k = found
        .into_iter()
        .find(|k| k.connection == ConnectionKind::Usb && k.command.is_some())
        .context("Klavye kabloda görünmüyor. Kabloyu takın ve arkadaki anahtarı ortaya (USB) getirin.")?;
    ensure!(
        k.protocol() == Protocol::SonixFf13 && k.model.tested(),
        "{} bu ölçüm için denenmiş klavyelerden değil; hiçbir şey yazılmadı.",
        k.model.name
    );
    let firmware = k.firmware.unwrap_or_default();
    ensure!(
        k.mode.verified_firmware.contains(&firmware),
        "{} yazılım 0x{firmware:04X}: tuş atama bu yazılımda denenmemiş; hiçbir şey yazılmadı.",
        k.model.name
    );
    Ok((k.model, firmware))
}

/// Put what `backup` holds back on the keyboard and set the file aside.
/// Keys the owner has saved since are not written over without asking.
/// `false`: the owner left, nothing changed.
fn restore_now(world: &mut Real, backup: &Backup) -> Result<bool> {
    ensure!(backup.model == world.model.id, "yedek başka bir klavyenin: {}", backup.model);
    let layer = backup.layer()?;
    if backup.is_older_than_the_record(&store::records()) {
        let answer = world.yes_no(&format!(
            "{} tarihli yedek, Keymotion'ın şimdiki tuş kaydından farklı: ölçümden sonra tuş ataması kaydetmiş olabilirsiniz.\n\
             Yedek yüklenirse o yeni atamalar klavyeden silinir. Yine de yedek yüklensin mi? (e/h)",
            backup.made
        ));
        match answer {
            Some(true) => {}
            Some(false) => {
                let kept = world.store.not_used(&world.stamp)?;
                show(&format!(
                    "Klavyeye hiçbir şey yazılmadı. Yedek kenara kondu: {}\n\
                     Sayı bölümündeki tuşlar hâlâ işini yapmıyorsa Keymotion'da bir tuşu değiştirip kaydedin, sonra\n\
                     geri alıp yeniden kaydedin.",
                    kept.display()
                ));
                return Ok(true);
            }
            None => {
                show("Vazgeçildi. Yedek duruyor, klavyeye hiçbir şey yazılmadı.");
                return Ok(false);
            }
        }
    }
    SAFE.store(false, Ordering::SeqCst);
    show(&format!("{} tarihli yedek geri yükleniyor ({})…", backup.made, own_keys(layer.len())));
    let done = plan::put_back(world, &layer, false);
    let kept = if done.written { world.store.done(&world.stamp) } else { Ok(()) };
    SAFE.store(true, Ordering::SeqCst);
    ensure!(done.written, "Geri yüklenmedi. Yedek duruyor: {}", world.store.pending_path().display());
    kept?;
    show("✓ Tuşlarınız geri yüklendi, klavye onayladı.");
    Ok(true)
}

fn own_keys(n: usize) -> String {
    if n == 0 {
        "bütün tuşlar kendi işinde".to_owned()
    } else {
        format!("{n} özel tuş")
    }
}

/// What both commands start with: the files, the lock, and the time (for
/// people, and for file names).
struct Session {
    store: Store,
    _lock: Lock,
    now: String,
    stamp: String,
}

impl Session {
    fn open() -> Result<Self> {
        let t = kb_core::clock::now();
        let now = format!("{:04}-{:02}-{:02} {:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute);
        let stamp = format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second);
        let home = store::home()?;
        let lock = Lock::take(&home, &now, running)?;
        Ok(Self { store: Store::new(&home), _lock: lock, now, stamp })
    }
}

/// `kb measure-restore`: only the way back, from the backup file.
pub fn restore() -> Result<()> {
    let s = Session::open()?;
    let Some(backup) = s.store.pending()? else {
        show("Geri yüklenecek bir şey yok: son ölçüm tuşlarınızı geri yükleyip bitmiş.");
        return Ok(());
    };
    let models = kb_devices::catalogue().map_err(|e| anyhow::anyhow!("{e}"))?;
    let model = models.iter().find(|m| m.id == backup.model).context("yedekteki klavye bilinmiyor")?;
    restore_now(&mut Real::new(model, s.store.clone(), s.stamp.clone())?, &backup).map(drop)
}

/// `kb measure`: the whole session.
pub fn measure(keymap: Option<&Path>) -> Result<()> {
    let s = Session::open()?;
    crate::ensure_alone()?;
    let (model, firmware) = on_the_cable()?;
    let mut world = Real::new(model, s.store.clone(), s.stamp.clone())?;
    ensure!(world.probe_exe.is_file(), "input_probe.exe, kb.exe'nin yanında değil: {}", world.probe_exe.display());

    // A measurement that did not get to its end: its way back first.
    if let Some(left) = s.store.pending()? {
        show("Son ölçüm yarıda kalmış; önce tuşlarınız geri yükleniyor.");
        if !restore_now(&mut world, &left)? {
            return Ok(());
        }
    }

    let files = keymap.map_or_else(store::records, |f| vec![f.to_path_buf()]);
    let (own, source) = store::owners_base(&files, &model.id)?;
    let geometry = model.geometry.as_ref().context("modelde geometri yok")?;
    let test = plan::test_layer(&own, |id| geometry.keys.iter().find(|k| k.id == id).map(|k| k.led))?;
    let backup = Backup::new(&model.id, &s.now, source.as_ref().map(|p| p.display().to_string()), &own)?;

    show(&format!("{} (yazılım 0x{firmware:04X})\n", model.name));
    show(&format!(
        "Bu ölçüm, sayı bölümündeki beş tuşun başka programlara nasıl ulaştığına bakar. {} adım, 20-25 dakika sürer.\n  \
         • Beş tuş (Num +  Num -  Num *  Num /  Num .) ölçüm boyunca kendi işini yapmaz.\n  \
         • Sonunda, ya da Ctrl + C'ye bastığınızda, tuşlarınız eski hâline getirilir.\n  \
         • {}\n  \
         • Yazdığınız harfler kaydedilmez. Sonuç dosyasında bu beş tuşun, Shift, Ctrl, Alt ve Win tuşlarının basılma\n    \
           zamanları ve o sırada önde olan programların adları bulunur; dosya bu bilgisayarda kalır.\n  \
         • Ölçüm bitene kadar Keymotion'ı açmayın.\n  \
         • İki soru, tuşlara tek tek verip kaydettiğiniz renkler ve ekrana yüklediğiniz resim hakkında. Yoksa,\n    \
           Ctrl + C ile çıkıp önce Keymotion'da kaydedebilirsiniz; istemezseniz sorulara h deyin.",
        plan::TASKS,
        plan::KEEP_OPEN
    ));
    show(&match &source {
        Some(file) => format!("\nEski hâl: {} ({})", own_keys(own.len()), file.display()),
        None => "\nEski hâl: Keymotion bu klavyeye hiç tuş yazmamış; bütün tuşlar fabrika ayarında sayılır.".to_owned(),
    });
    if let Some(app) = store::boxed_in() {
        show(&format!(
            "\nDİKKAT: Bu pencere başka bir uygulamanın içinden açılmış ({app}). Keymotion'ın tuş kaydı buradan eski\n\
             görünebilir ve yanlış tuşlar geri yüklenebilir. Ctrl + C ile çıkıp olcum.cmd dosyasını Dosya Gezgini'nden açın."
        ));
    }
    show("\nAJAZZ'ın programıyla tuş atadıysanız bu atamalar silinir.");
    let go = world.yes_no("\nBaşlayalım mı? (e: başla, h: çık; yazıp Enter'a basın)");
    if go != Some(true) {
        show("Vazgeçildi, klavyeye hiçbir şey yazılmadı.");
        return Ok(());
    }

    // Before the first write: what a crash would need.
    s.store.keep(&backup)?;
    SAFE.store(false, Ordering::SeqCst);
    let mut out = Outcome::new(s.now.clone(), model.name.clone(), format!("0x{firmware:04X}"));
    let measured = plan::measure(&mut world, &mut out, &backup, &test);
    world.stop_probe();
    let kept = if out.restored.back() { s.store.done(&s.stamp) } else { Ok(()) };
    SAFE.store(true, Ordering::SeqCst);
    measured?;

    show("\n── Sonuç ──");
    for line in &out.verdict {
        show(&format!("  {line}"));
    }
    show(&format!("\nSonuç dosyası: {}", s.store.result_path(&s.stamp).display()));
    if !out.restored.back() {
        bail!(
            "TUŞLARINIZ GERİ YÜKLENMEDİ{}. Kabloyu takıp geri-yukle.cmd dosyasını (kb measure-restore) çalıştırın.\n  \
             Yedek: {}",
            if out.restored.written { ": son denetimde bir tuş hâlâ deneme kodunu gönderiyordu" } else { "" },
            s.store.pending_path().display()
        );
    }
    show("Tuşlarınız eski hâlinde. Keymotion'ı açabilirsiniz.");
    kept
}
