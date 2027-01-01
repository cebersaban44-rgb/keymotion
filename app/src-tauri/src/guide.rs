//! What the test guide itself has a keyboard do, on the families nobody of
//! this project has a keyboard of (`kb_devices::Facts::results_carry` is
//! false).
//!
//! On the other families the guide opens a page and watches what its owner
//! saves there. Here it goes the other way round: until a step has worked,
//! nothing on the pages reaches the keyboard, and the guide asks for one
//! small thing at a time ([`GuideAction`]). Before each of them the page says
//! what it changes, and what of that can't come back: these keyboards don't
//! tell everything they hold ([`Unread`]). Each family's driver does them in
//! its own way ([`Steps`]); the device actor (device.rs `guide_step`) decides
//! whether one may go, and keeps what [`Session`] holds.
//!
//! * Anything unexpected stops the guide at once ([`StopReason`]): nothing
//!   more goes to the keyboard until it has been unplugged.
//! * What a step changed is on disk before it goes out (the driver's own
//!   notes), so that it is put back after a crash or a pulled cable too.
//! * A step out of its order is [`GuideState::NotNow`], and nothing is sent.

use crate::driver::{self, Error, Held};
use crate::dto::{EffectRequest, GeometryInfo, KeyActionInfo};
use kb_features::UnlockStep;
use serde::{Deserialize, Serialize};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use ts_rs::TS;

/// How long the guide waits for the light to be changed on the keyboard.
pub const LISTEN_FOR: Duration = Duration::from_secs(20);
/// How long the live step's keys are lit.
pub const SHOW_FOR: Duration = Duration::from_secs(5);
/// How long nothing is sent after that ([`GuideAction::LiveAlone`]).
pub const ALONE_FOR: Duration = Duration::from_secs(10);
/// How long there is to pull the cable ([`GuideAction::LiveUnplug`]).
pub const UNPLUG_FOR: Duration = Duration::from_secs(30);
/// After it is back in, the question is waited for this long; then the light
/// goes back without an answer.
pub const KEPT_WAIT: Duration = Duration::from_secs(10 * 60);
/// One piece of listening: the actor does other things in between.
pub const LISTEN_SLICE: Duration = Duration::from_millis(100);
/// Between two pieces of it.
pub const LISTEN_EVERY: Duration = Duration::from_millis(200);

/// One thing the guide asks for.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "do")]
#[ts(export)]
pub enum GuideAction {
    /// What are you? Questions only.
    Ask,
    /// Wait until the light is changed with the keyboard's own keys: it then
    /// says which one it shows. Nothing is sent.
    Listen,
    /// The light it has now, as its owner picked it from the list, where the
    /// keyboard doesn't say. Nothing is sent.
    OldLight { light: EffectRequest },
    /// The light that shows now, one level dimmer (brighter, where it is at
    /// the lowest).
    LightDimmer,
    /// A steady light, as bright as the one from before.
    LightSteady,
    /// The light from before.
    LightBack,
    /// Q, W and E lit for [`SHOW_FOR`], then the light from before.
    LiveShow,
    /// Esc alone, stored key by key.
    PaintEsc,
    /// Page Down acts as Pause.
    KeyChange,
    /// Page Down acts as before. Can be asked for again while the step is
    /// open; without a change before it nothing is sent.
    KeyBack,
    /// Everything the keyboard holds, read twice and the same both times.
    /// Questions only.
    Backup,
    /// The light written exactly as it was read.
    LightSame,
    /// The next effect the keyboard says it has.
    LightOther,
    /// What must not change (the magnetic settings of every key), next to
    /// what it was before. Questions only.
    Compare,
    /// The light, read again after the cable was out. Questions only.
    AfterReplug,
    /// Esc as it was painted before.
    PaintBack,
    /// A short macro in an empty slot, played by Page Down.
    MacroPut,
    /// The slot empty again, and Page Down as before. Can be asked for again
    /// while the step is open; without a macro before it nothing is sent.
    MacroBack,
    /// Page Down still plays the macro after that: another key's code first,
    /// then its own. That way back was seen on a keyboard, for a key without
    /// a macro. The next save of keys writes Page Down again as well. The step
    /// then hasn't worked, whatever Page Down does now.
    KeyAnew,
    /// Its owner saw that Page Down is itself again, or does what it did
    /// before. Nothing is sent; until then `KeyboardInfo::macro_unseen`.
    MacroGone,
    /// What the keyboard's magnetic settings are now is its owner's doing, or it
    /// is another keyboard of the kind: compared with these from now on, and
    /// no longer locked for the difference. Questions only; also where the
    /// guide stopped for it, and without the guide.
    OwnChange,
    /// Take the keys' own colours off, which Keymotion doesn't know: painting a
    /// key can't be tried over them. Its owner was told that they can't be
    /// brought back.
    ColorsOff,
    /// Three keys are lit for [`SHOW_FOR`]; then nothing at all is sent for
    /// [`ALONE_FOR`], not even what would bring the light back: does it come
    /// by itself? ([`LightTrial::Returns`])
    LiveAlone,
    /// Three keys are lit for [`UNPLUG_FOR`], and the cable is pulled
    /// meanwhile. Once it is back, nothing is sent until its owner said which
    /// light the keyboard has ([`LightTrial::Kept`]).
    LiveUnplug,
}

