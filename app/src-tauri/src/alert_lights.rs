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

use crate::dto::AgentWords;
use crate::{i18n, settings};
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
/// Instead of agents' lights that can't come any more, one notification in
/// this time at most: they signal far more often than anybody reminds. One
/// that waits for its owner's approval has a turn of its own.
const AGENTS_TOLD_EVERY: Duration = Duration::from_secs(5 * 60);
/// The days that are kept: a clock that was wrong for a while must not give
/// today's count back.
const DAYS_KEPT: usize = 30;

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
    /// Grows with every change of any day: the date of one that was counted
    /// under a wrong clock says nothing of its age.
    nth: u64,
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
    /// That one waits for approval, and anything else.
    agents_told: [Option<Instant>; 2],
}

impl AlertLights {
    pub fn open(dir: Option<PathBuf>) -> Self {
        let kept = dir.as_deref().and_then(|d| settings::load(d, FILE, VERSION)).unwrap_or_default();
        Self { dir, kept, session: None, alone: false, agents_told: [None; 2] }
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

    /// How many more of agents may light the keys today; `None`: as many as
    /// there are.
    pub fn agents_left(&self, record: &str, today: &str, cost: Cost) -> Option<u32> {
        let day = self.day(record, today);
        let all = PACKETS_A_DAY.saturating_sub(day.packets);
        cost.alerts(all.min(AGENTS_A_DAY.saturating_sub(day.agents)))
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

    /// Whether a notification may come now for an agent's light that can't; then
    /// the next of its kind has to wait ([`AGENTS_TOLD_EVERY`]).
    pub fn may_tell_agents(&mut self, waits: bool, now: Instant) -> bool {
        let told = &mut self.agents_told[usize::from(waits)];
        let may = told.is_none_or(|at| now.duration_since(at) >= AGENTS_TOLD_EVERY);
        if may {
            *told = Some(now);
        }
        may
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
        let nth = days.values().map(|d| d.nth).max().unwrap_or_default() + 1;
        let day = days.entry(today.to_string()).or_default();
        f(day);
        day.nth = nth;
        while days.len() > DAYS_KEPT {
            let Some(oldest) = days.iter().min_by_key(|(_, d)| d.nth).map(|(date, _)| date.clone()) else { break };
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

/// An agent's light says that it waits for its owner's approval.
pub fn agent_waits(about: Option<&str>) -> bool {
    about.is_some_and(|a| a.ends_with(":attention"))
}

/// An agent's name, from the one it gives itself.
pub fn agent_name<'a>(words: &'a AgentWords, agent: &'a str) -> &'a str {
    match agent {
        "" => &words.some,
        "claude-code" => "Claude Code",
        "codex" => "Codex",
        "cli" => &words.cli,
        other => other,
    }
}

/// What an agent's light is about, as its engine says it (`claude-code:done`,
/// `Engine::about`), in the window's words.
pub fn agent_says(words: &AgentWords, locale: &str, about: Option<&str>) -> String {
    let (agent, kind) = about.and_then(|a| a.rsplit_once(':')).unwrap_or_default();
    let agent = agent_name(words, agent);
    let what: &str = match kind {
        "done" => &words.done,
        "attention" => &words.attention,
        "error" => &words.error,
        "busy" => &words.busy,
        _ => &words.info,
    };
    i18n::fill(locale, &words.line, &[("agent", agent), ("what", what)])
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
            assert_eq!(a.agents_left(A, "2027-01-02", cost), Some(0));
            assert_eq!(a.agents_left(A, "2027-01-03", cost), Some(n / 2));
            // The others' count too, once they have taken more than their half.
            lit(&mut a, "2027-01-04", cost, false);
            assert_eq!(a.agents_left(A, "2027-01-04", cost), Some(0));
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
        assert_eq!(a.agents_left(A, "2027-01-02", free), None);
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
        // Through three weeks of other dates and back.
        for day in 3..=24 {
            a.count(A, &format!("2027-01-{day:02}"), MAX, false).unwrap();
        }
        assert!(!a.has_room(A, "2027-01-02", MAX, false));
        // Days that never were don't push out the one that is.
        for day in 1..=31 {
            a.count(A, &format!("2029-05-{day:02}"), MAX, false).unwrap();
        }
        lit(&mut a, "2027-02-01", MAX, false);
        a.count(A, "2027-02-02", MAX, false).unwrap();
        assert!(!a.has_room(A, "2027-02-01", MAX, false));
        assert_eq!(a.kept[A].days.len(), DAYS_KEPT);
        a.turn(A, false).unwrap();
        assert!(!AlertLights::open(Some(dir.0.clone())).is_on(A));
    }

    #[test]
    fn agents_are_told_of_in_words() {
        let w = AgentWords::default();
        for (about, says) in [
            (Some("claude-code:done"), "Claude Code: it finished its work"),
            (Some("codex:attention"), "Codex: it is waiting for your approval"),
            (Some("cli:usage_limit"), "Command line: it has something to tell you"),
            (Some("my-script:error"), "my-script: it stopped with an error"),
            (Some(":try"), "AI agent: it has something to tell you"),
            (None, "AI agent: it has something to tell you"),
        ] {
            assert_eq!(agent_says(&w, "en", about), says);
        }
    }

    #[test]
    fn one_notification_for_agents_in_five_minutes_and_one_that_waits() {
        let (mut a, t) = (AlertLights::open(None), Instant::now());
        let mut told = |about, s| a.may_tell_agents(agent_waits(Some(about)), t + Duration::from_secs(s));
        assert!(told("claude-code:done", 0) && !told("codex:done", 1) && !told("codex:error", 2));
        assert!(told("claude-code:attention", 3), "it waits for an answer");
        assert!(!told("codex:attention", 4) && !told("claude-code:done", 299));
        assert!(told("claude-code:done", 300) && !told("codex:attention", 302) && told("codex:attention", 303));
        assert!(!agent_waits(None));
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
