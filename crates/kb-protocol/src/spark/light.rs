//! The lights: `05 01` and `05 03` read, `05 02` and `05 04` write.

use super::{data, range, CodecError};
use crate::sonix::Rgb;

/// Lamps in one part of `05 03` and `05 04`.
pub const LAMPS_PER_PART: usize = 15;
/// The most brightness and speed can be.
pub const MAX_LEVEL: u8 = 100;
/// Colours to choose from.
pub const SWATCHES: usize = 8;

/// The effect of an area (`05 01 area 00`, bytes 4–9). An effect has a
/// number and no name: AJAZZ's program writes L1, L2… too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Base {
    /// 0 off, 1 on. Where keys have two lamps ([`super::global::double_lamps`])
    /// 1 is the lower, 2 the upper, 3 both: write back what was read.
    pub on: u8,
    /// From 0.
    pub effect: u8,
    /// 0–100.
    pub brightness: u8,
    /// 0–100.
    pub speed: u8,
    /// 0 forward, 1 backward.
    pub direction: u8,
    /// 0 for many colours, 1–7 for the palette's colour of that number (the
    /// maker's page shows colour 0 of the eight as "many").
    pub colour: u8,
}

impl Base {
    pub fn parse(reply: &[u8]) -> Result<Self, CodecError> {
        let d = data(reply, 4, 6)?;
        Ok(Self { on: d[0], effect: d[1], brightness: d[2], speed: d[3], direction: d[4], colour: d[5] })
    }

    /// The six bytes a write carries, in the order a read shows them.
    pub fn bytes(self) -> Result<[u8; 6], CodecError> {
        range("on", self.on.into(), 0, 3)?;
        range("effect", self.effect.into(), 0, 254)?;
        range("brightness", self.brightness.into(), 0, MAX_LEVEL.into())?;
        range("speed", self.speed.into(), 0, MAX_LEVEL.into())?;
        range("direction", self.direction.into(), 0, 1)?;
        range("colour", self.colour.into(), 0, SWATCHES as u32 - 1)?;
        Ok([self.on, self.effect, self.brightness, self.speed, self.direction, self.colour])
    }
}

/// One colour of the palette. On the wire it is `B G R H`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Swatch {
    pub rgb: Rgb,
    /// A fourth byte the maker calls H; its page writes 0 for all eight when
    /// one colour changes.
    pub h: u8,
}

/// The eight colours an effect can take (`05 01 area 01`, bytes 4–35).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Palette(pub [Swatch; SWATCHES]);

impl Palette {
    pub fn parse(reply: &[u8]) -> Result<Self, CodecError> {
        let d = data(reply, 4, 4 * SWATCHES)?;
        let mut out = Self::default();
        for (swatch, b) in out.0.iter_mut().zip(d.chunks_exact(4)) {
            *swatch = Swatch { rgb: [b[2], b[1], b[0]], h: b[3] };
        }
        Ok(out)
    }

    pub fn bytes(&self) -> [u8; 4 * SWATCHES] {
        let mut out = [0; 4 * SWATCHES];
        for (b, s) in out.chunks_exact_mut(4).zip(&self.0) {
            b.copy_from_slice(&[s.rgb[2], s.rgb[1], s.rgb[0], s.h]);
        }
        out
    }
}

/// `05 01 area 02`: how strong red, green and blue are, 0–100 each. In this
/// order here, unlike every colour.
pub fn correction(reply: &[u8]) -> Result<[u8; 3], CodecError> {
    let d = data(reply, 4, 3)?;
    Ok([d[0], d[1], d[2]])
}

/// One lamp, `B G R mark` on the wire.
///
/// A read shows the colour the lamp has at that moment, whatever makes it
/// (K0), so a colour read while an effect runs is **not** what is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Lamp {
    pub rgb: Rgb,
    /// `FF`: the user painted this key. Any other value: they didn't
    /// (AJAZZ's program compares with `FF` only; `F0` was seen too, K0).
    pub mark: u8,
}

impl Lamp {
    pub const PAINTED: u8 = 0xFF;

    pub fn painted(self) -> bool {
        self.mark == Self::PAINTED
    }

    pub fn bytes(self) -> [u8; 4] {
        [self.rgb[2], self.rgb[1], self.rgb[0], self.mark]
    }
}

/// The 15 lamps in the reply to `05 03 area part`. Lamp `i` of part `p` is
/// lamp `15 p + i` of the area; in the key area that is the key's cell, and
/// the last part's lamps from 126 on are none.
pub fn lamps(reply: &[u8]) -> Result<[Lamp; LAMPS_PER_PART], CodecError> {
    let d = data(reply, 4, 4 * LAMPS_PER_PART)?;
    let mut out = [Lamp::default(); LAMPS_PER_PART];
    for (lamp, b) in out.iter_mut().zip(d.chunks_exact(4)) {
        *lamp = Lamp { rgb: [b[2], b[1], b[0]], mark: b[3] };
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spark::frame;

    fn report(bytes: &[u8]) -> Vec<u8> {
        frame::wire(bytes)[1..].to_vec()
    }

    #[test]
    fn an_effect_reads_as_it_is_written() {
        let base = Base { on: 1, effect: 19, brightness: 100, speed: 0, direction: 1, colour: 7 };
        let mut bytes = vec![5, 1, 0, 0];
        bytes.extend(base.bytes().unwrap());
        assert_eq!(Base::parse(&report(&bytes)), Ok(base));
        for bad in [
            Base { on: 4, ..base },
            Base { effect: 255, ..base },
            Base { brightness: 101, ..base },
            Base { speed: 101, ..base },
            Base { direction: 2, ..base },
            Base { colour: 8, ..base },
        ] {
            assert!(bad.bytes().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn colours_are_blue_first_except_in_the_correction() {
        let mut bytes = vec![5, 1, 0, 1, 0x33, 0x22, 0x11, 0x09];
        bytes.extend((0..28).map(|i| i as u8));
        let palette = Palette::parse(&report(&bytes)).unwrap();
        assert_eq!(palette.0[0], Swatch { rgb: [0x11, 0x22, 0x33], h: 9 });
        assert_eq!(palette.bytes()[..], bytes[4..], "nothing is lost");
        assert_eq!(correction(&report(&[5, 1, 0, 2, 38, 35, 40])), Ok([38, 35, 40]));
    }

    #[test]
    fn fifteen_lamps_fill_a_part() {
        let mut bytes = vec![5, 3, 0, 1, 3, 2, 1, 0xFF, 6, 5, 4, 0xF0];
        bytes.resize(60, 0);
        bytes.extend([9, 8, 7, 0]);
        let lamps = lamps(&report(&bytes)).unwrap();
        assert_eq!(lamps[0], Lamp { rgb: [1, 2, 3], mark: 0xFF });
        assert_eq!(lamps.map(Lamp::painted).iter().filter(|&&p| p).count(), 1, "F0 is not painted");
        assert_eq!(lamps[14].rgb, [7, 8, 9]);
        assert_eq!(lamps.iter().flat_map(|l| l.bytes()).collect::<Vec<_>>()[..], bytes[4..]);
    }
}
