//! The keyboard settings page (`04 17`): sleep time, key response time and
//! the Windows key / Alt+F4 / Alt+Tab locks.
//!
//! Captured from AJAZZ's own Windows driver (AK980 V2 driver 1.0.0.0) talking
//! to an AK980 PRO (USB 0C45:8009, fw 0x0106) on 2026-12-12 with USBPcap
//! (measurement M5, evidence level K2): every change in its System Settings
//! page sends `04 18` → `04 17 01 … 01` (one page) → this page → `04 02`,
//! and the `04 02` echo carries the page's byte sum. The driver never reads
//! the settings back; it always sends the whole page from its own copy.
//!
//! The same page on the family's other keyboards (read as data on
//! 2026-12-31, nothing run; evidence level K1): 58 of the 67 makers'
//! programs looked at, for 56 keyboards, build it with the same 193
//! instructions, each byte from the database field named below. The other
//! nine are of an older make (Marvo KG991W, AULA F98 and F98 Pro, INFI75,
//! EPOMAKER EK68 and EK68 ISO, RECCAZR KW75, Womier WK61 V2, AJAZZ AK832
//! Pro) and put other things on it: a keyboard has the page here only when
//! its own maker's program was read and no keyboard of that make goes by its
//! name and ids (kb-devices, `settings`).
//!
//! Layout (payload bytes):
//!
//! | byte | meaning |
//! |---|---|
//! | 0 | 00 |
//! | 1 | 01 (the driver's profile slot, like the clock page; never changed) |
//! | 2 | Alt+Tab locked (0/1) |
//! | 3 | Alt+F4 locked (0/1) |
//! | 4 | Windows key locked (0/1) |
//! | 5 | `fn_switch`: 0 Fn works while it is held, 1 a press switches it on and off |
//! | 6 | `sleep_time`: 0 never, 1 = 1 min (2 on one keyboard), 2 = 5 min, 3 = 30 min |
//! | 7 | 00 |
//! | 8 | `key_respondtime`: key response level 1–5 |
//! | 62–63 | `AA 55` |
//!
//! No command reads the page, so byte 5 can't be kept as it was: it is
//! written 0, what every one of those programs starts with and sends until
//! its user changes it.

use super::{Invalid, PAYLOAD, TRAILER};

/// The profile slot byte the official driver always sends.
const SLOT: u8 = 0x01;

/// Sleep time choices offered by the official driver, by the AK980 PRO's
/// minutes; another keyboard's are in kb-devices `SettingsSpec`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Sleep {
    Never = 0,
    OneMinute = 1,
    FiveMinutes = 2,
    ThirtyMinutes = 3,
}

impl Sleep {
    /// Parse `never`, `1min`, `5min` or `30min`.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "never" | "off" | "0" => Self::Never,
            "1min" | "1" => Self::OneMinute,
            "5min" | "5" => Self::FiveMinutes,
            "30min" | "30" => Self::ThirtyMinutes,
            _ => return None,
        })
    }
}

/// Highest key response level ("5 Level" in the official driver).
pub const MAX_RESPONSE_LEVEL: u8 = 5;

/// Everything the settings page holds. The page always carries all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyboardSettings {
    pub sleep: Sleep,
    /// 1–5. The driver's text for level 1: wired 2–3 ms, 2.4 GHz 5–6 ms,
    /// Bluetooth 12–13 ms; level 2: 5–6 / 7–9 / 15–16 ms.
    pub response_level: u8,
    pub lock_windows_key: bool,
    pub lock_alt_f4: bool,
    pub lock_alt_tab: bool,
}

impl KeyboardSettings {
    /// What the official driver shows on a fresh install: 5 min, level 2,
    /// nothing locked.
    pub fn driver_default() -> Self {
        Self {
            sleep: Sleep::FiveMinutes,
            response_level: 2,
            lock_windows_key: false,
            lock_alt_f4: false,
            lock_alt_tab: false,
        }
    }
}

