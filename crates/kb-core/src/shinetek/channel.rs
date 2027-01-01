//! Finding and opening a Shinetek keyboard's command collection. Opening
//! sends nothing, and what is opened stays inside [`super::Keyboard`].

use super::{Port, Result, StError, TABLE_PACKET_WAIT};
use kb_protocol::shinetek::guard::{check, Packet};
use kb_protocol::shinetek::{Board, Dialect, FF01_REPORT_ID, FF01_WIRE_LEN, REPORT_LEN};
use kb_transport::descriptor::{report_ids, report_shape};
use kb_transport::hid::{Bus, Hid, HidChannel, HidInterface, SlowOutput};
use kb_transport::TransportError;
use std::time::Duration;

/// The board behind this collection, when it is the command collection of
/// one of the three that are known, over USB, and gives its name. An error
/// says what is missing. Nothing is opened.
///
/// The exact product id decides. Shinetek's boards share their collections
/// and their names, and what a command does differs from one to the next;
/// the receiver (`8FFF`) has the same collection too. Usage page **and**
/// usage are looked at: the `FF02` boards have an `FF01` page as well.
pub fn command_board(iface: &HidInterface) -> Result<Board> {
    let refused = |why: String| Err(StError::Channel(why));
    let Some(board) = Board::from_usb(iface.vid, iface.pid) else {
        return refused(format!("{:04X}:{:04X} is not a board that is known", iface.vid, iface.pid));
    };
    if iface.bus != Bus::Usb {
        return refused("not on USB".into());
    }
    let usage = board.dialect().usage();
    if (iface.usage_page, iface.usage) != usage {
        return refused(format!(
            "collection {:04X}/{:04X}, expected {:04X}/{:04X}",
            iface.usage_page, iface.usage, usage.0, usage.1
        ));
    }
    // A name Windows kept from earlier is not the keyboard's word.
    if iface.product_stored || iface.product.as_deref().is_none_or(|p| p.trim().is_empty()) {
        return refused("the keyboard gives no name (bootloader?); nothing is sent".into());
    }
    Ok(board)
}

/// Whether a report descriptor is the command collection's of `board`: the
/// sizes, and the report ID where there is one.
pub(super) fn fits(board: Board, desc: &[u8]) -> bool {
    let s = report_shape(desc);
    let sizes = (s.input, s.output, s.feature);
    match board.dialect() {
        Dialect::Ff02 => sizes == (64, 64, 0) && !s.has_report_ids,
        Dialect::Ff01 => sizes == (0, 63, 63) && report_ids(desc) == [FF01_REPORT_ID],
    }
}

/// The opened command collection of a board that is known. It writes only
/// packets that board's guard lets through, whoever asks it to.
pub(super) struct Channel {
    hid: HidChannel,
    board: Board,
    /// For the AK820's key table and nothing else, opened with its first
    /// packet.
    slow: Option<SlowOutput>,
}

impl Port for Channel {
    fn write(&mut self, wire: &[u8]) -> Result<usize> {
        if !matches!(check(self.board, wire)?, Packet::Table(_)) {
            return Ok(self.hid.write_output(wire)?);
        }
        if self.slow.is_none() {
            self.slow = Some(self.hid.slow_output()?);
        }
        let slow = self.slow.as_mut().expect("opened above");
        Ok(slow.write(wire, TABLE_PACKET_WAIT)?)
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        match self.hid.read_input(REPORT_LEN + 1, ms) {
            Ok(mut r) => {
                // Windows leaves the report ID out of unnumbered reports;
                // drop it should a backend keep it.
                if r.len() == REPORT_LEN + 1 && r[0] == 0 {
                    r.remove(0);
                }
                Ok(Some(r))
            }
            Err(TransportError::Timeout(_)) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn version_report(&mut self) -> Result<Vec<u8>> {
        Ok(self.hid.get_feature(FF01_REPORT_ID, FF01_WIRE_LEN)?)
    }
}

/// Open the command collection of a board that is known ([`command_board`],
/// [`fits`]). Nothing is sent to the keyboard; every error is
/// [`StError::Channel`].
pub(super) fn open_channel(hid: &Hid, iface: &HidInterface) -> Result<(Channel, Board)> {
    let board = command_board(iface)?;
    let closed = |e: TransportError| StError::Channel(e.to_string());
    let channel = hid.open(iface).map_err(closed)?;
    let desc = channel.report_descriptor().map_err(closed)?;
    if !fits(board, &desc) || channel.output_limit() != board.dialect().wire_len() {
        return Err(StError::Channel(format!("report layout {:?} is not this board's", report_shape(&desc))));
    }
    Ok((Channel { hid: channel, board, slow: None }, board))
}
