//! Reports as bytes: building a request, knowing its reply, and keeping the
//! keyboard's serial number out of everything.

use std::ops::Range;

/// Bytes of one report without the report ID.
pub const REPORT_LEN: usize = 64;
/// Bytes of one report as Windows takes it: a zero report ID first.
pub const WIRE_LEN: usize = REPORT_LEN + 1;
/// Where the reply to `01 02` carries the keyboard's serial number.
pub const SERIAL: Range<usize> = 17..29;

/// The buffer to write for a request's bytes: report ID 0, the bytes, zeros.
/// A request is never longer than a report; what is too much is an error of
/// this crate, and the buffer is then left all zero, which the guard refuses.
pub fn wire(request: &[u8]) -> [u8; WIRE_LEN] {
    let mut w = [0u8; WIRE_LEN];
    if let Some(to) = w.get_mut(1..1 + request.len()) {
        to.copy_from_slice(request);
    }
    w
}

/// `report` is the reply to `request` (its bytes without the zeros behind
/// them): it repeats every one of them. AJAZZ's program takes the first
/// report that comes for the reply; we don't, as other programs' replies and
/// the keyboard's own reports come the same way.
pub fn echoes(request: &[u8], report: &[u8]) -> bool {
    report.len() == REPORT_LEN && !request.is_empty() && report.starts_with(request)
}

/// `report` says the keyboard doesn't know `request` (K0: `0D FF` for
/// `0D 01`, `02 07 FF` for `02 07 01`).
pub fn refuses(request: &[u8], report: &[u8]) -> bool {
    let (Some(&group), Some(&command)) = (request.first(), request.get(1)) else { return false };
    report.len() == REPORT_LEN
        && report[0] == group
        && (report[1] == 0xFF
            || (report[1] == command && report[2] == 0xFF && request.get(2).is_some_and(|&a| a != 0xFF)))
}

/// Overwrite the serial number in a report that carries one. Every report
/// goes through this first, before anything keeps, shows, logs or sends it.
pub fn blank_serial(report: &mut [u8]) {
    if report.starts_with(&[0x01, 0x02]) {
        let end = SERIAL.end.min(report.len());
        report[SERIAL.start.min(end)..end].fill(0);
    }
}

/// What the keyboard tells by itself, in the shape of a reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// `02 03 01 p`: another profile is active. Lights, keys and magnetic
    /// settings are now that profile's.
    Profile(u8),
    /// `05 01 area 00 …`: the effect of an area changed.
    Effect { area: u8 },
    /// `0A 01 01 mode`: a mode of one maker's keyboards.
    Custom(u8),
}

/// The notice `report` is, if it is one. The reply to the same question
/// looks alike: ask [`echoes`] first.
pub fn notice(report: &[u8]) -> Option<Notice> {
    match report {
        [0x02, 0x03, 0x01, profile, ..] => Some(Notice::Profile(*profile)),
        [0x05, 0x01, area, 0x00, ..] => Some(Notice::Effect { area: *area }),
        [0x0A, 0x01, 0x01, mode, ..] => Some(Notice::Custom(*mode)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(bytes: &[u8]) -> Vec<u8> {
        wire(bytes)[1..].to_vec()
    }

    #[test]
    fn a_request_is_its_bytes_and_zeros() {
        let w = wire(&[0x03, 0x01, 2, 5]);
        assert_eq!(w.len(), 65);
        assert_eq!(w[..5], [0, 3, 1, 2, 5]);
        assert!(w[5..].iter().all(|&b| b == 0));
        assert_eq!(wire(&[1; 65]), [0; 65], "too long: nothing");
    }

    #[test]
    fn a_reply_repeats_the_whole_request() {
        let request = [0x03, 0x01, 1, 2];
        assert!(echoes(&request, &report(&[0x03, 0x01, 1, 2, 0x29, 0x00])));
        // Another row, another layer, another command, a short report.
        for other in [[3, 1, 1, 3], [3, 1, 0, 2], [3, 6, 1, 2]] {
            assert!(!echoes(&request, &report(&other)), "{other:?}");
        }
        assert!(!echoes(&request, &request));
        assert!(!echoes(&[], &report(&[])));
    }

    #[test]
    fn a_refusal_is_for_its_command() {
        assert!(refuses(&[0x0D, 0x01], &report(&[0x0D, 0xFF])));
        assert!(refuses(&[0x02, 0x07, 0x01], &report(&[0x02, 0x07, 0xFF])));
        assert!(!refuses(&[0x02, 0x0E, 0x00], &report(&[0x02, 0x07, 0xFF])), "another command's");
        assert!(!refuses(&[0x02, 0x0E, 0x00], &report(&[0x0D, 0xFF])), "another group's");
        // Data, not a refusal: the request has no third byte.
        assert!(!refuses(&[0x01, 0x03], &report(&[0x01, 0x03, 0xFF])));
    }

    #[test]
    fn the_serial_number_is_gone_and_nothing_else() {
        let mut info: Vec<u8> = (0..64).collect();
        info[0] = 1;
        info[1] = 2;
        let before = info.clone();
        blank_serial(&mut info);
        assert!(info[17..29].iter().all(|&b| b == 0));
        assert_eq!((&info[..17], &info[29..]), (&before[..17], &before[29..]));
        // Other replies carry none; a cut report doesn't panic.
        let mut feature: Vec<u8> = (0..64).collect();
        feature[..2].copy_from_slice(&[1, 3]);
        let kept = feature.clone();
        blank_serial(&mut feature);
        assert_eq!(feature, kept);
        let mut cut = vec![1, 2, 3];
        blank_serial(&mut cut);
        let mut part = before[..20].to_vec();
        blank_serial(&mut part);
        assert_eq!(part[17..], [0, 0, 0]);
    }

    #[test]
    fn the_keyboards_own_reports_are_told() {
        assert_eq!(notice(&report(&[2, 3, 1, 2])), Some(Notice::Profile(2)));
        assert_eq!(notice(&report(&[5, 1, 0, 0, 1, 7])), Some(Notice::Effect { area: 0 }));
        assert_eq!(notice(&report(&[10, 1, 1, 4])), Some(Notice::Custom(4)));
        assert_eq!(notice(&report(&[5, 1, 0, 1])), None, "a palette");
        assert_eq!(notice(&[]), None);
    }
}
