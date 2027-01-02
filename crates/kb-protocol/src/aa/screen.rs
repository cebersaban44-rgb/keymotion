//! Screen upload (§4.9): `50` packets on FF67.
//!
//! Packet (4104 bytes, written as 4105 with the report ID):
//! `AA 50 IDX_LO IDX_HI TOTAL_LO TOTAL_HI 50 06` and 4096 bytes of the blob.
//! Blob: a 256-byte header filled with `FF`, B[0] = frame count N, B[1..N]
//! the delays of frames 0..N−2 in 2 ms units, B[N] = 0; then the frames,
//! RGB565 rows of the panel's size, no padding between them; the last packet
//! is zero-padded. Every packet is answered `55 41 00 01` on FF67, but FF67
//! answers anything that way: the answer is no proof.
//!
//! Which byte of a pixel goes first, and which way round the screen stands,
//! the keyboard says itself ([`PictureFormat`]).
//!
//! The image comes from the "04 xx" family's validated
//! [`ScreenAnimation`] (here 1–140 frames, delays 1–254).

use super::info::{DeviceInfo, NO_SCREEN};
use crate::sonix::screen::{Panel, ScreenAnimation, FRAME_BYTES};

/// Blob bytes in one packet.
pub const PAYLOAD: usize = 4096;
/// Packet header bytes.
pub const HEADER_LEN: usize = 8;
/// A packet, report ID excluded.
pub const PACKET_LEN: usize = HEADER_LEN + PAYLOAD;
/// A packet as written: report ID `00` and the packet.
pub const WIRE_LEN: usize = PACKET_LEN + 1;
/// Header bytes 6–7.
pub const MARKER: [u8; 2] = [0x50, 0x06];
/// Blob header bytes.
pub const BLOB_HEADER: usize = 256;
/// Most frames ever sent: AJAZZ's tools allow 140–141, and a sibling
/// board's menu graphics were destroyed by going past its limit.
pub const MAX_FRAMES: usize = 140;
/// Packets of a 140-frame upload.
pub const MAX_PACKETS: usize = 2215;
/// The acknowledgement FF67 sends after every packet (and to anything else).
pub const ACK: [u8; 4] = [0x55, 0x41, 0x00, 0x01];
/// How long to wait for the acknowledgement (the first one can take
/// ~300 ms; AJAZZ's WebHID driver waits 2 s).
pub const ACK_TIMEOUT_MS: u32 = 2000;

/// Frames an upload may hold on an untried firmware that reports no frame
/// limit: a still picture.
pub const UNKNOWN_LIMIT_FRAMES: usize = 1;

/// Frames an upload may hold: the keyboard's `tft_max_frames`, never more
/// than 140. A limit of 0 is not reported: firmware 769 always fills in
/// its 146, so there 0 keeps the 140 it always had; on any other firmware
/// the limit is unknown, and only a still picture goes
/// ([`UNKNOWN_LIMIT_FRAMES`]). AJAZZ's driver asks before going past the
/// limit (8802 notes §3.2), and a sibling board's menu graphics were
/// destroyed past its own.
pub fn frame_limit(info: &DeviceInfo) -> usize {
    match usize::from(info.tft_max_frames) {
        0 if info.is_firmware_769() => MAX_FRAMES,
        0 => UNKNOWN_LIMIT_FRAMES,
        n => n.min(MAX_FRAMES),
    }
}

/// Which byte of an RGB565 pixel goes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteOrder {
    LowFirst,
    HighFirst,
}

impl ByteOrder {
    fn bytes(self, pixel: u16) -> [u8; 2] {
        match self {
            Self::LowFirst => pixel.to_le_bytes(),
            Self::HighFirst => pixel.to_be_bytes(),
        }
    }
}

/// How the keyboard's screen takes its pictures, as its device information
/// says (bytes 28 and 35). Read from the makers' web tools, where all that
/// know a byte do the same with it:
///
/// * Byte 28, direction (109 program files): at 1 the tools swap the width
///   and height of the model's screen, and draw, show and send every
///   picture upright in that size. Nothing is rotated: the screen stands the
///   other way round. 255 means no screen.
/// * Byte 35, colour order (the 38 newest of them): at 1 the high byte of
///   every pixel goes first.
///
/// They test for 1 and nothing else, so any other value is sent as for 0,
/// here too. Only 0 for both was seen on a real keyboard, on seven
/// firmwares: a picture that goes out otherwise goes through the test guide
/// first ([`Self::seen`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureFormat {
    /// As wide as the model's screen is said to be high.
    pub turned: bool,
    pub order: ByteOrder,
}

impl PictureFormat {
    /// The format of the two bytes ([`DeviceInfo::screen_bytes`]).
    pub const fn of([direction, order]: [u8; 2]) -> Self {
        Self { turned: direction == 1, order: if order == 1 { ByteOrder::HighFirst } else { ByteOrder::LowFirst } }
    }

