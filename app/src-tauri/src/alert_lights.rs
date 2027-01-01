//! Lights that come by themselves (a reminder's wave, a meeting, an agent's
//! signal) on a keyboard where a live stream costs writes
//! (`kb_devices::Facts::brief_lights`): Shinetek's boards get a light packet
//! when a stream opens and one when it ends. What those wear is not known
//! (keymotion-notes surum-1-4-3/35), so they come only when the keyboard's
//! owner turned them on after reading that, and [`PACKETS_A_DAY`] light
//! packets at most go out for them in a day. After that the same news comes
//! as a notification.
//!
//! Kept by record id, in a file of its own that no backup of the app has: a
//! yes is for the keyboard it was said for. Two keyboards of one model can't
//! be told apart and share one count.

use crate::settings;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const FILE: &str = "alert-lights.json";
const VERSION: u32 = 1;

/// The light packets that may go out for them in a day: 20 alerts on the
/// AK820 MAX, 10 on the AK108 V2, which gets everything twice.
pub const PACKETS_A_DAY: u32 = 40;
/// Agents have at most half of it: a reminder still shows after a busy day.
const AGENTS_A_DAY: u32 = PACKETS_A_DAY / 2;
/// Alerts that follow each other this closely share one stream.
pub const HOLD: Duration = Duration::from_secs(10);
/// The days that are kept: a clock that was wrong for a while must not give
/// today's count back.
const DAYS_KEPT: usize = 8;

/// The light packets one alert costs: to open the stream and to end it,
/// without those its owner saw leave nothing behind, in the guide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cost(pub u32);

