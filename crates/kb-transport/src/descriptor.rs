//! Report lengths from a HID report descriptor, and the last key code its
//! reports carry ([`array_top`]).
//!
//! A channel takes output reports no longer than its collection declares:
//! [`crate::hid::Hid::open`] sets each channel's output limit from its
//! descriptor ([`output_limit`]), so a 64-byte command collection is never
//! sent a 4 KiB report.

/// Byte lengths of the reports a collection declares (report IDs excluded).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ReportShape {
    pub input: usize,
    pub output: usize,
    pub feature: usize,
    pub has_report_ids: bool,
}

/// One short item: its type (0 main, 1 global, 2 local), tag and data.
struct ShortItem {
    kind: u8,
    tag: u8,
    value: u32,
}

/// The short items of a report descriptor, in order. Long items are
/// skipped; a truncated item ends the list.
fn short_items(desc: &[u8]) -> impl Iterator<Item = ShortItem> + '_ {
    let mut i = 0;
    std::iter::from_fn(move || loop {
        let prefix = *desc.get(i)?;
        if prefix == 0xFE {
            // Long item: size byte, tag byte, data.
            i += 3 + desc.get(i + 1).copied().unwrap_or(0) as usize;
            continue;
        }
        let len = match prefix & 0x03 {
            3 => 4,
            n => n as usize,
        };
        let data = desc.get(i + 1..i + 1 + len)?;
        let value = data.iter().rev().fold(0u32, |v, b| (v << 8) | u32::from(*b));
        i += 1 + len;
        break Some(ShortItem { kind: (prefix >> 2) & 0x03, tag: prefix >> 4, value });
    })
}

/// Read the report lengths from a HID report descriptor. Unknown or long
/// items are skipped; a truncated descriptor yields what was read so far.
/// With report IDs the lengths are the sums over all reports.
pub fn report_shape(desc: &[u8]) -> ReportShape {
    #[derive(Clone, Copy, Default)]
    struct Globals {
        size: u32,
        count: u32,
    }
    let (mut g, mut stack) = (Globals::default(), Vec::new());
    let mut bits = [0u64; 3]; // input, output, feature
    let mut has_report_ids = false;
    for ShortItem { kind, tag, value } in short_items(desc) {
        match kind {
            // Main items.
            0 => {
                let slot = match tag {
                    0x8 => Some(0),
                    0x9 => Some(1),
                    0xB => Some(2),
                    _ => None,
                };
                if let Some(s) = slot {
                    bits[s] += u64::from(g.size) * u64::from(g.count);
                }
            }
            // Global items.
            1 => match tag {
                0x7 => g.size = value,
                0x8 => has_report_ids = true,
                0x9 => g.count = value,
                0xA => stack.push(g),
                0xB => g = stack.pop().unwrap_or_default(),
                _ => {}
            },
            _ => {}
        }
    }
    let bytes = |b: u64| b.div_ceil(8) as usize;
    ReportShape { input: bytes(bits[0]), output: bytes(bits[1]), feature: bytes(bits[2]), has_report_ids }
}

/// The usage page and usage of the collection a descriptor describes: what
/// stands before its first collection opens.
pub fn top_usage(desc: &[u8]) -> Option<(u16, u16)> {
    let (mut page, mut usage) = (None, None);
    for ShortItem { kind, tag, value } in short_items(desc) {
        match (kind, tag) {
            (0, 0xA) => return page.zip(usage),
            (0, _) => return None,
            (1, 0x0) => page = u16::try_from(value).ok(),
            // Four bytes: the page is in it.
            (2, 0x0) if value > 0xFFFF => (page, usage) = (Some((value >> 16) as u16), Some(value as u16)),
            (2, 0x0) => usage = Some(value as u16),
            _ => {}
        }
    }
    None
}

