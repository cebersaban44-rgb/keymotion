//! `kb live-then-keys`: does an "04 xx" keyboard take a key map right after a
//! live light? An owner's report (121, AK980 PRO, firmware 1.06) says no;
//! with macros it was measured with `kb live-then-macro`.
//!
//! What is written is the keyboard's own key map, the one Keymotion's record
//! says it holds, so a write that goes through changes nothing. The keyboard
//! can't report its keys: the byte sum it answers with is all there is.

use anyhow::{Context, Result};
use kb_core::keymap::LayerMap;
use kb_core::sonix::{DriverError, SonixFf13};
use kb_protocol::sonix::keymap::{keymap_table, KeyAction, Layer};
use kb_transport::hid::HidChannel;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Nothing is sent for so long before each try and before the last write: the
/// keyboard has left its live state by then (5 to 6 seconds, measured).
pub const QUIET: Duration = Duration::from_secs(10);
/// Tries at most, and the longest gap: every one that goes through is a write
/// to the keyboard's memory.
const TRIES_MAX: usize = 8;
const GAP_MAX: u64 = 30_000;

pub struct Plan {
    /// Keymotion's `keymap.json`; its usual place when not given.
    pub record: Option<PathBuf>,
    /// There is no record: the keyboard has its factory keys.
    pub factory: bool,
    pub gaps: Vec<u64>,
    pub seconds: f32,
    pub yes: bool,
}

/// What the keyboard took of one write.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Taken {
    All,
    /// It answered with a sum of 0.
    Nothing,
    /// With another sum than the table's.
    Other(u16),
    Failed(String),
}

impl Taken {
    fn of(r: std::result::Result<(), DriverError>) -> Self {
        match r {
            Ok(()) => Self::All,
            Err(DriverError::Checksum { got: 0, .. }) => Self::Nothing,
            Err(DriverError::Checksum { got, .. }) => Self::Other(got),
            Err(e) => Self::Failed(e.to_string()),
        }
    }

    fn line(&self, expected: u16) -> String {
        match self {
            Self::All => format!("0x{expected:04X}  ALDI"),
            Self::Nothing => "0x0000  HİÇ ALMADI".into(),
            Self::Other(got) => format!("0x{got:04X}  YARIM ya da YANLIŞ"),
            Self::Failed(e) => format!("-       HATA: {e}"),
        }
    }
}

/// What the tries say about report 121.
fn verdict(tries: &[(u64, Taken)]) -> &'static str {
    let soon = || tries.iter().filter(|(gap, _)| *gap <= 1000).map(|(_, t)| t);
    let late = || tries.iter().filter(|(gap, _)| *gap >= 6000).map(|(_, t)| t);
    if soon().next().is_none() || late().next().is_none() || tries.iter().any(|(_, t)| matches!(t, Taken::Failed(_))) {
        return "Eksik ölçüm: bir deneme hata verdi ya da 1 saniyeden kısa / 6 saniyeden uzun aralık yok. Yineleyin.";
    }
    if late().any(|t| *t != Taken::All) {
        return "6 saniye sonra da almadı: bekleme yetmiyor ya da neden başka. Düzeltme bu hâliyle yetmez.";
    }
    if soon().all(|t| *t == Taken::Nothing) {
        return "Neden kesinleşti: canlı ışıktan hemen sonra klavye tuş atamayı almıyor, 6 saniye sonra alıyor. Düzeltme doğru.";
    }
    if tries.iter().all(|(_, t)| *t == Taken::All) {
        return "Canlı ışık tuş atamayı engellemiyor: rapor 121'in nedeni başka. Bekleme zararsız ama gereksiz.";
    }
    "Karışık: canlı ışığın etkisi var, her denemede aynı değil. Bekleme doğru; ölçümü bir kez daha yapın."
}