impl Cost {
    /// Alerts a day; `None`: as many as there are.
    fn alerts(self, packets: u32) -> Option<u32> {
        packets.checked_div(self.0)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Day {
    packets: u32,
    /// Of them, for agents alone.
    agents: u32,
    /// That the limit is reached was said, and that the agents' is.
    told: bool,
    told_agents: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Kept {
    on: bool,
    /// By date (YYYY-MM-DD) on this computer.
    days: BTreeMap<String, Day>,
}

/// The stream that is open for alerts alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Session {
    /// No alert shows any more: it ends then.
    pub ends: Option<Instant>,
}

#[derive(Default)]
pub struct AlertLights {
    dir: Option<PathBuf>,
    kept: BTreeMap<String, Kept>,
    pub session: Option<Session>,
    /// Nothing but alerts has shown in the stream that is open.
    pub alone: bool,
}

impl AlertLights {
    pub fn open(dir: Option<PathBuf>) -> Self {
        let kept = dir.as_deref().and_then(|d| settings::load(d, FILE, VERSION)).unwrap_or_default();
        Self { dir, kept, session: None, alone: false }
    }

    fn save(&self) -> Result<(), String> {
        let Some(dir) = &self.dir else { return Ok(()) };
        settings::save(dir, FILE, VERSION, &self.kept).map_err(|e| format!("alert lights not saved: {e}"))
    }

    pub fn is_on(&self, record: &str) -> bool {
        self.kept.get(record).is_some_and(|k| k.on)
    }

    pub fn turn(&mut self, record: &str, on: bool) -> Result<(), String> {
        let before = self.kept.clone();
        self.kept.entry(record.to_string()).or_default().on = on;
        self.save().inspect_err(|_| self.kept = before)
    }

    fn day(&self, record: &str, today: &str) -> Day {
        self.kept.get(record).and_then(|k| k.days.get(today)).cloned().unwrap_or_default()
    }

    /// One more alert may light the keys today.
    pub fn has_room(&self, record: &str, today: &str, cost: Cost, agents_only: bool) -> bool {
        let day = self.day(record, today);
        day.packets + cost.0 <= PACKETS_A_DAY && (!agents_only || day.agents + cost.0 <= AGENTS_A_DAY)
    }

    /// Count an alert, before anything of it goes out. An error: it couldn't
    /// be written down, and must not go.
    pub fn count(&mut self, record: &str, today: &str, cost: Cost, agents_only: bool) -> Result<(), String> {
        if cost.0 == 0 {
            return Ok(());
        }
        self.change(record, today, |day| {
            day.packets += cost.0;
            day.agents += if agents_only { cost.0 } else { 0 };
        })
    }

    /// Whether it is still to be said today that the limit, or the agents'
    /// part of it, is reached; then it is.
    pub fn tell(&mut self, record: &str, today: &str, agents: bool) -> bool {
        let day = self.day(record, today);
        let first = !if agents { day.told_agents } else { day.told };
        if first {
            let told = |day: &mut Day| if agents { day.told_agents = true } else { day.told = true };
            if let Err(e) = self.change(record, today, told) {
                tracing::warn!("{e}");
            }
        }
        first
    }

    fn change(&mut self, record: &str, today: &str, f: impl FnOnce(&mut Day)) -> Result<(), String> {
        let before = self.kept.clone();
        let days = &mut self.kept.entry(record.to_string()).or_default().days;
        f(days.entry(today.to_string()).or_default());
        while days.len() > DAYS_KEPT {
            // The oldest, but never the one just counted.
            let Some(oldest) = days.keys().find(|d| *d != today).cloned() else { break };
            days.remove(&oldest);
        }
        self.save().inspect_err(|_| self.kept = before)
    }

    /// Today's alerts that lit the keys, and how many may: for the page.
    pub fn of_today(&self, record: &str, today: &str, cost: Cost) -> (u32, Option<u32>, Option<u32>) {
        let used = self.day(record, today).packets;
        let used = cost.alerts(used).unwrap_or_default();
        (used, cost.alerts(PACKETS_A_DAY), cost.alerts(AGENTS_A_DAY))
    }
}

/// The date on this computer.
pub fn today() -> String {
    crate::zones::now().strftime("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aa::tests::TempDir;

    const MAX: Cost = Cost(2);
    const V2: Cost = Cost(4);
    const A: &str = "ajazz-ak820-max.st";

    fn lit(a: &mut AlertLights, day: &str, cost: Cost, agents: bool) -> usize {
        let mut n = 0;
        while a.has_room(A, day, cost, agents) {
            a.count(A, day, cost, agents).unwrap();
            n += 1;
            assert!(n < 1000, "no end");
        }
        n
    }

    #[test]
    fn twenty_alerts_a_day_and_half_of_them_for_agents() {
        for (cost, all) in [(MAX, 20), (V2, 10), (Cost(1), 40)] {
            let mut a = AlertLights::open(None);
            assert_eq!(lit(&mut a, "2027-01-02", cost, true), all / 2);
            assert_eq!(lit(&mut a, "2027-01-02", cost, false), all / 2, "the rest is for the others");
            assert!(!a.has_room(A, "2027-01-02", cost, true));
            let n = all as u32;
            assert_eq!(a.of_today(A, "2027-01-02", cost), (n, Some(n), Some(n / 2)));
            assert_eq!(a.of_today(A, "2027-01-03", cost).0, 0, "a new day");
            assert!(a.has_room("another", "2027-01-02", cost, false), "another model");
        }
        let free = Cost(0);
        let mut a = AlertLights::open(None);
        for _ in 0..500 {
            assert!(a.has_room(A, "2027-01-02", free, true));
            a.count(A, "2027-01-02", free, true).unwrap();
        }
        assert_eq!(a.of_today(A, "2027-01-02", free), (0, None, None));
    }

    /// What was counted holds over a new start and a clock that was wrong,
    /// and so does the yes.
    #[test]
    fn the_count_is_kept() {
        let dir = TempDir::new("alert-lights");
        let mut a = AlertLights::open(Some(dir.0.clone()));
        assert!(!a.is_on(A));
        a.turn(A, true).unwrap();
        lit(&mut a, "2027-01-02", MAX, false);
        assert!(a.tell(A, "2027-01-02", false) && !a.tell(A, "2027-01-02", false), "said once a day");
        assert!(a.tell(A, "2027-01-02", true), "the agents' is another");

        let mut a = AlertLights::open(Some(dir.0.clone()));
        assert!(a.is_on(A) && !a.is_on("another"));
        for wrong in ["2015-01-01", "2031-07-09"] {
            assert!(a.has_room(A, wrong, MAX, false));
            a.count(A, wrong, MAX, false).unwrap();
            assert!(!a.has_room(A, "2027-01-02", MAX, false), "after {wrong}");
        }
        assert!(!a.tell(A, "2027-01-02", false));
        for day in 3..=28 {
            a.count(A, &format!("2027-01-{day:02}"), MAX, false).unwrap();
        }
        assert!(a.kept[A].days.len() <= DAYS_KEPT);
        a.turn(A, false).unwrap();
        assert!(!AlertLights::open(Some(dir.0.clone())).is_on(A));
    }

    /// What can't be written down doesn't go out.
    #[test]
    fn nothing_goes_uncounted() {
        let dir = TempDir::new("alert-lights-full");
        let gone = dir.0.join("not-a-folder");
        std::fs::write(&gone, b"a file").unwrap();
        let mut a = AlertLights::open(Some(gone));
        assert!(a.turn(A, true).is_err() && !a.is_on(A));
        assert!(a.count(A, "2027-01-02", MAX, false).is_err());
        assert_eq!(a.of_today(A, "2027-01-02", MAX).0, 0);
    }
}