/// The report IDs a collection's reports carry, each once, in order. Empty
/// when it uses none.
pub fn report_ids(desc: &[u8]) -> Vec<u8> {
    let mut ids = Vec::new();
    for item in short_items(desc) {
        if (item.kind, item.tag) == (1, 0x8) {
            let id = u8::try_from(item.value).unwrap_or(0);
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

/// The last usage of `page` that an input array of this collection carries:
/// Windows drops a code past it. `None` when it has no such array.
///
/// Only arrays count (reports that name the pressed keys), not bitmaps (one
/// bit per key). SONiX's keyboards declare both: ordinary keys travel in the
/// array, and the bitmap, up to 0x77 on all of them, says nothing. On the
/// AK980 PRO (firmware 1.06) F13 (0x68) is in the bitmap's range but past
/// its array's end, 0x65, and was measured not to arrive.
pub fn array_top(desc: &[u8], page: u16) -> Option<u16> {
    let (mut current, mut stack) = (0, Vec::new());
    let (mut top, mut usage): (Option<u16>, Option<u16>) = (None, None);
    for ShortItem { kind, tag, value } in short_items(desc) {
        match (kind, tag) {
            (0, _) => {
                // An input that carries data (bit 0) as an array (bit 1).
                if tag == 0x8 && value & 0x03 == 0 && current == u32::from(page) {
                    top = top.max(usage);
                }
                // Usages belong to the next main item only.
                usage = None;
            }
            (1, 0x0) => current = value,
            (1, 0xA) => stack.push(current),
            (1, 0xB) => current = stack.pop().unwrap_or_default(),
            // One usage, or the end of a range of them.
            (2, 0x0 | 0x2) => usage = usage.max(u16::try_from(value).ok()),
            _ => {}
        }
    }
    top
}

/// The longest output report a channel with this descriptor sends, report
/// ID byte included (written as `00` when the collection uses none), at
/// most [`crate::hid::MAX_REPORT`]. A collection without output reports
/// takes none at all (0). With report IDs, the sum of all output reports
/// bounds the longest one.
pub fn output_limit(desc: &[u8]) -> usize {
    match report_shape(desc).output {
        0 => 0,
        n => (n + 1).min(crate::hid::MAX_REPORT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    #[test]
    fn a_collection_says_what_it_is_and_its_report_ids() {
        let ff01 = hex("06 01 FF 09 01 A1 01 85 07 09 04 95 3F 91 02 C0");
        assert_eq!((top_usage(&ff01), report_ids(&ff01)), (Some((0xFF01, 0x0001)), vec![7]));
        // The usage in two bytes, and in four with its page.
        assert_eq!(top_usage(&hex("06 01 FF 0A 01 FF A1 01 C0")), Some((0xFF01, 0xFF01)));
        assert_eq!(top_usage(&hex("0B 02 00 02 FF A1 01 C0")), Some((0xFF02, 0x0002)));
        // Usages inside it are not its own.
        assert_eq!(top_usage(&hex("05 01 09 02 A1 01 09 01 A1 00 C0 C0")), Some((0x0001, 0x0002)));
        for broken in ["", "06 01", "A1 01 09 01", "05 01 A1 01", "81 02 05 01 09 06 A1 01"] {
            assert_eq!(top_usage(&hex(broken)), None, "{broken}");
        }
        assert!(report_ids(&hex("06 02 FF 09 02 A1 01 C0")).is_empty());
    }

    #[test]
    fn survives_truncated_and_push_pop_descriptors() {
        assert_eq!(report_shape(&hex("06 13 ff 75 08 96 00")), ReportShape::default());
        let pushed = hex("75 08 95 40 a4 75 01 95 08 81 02 b4 b1 02");
        let s = report_shape(&pushed);
        assert_eq!((s.input, s.feature), (1, 64));
    }

    #[test]
    fn report_ids_are_listed_once_each() {
        // Shinetek's command collections: the AK820 MAX has no report ID,
        // the AK820 has 07 for its output and its feature report.
        let ff02 = "06 02 FF 09 02 A1 01 09 03 15 00 26 FF 00 75 08 95 40 81 00 09 04 15 00 26 FF 00 75 08 95 40 91 \
                    00 C0";
        let ff01 = "06 01 FF 09 01 A1 01 85 07 09 04 15 00 26 FF 00 75 08 95 3F 91 02 09 03 15 00 26 FF 00 75 08 95 \
                    3F B1 02 C0";
        assert!(report_ids(&hex(ff02)).is_empty());
        assert_eq!(report_ids(&hex(ff01)), [7]);
        assert_eq!(report_ids(&hex("85 01 81 02 85 04 81 02 85 01 91 02")), [1, 4]);
        assert!(report_ids(&[]).is_empty());
    }

    // From owners' "Request support" reports, as Windows rebuilds them.
    /// The key array of the AK980 PRO on firmware 3.01 (issue #154): it ends
    /// at 0x65, as measured on firmware 1.06.
    const KEYS_65: &str = "05 01 09 06 A1 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 75 08 95 01 81 03 19 00 \
                           29 65 15 00 26 FF 00 75 08 95 06 81 00 05 08 19 01 29 05 15 00 25 01 75 01 95 05 91 02 75 \
                           03 95 01 91 03 C0";
    /// The AULA F75 Max's: it ends at 0xFF.
    const KEYS_FF: &str = "05 01 09 06 A1 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 75 08 95 01 81 03 19 00 \
                           29 FF 15 00 26 FF 00 75 08 95 06 81 00 05 08 19 01 29 05 15 00 25 01 75 01 95 05 91 02 75 \
                           03 95 01 91 03 C0";
    /// The EPOMAKER TH99's: five keys and a byte of the maker's own.
    const KEYS_TH99: &str = "05 01 09 06 A1 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 75 08 95 01 81 03 19 \
                             00 29 FF 15 00 26 FF 00 75 08 95 05 81 00 05 FF 09 03 15 00 26 FF 00 75 08 95 01 81 02 \
                             05 08 19 01 29 05 15 00 25 01 75 01 95 05 91 02 75 03 95 01 91 03 C0";
    /// An AK820 MAX receiver's (firmware 1.13), with a report ID.
    const KEYS_WITH_ID: &str = "05 01 09 06 A1 01 85 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 75 08 95 01 \
                                81 03 19 00 29 65 15 00 25 65 75 08 95 06 81 00 05 08 19 01 29 05 15 00 25 01 75 01 \
                                95 05 91 02 75 03 95 01 91 03 C0";
    /// The bitmap all of them have too.
    const BITMAP: &str = "05 01 09 06 A1 01 85 01 05 07 19 00 29 77 15 00 25 01 75 01 95 78 81 02 C0";
    /// Their media keys.
    const MEDIA: &str = "05 0C 09 01 A1 01 85 03 19 00 2A 3C 03 15 00 26 3C 03 75 10 95 01 81 00 C0";

    #[test]
    fn the_last_key_code_is_the_arrays_not_the_bitmaps() {
        let keys = |d: &str| array_top(&hex(d), 0x07);
        assert_eq!(keys(KEYS_65), Some(0x65));
        assert_eq!(keys(KEYS_FF), Some(0xFF));
        assert_eq!(keys(KEYS_TH99), Some(0xFF));
        assert_eq!(keys(KEYS_WITH_ID), Some(0x65));
        assert_eq!(keys(BITMAP), None, "F13 is in its range, but does not travel in it");
        assert_eq!(array_top(&hex(MEDIA), 0x0C), Some(0x33C));
        // Another page's codes are not this one's.
        assert_eq!(keys(MEDIA), None);
        assert_eq!(array_top(&hex(KEYS_65), 0x0C), None);
        assert_eq!(array_top(&hex(KEYS_65), 0x08), None, "its lights are outputs");
    }

    #[test]
    fn the_last_code_of_odd_descriptors() {
        let keys = |d: &str| array_top(&hex(d), 0x07);
        assert_eq!(keys(""), None);
        assert_eq!(keys("05 07 19 00 29"), None, "cut short");
        assert_eq!(keys("05 07 19 00 29 65 75 08 95 06"), None, "no input item");
        // Usages named one by one; those of an earlier item do not count.
        assert_eq!(keys("05 07 09 A4 81 02 09 04 09 65 09 1D 81 00"), Some(0x65));
        // The page comes back with Pop.
        assert_eq!(keys("05 07 a4 05 0c b4 19 00 29 73 81 00"), Some(0x73));
        // The longest of two arrays; a constant one is padding.
        assert_eq!(keys("05 07 19 00 29 65 81 00 19 00 29 73 81 00 19 00 29 ff 81 01"), Some(0x73));
    }

    #[test]
    fn output_limits_of_both_families() {
        // "04 xx" family (the owner's AK980 PRO, fw 0x0106): the FF13
        // command collection (64-byte reports) and the FF68 screen (4096).
        let ff13 = hex("06 13 ff 09 01 a1 01 09 02 15 00 26 ff 00 75 08 95 40 81 02 09 03 15 00 26 ff 00 75 08 \
             95 40 91 02 0a 00 ff 15 00 26 ff 00 75 08 95 40 b1 02 c0");
        let ff68 = hex("06 68 ff 09 61 a1 01 09 62 15 00 26 ff 00 75 08 95 40 81 02 09 63 15 00 26 ff 00 75 08 \
             96 00 10 91 02 c0");
        assert_eq!(output_limit(&ff13), 65);
        assert_eq!(output_limit(&ff68), 4097, "what every channel had before");
        // "AA" family (firmware 769, issue #154): FF68 commands, FF67 screen.
        let aa_ff68 = hex("06 68 FF 09 61 A1 01 09 62 15 00 26 FF 00 75 08 95 40 81 02 09 63 15 00 26 FF 00 75 08 \
             95 40 91 02 C0");
        let aa_ff67 = hex("06 67 FF 09 61 A1 01 09 64 15 00 26 FF 00 75 08 95 40 81 02 09 63 15 00 26 FF 00 75 08 \
             96 08 10 91 02 09 62 15 00 26 FF 00 75 08 95 40 B1 02 C0");
        assert_eq!(output_limit(&aa_ff68), 65);
        assert_eq!(output_limit(&aa_ff67), 4105);
        // No output report: nothing may be written. Never above MAX_REPORT.
        assert_eq!(output_limit(&hex("06 ff ff 09 01 a1 01 85 05 75 08 95 03 81 02 c0")), 0);
        assert_eq!(output_limit(&hex("75 08 96 00 20 91 02")), crate::hid::MAX_REPORT);
        assert_eq!(output_limit(&[]), 0);
    }
}