/// What the two looks at a live light are about; each makes the lights that
/// come by themselves cheaper (alert_lights.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum LightTrial {
    /// Its light comes back by itself once the frames stop.
    Returns,
    /// It has its light again after it was without power in the middle of a
    /// stream.
    Kept,
}

/// What its owner saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum LightSeen {
    Yes,
    No,
    Unsure,
    /// The keys stayed lit without the cable: it ran on its battery, and that
    /// says nothing.
    Lit,
}

impl GuideAction {
    /// The step that has to be open for it; `None`: it writes nothing.
    pub fn step(&self) -> Option<UnlockStep> {
        match self {
            Self::Ask
            | Self::Listen
            | Self::OldLight { .. }
            | Self::Backup
            | Self::Compare
            | Self::AfterReplug
            | Self::OwnChange => None,
            Self::LightDimmer | Self::LightSteady | Self::LightBack | Self::LightSame | Self::LightOther => {
                Some(UnlockStep::Effect)
            }
            Self::LiveShow | Self::LiveAlone | Self::LiveUnplug => Some(UnlockStep::Live),
            Self::PaintEsc | Self::PaintBack | Self::ColorsOff => Some(UnlockStep::PerKey),
            Self::KeyChange | Self::KeyBack => Some(UnlockStep::Keymap),
            Self::MacroPut | Self::MacroBack | Self::KeyAnew | Self::MacroGone => Some(UnlockStep::Macros),
        }
    }

    /// The steps it can be asked for on: one of them has to be open. The
    /// light goes back on every step that showed another.
    pub fn on_steps(&self) -> Vec<UnlockStep> {
        match self {
            Self::LightBack => vec![UnlockStep::Effect, UnlockStep::Live, UnlockStep::PerKey],
            _ => self.step().into_iter().collect(),
        }
    }

    /// After it its owner can say whether the step worked: it changed
    /// something to see or to try out. Not what puts it back, nor the light
    /// written as it was: those alone say nothing. A macro counts once it has
    /// been taken off again: a key that can't be given back is no success.
    pub fn shows(&self) -> bool {
        match self {
            Self::LightDimmer
            | Self::LightSteady
            | Self::LightOther
            | Self::LiveShow
            | Self::PaintEsc
            | Self::KeyChange
            | Self::MacroBack => true,
            Self::Ask
            | Self::Listen
            | Self::OldLight { .. }
            | Self::LightSame
            | Self::LightBack
            | Self::KeyBack
            | Self::Backup
            | Self::Compare
            | Self::AfterReplug
            | Self::PaintBack
            | Self::MacroPut
            | Self::KeyAnew
            | Self::MacroGone
            | Self::OwnChange
            | Self::ColorsOff
            | Self::LiveAlone
            | Self::LiveUnplug => false,
        }
    }

