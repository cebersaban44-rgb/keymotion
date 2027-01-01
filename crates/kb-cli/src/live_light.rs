//! `kb live-then-light`: the same as [`crate::live_keys`] for a lighting effect
//! or the colours of the keys. The app saves those without a wait, and tries
//! once more when the sum is wrong; is that needed, and does it happen?
//!
//! The clock is left out: its `04 02` sum is 0 always, and its data packet is
//! echoed whether it was taken or not. Only the keyboard's screen shows it.

use crate::live_keys::{data_folder, green_light, stamp, QUIET};
use anyhow::{Context, Result};
use clap::ValueEnum;
use kb_core::color::LedCalibration;
use kb_core::sonix::{DriverError, SonixFf13};
use kb_protocol::sonix::{lighting_data, per_key_mode_data, per_key_table, EffectSettings, Rgb};
use kb_transport::hid::HidChannel;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::thread::sleep;

const TRIES_MAX: usize = 6;
const GAP_MAX: u64 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum What {
    /// The stored effect: one packet.
    Effect,
    /// The colours of the keys: the mode (one packet), then the table (nine).
    Colors,
}

pub struct Plan {
    pub what: What,
    /// Colours: with none stored, the design on the app's page.
    pub design: bool,
    /// Keymotion's data folder; the usual one when not given.
    pub data: Option<PathBuf>,
    pub gaps: Vec<u64>,
    pub seconds: f32,
    pub yes: bool,
}

/// A light as it goes to the keyboard, in LED colours.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Light {
    Effect(EffectSettings),
    Colors(BTreeMap<u8, Rgb>, u8),
}

fn sum(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u16, |s, &b| s.wrapping_add(u16::from(b)))
}

impl Light {
    fn save(&self, drv: &mut SonixFf13<HidChannel>) -> kb_core::sonix::Result<()> {
        match self {
            Self::Effect(e) => drv.apply_effect(e),
            Self::Colors(c, brightness) => drv.apply_per_key(c.iter().map(|(&l, &c)| (l, c)), *brightness),
        }
    }

    /// The sums of its sessions, in order.
    fn sums(&self) -> Result<Vec<u16>> {
        Ok(match self {
            Self::Effect(e) => vec![sum(&lighting_data(e)?)],
            Self::Colors(c, brightness) => {
                vec![sum(&per_key_mode_data(*brightness)?), sum(&per_key_table(c.iter().map(|(&l, &c)| (l, c)))?)]
            }
        })
    }

    fn says(&self) -> String {
        match self {
            Self::Effect(e) => format!("efekt: {e:?}"),
            Self::Colors(c, b) if c.is_empty() => format!("tuş renkleri: bütün tuşlar sönük, parlaklık {b}"),
            Self::Colors(c, b) => format!("tuş renkleri: {} tuş, parlaklık {b}", c.len()),
        }
    }

    /// What became of a save: "ALDI", or which session ended with what sum.
    fn outcome(&self, r: kb_core::sonix::Result<()>, sums: &[u16]) -> (bool, String) {
        match r {
            Ok(()) => (true, "ALDI".into()),
            Err(DriverError::Checksum { got, expected }) => {
                let step = match self {
                    Self::Effect(_) => "",
                    Self::Colors(..) if sums.first() == Some(&expected) => "kip: ",
                    Self::Colors(..) => "kip ALDI, renk tablosu: ",
                };
                let how = if got == 0 { "HİÇ ALMADI" } else { "YARIM ya da YANLIŞ" };
                (false, format!("{step}{how} (0x{got:04X}, beklenen 0x{expected:04X})"))
            }
            Err(e) => (false, format!("HATA: {e}")),
        }
    }
}

