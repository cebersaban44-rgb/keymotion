//! The files of a measurement, all under `~/.keymotion`: the lock shared
//! with the other programs of this project that touch the keyboard, the
//! owner's own assignments while the test ones are on the keys, and the
//! results.
//!
//! The keyboard cannot report its keymap ("04 xx" family), so the owner's
//! assignments come from the app's own record of them, `keymap.json`. That
//! file is only read.

use anyhow::{bail, ensure, Context, Result};
use kb_core::keymap::LayerMap;
use kb_protocol::sonix::keymap::KeyAction;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Written first in the lock, so a later run can tell a lock this tool left
/// behind.
const LOCK_MARK: &str = "kb measure, pid ";
/// The owner's assignments while they are not on the keyboard. Its being
/// there means: not put back yet.
const PENDING: &str = "not-restored.json";

/// The folder everything is kept in: `%USERPROFILE%\.keymotion`.
pub fn home() -> Result<PathBuf> {
    let user = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    Ok(PathBuf::from(user.context("kullanıcı klasörü bulunamadı (USERPROFILE)")?).join(".keymotion"))
}

/// Write `text` whole or not at all, and make sure it is on the disk.
fn write_whole(path: &Path, text: &str) -> Result<()> {
    let dir = path.parent().context("klasörsüz dosya")?;
    fs::create_dir_all(dir)?;
    let tmp = path.with_extension("tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)?;
    Ok(())
}

/// The lock file, held until this is dropped.
#[derive(Debug)]
pub struct Lock {
    path: PathBuf,
    text: String,
}

impl Lock {
    /// Take `home/locks/app.lock`, or say who holds it. `running(pid)`: such
    /// a program still runs (a lock this tool left behind in a crash is
    /// taken over once its program is gone; anyone else's never is).
    pub fn take(home: &Path, now: &str, running: impl Fn(u32) -> bool) -> Result<Self> {
        let path = home.join("locks").join("app.lock");
        fs::create_dir_all(home.join("locks"))?;
        let text = format!("{LOCK_MARK}{}, {now}\n", std::process::id());
        for _ in 0..2 {
            match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut f) => {
                    f.write_all(text.as_bytes())?;
                    return Ok(Self { path, text });
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    let held = fs::read_to_string(&path).unwrap_or_default();
                    let own = held
                        .strip_prefix(LOCK_MARK)
                        .and_then(|rest| rest.split(',').next())
                        .and_then(|pid| pid.trim().parse::<u32>().ok());
                    if own.is_some_and(|pid| !running(pid)) {
                        fs::remove_file(&path)?;
                        continue;
                    }
                    bail!(
                        "Klavye ya da uygulama şu an başka bir iş için ayrılmış; hiçbir şey yazılmadı.\n  \
                         Kilit: {}\n  İçinde yazan: {}\n  \
                         O iş bittiyse ve dosya geride kaldıysa dosyayı silip yeniden deneyin.",
                        path.display(),
                        held.lines().next().map(str::trim).filter(|l| !l.is_empty()).unwrap_or("(boş)")
                    );
                }
                Err(e) => return Err(e).with_context(|| format!("kilit alınamadı: {}", path.display())),
            }
        }
        bail!("kilit alınamadı: {}", path.display())
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if fs::read_to_string(&self.path).is_ok_and(|t| t == self.text) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// The owner's base layer, kept while the test assignments are on the keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    pub version: u32,
    pub model: String,
    pub made: String,
    /// The `keymap.json` it was read from; `None`: the app has no record,
    /// so the keys are taken to be at their factory function.
    pub source: Option<String>,
    /// LED index → table entry as 8 hex digits, as `keymap.json` has it.
    base: BTreeMap<String, String>,
}

impl Backup {
    pub const VERSION: u32 = 1;

    /// The app's record says something else by now (`files`: where to look
    /// when the backup names no file): the owner has saved keys since, or
    /// the record can't be read. Writing the backup would take those away.
    pub fn is_older_than_the_record(&self, files: &[PathBuf]) -> bool {
        let from = self.source.as_ref().map(PathBuf::from).filter(|f| f.is_file());
        let files = from.map_or_else(|| files.to_vec(), |f| vec![f]);
        match (owners_base(&files, &self.model), self.layer()) {
            (Ok((now, _)), Ok(then)) => now != then,
            _ => true,
        }
    }

    pub fn new(model: &str, made: &str, source: Option<String>, base: &LayerMap) -> Result<Self> {
        let base = base
            .iter()
            .map(|(led, action)| Ok((led.to_string(), hex(action.encode()?))))
            .collect::<Result<BTreeMap<_, _>>>()?;
        Ok(Self { version: Self::VERSION, model: model.to_owned(), made: made.to_owned(), source, base })
    }

