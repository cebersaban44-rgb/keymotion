//! Finding and opening the command collection. Opening sends nothing, and
//! what is opened stays inside [`super::Spark`].

use super::{Result, SparkError, SparkPort};
use crate::shape::report_shape;
use kb_protocol::spark::frame;
use kb_protocol::spark::guard::{listed, listed_write};
use kb_transport::hid::{Bus, Hid, HidChannel, HidInterface};
use kb_transport::TransportError;
use std::time::Duration;

/// The platform's USB vendor.
pub const VID: u16 = 0x1CA6;
/// Keyboards of the platform under another vendor, each by its exact ids:
/// the one AJAZZ's own list has. More brands use the platform under ids of
/// their own; they are asked nothing until those are known. This matters:
/// `01 02`, a question here, restarted another maker's keyboard (K0,
/// HallJoy's record of a SteelSeries board).
pub const OTHER_IDS: [(u16, u16); 1] = [(0x1CA4, 0x0601)];
/// Usage page of the command collection.
pub const COMMAND_USAGE_PAGE: u16 = 0xFFB0;
/// Its usage.
pub const COMMAND_USAGE: u16 = 0x0001;

/// The command collection's reports: 64 bytes in, 64 bytes out, nothing
/// else. The "AA" family's FF68 has the same shape, and so has a second
/// collection of the AK820 V2 (`FFF0`, use unknown): the shape alone says
/// nothing, [`could_be`] is asked too.
pub fn is_command_shape(desc: &[u8]) -> bool {
    let s = report_shape(desc);
    s.input == frame::REPORT_LEN && s.output == frame::REPORT_LEN && s.feature == 0 && !s.has_report_ids
}

/// `iface` can be the command collection of a keyboard, going by what
/// Windows says about it and about the device's other collections (`all`).
/// The device must be on the cable, under the platform's ids, name itself,
/// and have a standard keyboard too: the platform's mice and receivers have
/// none. A receiver has its commands on another page (`FF80`).
pub fn could_be(iface: &HidInterface, all: &[HidInterface]) -> bool {
    let named = |i: &HidInterface| !i.product_stored && i.product.as_deref().is_some_and(|p| !p.trim().is_empty());
    iface.bus == Bus::Usb
        && (iface.vid == VID || OTHER_IDS.contains(&(iface.vid, iface.pid)))
        && (iface.usage_page, iface.usage) == (COMMAND_USAGE_PAGE, COMMAND_USAGE)
        && named(iface)
        && all.iter().any(|i| {
            (i.vid, i.pid, i.release) == (iface.vid, iface.pid, iface.release)
                && i.bus == iface.bus
                && (i.usage_page, i.usage) == (0x0001, 0x0006)
        })
}

/// The opened command collection of such a keyboard. It writes only whole
/// packets the guard lists, questions and the lights' two writes, whoever
/// asks it to.
pub(super) struct Channel(HidChannel);

