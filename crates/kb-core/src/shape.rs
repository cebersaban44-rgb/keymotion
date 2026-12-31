//! Check that a vendor HID collection has the shape of its command family
//! before anything is sent to it.
//!
//! SONiX boards share VID/PIDs across two command families. The "04 xx"
//! family has a 64-byte FF13 command collection and a 4096-byte FF68 screen
//! collection; the "AA" family puts 64-byte commands on FF68 and its screen
//! on FF67 (docs site: developers/protocol). Sending one family's commands
//! to the other can erase the screen slot, so the shape is checked when a
//! channel is opened, on top of the model file's IDs and product name.
//!
//! The sizes of these two never overlap, but other makers' keyboards take
//! 64-byte requests and answer them just as "AA" does, with other meanings:
//! Shinetek's on FF02, SparkLink's on FFB0. So a layout is a family's only
//! under the family's own usage page, which the descriptor names itself.

use kb_devices::{InterfaceRole, Protocol};

use kb_transport::descriptor::{report_ids, top_usage};
pub use kb_transport::descriptor::{report_shape, ReportShape};

/// The FF13 command collection: 64-byte feature reports, no report IDs.
pub fn is_command_shape(desc: &[u8]) -> bool {
    let s = report_shape(desc);
    s.feature == 64 && s.output == 64 && !s.has_report_ids
}

/// The FF68 screen collection: 4096-byte output reports, no report IDs.
pub fn is_display_shape(desc: &[u8]) -> bool {
    let s = report_shape(desc);
    s.output == 4096 && !s.has_report_ids
}

/// The "AA" family's FF68 command collection: 64-byte output requests and
/// 64-byte input replies, no feature report, no report IDs.
pub fn is_aa_command_shape(desc: &[u8]) -> bool {
    let s = report_shape(desc);
    s.output == 64 && s.input == 64 && s.feature == 0 && !s.has_report_ids
}

/// The "AA" family's FF67 screen collection: 4104-byte output reports (an
/// 8-byte header and 4096 bytes of image) and 64-byte input acks, no report
/// IDs. It also declares a 64-byte feature report, which nothing uses and
/// kb-transport refuses: its size is not part of the check.
pub fn is_aa_display_shape(desc: &[u8]) -> bool {
    let s = report_shape(desc);
    s.output == 4104 && s.input == 64 && !s.has_report_ids
}

/// 64-byte output requests and 64-byte input replies and nothing else: what
/// "AA", Shinetek's FF02 and SparkLink's FFB0 collections all look like.
fn is_plain_64(desc: &[u8]) -> bool {
    is_aa_command_shape(desc)
}

/// Shinetek's FF01 command collection: 63-byte output and feature reports
/// under report ID 07. Its newer boards have an FF01 collection too, a
/// 3-byte input under report ID 06, which is no command channel.
fn is_shinetek_ff01_shape(desc: &[u8]) -> bool {
    let s = report_shape(desc);
    (s.input, s.output, s.feature) == (0, 63, 63) && report_ids(desc) == [0x07]
}

/// Whether a collection with this report descriptor can be `role` for a
/// keyboard of `protocol`: the family's usage page and its layout. A
/// standard collection (keyboard, consumer...) never fits: nothing is sent
/// on one.
pub fn fits(protocol: Protocol, role: InterfaceRole, desc: &[u8]) -> bool {
    use InterfaceRole::{Command, Display};
    let top = top_usage(desc);
    let on = |page: u16| top.is_some_and(|(p, _)| p == page);
    match (protocol, role) {
        (Protocol::SonixFf13, Command) => on(0xFF13) && is_command_shape(desc),
        (Protocol::SonixFf13, Display) => on(0xFF68) && is_display_shape(desc),
        (Protocol::AjazzAa, Command) => on(0xFF68) && is_aa_command_shape(desc),
        (Protocol::AjazzAa, Display) => on(0xFF67) && is_aa_display_shape(desc),
        (Protocol::ShinetekFf02, Command) => top == Some((0xFF02, 0x0002)) && is_plain_64(desc),
        (Protocol::ShinetekFf01, Command) => top == Some((0xFF01, 0x0001)) && is_shinetek_ff01_shape(desc),
        (Protocol::SparkLink, Command) => top == Some((0xFFB0, 0x0001)) && is_plain_64(desc),
        (Protocol::ShinetekFf02 | Protocol::ShinetekFf01 | Protocol::SparkLink, Display)
        | (_, InterfaceRole::Standard) => false,
    }
}

