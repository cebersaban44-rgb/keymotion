//! The keyboard's own options (56 bytes: read `11`, written `21`): of them
//! this project changes two, the sleep time and the key response time.
//!
//! What the bytes are comes from AJAZZ's web driver (read as data; evidence
//! level K1), which reads the block on every connection and writes it back
//! whole:
//!
//! | byte | meaning there |
//! |---|---|
//! | 1 | key locks: Windows key 1, Alt+Tab 2, Alt+F4 4 |
//! | 2 | how Fn works |
//! | **3** | minutes without a key press before it sleeps, 0–30; 0: never |
//! | **4** | key response time, 1–5; 1 is the quickest |
//! | 5 | report rate: 3–6 for 1, 2, 4 and 8 kHz |
//! | 6–9, 11, 14–24 | layers, clock, dead zones, calibration, radio, lights |
//! | 0, 10, 12, 13, 25–55 | written 0 |
//!
//! Owners' reports (four firmware versions; K3) show 5 in byte 3, 2, 3 or 5
//! in byte 4, 0 or 6 in byte 5, and 0 in every other byte. A block that says
//! anything else is not one this project knows, and is never written: on a
//! keyboard with magnetic switches the bytes from 8 on are how its keys feel.
//!
//! On firmware 769 the block has a flash page of its own, erased by a write
//! at address 0, so the whole block goes in one packet (protocol notes
//! §F.1). [`super::guard`] checks both sides: the packet
//! ([`super::guard::guard`]) and what changes
//! ([`super::guard::guard_options`]).

use super::guard::Blocked;

/// The whole block; it is only read and written at this length.
pub const LEN: usize = 56;
/// Where the sleep time is.
pub const SLEEP: usize = 3;
/// Where the key response time is.
pub const RESPONSE: usize = 4;
/// Where the report rate is: kept as read.
const REPORT_RATE: usize = 5;

/// The longest sleep time its maker's driver sets, in minutes.
pub const MAX_SLEEP: u8 = 30;
/// The slowest key response its maker's driver sets.
pub const MAX_RESPONSE: u8 = 5;
/// The report rates its maker's driver writes, and 0 as owners' keyboards
/// have it.
const REPORT_RATES: [u8; 5] = [0, 3, 4, 5, 6];

/// The two options this project changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Minutes without a key press before the keyboard sleeps; 0: never.
    pub sleep: u8,
    /// 1–5; 1 is the quickest.
    pub response: u8,
}

impl Options {
    /// Of a block the keyboard answered, when it is one this project knows.
    pub fn decode(block: &[u8]) -> Result<Self, Blocked> {
        check(block)?;
        Ok(Self { sleep: block[SLEEP], response: block[RESPONSE] })
    }

    /// `fresh`, just read, with these two in it and every other byte as it
    /// was.
    pub fn onto(self, fresh: &[u8]) -> Result<[u8; LEN], Blocked> {
        check(fresh)?;
        let mut block = [0u8; LEN];
        block.copy_from_slice(fresh);
        block[SLEEP] = self.sleep;
        block[RESPONSE] = self.response;
        check(&block)?;
        Ok(block)
    }
}

/// Which of the two is to change, and to what; `None` stays as it is on the
/// keyboard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pick {
    pub sleep: Option<u8>,
    pub response: Option<u8>,
}

impl Pick {
    /// The write that puts this in `fresh`, just read; `None` when the
    /// keyboard holds it already.
    pub fn change(self, fresh: &[u8]) -> Result<Option<Change>, Blocked> {
        let held = Options::decode(fresh)?;
        let sleep = self.sleep.unwrap_or(held.sleep);
        let new = Options { sleep, response: self.response.unwrap_or(held.response) }.onto(fresh)?;
        let mut old = [0u8; LEN];
        old.copy_from_slice(fresh);
        Ok((old != new).then_some(Change { old, new }))
    }
}

/// One write of the block: what the keyboard held, whole, and what it is to
/// hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub old: [u8; LEN],
    pub new: [u8; LEN],
}

/// A block as the maker's driver writes it on a keyboard like its owners':
/// the whole of it, the sleep time, key response and report rate in their
/// ranges, and nothing in any other byte.
pub fn check(block: &[u8]) -> Result<(), Blocked> {
    if block.len() != LEN {
        return Err(Blocked::OptionsLength(block.len()));
    }
    let unknown = block.iter().enumerate().find(|&(at, &value)| !match at {
        SLEEP => value <= MAX_SLEEP,
        RESPONSE => (1..=MAX_RESPONSE).contains(&value),
        REPORT_RATE => REPORT_RATES.contains(&value),
        _ => value == 0,
    });
    match unknown {
        Some((at, &value)) => Err(Blocked::OptionsByte { at, value }),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As owners' keyboards answered: AK980 PRO 3.01, AK980 V2 PRO 1.33.
    #[test]
    fn owners_blocks_are_known_and_keep_everything_else() {
        for (response, rate) in [(5, 0), (3, 6)] {
            let mut block = [0u8; LEN];
            block[3..6].copy_from_slice(&[5, response, rate]);
            assert_eq!(Options::decode(&block), Ok(Options { sleep: 5, response }));
            let new = Options { sleep: 1, response: 4 }.onto(&block).unwrap();
            assert_eq!(new[..6], [0, 0, 0, 1, 4, rate]);
            assert_eq!(new[6..], block[6..]);
            // One of the two alone leaves the other as it is.
            let sleep = Pick { sleep: Some(30), response: None }.change(&block).unwrap().unwrap();
            assert_eq!((sleep.old, &sleep.new[..6]), (block, &[0, 0, 0, 30, response, rate][..]));
            assert_eq!(Pick { sleep: Some(5), response: None }.change(&block), Ok(None), "nothing to write");
            assert_eq!(Pick::default().change(&block), Ok(None));
        }
    }

    #[test]
    fn no_other_block_is_taken_for_one() {
        // What an Epomaker HE80 (magnetic switches) answered.
        let mut he80 = [0u8; LEN];
        for (at, value) in [(5, 6), (8, 0x1E), (9, 0x1E), (11, 1), (14, 1)] {
            he80[at] = value;
        }
        assert!(Options::decode(&he80).is_err());
        let mut plain = [0u8; LEN];
        plain[4] = 2;
        assert!(Options::decode(&plain).is_ok());
        assert_eq!(Options::decode(&[0; LEN]), Err(Blocked::OptionsByte { at: 4, value: 0 }), "all zero");
        assert_eq!(Options::decode(&[0xFF; LEN]), Err(Blocked::OptionsByte { at: 0, value: 0xFF }), "erased flash");
        assert_eq!(Options::decode(&plain[..8]), Err(Blocked::OptionsLength(8)));
        assert_eq!(Options::decode(&[]), Err(Blocked::OptionsLength(0)));
        for o in
            [Options { sleep: 31, response: 2 }, Options { sleep: 5, response: 0 }, Options { sleep: 5, response: 6 }]
        {
            assert!(o.onto(&plain).is_err(), "{o:?}");
        }
    }
}
