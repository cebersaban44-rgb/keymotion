//! Who is on the keys ("Şu an klavyede"): the order the features' lights
//! cover each other in, which of them show now and what hides the others,
//! and what showed a moment ago. The user changes the order; the device
//! actor draws by it (device.rs `compose`) and tells the UI when anything
//! here changes ([`EVENT_ON_KEYS`]). Nothing here leaves the computer, and
//! what showed is kept only while the app runs.

use crate::device::{quiet_layers, Layers, LightLayer, Quiet};
use kb_features::FeatureId;
use serde::{Deserialize, Serialize};
use std::path::Path;
use ts_rs::TS;

pub const EVENT_ON_KEYS: &str = "on-keys";
const FILE: &str = "light-order.json";
const VERSION: u32 = 1;
/// What showed a moment ago, at most.
const RECENT: usize = 12;
/// The same light again within this long is the same one: the volume keys
/// pressed a few times, a pause between two songs.
const SAME_WITHIN_MS: f64 = 5.0 * 60_000.0;
/// The same for a signal: a reminder that comes again a few minutes later is
/// said again, with its own time; only a blinking key's gaps are bridged.
const SAME_SIGNAL_WITHIN_MS: f64 = 10_000.0;
/// An agent's light that names at least this many keys fills the keyboard to
/// the eye. A wave over the smaller boards lights some 30 keys at once; a
/// word, a number or a bar on the F row stays well below.
const FILLS: usize = 30;
/// A wave has more keys in the middle than at its ends: an agent's light that
/// filled the keyboard still does this long after.
const FILLED_FOR_MS: f64 = 3_000.0;
/// The longest name kept with a light (a reminder's or a meeting's title).
const ABOUT_MAX: usize = 80;

impl LightLayer {
    /// From the top down, as it was before the user could change it.
    pub const DEFAULT_ORDER: [LightLayer; 9] = [
        LightLayer::Nudges,
        LightLayer::Reminders,
        LightLayer::Alerts,
        LightLayer::Agent,
        LightLayer::Timer,
        LightLayer::Game,
        LightLayer::Music,
        LightLayer::Gauges,
        LightLayer::Profile,
    ];

    /// It lights the whole keyboard, so nothing below it shows. The others
    /// light only the keys they name.
    pub fn whole(self) -> bool {
        matches!(self, Self::Timer | Self::Game | Self::Music | Self::Gauges | Self::Profile)
    }
}

/// Every light once, the one that covers the others first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LightOrder(Vec<LightLayer>);

impl Default for LightOrder {
    fn default() -> Self {
        Self(LightLayer::DEFAULT_ORDER.to_vec())
    }
}

impl LightOrder {
    /// `wanted`, each light once. One it leaves out (a light newer than the
    /// saved order) goes where it is by default: just above the first of
    /// those below it there, else last.
    pub fn of(wanted: &[LightLayer]) -> Self {
        let mut order: Vec<LightLayer> = Vec::new();
        for &l in wanted {
            if !order.contains(&l) {
                order.push(l);
            }
        }
        for (i, l) in LightLayer::DEFAULT_ORDER.iter().enumerate() {
            if !order.contains(l) {
                let below = &LightLayer::DEFAULT_ORDER[i + 1..];
                let at = order.iter().position(|o| below.contains(o)).unwrap_or(order.len());
                order.insert(at, *l);
            }
        }
        Self(order)
    }

    pub fn top_down(&self) -> &[LightLayer] {
        &self.0
    }

    /// The saved order; a light this version doesn't know is left out.
    pub fn load(dir: &Path) -> Self {
        let saved = crate::settings::load::<Saved>(dir, FILE, VERSION).unwrap_or_default();
        Self::from_values(saved.order)
    }

    /// An order as saved or in a backup file.
    pub fn from_values(order: Vec<serde_json::Value>) -> Self {
        let known: Vec<LightLayer> = order.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect();
        Self::of(&known)
    }