/// The usages the families take their commands on.
const COMMAND_USAGES: [((u16, u16), Protocol); 5] = [
    ((0xFF13, 0x0001), Protocol::SonixFf13),
    ((0xFF68, 0x0061), Protocol::AjazzAa),
    ((0xFF02, 0x0002), Protocol::ShinetekFf02),
    ((0xFF01, 0x0001), Protocol::ShinetekFf01),
    ((0xFFB0, 0x0001), Protocol::SparkLink),
];

/// The family that takes its commands on this usage, if its layout is the
/// family's too ([`command_family`]).
pub fn command_usage(usage_page: u16, usage: u16) -> Option<Protocol> {
    COMMAND_USAGES.iter().find(|(u, _)| *u == (usage_page, usage)).map(|&(_, protocol)| protocol)
}

/// The command family a collection is the command channel of, by its usage
/// and report layout alone. Whose keyboard it is does not matter for "04 xx"
/// and "AA": many brands sell boards of these two, some under Apple's ids or
/// their own. The others' commands go to the keyboards of
/// `Protocol::facts().usb_ids` only.
pub fn command_family(usage_page: u16, usage: u16, desc: &[u8]) -> Option<Protocol> {
    command_usage(usage_page, usage).filter(|&p| fits(p, InterfaceRole::Command, desc))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    // Read from the user's AK980 PRO (fw 0x0106) with `kb descriptors`.
    const AK980_FF13: &str = "06 13 ff 09 01 a1 01 09 02 15 00 26 ff 00 75 08 95 40 81 02 09 03 15 00 26 ff 00 75 08 \
                              95 40 91 02 0a 00 ff 15 00 26 ff 00 75 08 95 40 b1 02 c0";
    const AK980_FF68: &str = "06 68 ff 09 61 a1 01 09 62 15 00 26 ff 00 75 08 95 40 81 02 09 63 15 00 26 ff 00 75 08 \
                              96 00 10 91 02 c0";

    #[test]
    fn reads_the_ak980_pro_collections() {
        let cmd = report_shape(&hex(AK980_FF13));
        assert_eq!((cmd.input, cmd.output, cmd.feature, cmd.has_report_ids), (64, 64, 64, false));
        let disp = report_shape(&hex(AK980_FF68));
        assert_eq!((disp.input, disp.output, disp.feature), (64, 4096, 0));
        assert!(is_command_shape(&hex(AK980_FF13)));
        assert!(is_display_shape(&hex(AK980_FF68)));
        assert!(!is_command_shape(&hex(AK980_FF68)));
        assert!(!is_display_shape(&hex(AK980_FF13)));
    }

    #[test]
    fn rejects_the_aa_family_shape() {
        // "AA" family: FF68 carries 64-byte commands, not 4096-byte pages.
        let aa_ff68 = hex("06 68 ff 09 61 a1 01 15 00 26 ff 00 75 08 95 40 09 62 81 02 95 40 09 63 91 02 c0");
        assert!(!is_display_shape(&aa_ff68));
        // A report ID in front of the command report is another layout too.
        let with_id = hex("06 13 ff 09 01 a1 01 85 01 75 08 95 40 09 02 81 02 09 03 91 02 09 04 b1 02 c0");
        assert!(!is_command_shape(&with_id));
    }

    // An AK980 PRO on firmware 769 (USB 0C45:8039, release 0x0301), from
    // its "Request support" report (issue #154).
    const AA_FF68: &str = "06 68 FF 09 61 A1 01 09 62 15 00 26 FF 00 75 08 95 40 81 02 09 63 15 00 26 FF 00 75 08 \
                           95 40 91 02 C0";
    const AA_FF67: &str = "06 67 FF 09 61 A1 01 09 64 15 00 26 FF 00 75 08 95 40 81 02 09 63 15 00 26 FF 00 75 08 \
                           96 08 10 91 02 09 62 15 00 26 FF 00 75 08 95 40 B1 02 C0";
    const AA_FFFF: &str = "06 FF FF 09 01 A1 01 85 05 09 01 15 00 26 FF 00 75 08 95 03 81 02 C0";
    const AA_KEYBOARD: &str = "05 01 09 06 A1 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 75 08 95 01 81 03 \
                               19 00 29 65 15 00 26 FF 00 75 08 95 06 81 00 05 08 19 01 29 05 15 00 25 01 75 01 95 \
                               05 91 02 75 03 95 01 91 03 C0";

    #[test]
    fn reads_the_aa_family_collections() {
        let cmd = report_shape(&hex(AA_FF68));
        assert_eq!((cmd.input, cmd.output, cmd.feature, cmd.has_report_ids), (64, 64, 0, false));
        let disp = report_shape(&hex(AA_FF67));
        assert_eq!((disp.input, disp.output, disp.feature, disp.has_report_ids), (64, 4104, 64, false));
        assert!(is_aa_command_shape(&hex(AA_FF68)));
        assert!(is_aa_display_shape(&hex(AA_FF67)));
        assert!(!is_aa_command_shape(&hex(AA_FF67)));
        assert!(!is_aa_display_shape(&hex(AA_FF68)));
    }

    #[test]
    fn each_layout_fits_one_family_and_role() {
        use InterfaceRole::{Command, Display, Standard};
        use Protocol::{AjazzAa, SonixFf13};
        let cases = [
            (AK980_FF13, Some((SonixFf13, Command))),
            (AK980_FF68, Some((SonixFf13, Display))),
            (AA_FF68, Some((AjazzAa, Command))),
            (AA_FF67, Some((AjazzAa, Display))),
            // Report IDs and standard collections fit nowhere.
            (AA_FFFF, None),
            (AA_KEYBOARD, None),
        ];
        for (desc, only) in cases {
            for protocol in Protocol::ALL {
                for role in [Command, Display, Standard] {
                    assert_eq!(
                        fits(protocol, role, &hex(desc)),
                        only == Some((protocol, role)),
                        "{protocol} {role:?} on {}",
                        &desc[..8]
                    );
                }
            }
        }
        // The "04 xx" command collection has the AA command's 64/64 reports
        // and a feature report on top: still not an AA command channel.
        assert!(!is_aa_command_shape(&hex(AK980_FF13)));
        // A 4104-byte screen with a report ID in front is another layout.
        let with_id = hex("06 67 ff 09 61 a1 01 85 01 75 08 95 40 09 64 81 02 96 08 10 09 63 91 02 c0");
        assert!(!is_aa_display_shape(&with_id));
    }

    // An AK980 V2 PRO (USB 0C45:8802, release 0x0129), from its "Request
    // support" report (issue #221): all seven collections. FF68 is firmware
    // 769's byte for byte; FF67 declares the same reports with its input
    // and output usages swapped (`09 63` input, `09 64` output). No FFFF
    // collection.
    const V2PRO_FF68: &str = "06 68 FF 09 61 A1 01 09 62 15 00 26 FF 00 75 08 95 40 81 02 09 63 15 00 26 FF 00 75 08 \
                              95 40 91 02 C0";
    const V2PRO_FF67: &str = "06 67 FF 09 61 A1 01 09 63 15 00 26 FF 00 75 08 95 40 81 02 09 64 15 00 26 FF 00 75 08 \
                              96 08 10 91 02 09 62 15 00 26 FF 00 75 08 95 40 B1 02 C0";
    const V2PRO_STANDARD: [&str; 5] = [
        // Boot keyboard (interface 0).
        "05 01 09 06 A1 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 75 08 95 01 81 03 19 00 29 FF 15 00 26 FF \
         00 75 08 95 06 81 00 05 08 19 01 29 05 15 00 25 01 75 01 95 05 91 02 75 03 95 01 91 03 C0",
        // NKRO keyboard, consumer, system control, mouse (interface 1).
        "05 01 09 06 A1 01 85 01 05 07 19 00 29 77 15 00 25 01 75 01 95 78 81 02 C0",
        "05 0C 09 01 A1 01 85 03 19 00 2A 3C 03 15 00 26 3C 03 75 10 95 01 81 00 C0",
        "05 01 09 80 A1 01 85 02 19 81 29 83 15 00 25 01 75 01 95 03 81 02 75 05 95 01 81 03 C0",
        "05 01 09 02 A1 01 09 01 A1 00 85 06 05 09 19 01 29 03 15 00 25 01 75 01 95 05 81 02 75 03 95 01 81 03 05 01 \
         09 30 09 31 09 38 15 81 25 7F 75 08 95 03 81 06 C0 C0",
    ];

    #[test]
    fn the_v2_pro_collections_have_the_aa_layout() {
        let cmd = report_shape(&hex(V2PRO_FF68));
        assert_eq!((cmd.input, cmd.output, cmd.feature, cmd.has_report_ids), (64, 64, 0, false));
        let disp = report_shape(&hex(V2PRO_FF67));
        assert_eq!((disp.input, disp.output, disp.feature, disp.has_report_ids), (64, 4104, 64, false));
        // The usages are swapped against 769's screen, nothing else: the
        // checks look at report sizes only.
        assert_eq!(hex(V2PRO_FF68), hex(AA_FF68));
        let (v2, aa) = (hex(V2PRO_FF67), hex(AA_FF67));
        let differ: Vec<(usize, u8, u8)> =
            v2.iter().zip(&aa).enumerate().filter(|(_, (a, b))| a != b).map(|(i, (a, b))| (i, *a, *b)).collect();
        assert_eq!(command_family(0xFF68, 0x0061, &hex(V2PRO_FF68)), Some(Protocol::AjazzAa));
        assert_eq!((v2.len(), differ), (aa.len(), vec![(8, 0x63, 0x64), (21, 0x64, 0x63)]));

        use InterfaceRole::{Command, Display, Standard};
        use Protocol::{AjazzAa, SonixFf13};
        let mut cases = vec![(V2PRO_FF68, Some((AjazzAa, Command))), (V2PRO_FF67, Some((AjazzAa, Display)))];
        cases.extend(V2PRO_STANDARD.map(|d| (d, None)));
        for (desc, only) in cases {
            for protocol in Protocol::ALL {
                for role in [Command, Display, Standard] {
                    assert_eq!(
                        fits(protocol, role, &hex(desc)),
                        only == Some((protocol, role)),
                        "{protocol} {role:?} on {}",
                        &desc[..8]
                    );
                }
            }
        }
        // And the "04 xx" family's channels are still not these.
        assert!(!is_aa_command_shape(&hex(AK980_FF13)) && !is_aa_display_shape(&hex(AK980_FF68)));
        assert!(!is_command_shape(&hex(V2PRO_FF68)) && !is_display_shape(&hex(V2PRO_FF68)));
        assert!(!is_command_shape(&hex(V2PRO_FF67)) && !is_display_shape(&hex(V2PRO_FF67)));
    }

    // Their owners' "Send keyboard details" reports, as Windows lists them.
    // The AK820 MAX (USB 1A2C:A036, release 0x0037; the AK108 V2, 1A2C:A143,
    // declares the same).
    const SHINETEK_FF02: &str = "06 02 FF 09 02 A1 01 09 03 15 00 26 FF 00 75 08 95 40 81 00 09 04 15 00 26 FF 00 75 \
                                 08 95 40 91 00 C0";
    const SHINETEK_FF01_SMALL: &str = "06 01 FF 0A 01 FF A1 01 85 06 09 2F 15 00 26 FF 00 75 08 95 03 81 00 C0";
    // The AK820 on Shinetek's older board (USB 1A2C:6E81, release 0x0008).
    const SHINETEK_FF01: &str = "06 01 FF 09 01 A1 01 85 07 09 04 15 00 26 FF 00 75 08 95 3F 91 02 09 03 15 00 26 FF \
                                 00 75 08 95 3F B1 02 C0";
    const SHINETEK_FF00: &str = "06 00 FF 09 01 A1 01 85 03 19 F1 29 F8 15 00 25 01 75 01 95 08 81 02 C0";
    // The AK980 MAX (USB 1CA6:5405) and the AK820 V2 (USB 1CA6:090E); the
    // second has an FFF0 collection of the same layout, whose use is not
    // known.
    const SPARK_FFB0: &str = "06 B0 FF 09 01 A1 01 09 02 15 00 26 FF 00 75 08 95 40 81 02 09 03 15 00 26 FF 00 75 08 \
                              95 40 91 02 C0";
    const SPARK_FFF0: &str = "06 F0 FF 09 01 A1 01 09 02 15 00 26 FF 00 75 08 95 40 81 02 09 03 15 00 26 FF 00 75 08 \
                              95 40 91 02 C0";

    /// Three families have the same report sizes: only the usage page tells
    /// them apart, and nobody's layout passes for another's.
    #[test]
    fn each_family_is_refused_on_anothers_page() {
        use InterfaceRole::{Command, Display, Standard};
        let channels = [
            (AK980_FF13, Some((Protocol::SonixFf13, Command))),
            (AK980_FF68, Some((Protocol::SonixFf13, Display))),
            (AA_FF68, Some((Protocol::AjazzAa, Command))),
            (AA_FF67, Some((Protocol::AjazzAa, Display))),
            (SHINETEK_FF02, Some((Protocol::ShinetekFf02, Command))),
            (SHINETEK_FF01, Some((Protocol::ShinetekFf01, Command))),
            (SPARK_FFB0, Some((Protocol::SparkLink, Command))),
            (SHINETEK_FF01_SMALL, None),
            (SHINETEK_FF00, None),
            (SPARK_FFF0, None),
        ];
        for (desc, whose) in channels {
            let desc = hex(desc);
            let (page, usage) = top_usage(&desc).unwrap();
            for protocol in Protocol::ALL {
                for role in [Command, Display, Standard] {
                    assert_eq!(
                        fits(protocol, role, &desc),
                        whose == Some((protocol, role)),
                        "{protocol} on {page:04X}"
                    );
                }
            }
            let commands = whose.filter(|w| w.1 == Command).map(|w| w.0);
            assert_eq!(command_family(page, usage, &desc), commands, "{page:04X}");
            // Its layout under another family's page is not its own.
            for ((to, _), _) in COMMAND_USAGES.iter().filter(|(u, _)| u.0 != page) {
                let mut moved = desc.clone();
                moved[1..3].copy_from_slice(&to.to_le_bytes());
                assert!(whose.is_none_or(|(p, role)| !fits(p, role, &moved)), "{page:04X} as {to:04X}");
            }
        }
        assert!(is_plain_64(&hex(SPARK_FFB0)) && is_plain_64(&hex(SHINETEK_FF02)) && is_plain_64(&hex(AA_FF68)));
        // Another report ID, or the feature report missing: not the older
        // Shinetek board.
        for other in [SHINETEK_FF01.replace("85 07", "85 06"), SHINETEK_FF01.replace("B1 02", "C0")] {
            assert_eq!(command_family(0xFF01, 0x0001, &hex(&other)), None, "{other}");
        }
    }

    #[test]
    fn a_command_channel_tells_its_family() {
        assert_eq!(command_family(0xFF13, 0x0001, &hex(AK980_FF13)), Some(Protocol::SonixFf13));
        assert_eq!(command_family(0xFF68, 0x0061, &hex(AA_FF68)), Some(Protocol::AjazzAa));
        // FF68 is the "04 xx" family's screen, not a command channel.
        assert_eq!(command_family(0xFF68, 0x0061, &hex(AK980_FF68)), None);
        // The right layout on another usage, the usage with another layout.
        assert_eq!(command_family(0xFF13, 0x0002, &hex(AK980_FF13)), None);
        assert_eq!(command_family(0xFF13, 0x0001, &hex(AA_FF68)), None);
        assert_eq!(command_family(0xFF13, 0x0001, &[]), None);
        assert_eq!(command_family(0x0001, 0x0006, &hex(AA_KEYBOARD)), None);
    }
}
