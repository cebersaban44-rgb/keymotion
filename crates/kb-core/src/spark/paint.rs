//! Painting keys: each its own colour, over whatever effect runs. All nine
//! parts of `05 04` go out, in the order AJAZZ's page sends them, each once
//! and read back before the next one.
//!
//! What a painted key reads as is the colour it shows; how bright it was when
//! it was painted nobody knows. So a colour can't be put back for sure, and
//! keys somebody else painted are never written over
//! ([`SparkError::PaintedByOthers`]): the caller says which ones it painted
//! itself. For the same reason the marks are compared after a write, and the
//! colours aren't.

use super::lights::{Replied, Tie};
use super::snapshot::Painted;
use super::{Read, Result, Spark, SparkError, SparkSnapshot};
use kb_protocol::spark::guard::guard_write;
use kb_protocol::spark::keymap::Code;
use kb_protocol::spark::light::{self, Lamp, LAMPS_PER_PART};
use kb_protocol::spark::{cell, row_col, System, Write, CELLS};
use std::collections::{BTreeMap, BTreeSet};

/// The parts of the keys' area.
const PARTS: u8 = CELLS.div_ceil(LAMPS_PER_PART) as u8;
const SPACE: Code = Code(0x002C);

pub type Rgb = [u8; 3];

/// The cells whose lamps light up with the key in `at`: the space bar has
/// more of them, in the cells beside it, and AJAZZ's page paints two on each
/// side.
fn lamps_of(s: &SparkSnapshot, at: u8) -> Vec<u8> {
    let system = System::from_byte(s.system).unwrap_or(System::Windows);
    let code = s.factory_code(system, 0, at).or_else(|| s.code(0, at));
    let (Some((row, col)), true) = (row_col(at), code == Some(SPACE) && s.space_lamps > 1) else { return vec![at] };
    let beside = (col.saturating_sub(2)..=col + 2).filter_map(|c| cell(row, c));
    let keys = s.keys_there();
    beside.filter(|c| *c == at || !keys.contains(c)).collect()
}

/// Every cell that is painted with these keys.
pub fn cells_of<'a>(s: &SparkSnapshot, keys: impl IntoIterator<Item = &'a u8>) -> BTreeSet<u8> {
    let there = s.keys_there();
    keys.into_iter().filter(|at| there.contains(at)).flat_map(|&at| lamps_of(s, at)).collect()
}

/// The painted cells of the keys' area.
pub fn painted(s: &SparkSnapshot) -> BTreeSet<u8> {
    s.area(0).map(|a| a.painted.iter().map(|p| p.lamp).collect()).unwrap_or_default()
}

/// Of the cells in `noted`, the ones that still read as they did right after
/// they were painted, or whose save is not known to have gone through
/// (`None`). Any other colour was given by another program. All of them darker
/// or brighter by the same factor are the same colours still: nobody has seen
/// whether a light turned down on the keyboard reads darker.
pub fn unchanged(noted: &[(u8, Option<Rgb>)], now: &[Painted]) -> BTreeSet<u8> {
    let now: BTreeMap<u8, Rgb> = now.iter().map(|p| (p.lamp, p.rgb)).collect();
    let pairs: Vec<(u8, Rgb, Rgb)> = noted.iter().filter_map(|&(c, then)| Some((c, then?, *now.get(&c)?))).collect();
    let top = |of: fn(&(u8, Rgb, Rgb)) -> Rgb| i32::from(pairs.iter().flat_map(of).max().unwrap_or(0));
    let (then, after) = (top(|p| p.1), top(|p| p.2));
    // Within two steps of what the factor makes of it. A design that was all
    // dark has none.
    let fits = |a: u8, b: u8| then > 0 && (i32::from(b) * then - i32::from(a) * after).abs() <= 2 * then;
    let same = pairs.iter().filter(|(_, a, b)| a == b || a.iter().zip(b).all(|(&a, &b)| fits(a, b)));
    let open = noted.iter().filter(|(_, then)| then.is_none());
    same.map(|p| p.0).chain(open.map(|n| n.0)).collect()
}