    /// Whether a picture was seen to come out right the way it goes to a
    /// keyboard that reports these bytes: as it does for 0 and 0. On one that
    /// says it has no screen there was none to see.
    pub const fn seen([direction, order]: [u8; 2]) -> bool {
        !matches!(direction, 1 | NO_SCREEN) && order != 1
    }

    /// The size a picture must have on a screen its model lists as `listed`.
    pub const fn panel(self, listed: Panel) -> Panel {
        if self.turned {
            listed.turned()
        } else {
            listed
        }
    }
}

/// The blob header: N, the delays of every frame but the last, 0, `FF`s.
pub fn blob_header(delays: &[u8]) -> [u8; BLOB_HEADER] {
    let mut h = [0xFFu8; BLOB_HEADER];
    let n = delays.len().min(BLOB_HEADER - 1);
    h[0] = n as u8;
    h[1..n].copy_from_slice(&delays[..n.saturating_sub(1)]);
    h[n] = 0;
    h
}

/// The whole blob: header and frames, unpadded, each pixel in `order`.
pub fn blob(anim: &ScreenAnimation, order: ByteOrder) -> Vec<u8> {
    let frames = anim.frames();
    let delays: Vec<u8> = frames.iter().map(|(_, d)| *d).collect();
    let mut out = Vec::with_capacity(BLOB_HEADER + frames.len() * anim.panel().frame_bytes());
    out.extend_from_slice(&blob_header(&delays));
    for (frame, _) in frames {
        for &p in frame.pixels() {
            out.extend_from_slice(&order.bytes(p));
        }
    }
    out
}

/// Packets a 240×135 upload of `frames` frames takes.
pub const fn packets_for(frames: usize) -> usize {
    (BLOB_HEADER + FRAME_BYTES * frames).div_ceil(PAYLOAD)
}