    /// It needs a light to go back to.
    pub fn needs_light(&self) -> bool {
        match self {
            Self::LightDimmer
            | Self::LightSteady
            | Self::LightBack
            | Self::LightSame
            | Self::LightOther
            | Self::LiveShow
            | Self::LiveAlone
            | Self::LiveUnplug
            | Self::PaintEsc => true,
            Self::Ask
            | Self::Listen
            | Self::OldLight { .. }
            | Self::KeyChange
            | Self::KeyBack
            | Self::Backup
            | Self::Compare
            | Self::AfterReplug
            | Self::PaintBack
            | Self::MacroPut
            | Self::MacroBack
            | Self::KeyAnew
            | Self::MacroGone
            | Self::OwnChange
            | Self::ColorsOff => false,
        }
    }

    /// What takes its time.
    pub fn run(&self) -> Option<Run> {
        match self {
            Self::Listen => Some(Run::Listen),
            Self::LiveShow => Some(Run::Show),
            Self::LiveAlone => Some(Run::Alone),
            Self::LiveUnplug => Some(Run::Unplug),
            Self::Ask
            | Self::OldLight { .. }
            | Self::LightDimmer
            | Self::LightSteady
            | Self::LightBack
            | Self::PaintEsc
            | Self::KeyChange
            | Self::KeyBack
            | Self::Backup
            | Self::LightSame
            | Self::LightOther
            | Self::Compare
            | Self::AfterReplug
            | Self::PaintBack
            | Self::MacroPut
            | Self::MacroBack
            | Self::KeyAnew
            | Self::MacroGone
            | Self::OwnChange
            | Self::ColorsOff => None,
        }
    }

    /// Its name in the log.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Listen => "listen",
            Self::OldLight { .. } => "old-light",
            Self::LightDimmer => "light-dimmer",
            Self::LightSteady => "light-steady",
            Self::LightBack => "light-back",
            Self::LiveShow => "live-show",
            Self::PaintEsc => "paint-esc",
            Self::KeyChange => "key-change",
            Self::KeyBack => "key-back",
            Self::Backup => "backup",
            Self::LightSame => "light-same",
            Self::LightOther => "light-other",
            Self::Compare => "compare",
            Self::AfterReplug => "after-replug",
            Self::PaintBack => "paint-back",
            Self::MacroPut => "macro-put",
            Self::MacroBack => "macro-back",
            Self::KeyAnew => "key-anew",
            Self::MacroGone => "macro-gone",
            Self::OwnChange => "own-change",
            Self::ColorsOff => "colors-off",
            Self::LiveAlone => "live-alone",
            Self::LiveUnplug => "live-unplug",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum GuideState {
    Done,
    /// Something unexpected: `why`. Nothing more is sent (`locked`).
    Stopped,
    /// Out of its order, or something else runs; nothing was sent.
    NotNow,
}

/// What made the guide stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum StopReason {
    NoAnswer,
    /// It answered something that makes no sense, or as another keyboard
    /// (`reports`).
    WrongAnswer,
    Unplugged,
    /// The cable is in, and the keyboard says it is on its receiver or on
    /// Bluetooth: the switch on it.
    WrongSwitch,
    /// It was reset to its factory state meanwhile.
    KeyboardReset,
    WriteFailed,
    /// Another profile was chosen on the keyboard, or another program wrote
    /// to it, in the middle of a step.
    SettingsChanged,
    /// A key's magnetic settings are not what they were before one of
    /// Keymotion's saves.
    MagneticChanged,
    /// They are not what they were in the guide's backup, and no save of
    /// Keymotion's did it.
    MagneticDiffers,
}

impl StopReason {
    /// How long it holds: what should never have changed keeps the keyboard
    /// locked.
    pub fn lock(self) -> GuideLock {
        match self {
            Self::MagneticChanged => GuideLock::ForGood,
            Self::NoAnswer
            | Self::WrongAnswer
            | Self::Unplugged
            | Self::WrongSwitch
            | Self::KeyboardReset
            | Self::WriteFailed
            | Self::SettingsChanged
            | Self::MagneticDiffers => GuideLock::UntilReplug,
        }
    }
}