/// Encode the data page that follows `04 17 01 … 01`.
pub fn settings_data(s: &KeyboardSettings) -> Result<[u8; PAYLOAD], Invalid> {
    if !(1..=MAX_RESPONSE_LEVEL).contains(&s.response_level) {
        return Err(Invalid::Range { field: "response level", value: s.response_level, max: MAX_RESPONSE_LEVEL });
    }
    let mut p = [0u8; PAYLOAD];
    p[1] = SLOT;
    p[2] = u8::from(s.lock_alt_tab);
    p[3] = u8::from(s.lock_alt_f4);
    p[4] = u8::from(s.lock_windows_key);
    p[6] = s.sleep as u8;
    p[8] = s.response_level;
    p[PAYLOAD - 2..].copy_from_slice(&TRAILER);
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(prefix: &[u8]) -> [u8; PAYLOAD] {
        let mut p = [0u8; PAYLOAD];
        p[..prefix.len()].copy_from_slice(prefix);
        p[62] = 0xAA;
        p[63] = 0x55;
        p
    }

    fn s(sleep: Sleep, level: u8, win: bool, f4: bool, tab: bool) -> KeyboardSettings {
        KeyboardSettings { sleep, response_level: level, lock_windows_key: win, lock_alt_f4: f4, lock_alt_tab: tab }
    }

    /// Every page AJAZZ's driver sent in the M5 capture
    /// (`m5-03-acilis-ve-ayarlar.pcap`, 2026-12-12 22:24–22:26), in order.
    #[test]
    fn matches_every_page_the_official_driver_sent() {
        use Sleep::*;
        let cases = [
            (s(OneMinute, 2, false, false, false), page(&[0, 1, 0, 0, 0, 0, 1, 0, 2])),
            (s(OneMinute, 1, false, false, false), page(&[0, 1, 0, 0, 0, 0, 1, 0, 1])),
            (s(OneMinute, 1, true, false, false), page(&[0, 1, 0, 0, 1, 0, 1, 0, 1])),
            (s(OneMinute, 1, true, true, false), page(&[0, 1, 0, 1, 1, 0, 1, 0, 1])),
            (s(OneMinute, 1, true, true, true), page(&[0, 1, 1, 1, 1, 0, 1, 0, 1])),
            (s(OneMinute, 1, true, true, false), page(&[0, 1, 0, 1, 1, 0, 1, 0, 1])),
            (s(OneMinute, 1, true, false, false), page(&[0, 1, 0, 0, 1, 0, 1, 0, 1])),
            (s(OneMinute, 1, false, false, false), page(&[0, 1, 0, 0, 0, 0, 1, 0, 1])),
            (s(OneMinute, 2, false, false, false), page(&[0, 1, 0, 0, 0, 0, 1, 0, 2])),
            (s(ThirtyMinutes, 2, false, false, false), page(&[0, 1, 0, 0, 0, 0, 3, 0, 2])),
            (s(Never, 2, false, false, false), page(&[0, 1, 0, 0, 0, 0, 0, 0, 2])),
            (s(FiveMinutes, 2, false, false, false), page(&[0, 1, 0, 0, 0, 0, 2, 0, 2])),
        ];
        for (settings, expected) in cases {
            assert_eq!(settings_data(&settings).unwrap(), expected, "{settings:?}");
        }
        assert_eq!(settings_data(&KeyboardSettings::driver_default()).unwrap(), page(&[0, 1, 0, 0, 0, 0, 2, 0, 2]));
    }

    #[test]
    fn the_byte_sum_matches_the_keyboards_echo() {
        // The `04 02` echo after the first page above was `04 02 00 01 03 01`.
        let p = settings_data(&s(Sleep::OneMinute, 2, false, false, false)).unwrap();
        assert_eq!(p.iter().map(|&b| u16::from(b)).sum::<u16>(), 0x0103);
    }

    /// Whatever is chosen, only bytes 2, 3, 4, 6 and 8 differ from page to
    /// page; how Fn works (byte 5) is what the makers' programs start with.
    #[test]
    fn nothing_else_is_ever_on_the_page() {
        for sleep in [Sleep::Never, Sleep::OneMinute, Sleep::FiveMinutes, Sleep::ThirtyMinutes] {
            for level in 1..=MAX_RESPONSE_LEVEL {
                for locks in 0..8u8 {
                    let p = settings_data(&s(sleep, level, locks & 1 != 0, locks & 2 != 0, locks & 4 != 0)).unwrap();
                    let mut fixed = p;
                    for at in [2, 3, 4, 6, 8] {
                        fixed[at] = 0;
                    }
                    assert_eq!(fixed, page(&[0, 1]));
                    assert!(p[2..5].iter().all(|b| *b <= 1) && p[6] <= 3 && (1..=5).contains(&p[8]));
                }
            }
        }
    }

    #[test]
    fn response_level_out_of_range_is_refused() {
        for level in [0, 6, 0xFF] {
            assert!(settings_data(&s(Sleep::Never, level, false, false, false)).is_err());
        }
    }

    #[test]
    fn sleep_names_parse() {
        assert_eq!(Sleep::parse("never"), Some(Sleep::Never));
        assert_eq!(Sleep::parse("1min"), Some(Sleep::OneMinute));
        assert_eq!(Sleep::parse("5MIN"), Some(Sleep::FiveMinutes));
        assert_eq!(Sleep::parse("30min"), Some(Sleep::ThirtyMinutes));
        assert_eq!(Sleep::parse("10min"), None);
    }
}