/// Packet `index` of `total` from `blob`, report ID excluded.
pub fn packet(blob: &[u8], index: usize, total: usize) -> Vec<u8> {
    let mut p = vec![0u8; PACKET_LEN];
    let [il, ih] = (index as u16).to_le_bytes();
    let [tl, th] = (total as u16).to_le_bytes();
    p[..HEADER_LEN].copy_from_slice(&[0xAA, super::cmd::SCREEN, il, ih, tl, th, MARKER[0], MARKER[1]]);
    let start = (index * PAYLOAD).min(blob.len());
    let end = (start + PAYLOAD).min(blob.len());
    p[HEADER_LEN..HEADER_LEN + (end - start)].copy_from_slice(&blob[start..end]);
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sonix::screen::{rgb565, test_pattern, Frame};

    #[test]
    fn header_matches_the_capture() {
        // S11 (AJAZZ's WebHID driver, an AK820 Pro): the first packet's blob
        // starts `84 19 19 …`: 132 frames of 50 ms.
        let h = blob_header(&[25; 132]);
        assert_eq!(&h[..3], &[0x84, 0x19, 0x19]);
        assert!(h[1..132].iter().all(|&d| d == 25), "frames 0–130");
        assert_eq!(h[132], 0, "no delay for the last frame");
        assert!(h[133..].iter().all(|&b| b == 0xFF));
        // One frame: just N and the terminator.
        assert_eq!(&blob_header(&[50])[..3], &[1, 0, 0xFF]);
    }

    #[test]
    fn one_and_140_frames() {
        let one = ScreenAnimation::still(test_pattern());
        let b = blob(&one, ByteOrder::LowFirst);
        assert_eq!(b.len(), 256 + FRAME_BYTES);
        assert_eq!(packets_for(1), 16);
        let last = packet(&b, 15, 16);
        let used = b.len() - 15 * PAYLOAD;
        assert!(last[HEADER_LEN + used..].iter().all(|&x| x == 0), "the last packet is zero-padded");
        let first = packet(&b, 0, 16);
        assert_eq!(&first[..10], &[0xAA, 0x50, 0, 0, 16, 0, 0x50, 0x06, 1, 0]);
        assert_eq!(&first[HEADER_LEN + 256..HEADER_LEN + 258], &rgb565(255, 255, 255).to_le_bytes(), "border pixel");

        assert_eq!(packets_for(MAX_FRAMES), MAX_PACKETS);
        let red = Frame::filled(rgb565(255, 0, 0));
        let anim = ScreenAnimation::new(vec![(red, 50); MAX_FRAMES]).unwrap();
        let b = blob(&anim, ByteOrder::LowFirst);
        assert_eq!(b.len().div_ceil(PAYLOAD), MAX_PACKETS);
        let p = packet(&b, MAX_PACKETS - 1, MAX_PACKETS);
        assert_eq!(&p[2..6], &[0xA6, 0x08, 0xA7, 0x08], "index 2214 of 2215");
        assert_eq!(&p[HEADER_LEN..HEADER_LEN + 2], &[0x00, 0xF8]);
    }

    /// As the makers' tools have it: 1 means something, any other value what
    /// 0 means; and only a picture sent as to a real keyboard counts as seen.
    #[test]
    fn a_format_is_told_by_its_two_bytes() {
        use ByteOrder::{HighFirst, LowFirst};
        for direction in 0..=u8::MAX {
            for order in 0..=u8::MAX {
                let mut d = [0u8; crate::aa::info::LEN];
                (d[28], d[35]) = (direction, order);
                let bytes = DeviceInfo::parse(&d).unwrap().screen_bytes();
                assert_eq!(bytes, [direction, order]);
                let want =
                    PictureFormat { turned: direction == 1, order: if order == 1 { HighFirst } else { LowFirst } };
                assert_eq!(PictureFormat::of(bytes), want, "{bytes:?}");
                let as_before = want == PictureFormat::of([0, 0]) && direction != NO_SCREEN;
                assert_eq!(PictureFormat::seen(bytes), as_before, "{bytes:?}");
            }
        }
    }

    #[test]
    fn a_turned_screen_is_as_wide_as_it_was_high() {
        let of = |turned| PictureFormat { turned, order: ByteOrder::LowFirst };
        let wide = Panel::new(240, 135).unwrap();
        assert_eq!(of(false).panel(wide), wide);
        assert_eq!(of(true).panel(wide).size(), (135, 240));
        assert_eq!(of(true).panel(Panel::new(135, 240).unwrap()), wide, "and one listed upright lies down");
        let square = Panel::new(128, 128).unwrap();
        assert_eq!(of(true).panel(square), square);
    }

    /// The colour order moves the bytes within a pixel and nothing else: not
    /// the header, not the place of a pixel, on a screen of either shape.
    #[test]
    fn the_colour_order_swaps_the_bytes_of_every_pixel() {
        for (w, h) in [(240, 135), (135, 240)] {
            let panel = Panel::new(w, h).unwrap();
            let mut frame = Frame::on(panel, vec![0; panel.pixels()]).unwrap();
            frame.set(0, 0, rgb565(255, 0, 0));
            frame.set(panel.width - 1, 0, rgb565(0, 255, 0));
            frame.set(0, 1, rgb565(0, 0, 255));
            let anim = ScreenAnimation::new(vec![(frame, 25); 2]).unwrap();
            let (low, high) = (blob(&anim, ByteOrder::LowFirst), blob(&anim, ByteOrder::HighFirst));
            assert_eq!(low.len(), high.len());
            assert_eq!(low[..BLOB_HEADER], high[..BLOB_HEADER], "the delays are bytes, not colours");
            for (l, h) in low[BLOB_HEADER..].chunks_exact(2).zip(high[BLOB_HEADER..].chunks_exact(2)) {
                assert_eq!([l[0], l[1]], [h[1], h[0]]);
            }
            let at = |x: usize, y: usize| BLOB_HEADER + (y * panel.width + x) * 2;
            assert_eq!((&low[at(0, 0)..][..2], &high[at(0, 0)..][..2]), (&[0x00, 0xF8][..], &[0xF8, 0x00][..]));
            assert_eq!(&high[at(panel.width - 1, 0)..][..2], &[0x07, 0xE0]);
            assert_eq!(&high[at(0, 1)..][..2], &[0x00, 0x1F], "the second row starts after the screen's own width");
        }
    }

    #[test]
    fn frame_limits() {
        let device = |pid: u16, version: u16, frames: u16| {
            let mut d = [0u8; crate::aa::info::LEN];
            d[6..8].copy_from_slice(&pid.to_le_bytes());
            d[8..10].copy_from_slice(&version.to_le_bytes());
            d[22..24].copy_from_slice(&frames.to_le_bytes());
            DeviceInfo::parse(&d).unwrap()
        };
        // What the keyboard reports, never past 140.
        for (pid, version) in [(0x8039u16, 0x0301u16), (0x8802, 0x0129)] {
            assert_eq!(frame_limit(&device(pid, version, 146)), 140);
            assert_eq!(frame_limit(&device(pid, version, 142)), 140);
            assert_eq!(frame_limit(&device(pid, version, 24)), 24);
        }
        // Not reported: 769 as before, anything else a still picture.
        assert_eq!(frame_limit(&device(0x8039, 0x0301, 0)), 140);
        assert_eq!(frame_limit(&device(0x8802, 0x0129, 0)), UNKNOWN_LIMIT_FRAMES);
        assert_eq!(frame_limit(&device(0x8039, 0x0302, 0)), 1, "a patched 769 is not the firmware read");
    }
}