    /// The layer to write back.
    pub fn layer(&self) -> Result<LayerMap> {
        ensure!(self.version == Self::VERSION, "yedek dosyası bu sürümün değil ({})", self.version);
        layer(&self.base)
    }
}

fn hex(e: [u8; 4]) -> String {
    e.iter().map(|b| format!("{b:02x}")).collect()
}

/// A stored layer as actions. An entry this program can't write back fails
/// the whole: a backup that loses a key is none.
fn layer(entries: &BTreeMap<String, String>) -> Result<LayerMap> {
    entries
        .iter()
        .map(|(led, entry)| {
            let known = u32::from_str_radix(entry, 16)
                .ok()
                .filter(|_| entry.len() == 8)
                .and_then(|v| KeyAction::decode(v.to_be_bytes()))
                .zip(led.parse::<u8>().ok());
            let (action, led) = known.with_context(|| format!("bilinmeyen tuş ataması: {led} = {entry}"))?;
            Ok((led, action))
        })
        .collect()
}

/// The base layer `keymap.json` (its text) holds for `model`; `None` when
/// the app never wrote one (`writtenMs` is null: "no keys of the owner's"
/// would be a claim no one made).
fn base_in(text: &str, model: &str) -> Result<Option<LayerMap>> {
    #[derive(Deserialize)]
    struct File {
        version: u32,
        #[serde(default)]
        models: BTreeMap<String, Model>,
    }
    #[derive(Deserialize, Default)]
    struct Model {
        #[serde(default)]
        base: Layer,
    }
    #[derive(Deserialize, Default)]
    struct Layer {
        #[serde(default)]
        entries: BTreeMap<String, String>,
        #[serde(default, rename = "writtenMs")]
        written_ms: Option<u64>,
    }
    let file: File = serde_json::from_str(text).context("dosya okunamadı")?;
    ensure!(file.version == 1, "dosyanın sürümü bilinmiyor ({})", file.version);
    let written = |l: &&Layer| l.written_ms.is_some() || !l.entries.is_empty();
    file.models.get(model).map(|m| &m.base).filter(written).map(|l| layer(&l.entries)).transpose()
}

/// Whether this program's `%APPDATA%` is another app's private copy of it,
/// and whose: so it is for whatever the Claude desktop app starts, with no
/// other sign of it (measured 2026-11-22, `kb_winsys::package`). The app's
/// record read there may be an old one. A file written there and looked for
/// in the packages' folders tells.
pub fn boxed_in() -> Option<String> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let (roaming, local) = (var("APPDATA")?, var("LOCALAPPDATA")?);
    let name = format!("kb-measure-{}.tmp", std::process::id());
    let probe = roaming.join(&name);
    fs::write(&probe, b"kb measure: deleted right away").ok()?;
    let packages = fs::read_dir(local.join("Packages")).ok();
    let whose = packages
        .into_iter()
        .flatten()
        .flatten()
        .find(|p| p.path().join("LocalCache").join("Roaming").join(&name).symlink_metadata().is_ok());
    let _ = fs::remove_file(&probe);
    whose.map(|p| p.file_name().to_string_lossy().into_owned())
}

/// Where the app keeps `keymap.json`: its own folder, and the Store copy's.
pub fn records() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut out: Vec<PathBuf> = var("APPDATA").into_iter().map(|d| d.join("dev.keymotion")).collect();
    let packages = var("LOCALAPPDATA").and_then(|d| fs::read_dir(d.join("Packages")).ok());
    for p in packages.into_iter().flatten().flatten() {
        if p.file_name().to_string_lossy().to_ascii_lowercase().contains("keymotion") {
            out.push(p.path().join("LocalCache").join("Roaming").join("dev.keymotion"));
        }
    }
    out.into_iter().map(|d| d.join("keymap.json")).filter(|f| f.is_file()).collect()
}

/// The owner's base layer out of `files`, and the file it is from. Two
/// files that say different things stop the measurement: only the owner
/// knows which app wrote last.
pub fn owners_base(files: &[PathBuf], model: &str) -> Result<(LayerMap, Option<PathBuf>)> {
    let mut found: Option<(LayerMap, PathBuf)> = None;
    for file in files {
        let text = fs::read_to_string(file).with_context(|| format!("okunamadı: {}", file.display()))?;
        let Some(base) = base_in(&text, model).with_context(|| file.display().to_string())? else { continue };
        match &found {
            Some((other, first)) if *other != base => bail!(
                "Bu bilgisayarda iki Keymotion kopyası var ve tuş atamaları farklı; hangisinin klavyede \
                 olduğu bilinmiyor, hiçbir şey yazılmadı.\n  {}\n  {}\n  \
                 Doğru olanı `--keymap DOSYA` ile verin.",
                first.display(),
                file.display()
            ),
            Some(_) => {}
            None => found = Some((base, file.clone())),
        }
    }
    Ok(found.map_or_else(Default::default, |(base, file)| (base, Some(file))))
}