/// The base layer Keymotion's record has for `model`. An entry nobody can
/// read is an error: nothing but the keyboard's own keys may go to it.
fn recorded(text: &str, model: &str) -> Result<LayerMap> {
    let record: serde_json::Value = serde_json::from_str(text).context("kayıt okunamadı")?;
    let entries = record["models"][model]["base"]["entries"]
        .as_object()
        .with_context(|| format!("kayıtta {model} yok; klavye fabrika tuşlarındaysa --factory ekleyin"))?;
    let entry = |(led, hex): (&String, &serde_json::Value)| -> Option<(u8, KeyAction)> {
        let hex = hex.as_str().filter(|h| h.len() == 8)?;
        let action = KeyAction::decode(u32::from_str_radix(hex, 16).ok()?.to_be_bytes())?;
        Some((led.parse().ok()?, action))
    };
    entries.iter().map(|e| entry(e).with_context(|| format!("kayıtta anlaşılmayan girdi: {e:?}"))).collect()
}

fn usual_record() -> Result<PathBuf> {
    Ok(data_folder()?.join("keymap.json"))
}

/// Keymotion's data folder.
pub fn data_folder() -> Result<PathBuf> {
    let roaming = std::env::var_os("APPDATA").context("APPDATA yok")?;
    Ok(Path::new(&roaming).join("dev.keymotion"))
}

/// After [`QUIET`], a green live light for `seconds`, then nothing for `gap`
/// ms: how many frames went, and how long ago the last one is (ms).
pub fn green_light(drv: &mut SonixFf13<HidChannel>, geo: &kb_devices::Geometry, seconds: f32, gap: u64) -> (u32, u128) {
    sleep(QUIET);
    let (start, mut frames, mut last) = (Instant::now(), 0u32, Instant::now());
    while start.elapsed() < Duration::from_secs_f32(seconds) {
        sleep(Duration::from_millis(50));
        if drv.realtime_frame(geo.keys.iter().map(|k| (k.led, [0x20, 0xC0, 0x40]))).is_ok() {
            frames += 1;
        }
        last = Instant::now();
    }
    sleep(Duration::from_millis(gap).saturating_sub(last.elapsed()));
    (frames, last.elapsed().as_millis())
}