/// How long the guide's stop holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GuideLock {
    UntilReplug,
    /// Kept on disk, by the family's driver.
    ForGood,
}

/// How bright a light is, next to the one that showed before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum LightChange {
    Dimmer,
    Brighter,
    Same,
}

/// The light a keyboard shows now.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GuideLight {
    pub effect: EffectRequest,
    /// The keyboard said so, or Keymotion set it. Else its owner picked the
    /// effect from the list: level, speed and colour are a guess.
    pub exact: bool,
    /// How its level stands to the light that showed before this one.
    pub change: LightChange,
}

/// What the guide changes and the keyboard can't be asked about before. If it
/// was set on the keyboard or in the maker's program, Keymotion doesn't know
/// it, and it doesn't come back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum Unread {
    /// The light it shows: the one set here last, or picked from the list, is
    /// the one that comes back.
    Light,
    /// The colours stored key by key: [`GuideAction::PaintEsc`] replaces all
    /// of them, and only those painted here are painted again.
    Colors,
    /// What any key was made to do, macros included, and all of it goes with
    /// the first change: the keyboard takes its changed keys only together.
    AllKeys,
    /// What a key was made to do, a macro on it included: Page Down goes back
    /// to what it was set to here, else to its own code. Whatever another
    /// program had put on it is gone.
    Keys,
}

/// What came of an action.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GuideAnswer {
    pub state: GuideState,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub why: Option<StopReason>,
    /// With `stopped`: how long nothing more is sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub locked: Option<GuideLock>,
    /// What the keyboard says its firmware is, where it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub firmware: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub battery: Option<u8>,
    /// With `ask`: it says by itself when its light is changed on the
    /// keyboard, so `listen` can be asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tells_light: Option<bool>,
    /// With `ask`: what won't come back unless it was set here. Empty on a
    /// keyboard that tells everything the guide changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub unread: Option<Vec<Unread>>,
    /// Its light after the action, as far as it is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub light: Option<GuideLight>,
    /// With `backup`: when it was taken (Unix ms).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub backup: Option<u64>,
    /// With `backup`: the keyboard's keys as it describes them itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub drawing: Option<GeometryInfo>,
    /// With `paint-back`: Esc keeps the guide's colour. Other keys were given
    /// colours meanwhile, and those would go with it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub esc_stays: Option<bool>,
    /// With `macro-put`, `macro-back` and `key-anew`: what Page Down does by
    /// Keymotion's own record. Missing: it is itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub page_down: Option<KeyActionInfo>,
    /// With `magnetic-changed`: what the guide changed and doesn't put back, by
    /// the steps that did, as nothing is written there any more.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stays: Option<Vec<UnlockStep>>,
    /// With `settings-changed`: the keyboard's own profile the guide was on
    /// (from 0), if another one is on now.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub profile: Option<u8>,
    /// What came from the keyboard, as it came (hex): with `wrong-answer`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reports: Option<Vec<String>>,
}

impl GuideAnswer {
    const fn of(state: GuideState) -> Self {
        Self {
            state,
            why: None,
            locked: None,
            firmware: None,
            battery: None,
            tells_light: None,
            unread: None,
            light: None,
            backup: None,
            esc_stays: None,
            page_down: None,
            stays: None,
            profile: None,
            drawing: None,
            reports: None,
        }
    }

    pub const fn done() -> Self {
        Self::of(GuideState::Done)
    }

    pub const fn not_now() -> Self {
        Self::of(GuideState::NotNow)
    }

    pub fn with_light(light: Option<GuideLight>) -> Self {
        Self { light, ..Self::done() }
    }

    pub fn stopped(stop: &Stop) -> Self {
        // Without the zeros at its end.
        let hex = |r: &Vec<u8>| -> String {
            let end = r.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
            r[..end].iter().map(|b| format!("{b:02X}")).collect()
        };
        let reports = (stop.why == StopReason::WrongAnswer).then(|| stop.reports.iter().map(hex).collect());
        let stays = (!stop.stays.is_empty()).then(|| stop.stays.clone());
        let (why, locked, profile) = (Some(stop.why), Some(stop.lock), stop.profile);
        Self { why, locked, reports, stays, profile, ..Self::of(GuideState::Stopped) }
    }
}