    pub fn values(&self) -> Vec<serde_json::Value> {
        self.0.iter().filter_map(|l| serde_json::to_value(l).ok()).collect()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        crate::settings::save(dir, FILE, VERSION, Saved { order: self.values() })
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    order: Vec<serde_json::Value>,
}

/// Why a light that is on doesn't show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "by", rename_all = "camelCase")]
#[ts(export)]
pub enum HiddenBy {
    /// One above it lights the whole keyboard.
    Light { light: LightLayer },
    /// A preview on one of the app's pages.
    Preview,
    /// A game wants the keyboard left alone.
    Game,
    /// It doesn't come on by itself on this keyboard
    /// (`kb_devices::Facts::brief_lights`), and no light it could show over
    /// is on.
    Alone,
}

/// A feature that lights keys now, or would.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LightNow {
    pub light: LightLayer,
    /// It fills the keyboard now; else only some of its keys.
    pub full: bool,
    /// `null`: it shows.
    pub hidden: Option<HiddenBy>,
}

/// A light that showed.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RecentLight {
    pub light: LightLayer,
    /// What it was about: the reminder's or the meeting's title, the game,
    /// the profile, the agent.
    pub about: Option<String>,
    pub from_ms: f64,
    /// `null`: it is still on.
    pub until_ms: Option<f64>,
    /// A signal that didn't show, and the light that covered it.
    pub missed: Option<LightLayer>,
}

/// Who is on the keys.
#[derive(Debug, Clone, PartialEq, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OnKeys {
    /// Every light, the one that covers the others first.
    pub order: Vec<LightLayer>,
    /// The order is the one Keymotion comes with.
    pub default_order: bool,
    /// The lights that are on, in that order.
    pub lights: Vec<LightNow>,
    /// The page whose preview covers them all, while one is shown.
    pub preview: Option<FeatureId>,
    /// What showed, the newest first.
    pub recent: Vec<RecentLight>,
}

/// What the device actor knows when it asks.
#[derive(Debug, Clone, Copy)]
pub struct Now<'a> {
    pub layers: &'a Layers,
    pub preview: Option<FeatureId>,
    pub quiet: Quiet,
    pub game_tried: bool,
    pub agent_in_quiet: bool,
    /// The keyboard shows live lights, or one that is on may have it show
    /// them. Else nothing of them reaches its keys.
    pub stream: bool,
    pub ms: f64,
}

/// What decides who shows: while it stays the same, nothing is told. Asked
/// for every frame, so it is small.
type Key = (u16, u16, Option<FeatureId>, Quiet, bool, bool, bool);

/// The order, and what was told last.
#[derive(Debug, Default)]
pub struct Board {
    key: Option<Key>,
    order: LightOrder,
    /// What a light is about, said by its feature before it shows.
    about: Vec<(LightLayer, String)>,
    /// When an agent's light last filled the keyboard.
    agent_filled: Option<f64>,
    recent: Vec<RecentLight>,
    told: OnKeys,
}

impl Board {
    pub fn new(order: LightOrder) -> Self {
        let mut b = Self { order, ..Self::default() };
        b.told = b.view(Vec::new(), None);
        b
    }

    pub fn order(&self) -> &LightOrder {
        &self.order
    }

    pub fn set_order(&mut self, order: LightOrder) {
        self.order = order;
        self.key = None;
    }

    pub fn told(&self) -> &OnKeys {
        &self.told
    }

    /// What `light` is about, as it was said ([`Self::set_about`]).
    pub fn about(&self, light: LightLayer) -> Option<String> {
        self.about.iter().find(|(l, _)| *l == light).map(|(_, a)| a.clone())
    }

    pub fn set_about(&mut self, light: LightLayer, about: Option<String>) {
        self.about.retain(|(l, _)| *l != light);
        let about = about.map(|a| a.trim().chars().take(ABOUT_MAX).collect::<String>()).filter(|a| !a.is_empty());
        self.about.extend(about.map(|a| (light, a)));
        self.key = None;
    }