/// The time now, for a file's name.
pub fn stamp() -> String {
    let t = kb_core::clock::now();
    format!("{}{:02}{:02}-{:02}{:02}{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second)
}

pub fn run(plan: Plan) -> Result<()> {
    anyhow::ensure!((1..=TRIES_MAX).contains(&plan.gaps.len()), "1 ile {TRIES_MAX} arası deneme");
    anyhow::ensure!(plan.gaps.iter().all(|g| *g <= GAP_MAX), "aralık en çok {GAP_MAX} ms");
    anyhow::ensure!((0.5..=10.0).contains(&plan.seconds), "canlı ışık 0,5 ile 10 saniye arası");
    // Opens the channel and sends nothing yet.
    let (mut drv, model) = crate::open_command()?;
    let geo = model.geometry.as_ref().context("modelde geometri yok")?;
    let text =
        if plan.factory {
            None
        } else {
            let file = plan.record.map_or_else(usual_record, Ok)?;
            Some(std::fs::read_to_string(&file).with_context(|| {
                format!("{} okunamadı; klavye fabrika tuşlarındaysa --factory ekleyin", file.display())
            })?)
        };
    let map = text.as_deref().map(|t| recorded(t, &model.id)).transpose()?.unwrap_or_default();
    let table = keymap_table(map.iter().map(|(&l, &a)| (l, a)))?;
    let expected = table.iter().fold(0u16, |s, &b| s.wrapping_add(u16::from(b)));
    println!("{}: yazılacak olan klavyenin kendi tuş ataması (temel katman):", model.name);
    if map.is_empty() {
        println!("  bütün tuşlar varsayılan");
    }
    for (led, action) in &map {
        let name = geo.keys.iter().find(|k| k.led == *led).map_or("?", |k| k.id.as_str());
        println!("  {name:<10} → {action:?}");
    }
    println!("{} deneme ve sonda bir yazma, yaklaşık {} sn.", plan.gaps.len(), 20 + 15 * plan.gaps.len());
    if !plan.yes {
        println!("Hiçbir şey gönderilmedi. Klavyedeki tuşlar bunlarsa aynı komutu --yes ile çalıştırın.");
        return Ok(());
    }
    let now = stamp();
    if let Some(text) = &text {
        let copy = format!("keymap-yedek-{now}.json");
        std::fs::write(&copy, text).context("yedek yazılamadı; hiçbir şey gönderilmedi")?;
        println!("Kaydın yedeği: {copy}");
    }

    let keys = || map.iter().map(|(&l, &a)| (l, a));
    let mut out = String::new();
    writeln!(out, "{} {now}, beklenen toplam 0x{expected:04X}", model.name)?;
    writeln!(out, "istenen ms | gerçek ms | kare | klavyenin toplamı")?;
    let mut tries = Vec::new();
    for &gap in &plan.gaps {
        let (frames, waited) = green_light(&mut drv, geo, plan.seconds, gap);
        let taken = if frames == 0 {
            Taken::Failed("canlı kare gitmedi".into())
        } else {
            Taken::of(drv.apply_keymap(Layer::Base, keys()))
        };
        let line = format!("{gap:>10} | {waited:>9} | {frames:>4} | {}", taken.line(expected));
        println!("{line}");
        writeln!(out, "{line}")?;
        tries.push((gap, taken));
    }

    // Whatever became of the tries: the keyboard's own keys, once the live
    // state is over for sure.
    let mut back = Taken::Failed("denenmedi".into());
    for _ in 0..3 {
        sleep(QUIET);
        back = Taken::of(drv.apply_keymap(Layer::Base, keys()));
        if back == Taken::All {
            break;
        }
    }
    writeln!(out, "geri koyma (10 sn sessizlikten sonra): {}", back.line(expected))?;
    writeln!(out, "Sonuç: {}", verdict(&tries))?;
    println!("\n{out}");
    let file = format!("live-then-keys-{now}.txt");
    std::fs::write(&file, &out).with_context(|| format!("{file} yazılamadı"))?;
    println!("Tablo: {file}");
    anyhow::ensure!(
        back == Taken::All,
        "Son yazma doğrulanmadı. Keymotion'ı açın, Tuş atama'da bir tuşu değiştirip kaydedin, sonra geri alıp yeniden kaydedin."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verdict_says_what_the_sums_mean() {
        use Taken::*;
        let of = |sums: [Taken; 4]| verdict(&[0, 700, 3000, 6000].into_iter().zip(sums).collect::<Vec<_>>());
        assert!(of([Nothing, Nothing, Nothing, All]).starts_with("Neden kesinleşti"));
        assert!(of([Nothing, Nothing, Other(3), All]).starts_with("Neden kesinleşti"));
        assert!(of([All, All, All, All]).starts_with("Canlı ışık tuş atamayı engellemiyor"));
        assert!(of([Nothing, All, All, All]).starts_with("Karışık"));
        assert!(of([Nothing, Nothing, Nothing, Nothing]).starts_with("6 saniye sonra da almadı"));
        assert!(of([All, All, Failed("x".into()), All]).starts_with("Eksik"));
        assert!(verdict(&[(6000, All)]).starts_with("Eksik"));
    }

    #[test]
    fn only_the_keyboards_own_keys_are_read_from_the_record() {
        let text = r#"{"version":1,"models":{"ajazz-ak980-pro":{"base":{"entries":{"33":"02000500"},"writtenMs":1},
            "fn":{"entries":{"1":"05030000"},"writtenMs":null}}}}"#;
        let map = recorded(text, "ajazz-ak980-pro").unwrap();
        assert_eq!(map.into_iter().collect::<Vec<_>>(), [(33, KeyAction::key(0x05))]);
        assert!(recorded(text, "ajazz-ak820-pro").is_err(), "another keyboard's");
        assert!(recorded(&text.replace("02000500", "FF000500"), "ajazz-ak980-pro").is_err());
        assert!(recorded("{}", "ajazz-ak980-pro").is_err() && recorded("", "ajazz-ak980-pro").is_err());
        let none = r#"{"models":{"ajazz-ak980-pro":{"base":{"entries":{},"writtenMs":1}}}}"#;
        assert!(recorded(none, "ajazz-ak980-pro").unwrap().is_empty());
    }
}
