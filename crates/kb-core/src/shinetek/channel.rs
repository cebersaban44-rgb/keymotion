//! Opening a Shinetek keyboard's command collection.

use super::{Result, StError};
use kb_protocol::shinetek::{Board, Dialect, FF01_REPORT_ID};
use kb_transport::descriptor::{report_ids, report_shape};
use kb_transport::hid::{Bus, Hid, HidChannel, HidInterface};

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
pub fn fits(board: Board, desc: &[u8]) -> bool {
    let s = report_shape(desc);
    let sizes = (s.input, s.output, s.feature);
    match board.dialect() {
        Dialect::Ff02 => sizes == (64, 64, 0) && !s.has_report_ids,
        Dialect::Ff01 => sizes == (0, 63, 63) && report_ids(desc) == [FF01_REPORT_ID],
    }
}

/// Open the command collection of a board that is known ([`command_board`],
/// [`fits`]). The channel then takes packets of exactly its length and no
/// longer ones. Nothing is sent to the keyboard.
pub fn open_channel(hid: &Hid, iface: &HidInterface) -> Result<(HidChannel, Board)> {
    let board = command_board(iface)?;
    let channel = hid.open(iface)?;
    let desc = channel.report_descriptor()?;
    let limit = channel.output_limit();
    if !fits(board, &desc) || limit != board.dialect().wire_len() {
        return Err(StError::Channel(format!("report layout {:?} is not this board's", report_shape(&desc))));
    }
    Ok((channel, board))
}