fn read(data: &Path, file: &str) -> Result<Value> {
    let path = data.join(file);
    let text = std::fs::read_to_string(&path).with_context(|| format!("{} okunamadı", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("{file} anlaşılmadı"))
}

fn color(v: &Value, cal: LedCalibration) -> Result<Rgb> {
    Ok(cal.apply(crate::parse_hex(v.as_str().context("renk yok")?)?))
}

fn level(v: &Value, name: &str) -> Result<u8> {
    v.as_u64().and_then(|n| u8::try_from(n).ok()).with_context(|| format!("kayıtta {name} yok"))
}

fn colors(colors: &Value, brightness: &Value, cal: LedCalibration) -> Result<Light> {
    let map = colors.as_object().context("kayıtta renk listesi yok")?;
    let keys = map.iter().map(|(led, hex)| Ok((led.parse().context("LED numarası")?, color(hex, cal)?)));
    Ok(Light::Colors(keys.collect::<Result<_>>()?, level(brightness, "parlaklık")?))
}

/// What the app last stored on the keyboard, from its `lighting.json`.
fn stored(record: &Value, cal: LedCalibration) -> Result<Light> {
    let state = &record["state"];
    let (effect, saved) = (&state["appliedEffect"], &state["savedPerKey"]);
    match (effect.is_object(), saved.is_object()) {
        (true, false) => Ok(Light::Effect(EffectSettings {
            mode: level(&effect["mode"], "efekt")?,
            color: color(&effect["color"], cal)?,
            rainbow: effect["rainbow"].as_bool().context("kayıtta gökkuşağı yok")?,
            brightness: level(&effect["brightness"], "parlaklık")?,
            speed: level(&effect["speed"], "hız")?,
            direction: level(&effect["direction"], "yön")?,
        })),
        (false, true) => colors(&saved["colors"], &saved["brightness"], cal),
        _ => anyhow::bail!("kayıt klavyede hangi ışığın olduğunu söylemiyor; önce Keymotion'dan bir ışık kaydedin"),
    }
}

/// What is saved after each live light, and what goes back at the end.
fn plan(what: What, design: bool, record: &Value, cal: LedCalibration) -> Result<(Light, Light)> {
    let back = stored(record, cal)?;
    let tried = match (what, &back) {
        (What::Effect, Light::Effect(_)) | (What::Colors, Light::Colors(..)) => back.clone(),
        (What::Effect, _) => anyhow::bail!("klavyede efekt değil tuş renkleri kayıtlı: --what colors kullanın"),
        (What::Colors, _) if design => colors(&record["state"]["perKey"], &record["state"]["perKeyBrightness"], cal)?,
        (What::Colors, _) => anyhow::bail!(
            "klavyede tuş rengi değil efekt kayıtlı. --design ile Keymotion'ın Işıklar sayfasındaki tasarım yazılır: \
             klavyenin içindeki eski renk tablosunun yerine geçer (o tablo şu an görünmüyor), sonda efekt geri konur"
        ),
    };
    Ok((tried, back))
}

pub fn run(p: Plan) -> Result<()> {
    anyhow::ensure!((1..=TRIES_MAX).contains(&p.gaps.len()), "1 ile {TRIES_MAX} arası deneme");
    anyhow::ensure!(p.gaps.iter().all(|g| *g <= GAP_MAX), "aralık en çok {GAP_MAX} ms");
    anyhow::ensure!((0.5..=10.0).contains(&p.seconds), "canlı ışık 0,5 ile 10 saniye arası");
    let data = p.data.map_or_else(data_folder, Ok)?;
    // As the app reads it: its default where there is no such file.
    let cal = if data.join("calibration.json").exists() {
        serde_json::from_value::<LedCalibration>(read(&data, "calibration.json")?)?.sanitized()
    } else {
        LedCalibration::DEFAULT
    };
    let record = read(&data, "lighting.json")?;
    let (tried, back) = plan(p.what, p.design, &record, cal)?;
    let (sums, back_sums) = (tried.sums()?, back.sums()?);
    // Opens the channel and sends nothing yet.
    let (mut drv, model) = crate::open_command()?;
    let geo = model.geometry.as_ref().context("modelde geometri yok")?;
    println!("{}: her denemede yazılacak {}", model.name, tried.says());
    println!("sonda geri konacak {}", back.says());
    println!("{} deneme ve sonda bir yazma, yaklaşık {} sn.", p.gaps.len(), 15 + 16 * p.gaps.len());
    if !p.yes {
        println!("Hiçbir şey gönderilmedi. Klavyede kayıtlı ışık sondakiyse aynı komutu --yes ile çalıştırın.");
        return Ok(());
    }
    let now = stamp();
    let copy = format!("lighting-yedek-{now}.json");
    std::fs::write(&copy, serde_json::to_string_pretty(&record)?)
        .context("yedek yazılamadı; hiçbir şey gönderilmedi")?;
    println!("Kaydın yedeği: {copy}");

    let mut out = String::new();
    writeln!(out, "{} {now}, {}", model.name, tried.says())?;
    writeln!(out, "istenen ms | gerçek ms | kare | sonuç")?;
    for &gap in &p.gaps {
        let (frames, waited) = green_light(&mut drv, geo, p.seconds, gap);
        let (_, said) = if frames == 0 {
            (false, "HATA: canlı kare gitmedi".into())
        } else {
            tried.outcome(tried.save(&mut drv), &sums)
        };
        let line = format!("{gap:>10} | {waited:>9} | {frames:>4} | {said}");
        println!("{line}");
        writeln!(out, "{line}")?;
    }
    // Whatever became of the tries: the light that was there.
    let mut last = (false, String::new());
    for _ in 0..3 {
        sleep(QUIET);
        last = back.outcome(back.save(&mut drv), &back_sums);
        if last.0 {
            break;
        }
    }
    writeln!(out, "geri koyma (10 sn sessizlikten sonra): {}", last.1)?;
    println!("\n{out}");
    let file = format!("live-then-light-{now}.txt");
    std::fs::write(&file, &out).with_context(|| format!("{file} yazılamadı"))?;
    println!("Tablo: {file}");
    anyhow::ensure!(last.0, "Son yazma doğrulanmadı. Keymotion'ı açın, Işıklar'da ışığı yeniden kaydedin.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(applied: Value, saved: Value) -> Value {
        json!({ "version": 1, "state": {
            "appliedEffect": applied, "savedPerKey": saved, "perKey": { "40": "#00ff00" }, "perKeyBrightness": 4,
        } })
    }

    #[test]
    fn only_what_the_record_says_is_stored_goes() {
        let effect =
            json!({ "mode": 1, "color": "#ff8a3d", "rainbow": true, "brightness": 5, "speed": 3, "direction": 0 });
        let saved = json!({ "colors": { "33": "#ff8a3d" }, "brightness": 3 });
        let of = |what, design, r: &Value| plan(what, design, r, LedCalibration::RAW);
        let shows_effect = record(effect, Value::Null);
        let (tried, back) = of(What::Effect, false, &shows_effect).unwrap();
        let e =
            EffectSettings { mode: 1, color: [0xFF, 0x8A, 0x3D], rainbow: true, brightness: 5, speed: 3, direction: 0 };
        assert_eq!((&tried, &back), (&Light::Effect(e), &Light::Effect(e)));
        assert!(of(What::Colors, false, &shows_effect).is_err(), "no colours are stored");
        let (tried, back) = of(What::Colors, true, &shows_effect).unwrap();
        assert_eq!((tried, back), (Light::Colors([(40, [0, 255, 0])].into(), 4), Light::Effect(e)));
        let shows_colors = record(Value::Null, saved);
        let (tried, back) = of(What::Colors, false, &shows_colors).unwrap();
        assert_eq!(tried, Light::Colors([(33, [0xFF, 0x8A, 0x3D])].into(), 3));
        assert_eq!(tried, back);
        assert!(of(What::Effect, false, &shows_colors).is_err());
        assert!(of(What::Effect, false, &record(Value::Null, Value::Null)).is_err());
        assert!(of(What::Effect, false, &json!({})).is_err());
    }

    #[test]
    fn the_table_says_which_session_was_refused() {
        let light = Light::Colors(BTreeMap::new(), 5);
        let sums = light.sums().unwrap();
        let said = |expected, got| light.outcome(Err(DriverError::Checksum { expected, got }), &sums).1;
        assert!(said(sums[0], 0).starts_with("kip: HİÇ ALMADI"));
        assert!(said(sums[1], 7).starts_with("kip ALDI, renk tablosu: YARIM"));
        assert_eq!(light.outcome(Ok(()), &sums), (true, "ALDI".into()));
    }
}