impl SparkPort for Channel {
    fn write(&mut self, wire: &[u8]) -> Result<usize> {
        if listed(wire).is_err() {
            listed_write(wire)?;
        }
        Ok(self.0.write_output(wire)?)
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        match self.0.read_input(frame::WIRE_LEN, ms) {
            Ok(r) => Ok(Some(r)),
            Err(TransportError::Timeout(_)) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

/// Open the command collection, after [`could_be`] and a look at its report
/// descriptor. The channel's output limit is set from that descriptor, so
/// nothing longer can be written to it. Every error is
/// [`SparkError::Channel`]: nothing was sent.
pub(super) fn open_channel(hid: &Hid, iface: &HidInterface, all: &[HidInterface]) -> Result<Channel> {
    if !could_be(iface, all) {
        return Err(SparkError::Channel(format!(
            "{:04X}:{:04X} usage {:04X}/{:04X} is not such a keyboard's command channel",
            iface.vid, iface.pid, iface.usage_page, iface.usage
        )));
    }
    let closed = |e: TransportError| SparkError::Channel(e.to_string());
    let mut ch = hid.open(iface).map_err(closed)?;
    let desc = ch.report_descriptor().map_err(closed)?;
    if !is_command_shape(&desc) {
        return Err(SparkError::Channel(format!("report layout {:?} is not the expected one", report_shape(&desc))));
    }
    ch.set_output_limit(frame::WIRE_LEN).map_err(closed)?;
    if ch.output_limit() != frame::WIRE_LEN {
        return Err(SparkError::Channel(format!("output limit {} bytes", ch.output_limit())));
    }
    Ok(Channel(ch))
}

#[cfg(test)]
mod tests {
    use super::super::sim;
    use super::*;
    use kb_devices::Protocol;

    fn of(board: &sim::UsbBoard) -> Vec<HidInterface> {
        board.interfaces()
    }

    fn commands(all: &[HidInterface]) -> Vec<(u16, i32)> {
        all.iter().filter(|i| could_be(i, all)).map(|i| (i.usage_page, i.interface_number)).collect()
    }

    #[test]
    fn both_owners_keyboards_have_one_command_channel() {
        assert_eq!(commands(&of(&sim::AK980_MAX)), [(0xFFB0, 2)]);
        // The AK820 V2 has a second collection of the same shape, FFF0:
        // never chosen.
        assert_eq!(commands(&of(&sim::AK820_V2)), [(0xFFB0, 3)]);
        for board in [&sim::AK980_MAX, &sim::AK820_V2] {
            for (i, c) in board.collections.iter().enumerate() {
                let vendor = c.usage_page >= 0xFF00;
                assert_eq!(is_command_shape(&board.descriptor(i)), vendor, "collection {i}");
            }
        }
    }

    #[test]
    fn nothing_else_is_ever_opened() {
        let all = of(&sim::AK980_MAX);
        let change = |f: &dyn Fn(&mut HidInterface)| {
            let mut all = all.clone();
            all.iter_mut().for_each(f);
            commands(&all)
        };
        // Another vendor with the same page and shape, SteelSeries among them.
        for vid in [0x1038, 0x0C45, 0x38A6, 0x1CA4, 0x0000] {
            assert!(change(&|i| i.vid = vid).is_empty(), "{vid:04X}");
        }
        // One keyboard of the platform has another vendor.
        assert_eq!(change(&|i| (i.vid, i.pid) = (0x1CA4, 0x0601)), [(0xFFB0, 2)]);
        assert!(change(&|i| i.bus = Bus::Bluetooth).is_empty());
        assert!(change(&|i| i.product = None).is_empty());
        assert!(change(&|i| i.product = Some("  ".into())).is_empty());
        assert!(change(&|i| i.product_stored = true).is_empty(), "a name Windows remembers is none");
        // A mouse or a receiver: no standard keyboard, or another page.
        let mouse: Vec<_> = all.iter().filter(|i| i.usage != 0x0006).cloned().collect();
        assert!(commands(&mouse).is_empty());
        let receiver = |i: &mut HidInterface| {
            if i.usage_page == 0xFFB0 {
                i.usage_page = 0xFF80;
            }
        };
        assert!(change(&receiver).is_empty());
        // The keyboard next to it is another device's.
        let mut two = mouse;
        let mut other = all.iter().find(|i| i.usage == 0x0006).unwrap().clone();
        other.pid = 0x090E;
        two.push(other);
        assert!(commands(&two).is_empty());
    }

    #[test]
    fn other_families_channels_have_another_page_or_shape() {
        let hex = |s: &str| -> Vec<u8> { s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect() };
        let ff13 = hex(
            "06 13 ff 09 01 a1 01 09 02 15 00 26 ff 00 75 08 95 40 81 02 09 03 15 00 26 ff 00 75 08 95 40 91 02 0a 00 \
             ff 15 00 26 ff 00 75 08 95 40 b1 02 c0",
        );
        assert!(!is_command_shape(&ff13), "it has a feature report");
        // And the two older families do not take this one for theirs.
        let ffb0 = sim::AK980_MAX.descriptor(5);
        let family = crate::shape::command_family(COMMAND_USAGE_PAGE, COMMAND_USAGE, &ffb0);
        assert!(!matches!(family, Some(Protocol::SonixFf13 | Protocol::AjazzAa)));
    }
}