/// Why and for how long the guide stopped, and what the keyboard had said.
#[derive(Debug, Clone, PartialEq)]
pub struct Stop {
    pub why: StopReason,
    pub lock: GuideLock,
    pub reports: Vec<Vec<u8>>,
    /// [`GuideAnswer::stays`].
    pub stays: Vec<UnlockStep>,
    /// [`GuideAnswer::profile`].
    pub profile: Option<u8>,
}

impl Stop {
    pub const UNPLUGGED: Self = Self {
        why: StopReason::Unplugged,
        lock: GuideLock::UntilReplug,
        reports: Vec::new(),
        stays: Vec::new(),
        profile: None,
    };

    pub fn new(why: StopReason, reports: Vec<Vec<u8>>) -> Self {
        Self { why, lock: why.lock(), reports, stays: Vec::new(), profile: None }
    }

    /// `steps` stopped for `why`, with what it knows of that.
    pub fn of(why: StopReason, steps: &dyn Steps) -> Self {
        let mut stop = Self::new(why, steps.reports());
        if stop.lock == GuideLock::ForGood {
            stop.stays = steps.stays();
        }
        stop.profile = steps.profile_left().filter(|_| why == StopReason::SettingsChanged);
        stop
    }
}

/// The guide's page doesn't offer it there.
fn no_such<T>() -> driver::Result<T> {
    Err(Error::Refused("this keyboard has no such step".into()))
}

/// What a family's driver does for the guide, one method for each thing it
/// asks for; those it doesn't have are refused. Each leaves a note of what
/// it changes before it does. [`Error::NotNow`]: nothing was sent, and the
/// guide hears [`GuideState::NotNow`].
pub trait Steps {
    /// Ask the keyboard what it is; nothing on it changes.
    fn ask(&mut self) -> driver::Result<GuideAnswer>;
    /// The light from before the guide, `None` while nobody knows it.
    fn light(&self) -> Option<GuideLight>;
    /// It says by itself when its light is changed on the keyboard.
    fn tells_its_light(&self) -> bool;
    /// Wait up to `time` for that; the light it then has is the one to go
    /// back to.
    fn listen(&mut self, _time: Duration) -> driver::Result<Option<GuideLight>> {
        no_such()
    }
    /// The lights to pick from, each ready for [`Self::pick`].
    fn lights(&self) -> Vec<EffectRequest>;
    /// Its owner says this is the light it has. Nothing is sent.
    fn pick(&mut self, light: &EffectRequest) -> driver::Result<GuideLight>;
    fn dimmer(&mut self) -> driver::Result<GuideLight>;
    fn steady(&mut self) -> driver::Result<GuideLight> {
        no_such()
    }
    fn back(&mut self) -> driver::Result<GuideLight>;
    /// One live frame: Q, W and E. `false`: somebody chose a light on the
    /// keyboard, and that one stays.
    fn show(&mut self) -> driver::Result<bool>;
    /// The live step is over: the light from before. What was painted over it
    /// waits for [`Self::undo`].
    fn end_show(&mut self) -> driver::Result<()>;
    /// It ran to its end, and the light went back: that can be sent once more
    /// ([`GuideAction::LightBack`]).
    fn shown_to_the_end(&mut self) {}
    /// What its owner saw of `trial` is kept with the keyboard.
    fn light_answer(&mut self, _trial: LightTrial, _seen: bool) -> driver::Result<()> {
        no_such()
    }
    fn paint_esc(&mut self) -> driver::Result<()>;
    /// Page Down acts as Pause; `held` is what the app's own record says of
    /// the base layer and the macros, for the way back.
    fn change_key(&mut self, held: &Held) -> driver::Result<()>;
    fn key_back(&mut self) -> driver::Result<()>;
    /// When the backup was taken (Unix ms), and the drawing.
    fn backup(&mut self) -> driver::Result<(u64, GeometryInfo)> {
        no_such()
    }
    fn same_light(&mut self) -> driver::Result<GuideLight> {
        no_such()
    }
    fn other_light(&mut self) -> driver::Result<GuideLight> {
        no_such()
    }
    fn after_replug(&mut self) -> driver::Result<GuideLight> {
        no_such()
    }
    fn compare(&mut self) -> driver::Result<()> {
        no_such()
    }
    /// `false`: Esc keeps its colour, since other keys were painted meanwhile
    /// and would lose theirs.
    fn paint_back(&mut self) -> driver::Result<bool> {
        no_such()
    }
    /// `held`: as in [`Self::change_key`].
    fn put_macro(&mut self, _held: &Held) -> driver::Result<()> {
        no_such()
    }
    /// `true`: it went off the way a save of keys takes one off. `false`: a
    /// command for it had gone out before, and only that is known to work
    /// which takes more than the app's pages send.
    fn macro_back(&mut self, _held: &Held) -> driver::Result<bool> {
        no_such()
    }
    fn key_anew(&mut self, _held: &Held) -> driver::Result<()> {
        no_such()
    }
    fn macro_gone(&mut self) -> driver::Result<()> {
        no_such()
    }
    /// [`GuideAction::ColorsOff`].
    fn colors_off(&mut self) -> driver::Result<()> {
        no_such()
    }
    /// [`GuideAction::OwnChange`]: as [`Self::backup`].
    fn own_change(&mut self) -> driver::Result<(u64, GeometryInfo)> {
        no_such()
    }
    /// What the guide changed and nobody puts back any more, as the keyboard
    /// is locked for good.
    fn stays(&self) -> Vec<UnlockStep> {
        Vec::new()
    }
    /// The keyboard's own profile the guide was on, if it is on another one.
    fn profile_left(&self) -> Option<u8> {
        None
    }
    /// Put back whatever of this is still changed. Only when a write may go
    /// (device.rs `may_put_back`).
    fn undo(&mut self) -> driver::Result<()>;
    /// What came from the keyboard on this connection, as it came.
    fn reports(&self) -> Vec<Vec<u8>>;
}