    fn view(&self, lights: Vec<LightNow>, preview: Option<FeatureId>) -> OnKeys {
        OnKeys {
            order: self.order.0.clone(),
            default_order: self.order == LightOrder::default(),
            lights,
            preview,
            recent: self.recent.clone(),
        }
    }

    /// Bring it up to date; the new state when it changed.
    pub fn update(&mut self, now: Now<'_>) -> Option<OnKeys> {
        let bit = |l: LightLayer| 1u16 << (l as u16);
        let on = now.layers.present().fold(0u16, |m, l| m | bit(l));
        let mut full = now.layers.present().filter(|&l| fills(now.layers, l)).fold(0u16, |m, l| m | bit(l));
        let agent = bit(LightLayer::Agent);
        if full & agent != 0 {
            self.agent_filled = Some(now.ms);
        } else if on & agent == 0 {
            self.agent_filled = None;
        } else if self.agent_filled.is_some_and(|at| now.ms - at < FILLED_FOR_MS) {
            full |= agent;
        }
        let key = (on, full, now.preview, now.quiet, now.game_tried, now.agent_in_quiet, now.stream);
        if self.key == Some(key) {
            return None;
        }
        self.key = Some(key);
        let mut lights = lights(&self.order, now);
        for l in &mut lights {
            l.full = (full & bit(l.light)) != 0;
        }
        // What shows, and the signals a light of the whole keyboard covers.
        let noted: Vec<(LightLayer, Option<LightLayer>)> = lights
            .iter()
            .filter_map(|l| match l.hidden {
                None => Some((l.light, None)),
                Some(HiddenBy::Light { light: by }) if !l.light.whole() => Some((l.light, Some(by))),
                Some(_) => None,
            })
            .collect();
        for &(light, missed) in &noted {
            self.seen(light, missed, now.ms);
        }
        for r in self.recent.iter_mut() {
            if r.until_ms.is_none() && !noted.iter().any(|(l, _)| *l == r.light) {
                r.until_ms = Some(now.ms);
            }
        }
        let view = self.view(lights, now.preview);
        (view != self.told).then(|| {
            self.told = view.clone();
            view
        })
    }

    /// `light` shows, or is `missed` under another: the entry that is open
    /// goes on (once it showed, it wasn't missed), one that ended just before
    /// is opened again, else a new one goes on top.
    fn seen(&mut self, light: LightLayer, missed: Option<LightLayer>, now: f64) {
        let about = self.about.iter().find(|(l, _)| *l == light).map(|(_, a)| a.clone());
        let last = self.recent.iter_mut().find(|r| r.light == light);
        if let Some(r) = last.filter(|r| r.about == about) {
            match r.until_ms {
                None => {
                    if missed.is_none() {
                        r.missed = None;
                    }
                    return;
                }
                Some(until) if now - until < same_within(light) && r.missed.is_some() == missed.is_some() => {
                    r.until_ms = None;
                    r.missed = missed;
                    return;
                }
                Some(_) => {}
            }
        } else {
            // The same light, about something else now.
            for r in self.recent.iter_mut().filter(|r| r.light == light && r.until_ms.is_none()) {
                r.until_ms = Some(now);
            }
        }
        self.recent.insert(0, RecentLight { light, about, from_ms: now, until_ms: None, missed });
        // The oldest that ended goes; one that still shows stays.
        while self.recent.len() > RECENT {
            let ended = self.recent.iter().rposition(|r| r.until_ms.is_some());
            self.recent.remove(ended.unwrap_or(self.recent.len() - 1));
        }
    }
}

/// How soon after it went a light is still the same entry.
fn same_within(light: LightLayer) -> f64 {
    match light {
        LightLayer::Nudges | LightLayer::Reminders | LightLayer::Agent => SAME_SIGNAL_WITHIN_MS,
        _ => SAME_WITHIN_MS,
    }
}