/// How colours that were just painted read, in a few words: nobody has seen it
/// on these keyboards yet, and [`unchanged`] goes by it.
pub fn read_as(painted: &BTreeMap<u8, Rgb>, now: &[Painted]) -> String {
    let now: BTreeMap<u8, Rgb> = now.iter().map(|p| (p.lamp, p.rgb)).collect();
    let pairs: Vec<(Rgb, Rgb)> = painted.iter().filter_map(|(c, rgb)| Some((*rgb, *now.get(c)?))).collect();
    let top = |of: fn(&(Rgb, Rgb)) -> Rgb| pairs.iter().flat_map(of).max().unwrap_or(0);
    let off = |(a, b): &(Rgb, Rgb)| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
    let other = pairs.iter().filter(|p| off(p) > 0).count();
    let (asked, read, most) = (top(|p| p.0), top(|p| p.1), pairs.iter().map(off).max().unwrap_or(0));
    format!(
        "{} cells painted, {} read, {other} of them otherwise, by {most} at most; brightest {asked}, read {read}",
        painted.len(),
        pairs.len(),
    )
}

impl Spark {
    /// Give the keys in `colours` these colours and no other key one. `mine`
    /// are the cells the caller painted before: any other painted one is
    /// somebody else's, and nothing is written. Returns the cells that are
    /// painted now, for the next time. **Writes the keyboard's memory.**
    pub fn paint(
        &mut self,
        backup: &SparkSnapshot,
        mine: &BTreeSet<u8>,
        colours: &BTreeMap<u8, Rgb>,
    ) -> Result<BTreeSet<u8>> {
        let tie = self.tied(backup)?;
        let keys = backup.keys_there();
        let mut wanted: BTreeMap<u8, Rgb> = BTreeMap::new();
        for (&at, &rgb) in colours.iter().filter(|(at, _)| keys.contains(at)) {
            wanted.extend(lamps_of(backup, at).into_iter().map(|lamp| (lamp, rgb)));
        }
        let now = self.lamps_now(tie)?;
        let marked = |lamps: &[Lamp]| (0u8..).zip(lamps).filter(|(_, l)| l.painted()).map(|(i, _)| i).collect();
        let painted: BTreeSet<u8> = marked(&now);
        let others: Vec<u8> = painted.difference(mine).copied().collect();
        if !others.is_empty() {
            return Err(SparkError::PaintedByOthers(others));
        }
        if painted.is_empty() && wanted.is_empty() {
            return Ok(BTreeSet::new());
        }
        // The others keep the colour they were read with and have no mark, as
        // on AJAZZ's page.
        let lamps: Vec<Lamp> = (0u8..)
            .zip(&now)
            .map(|(i, l)| match wanted.get(&i) {
                Some(&rgb) => Lamp { rgb, mark: Lamp::PAINTED },
                None if usize::from(i) < CELLS => Lamp { mark: 0, ..*l },
                None => Lamp::default(),
            })
            .collect();
        let writes: Vec<Write> = (0u8..)
            .zip(lamps.chunks_exact(LAMPS_PER_PART))
            .map(|(part, l)| Write::Lamps { area: 0, part, lamps: std::array::from_fn(|i| l[i]) })
            .collect();
        // Before the first packet: all of them may go.
        for w in &writes {
            guard_write(self.known, &w.wire()?, &[])?;
        }
        for (w, wanted) in writes.iter().zip(lamps.chunks_exact(LAMPS_PER_PART)) {
            let Write::Lamps { part, .. } = *w else { continue };
            let replied = self.put(w, &[], tie, "painted keys", |kb| {
                let held = light::lamps(&kb.ask(Read::Lamps { area: 0, part })?)?;
                Ok(held.iter().zip(wanted).all(|(h, w)| h.painted() == w.painted()))
            })?;
            if replied == Replied::Refused {
                return Err(SparkError::Unknown(w.bytes()?[..w.head_len()].to_vec()));
            }
        }
        let after: BTreeSet<u8> = marked(&self.lamps_now(tie)?);
        if !after.iter().eq(wanted.keys()) {
            return Err(SparkError::Readback("painted keys"));
        }
        tracing::info!(cells = after.len(), "keys painted and read back");
        Ok(after)
    }

    /// What every lamp of the keys shows, and its mark.
    fn lamps_now(&mut self, tie: Tie) -> Result<Vec<Lamp>> {
        self.steady(tie, |kb| {
            let mut out = Vec::with_capacity(usize::from(PARTS) * LAMPS_PER_PART);
            for part in 0..PARTS {
                out.extend(light::lamps(&kb.ask(Read::Lamps { area: 0, part })?)?);
            }
            // Behind the last cell there is none.
            out[CELLS..].fill(Lamp::default());
            Ok(out)
        })
    }
}