/// Something of the guide's that takes its time. The actor does it in
/// pieces and answers at the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    Listen,
    Show,
    /// [`GuideAction::LiveAlone`]
    Alone,
    /// [`GuideAction::LiveUnplug`]
    Unplug,
}

pub type Reply = Sender<Result<GuideAnswer, String>>;

struct Running {
    run: Run,
    until: Instant,
    next: Instant,
    /// Something of it was on the keyboard to be seen.
    seen: bool,
    /// The keys were lit long enough; nothing is sent until its time is over.
    silent: bool,
    reply: Reply,
}

/// [`GuideAction::LiveUnplug`], until its owner said what they see.
#[derive(Debug, Clone)]
pub struct KeptAsked {
    pub key: String,
    pub lit: bool,
    /// The cable came out while the keys were lit.
    pub out: bool,
    pub since: Instant,
}

/// Where the guide is with the keyboard on the cable.
#[derive(Default)]
pub struct Session {
    /// The keyboard (trial.rs `key`) that stopped it, and why: until it is
    /// unplugged.
    stopped: Option<(String, Stop)>,
    /// The keyboard that has answered what it is since it was plugged in:
    /// everything else waits for that.
    asked: Option<String>,
    running: Option<Running>,
    /// Nothing goes to this keyboard until the question is answered.
    pub kept: Option<KeptAsked>,
    /// Until when [`GuideAction::LiveAlone`] waits for its answer; then the
    /// light goes back without one.
    pub unanswered: Option<Instant>,
    /// The looks that were had at a keyboard's light, so that there is
    /// something to answer. Over a pulled cable too.
    looked: Option<(String, Vec<LightTrial>)>,
}

impl Session {
    pub fn start(&mut self, run: Run, reply: Reply) {
        let now = Instant::now();
        let time = match run {
            Run::Listen => LISTEN_FOR,
            Run::Show | Run::Alone => SHOW_FOR,
            Run::Unplug => UNPLUG_FOR,
        };
        self.running = Some(Running { run, until: now + time, next: now, seen: false, silent: false, reply });
    }