/// The measurement's own folder.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(home: &Path) -> Self {
        Self { dir: home.join("measure") }
    }

    pub fn pending_path(&self) -> PathBuf {
        self.dir.join(PENDING)
    }

    /// The assignments still to be put back, if any. One that can't be read
    /// is an error, not "none".
    pub fn pending(&self) -> Result<Option<Backup>> {
        let path = self.pending_path();
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("yedek okunamadı: {}", path.display())),
        };
        let backup: Backup =
            serde_json::from_str(&text).with_context(|| format!("yedek okunamadı: {}", path.display()))?;
        backup.layer()?;
        Ok(Some(backup))
    }

    /// Keep `backup` until it is on the keyboard again. Before anything is
    /// written to the keyboard.
    pub fn keep(&self, backup: &Backup) -> Result<()> {
        ensure!(!self.pending_path().exists(), "geri yüklenmemiş bir yedek var: {}", self.pending_path().display());
        write_whole(&self.pending_path(), &serde_json::to_string_pretty(backup)?)?;
        // What a crash would leave is read now, not then.
        ensure!(self.pending()?.as_ref() == Some(backup), "yedek dosyası yazıldığı gibi okunmadı");
        Ok(())
    }

    /// The assignments are on the keyboard again: the backup stays, under a
    /// name that says so.
    pub fn done(&self, stamp: &str) -> Result<()> {
        self.set_aside(&format!("restored-{stamp}.json")).map(drop)
    }

    /// The owner has put newer keys on the keyboard and keeps them: the
    /// backup stays, out of the way.
    pub fn not_used(&self, stamp: &str) -> Result<PathBuf> {
        self.set_aside(&format!("not-used-{stamp}.json"))
    }

    fn set_aside(&self, name: &str) -> Result<PathBuf> {
        let to = self.dir.join(name);
        fs::rename(self.pending_path(), &to).context("yedek dosyasının adı değiştirilemedi")?;
        Ok(to)
    }

    pub fn result_path(&self, stamp: &str) -> PathBuf {
        self.dir.join(format!("result-{stamp}.json"))
    }

    pub fn save_result(&self, stamp: &str, result: &impl Serialize) -> Result<()> {
        write_whole(&self.result_path(stamp), &serde_json::to_string_pretty(result)?)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A folder of the test's own, removed with it.
    pub struct Temp(pub PathBuf);

    impl Temp {
        pub fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("kb-measure-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const MODEL: &str = "ajazz-ak980-pro";

    fn record(entries: &str) -> String {
        format!(
            r#"{{"version":1,"models":{{"{MODEL}":{{"base":{{"entries":{{{entries}}},"writtenMs":5}},"fn":{{"entries":{{}},"writtenMs":null}}}}}}}}"#
        )
    }

    #[test]
    fn the_lock_is_one_programs_at_a_time() {
        let t = Temp::new("lock");
        let own = Lock::take(&t.0, "now", |_| true).unwrap();
        let e = Lock::take(&t.0, "now", |_| true).unwrap_err().to_string();
        assert!(e.contains("app.lock") && e.contains(&format!("pid {}", std::process::id())), "{e}");
        drop(own);
        drop(Lock::take(&t.0, "now", |_| true).unwrap());
        assert!(!t.0.join("locks/app.lock").exists());
    }

    #[test]
    fn only_a_lock_this_tool_left_is_taken_over() {
        let t = Temp::new("lock-left");
        let file = t.0.join("locks").join("app.lock");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "kb measure, pid 424242, 2026-12-31\n").unwrap();
        assert!(Lock::take(&t.0, "now", |pid| pid == 424_242).is_err(), "still running");
        assert!(Lock::take(&t.0, "now", |_| false).is_ok());
        for other in ["e2e session", "", "kb measure, pid x"] {
            fs::write(&file, other).unwrap();
            assert!(Lock::take(&t.0, "now", |_| false).is_err(), "{other:?}");
            assert_eq!(fs::read_to_string(&file).unwrap(), other, "left alone");
        }
    }

    #[test]
    fn the_owners_keys_come_from_the_apps_record() {
        let t = Temp::new("record");
        let (a, b) = (t.0.join("a.json"), t.0.join("b.json"));
        // Num + sends Win+L, Caps Lock is off.
        fs::write(&a, record(r#""123":"02080f00","55":"05030000""#)).unwrap();
        let (base, from) = owners_base(std::slice::from_ref(&a), MODEL).unwrap();
        assert_eq!(from, Some(a.clone()));
        assert_eq!(base[&123], KeyAction::Key { mods: 8, code: 0x0F });
        assert_eq!(base[&55], KeyAction::Disabled);
        // The same in both copies of the app is no question.
        fs::write(&b, record(r#""123":"02080f00","55":"05030000""#)).unwrap();
        assert!(owners_base(&[a.clone(), b.clone()], MODEL).is_ok());
        fs::write(&b, record("")).unwrap();
        assert!(owners_base(&[a.clone(), b.clone()], MODEL).is_err(), "which one is on the keyboard?");
        // Another keyboard's record says nothing about this one.
        fs::write(&b, r#"{"version":1,"models":{"other":{"base":{"entries":{"1":"02000400"}}}}}"#).unwrap();
        assert_eq!(owners_base(&[b.clone(), a.clone()], MODEL).unwrap().1, Some(a));
        assert_eq!(owners_base(&[b], MODEL).unwrap(), (LayerMap::new(), None));
        assert_eq!(owners_base(&[], MODEL).unwrap(), (LayerMap::new(), None));
    }

    #[test]
    fn a_layer_never_written_is_no_record() {
        let t = Temp::new("never");
        let (a, b) = (t.0.join("a.json"), t.0.join("b.json"));
        fs::write(&a, record("").replace("\"writtenMs\":5", "\"writtenMs\":null")).unwrap();
        assert_eq!(owners_base(std::slice::from_ref(&a), MODEL).unwrap(), (LayerMap::new(), None));
        // Written, with every key at its own function: that is one.
        fs::write(&b, record("")).unwrap();
        assert_eq!(owners_base(std::slice::from_ref(&b), MODEL).unwrap(), (LayerMap::new(), Some(b.clone())));
        // And only that copy of the app has a say.
        fs::write(&b, record(r#""123":"02080f00""#)).unwrap();
        assert_eq!(owners_base(&[a, b.clone()], MODEL).unwrap().1, Some(b));
    }

    #[test]
    fn a_backup_knows_when_newer_keys_were_saved() {
        let t = Temp::new("newer");
        let file = t.0.join("keymap.json");
        fs::write(&file, record(r#""123":"02080f00""#)).unwrap();
        let (base, _) = owners_base(std::slice::from_ref(&file), MODEL).unwrap();
        let named = Backup::new(MODEL, "now", Some(file.display().to_string()), &base).unwrap();
        assert!(!named.is_older_than_the_record(&[]));
        fs::write(&file, record(r#""123":"02000400""#)).unwrap();
        assert!(named.is_older_than_the_record(&[]));
        fs::write(&file, "{").unwrap();
        assert!(named.is_older_than_the_record(&[]), "nobody knows: asked");
        // Made when the app had no record, and it has one now.
        let none = Backup::new(MODEL, "now", None, &LayerMap::new()).unwrap();
        assert!(!none.is_older_than_the_record(&[]));
        fs::write(&file, record(r#""123":"02000400""#)).unwrap();
        assert!(none.is_older_than_the_record(&[file]));
    }

    #[test]
    fn a_record_that_cannot_be_put_back_stops_it() {
        for bad in [record(r#""123":"0502""#), record(r#""123":"05020100""#), record(r#""x":"02000400""#)] {
            assert!(base_in(&bad, MODEL).is_err(), "{bad}");
        }
        assert!(base_in("{", MODEL).is_err());
        assert!(base_in(r#"{"version":2,"models":{}}"#, MODEL).is_err(), "a newer app's file");
    }

    #[test]
    fn a_backup_stays_until_it_is_done() {
        let t = Temp::new("backup");
        let store = Store::new(&t.0);
        assert_eq!(store.pending().unwrap(), None);
        let base = LayerMap::from([(123, KeyAction::Consumer(0x192)), (33, KeyAction::key(0x04))]);
        let backup = Backup::new(MODEL, "now", None, &base).unwrap();
        store.keep(&backup).unwrap();
        assert_eq!(store.pending().unwrap().unwrap().layer().unwrap(), base);
        assert!(store.keep(&backup).is_err(), "never written over");
        store.done("1").unwrap();
        assert_eq!(store.pending().unwrap(), None);
        assert!(t.0.join("measure/restored-1.json").is_file());
        store.keep(&backup).unwrap();
        assert!(store.not_used("2").unwrap().ends_with("not-used-2.json"));
        assert_eq!(store.pending().unwrap(), None);
        // One that can't be read is not taken for none.
        fs::write(store.pending_path(), "{").unwrap();
        assert!(store.pending().is_err());
    }
}