/// Whether `light` fills the keyboard now: a reminder's wave goes over all of
/// it, an agent's light over all of it or a few keys.
fn fills(layers: &Layers, light: LightLayer) -> bool {
    light.whole()
        || light == LightLayer::Nudges
        || (light == LightLayer::Agent && layers.get(light).is_some_and(|f| f.colors.len() >= FILLS))
}

/// The lights that are on, from the top down, and what hides those that
/// don't show.
fn lights(order: &LightOrder, now: Now<'_>) -> Vec<LightNow> {
    let on: Vec<LightLayer> = now.layers.present().collect();
    let heard: Vec<LightLayer> = if now.quiet == Quiet::Off {
        on.clone()
    } else {
        quiet_layers(now.layers, now.quiet, now.game_tried, now.agent_in_quiet).present().collect()
    };
    let mut cover: Option<LightLayer> = None;
    order
        .0
        .iter()
        .filter(|l| on.contains(l))
        .map(|&light| {
            let hidden = if now.preview.is_some() {
                Some(HiddenBy::Preview)
            } else if !heard.contains(&light) {
                Some(HiddenBy::Game)
            } else if !now.stream {
                Some(HiddenBy::Alone)
            } else {
                let by = cover.map(|light| HiddenBy::Light { light });
                if cover.is_none() && light.whole() {
                    cover = Some(light);
                }
                by
            };
            LightNow { light, full: fills(now.layers, light), hidden }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::LiveFrame;
    use LightLayer::*;

    fn layers(on: &[LightLayer]) -> Layers {
        let mut l = Layers::default();
        for &x in on {
            *l.slot(x) = Some(LiveFrame { colors: vec![(1, [9; 3])], level: 1.0 });
        }
        l
    }

    fn now(l: &Layers, ms: f64) -> Now<'_> {
        Now { layers: l, preview: None, quiet: Quiet::Off, game_tried: false, agent_in_quiet: false, stream: true, ms }
    }

    #[test]
    fn an_order_has_every_light_once() {
        assert_eq!(LightOrder::of(&[]), LightOrder::default());
        assert_eq!(LightOrder::of(&LightLayer::DEFAULT_ORDER), LightOrder::default());
        let o = LightOrder::of(&[Music, Music, Nudges]);
        assert_eq!(o.top_down().len(), 9);
        assert_eq!(o.top_down()[0], Reminders, "what it leaves out takes its default place");
        let at = |l| o.top_down().iter().position(|x| *x == l).unwrap();
        assert!(at(Music) < at(Nudges), "the wanted order stays");
        assert!(at(Timer) < at(Music) && at(Gauges) > at(Music));
    }

    #[test]
    fn the_order_survives_a_restart_and_a_light_it_does_not_know() {
        let dir = std::env::temp_dir().join(format!("km-order-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(LightOrder::load(&dir), LightOrder::default());
        let mut wanted = LightLayer::DEFAULT_ORDER.to_vec();
        wanted.swap(0, 6);
        let o = LightOrder::of(&wanted);
        o.save(&dir).unwrap();
        assert_eq!(LightOrder::load(&dir), o);
        std::fs::write(dir.join(FILE), r#"{"version":1,"order":["weather","music","nudges"]}"#).unwrap();
        assert_eq!(LightOrder::load(&dir), LightOrder::of(&[Music, Nudges]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn it_says_what_hides_each_light() {
        let mut b = Board::new(LightOrder::default());
        let l = layers(&[Gauges, Music, Agent]);
        let s = b.update(now(&l, 0.0)).unwrap();
        let hidden: Vec<_> = s.lights.iter().map(|x| (x.light, x.hidden)).collect();
        assert_eq!(hidden, [(Agent, None), (Music, None), (Gauges, Some(HiddenBy::Light { light: Music }))]);
        assert!(s.default_order);
        assert_eq!(b.update(now(&l, 10.0)), None, "nothing changed");
        // The music above the agents hides them.
        b.set_order(LightOrder::of(&[Music, Nudges, Reminders, Alerts, Agent, Timer, Game, Gauges, Profile]));
        let s = b.update(now(&l, 20.0)).unwrap();
        assert!(!s.default_order);
        assert_eq!(s.lights[0], LightNow { light: Music, full: true, hidden: None });
        assert!(!s.lights[1].full, "one key");
        assert_eq!(s.lights[1].hidden, Some(HiddenBy::Light { light: Music }));
        // A preview, and a game that wants quiet, are above any order.
        let s = b.update(Now { preview: Some(FeatureId::LightingEffect), ..now(&l, 30.0) }).unwrap();
        assert!(s.lights.iter().all(|x| x.hidden == Some(HiddenBy::Preview)));
        let quiet = Now { quiet: Quiet::All, agent_in_quiet: true, ..now(&l, 40.0) };
        let s = b.update(quiet).unwrap();
        let hidden: Vec<_> = s.lights.iter().map(|x| (x.light, x.hidden)).collect();
        assert_eq!(hidden, [(Music, Some(HiddenBy::Game)), (Agent, None), (Gauges, Some(HiddenBy::Game))]);
    }

    /// On a keyboard where a short light opens no live stream: one that is on
    /// with nothing below it isn't said to light the keys, nor to have lit them.
    #[test]
    fn a_light_that_reaches_no_key_is_not_on_them() {
        let mut b = Board::new(LightOrder::default());
        let alone = layers(&[Profile, Nudges]);
        let s = b.update(Now { stream: false, ..now(&alone, 0.0) }).unwrap();
        assert!(s.lights.iter().all(|l| l.hidden == Some(HiddenBy::Alone)), "{s:?}");
        assert!(s.recent.is_empty());
        // With the gauges on, the reminder shows over them and the profile,
        // which is below, doesn't.
        let with = layers(&[Profile, Nudges, Gauges]);
        let s = b.update(now(&with, 1_000.0)).unwrap();
        let hidden: Vec<_> = s.lights.iter().map(|x| (x.light, x.hidden)).collect();
        assert_eq!(hidden, [(Nudges, None), (Gauges, None), (Profile, Some(HiddenBy::Light { light: Gauges }))]);
        // They go off: the same lights as at first, and it is told.
        let s = b.update(Now { stream: false, ..now(&alone, 2_000.0) }).unwrap();
        assert!(s.lights.iter().all(|l| l.hidden == Some(HiddenBy::Alone)));
        assert!(s.recent.iter().all(|r| r.light != Profile && r.until_ms == Some(2_000.0)));
    }

    /// The complaint this view answers: an agent's green over every key,
    /// with the music on below.
    #[test]
    fn a_signal_on_every_key_fills_the_keyboard() {
        let mut b = Board::new(LightOrder::default());
        let mut l = layers(&[Music, Agent]);
        assert!(!b.update(now(&l, 0.0)).unwrap().lights[0].full);
        l.slot(Agent).as_mut().unwrap().colors = (0..98).map(|k| (k, [0, 200, 0])).collect();
        let s = b.update(now(&l, 10.0)).expect("the same lights, but it fills the keyboard now");
        assert_eq!(s.lights[0], LightNow { light: Agent, full: true, hidden: None });
        // Its wave gets narrow at the edge: still the same light.
        l.slot(Agent).as_mut().unwrap().colors.truncate(3);
        assert!(b.update(now(&l, 20.0)).is_none());
        // A progress bar stays after the wave: the music is seen again.
        assert!(!b.update(now(&l, 5_000.0)).unwrap().lights[0].full);
        l.slot(Agent).as_mut().unwrap().colors = (0..98).map(|k| (k, [0, 200, 0])).collect();
        b.update(now(&l, 6_000.0));
        b.update(now(&layers(&[Music]), 6_030.0));
        assert!(!b.update(now(&layers(&[Music, Agent]), 6_040.0)).unwrap().lights[0].full, "a new one, on one key");
    }

    /// An agent that finishes every few minutes: each has its own time.
    #[test]
    fn a_signal_that_comes_again_is_said_again() {
        let mut b = Board::new(LightOrder::default());
        let (music, with) = (layers(&[Music]), layers(&[Music, Agent]));
        b.set_about(Agent, Some("claude-code:done".into()));
        for at in [0.0, 240_000.0] {
            b.update(now(&with, at));
            b.update(now(&music, at + 2_000.0));
        }
        let agents: Vec<_> = b.told().recent.iter().filter(|r| r.light == Agent).map(|r| r.from_ms).collect();
        assert_eq!(agents, [240_000.0, 0.0]);
        assert_eq!(b.told().recent[0].light, Agent, "the newest first");
    }

    #[test]
    fn a_signal_under_the_music_is_kept_as_missed() {
        let mut order = LightLayer::DEFAULT_ORDER.to_vec();
        order.retain(|l| *l != Music);
        order.insert(0, Music);
        let mut b = Board::new(LightOrder::of(&order));
        b.update(now(&layers(&[Music]), 0.0));
        b.set_about(Nudges, Some("Drink water".into()));
        b.update(now(&layers(&[Music, Nudges]), 1_000.0));
        let s = b.update(now(&layers(&[Music]), 5_000.0)).unwrap();
        let r = &s.recent[0];
        assert_eq!((r.light, r.missed, r.until_ms), (Nudges, Some(Music), Some(5_000.0)));
        // The music stops while it is on: it showed after all.
        b.set_about(Nudges, Some("Stand up".into()));
        b.update(now(&layers(&[Music, Nudges]), 10_000.0));
        let s = b.update(now(&layers(&[Nudges]), 12_000.0)).unwrap();
        assert_eq!((s.recent[0].about.as_deref(), s.recent[0].missed), (Some("Stand up"), None));
    }

    #[test]
    fn what_showed_is_kept_with_its_name_and_times() {
        let mut b = Board::new(LightOrder::default());
        let (gauges, with) = (layers(&[Gauges]), layers(&[Gauges, Nudges]));
        b.update(now(&gauges, 0.0));
        b.set_about(Nudges, Some("  Drink water ".into()));
        b.update(now(&with, 60_000.0));
        let s = b.update(now(&gauges, 64_000.0)).unwrap();
        let first = &s.recent[0];
        assert_eq!((first.light, first.about.as_deref()), (Nudges, Some("Drink water")));
        assert_eq!((first.from_ms, first.until_ms), (60_000.0, Some(64_000.0)));
        assert_eq!((s.recent[1].light, s.recent[1].until_ms), (Gauges, None));
        // Again a little later: the same entry. Another reminder: its own.
        b.update(now(&with, 70_000.0));
        let s = b.update(now(&gauges, 75_000.0)).unwrap();
        assert_eq!((s.recent.len(), s.recent[0].until_ms), (2, Some(75_000.0)));
        b.set_about(Nudges, Some("Stand up".into()));
        let s = b.update(now(&with, 80_000.0)).unwrap();
        assert_eq!((s.recent.len(), s.recent[0].about.as_deref()), (3, Some("Stand up")));
        // Long after: a new entry, and no more than RECENT.
        for i in 1..40 {
            let at = 1e6 * f64::from(i);
            b.update(now(&gauges, at));
            b.update(now(&with, at + 5e5));
        }
        let recent = &b.told().recent;
        assert_eq!(recent.len(), RECENT);
        assert!(recent.iter().any(|r| r.light == Gauges && r.from_ms == 0.0), "one that still shows stays");
    }
}