    /// From now on nothing is sent for `time`, and then it is over.
    pub fn falls_silent(&mut self, time: Duration) {
        if let Some(r) = self.running.as_mut() {
            r.silent = true;
            r.until = Instant::now() + time;
            r.next = r.until;
        }
    }

    pub fn is_silent(&self) -> bool {
        self.running.as_ref().is_some_and(|r| r.silent)
    }

    /// Its owner had that look at the keyboard `key`.
    pub fn looked_at(&mut self, key: &str, trial: LightTrial) {
        let (of, seen) = self.looked.get_or_insert_with(|| (key.to_string(), Vec::new()));
        if of != key {
            *of = key.to_string();
            seen.clear();
        }
        if !seen.contains(&trial) {
            seen.push(trial);
        }
    }

    pub fn had_a_look(&self, key: &str, trial: LightTrial) -> bool {
        self.looked.as_ref().is_some_and(|(of, seen)| of == key && seen.contains(&trial))
    }

    /// The keyboard `key` is back and its owner is to say which light it has:
    /// until then, or for [`KEPT_WAIT`], nothing goes to it.
    pub fn waits_for_kept(&self, key: &str) -> bool {
        self.kept.as_ref().is_some_and(|k| k.out && k.key == key && k.since.elapsed() < KEPT_WAIT)
    }

    /// When the next piece of what runs is due; `None`: nothing runs.
    pub fn next_due(&self) -> Option<Instant> {
        self.running.as_ref().map(|r| r.next)
    }

    /// What runs, and whether its time is over.
    pub fn piece(&self) -> Option<(Run, bool)> {
        self.running.as_ref().map(|r| (r.run, Instant::now() >= r.until))
    }

    /// The next piece of it comes `after` from now.
    pub fn goes_on(&mut self, after: Duration) {
        if let Some(r) = self.running.as_mut() {
            r.next = Instant::now() + after;
        }
    }

    /// Its time is over now (the tests don't wait for it).
    #[cfg(test)]
    pub fn hurry(&mut self) {
        if let Some(r) = self.running.as_mut() {
            r.until = Instant::now();
            r.next = r.until;
        }
    }

    /// A piece of it was there to be seen.
    pub fn saw(&mut self) {
        if let Some(r) = self.running.as_mut() {
            r.seen = true;
        }
        if let Some(kept) = self.kept.as_mut() {
            kept.lit = true;
        }
    }

    pub fn seen(&self) -> bool {
        self.running.as_ref().is_some_and(|r| r.seen)
    }

    pub fn was_asked(&mut self, key: &str) {
        self.asked = Some(key.to_string());
    }

    pub fn asked(&self, key: &str) -> bool {
        self.asked.as_deref() == Some(key)
    }

    /// Answer what runs, if anything does; it is over.
    pub fn finish(&mut self, answer: Result<GuideAnswer, String>) {
        if let Some(r) = self.running.take() {
            let _ = r.reply.send(answer);
        }
    }

    pub fn stop(&mut self, key: String, stop: Stop) {
        self.stopped = Some((key, stop));
    }

    /// Whether it was this keyboard that stopped it.
    pub fn stopped_by(&self, key: &str) -> Option<&Stop> {
        self.stopped.as_ref().filter(|(k, _)| k == key).map(|(_, s)| s)
    }

    /// Its owner cleared up why the guide had stopped on `key`: it goes on, and
    /// the keyboard has said what it is.
    pub fn cleared_up(&mut self, key: &str) {
        self.stopped = None;
        self.was_asked(key);
    }

