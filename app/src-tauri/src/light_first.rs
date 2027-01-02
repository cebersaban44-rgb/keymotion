//! A light that says something goes before a picture for the screen.
//!
//! Both use the one cable, on the device actor's thread: while a picture goes
//! up (a card about 3 s, the user's own animation minutes) no frame of a light
//! does. The keys keep the last frame for about 5 s and then show the
//! keyboard's own light (docs site: developers/protocol). Until 1.4.3 a
//! reminder began its wave and handed in its card at the same moment, and only
//! the wave's end was seen (owner's test, 2027-01-02).
//!
//! Two rules, the same for every source:
//! * Whoever shows a light that says something for a moment tells it here
//!   ([`LightFirst::says`]), before asking for a card. What the live screen
//!   has to upload waits until that was seen (live.rs), [`CARD_WAITS`] at most.
//! * Such a light that meets a write to the keyboard begins anew when the
//!   write is over ([`Moment`]). A source has one at a time, so after a long
//!   upload its newest shows, once.
//!
//! A light that stays (the gauges, the music, a game's keys, the timer's bar, a
//! muted microphone, an agent's steady light) holds nothing up: a card is there
//! sooner than the keys let go of the last frame, so that light only stands
//! still meanwhile.

use crate::device::LightLayer;
use std::sync::Mutex;

/// What is due for the screen waits no longer than this (ms) for lights, also
/// when one comes after the other.
pub const CARD_WAITS: f64 = if cfg!(test) { 1_500.0 } else { 15_000.0 };
/// The light's last frame, and the one that takes it off, go out before the
/// upload begins.
const LAST_FRAME: f64 = 100.0;
/// A light that could not show for so long after it came says nothing any more.
pub const STILL_TRUE: f64 = 10.0 * 60_000.0;

/// Until when (Unix ms) each layer's light says something.
#[derive(Debug, Default)]
pub struct LightFirst(Mutex<[f64; LAYERS]>);

const LAYERS: usize = LightLayer::Nudges as usize + 1;

impl LightFirst {
    /// What shows on `layer` says something until then (Unix ms).
    pub fn says(&self, layer: LightLayer, until: f64) {
        if let Ok(mut all) = self.0.lock() {
            all[layer as usize] = until;
        }
    }

    /// For how long (ms) a light still says something, `None` when none does.
    pub fn left(&self, now: f64) -> Option<f64> {
        let last = self.0.lock().ok()?.iter().copied().fold(0.0, f64::max);
        (last > 0.0 && now < last + LAST_FRAME).then_some(last + LAST_FRAME - now)
    }
}

/// A light that says something for a moment, on a clock that stands still while
/// the keyboard is written to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moment {
    came: f64,
    from: f64,
    lasts: f64,
}

impl Moment {
    /// It came at `now` and takes `lasts` ms.
    pub fn new(now: f64, lasts: f64) -> Self {
        Self { came: now, from: now, lasts }
    }

    /// How long ago (ms) it began to show; `None` once it is over, or says
    /// nothing true any more. `covered`: no frame reaches the keys now, so it
    /// begins when one does.
    pub fn since(&mut self, now: f64, covered: bool) -> Option<f64> {
        if now < self.from {
            // The clock was set back.
            *self = Self::new(now, self.lasts);
        }
        if now >= self.until() || now - self.came > STILL_TRUE {
            return None;
        }
        if covered {
            self.from = now;
        }
        Some(now - self.from)
    }

    /// When it will be over.
    pub fn until(&self) -> f64 {
        self.from + self.lasts
    }

    /// When it began to show.
    pub fn began(&self) -> f64 {
        self.from
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_light_that_says_something_counts() {
        let lights = LightFirst::default();
        assert_eq!(lights.left(1_000.0), None);
        lights.says(LightLayer::Nudges, 4_000.0);
        lights.says(LightLayer::Agent, 2_000.0);
        assert_eq!(lights.left(1_000.0), Some(3_000.0 + LAST_FRAME));
        assert_eq!(lights.left(4_000.0), Some(LAST_FRAME), "its last frame goes out first");
        assert_eq!(lights.left(4_000.0 + LAST_FRAME), None);
    }

    #[test]
    fn a_light_met_by_an_upload_begins_anew_when_that_is_over() {
        let mut wave = Moment::new(0.0, 3_000.0);
        assert_eq!(wave.since(1_000.0, false), Some(1_000.0));
        // Two minutes of the user's own animation.
        for t in (1_033..121_000).step_by(33) {
            assert_eq!(wave.since(f64::from(t), true), Some(0.0), "{t}");
        }
        let over = wave.began();
        assert!((120_900.0..121_000.0).contains(&over), "{over}");
        assert_eq!(wave.since(over + 2_999.0, false), Some(2_999.0), "all of it");
        assert_eq!(wave.since(over + 3_000.0, false), None, "and once");
        // The clock is set back an hour in the middle: it begins anew.
        let mut wave = Moment::new(3_600_000.0, 3_000.0);
        assert_eq!(wave.since(3_601_000.0, false), Some(1_000.0));
        assert_eq!((wave.since(1_000.0, false), wave.since(4_000.0, false)), (Some(0.0), None));
        // One that was over before the upload doesn't come again.
        let mut seen = Moment::new(0.0, 3_000.0);
        assert_eq!(seen.since(3_000.0, true), None);
    }

    #[test]
    fn a_light_says_nothing_true_after_ten_minutes() {
        let mut wave = Moment::new(0.0, 3_000.0);
        let mut t = 0.0;
        while t <= STILL_TRUE {
            assert_eq!(wave.since(t, true), Some(0.0), "{t}");
            t += 1_000.0;
        }
        assert_eq!(wave.since(t, true), None);
        assert_eq!(wave.since(t, false), None);
    }
}