    /// The cable is out: a keyboard plugged in from now on is asked anew.
    pub fn unplugged(&mut self) {
        if self.stopped.as_ref().is_some_and(|(_, s)| s.lock == GuideLock::UntilReplug) {
            self.stopped = None;
        }
        self.asked = None;
        self.kept = self.kept.take().filter(|k| k.lit);
        if let Some(kept) = self.kept.as_mut().filter(|k| !k.out) {
            kept.out = true;
            kept.since = Instant::now();
            let key = kept.key.clone();
            self.looked_at(&key, LightTrial::Kept);
        }
        self.finish(Ok(GuideAnswer::stopped(&Stop::UNPLUGGED)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_writes_needs_its_step_and_a_way_back() {
        let light = EffectRequest {
            mode: 204,
            color: "#0000ff".into(),
            rainbow: false,
            brightness: 3,
            speed: 3,
            direction: 0,
            swatch: None,
        };
        use GuideAction::*;
        for a in [Ask, Listen, OldLight { light }, Backup, Compare, AfterReplug] {
            assert_eq!((a.step(), a.needs_light()), (None, false), "{a:?}");
        }
        for a in [LightDimmer, LightSteady, LightBack, LightSame, LightOther] {
            assert_eq!((a.step(), a.needs_light()), (Some(UnlockStep::Effect), true), "{a:?}");
        }
        assert_eq!((LiveShow.step(), LiveShow.needs_light()), (Some(UnlockStep::Live), true));
        assert_eq!((PaintEsc.step(), PaintEsc.needs_light()), (Some(UnlockStep::PerKey), true));
        // A key's way back is its own code.
        for a in [KeyChange, KeyBack] {
            assert_eq!((a.step(), a.needs_light()), (Some(UnlockStep::Keymap), false), "{a:?}");
        }
        for a in [MacroPut, MacroBack, KeyAnew] {
            assert_eq!((a.step(), a.needs_light()), (Some(UnlockStep::Macros), false), "{a:?}");
        }
        // A macro has worked once it is off its key again.
        assert!(!MacroPut.shows() && MacroBack.shows() && !KeyAnew.shows());
        assert_eq!((PaintBack.step(), PaintBack.needs_light()), (Some(UnlockStep::PerKey), false));
    }

    #[test]
    fn the_page_reads_an_answer_by_its_state() {
        let json = |a: &GuideAnswer| serde_json::to_value(a).unwrap();
        assert_eq!(json(&GuideAnswer::done()), serde_json::json!({ "state": "done" }));
        assert_eq!(json(&GuideAnswer::not_now()), serde_json::json!({ "state": "not-now" }));
        let stop = |why| Stop::new(why, vec![vec![0xAA, 0x55, 0, 1, 0, 0]]);
        assert_eq!(
            json(&GuideAnswer::stopped(&stop(StopReason::NoAnswer))),
            serde_json::json!({ "state": "stopped", "why": "no-answer", "locked": "untilReplug" })
        );
        assert_eq!(
            json(&GuideAnswer::stopped(&stop(StopReason::WrongAnswer)))["reports"],
            serde_json::json!(["AA550001"])
        );
        assert_eq!(
            json(&GuideAnswer::stopped(&stop(StopReason::MagneticChanged))),
            serde_json::json!({ "state": "stopped", "why": "magnetic-changed", "locked": "forGood" })
        );
        let action: GuideAction = serde_json::from_value(serde_json::json!({ "do": "light-dimmer" })).unwrap();
        assert_eq!(action, GuideAction::LightDimmer);
    }

    #[test]
    fn a_stop_holds_until_the_cable_is_out() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Session::default();
        s.start(Run::Listen, tx);
        s.unplugged();
        let answer = rx.try_recv().unwrap().unwrap();
        assert_eq!((answer.state, answer.why), (GuideState::Stopped, Some(StopReason::Unplugged)));
        assert!(s.next_due().is_none() && s.stopped.is_none());
        s.was_asked("a@1");
        assert!(s.asked("a@1") && !s.asked("b@1"));
        let stop = |lock| Stop { lock, ..Stop::new(StopReason::NoAnswer, Vec::new()) };
        s.stop("a@1".into(), stop(GuideLock::UntilReplug));
        assert!(s.stopped_by("a@1").is_some() && s.stopped_by("b@1").is_none());
        s.unplugged();
        assert!(s.stopped.is_none() && !s.asked("a@1"));
        s.stop("a@1".into(), stop(GuideLock::ForGood));
        s.unplugged();
        assert!(s.stopped_by("a@1").is_some());
    }
}
