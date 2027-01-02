//! The keyboard's command family, behind one type.
//!
//! The device actor (device.rs) talks to a keyboard only through [`Driver`]
//! and asks [`family`] and kb-devices' table ([`Protocol::facts`]) what the
//! app knows about a family without talking to the keyboard (its limits,
//! whether it reports its battery on the cable). The families it drives:
//!
//! * SONiX's "04 xx" ([`Protocol::SonixFf13`], `kb_core::sonix`): every
//!   operation is its driver's own, and the hooks around them
//!   ([`Driver::live_starting`], [`Driver::live_stopped`],
//!   [`Driver::device_info`]) do nothing, so its keyboards get exactly the
//!   packets they got before families existed.
//! * AJAZZ's "AA" ([`Protocol::AjazzAa`], AK980 PRO firmware 769,
//!   `kb_core::aa`): its arm is [`crate::aa::AaDriver`], which reads the
//!   keyboard when the channel opens, keeps it read-only when it does not
//!   look as expected, switches it to per-key mode for live lights and back,
//!   and keeps its backups.
//! * SparkLink ([`Protocol::SparkLink`], `kb_core::spark`): its arm is
//!   [`crate::spark::SparkDriver`], which reads the keyboard when the channel
//!   opens, backs it up, saves one profile at a time and can put a backup
//!   back. Nothing of it reaches a keyboard before its owner has the guide do
//!   it.
//! * Shinetek's two ([`Protocol::ShinetekFf02`], [`Protocol::ShinetekFf01`],
//!   `kb_core::shinetek`): their arm is [`crate::shinetek::StDriver`], which
//!   remembers what the keyboard doesn't tell, the light to go back to
//!   first. Nothing of it reaches a keyboard before its owner has the guide
//!   do it.
//!
//! [`Ports`] is where channels come from: the HID subsystem, or in debug
//! builds a simulated "AA" keyboard (`KEYMOTION_SIM`, sim.rs), in which
//! case no HID device is enumerated or opened at all.

use crate::aa::{AaContents, AaDriver, AaPort, AaTarget, ReadOnly};
use crate::alert_lights::Cost;
use crate::device::{Expected, MirrorExpect};
use crate::dto::{AaStatus, ColorRow, DeviceReport, EffectRequest, OwnEffect};
use crate::guide::{Steps, StopReason};
use crate::keyboard_backups::Target;
use crate::shinetek::StDriver;
use crate::spark::SparkDriver;
use kb_core::aa::{AaEffect, AaError, EffectColor, RestoreReport, UsbIdentity};
use kb_core::color::LedCalibration;
use kb_core::keymap::LayerMap;
use kb_core::readback;
use kb_core::receiver::ReceiverPort;
use kb_core::shinetek::StError;
use kb_core::sonix::{DisplayPort, FeaturePort, SonixFf13};
use kb_core::spark::{Spark, SparkError};
use kb_devices::{InterfaceRole, Model, Protocol};
use kb_features::UnlockStep;
use kb_protocol::sonix::keymap::Layer;
use kb_protocol::sonix::macros::MacroStep;
use kb_protocol::sonix::screen::ScreenAnimation;
use kb_protocol::sonix::{scale_to_level, ClockTime, EffectSettings, Rgb, MAX_LEVEL};
use kb_transport::hid::{Hid, HidChannel, HidInterface};
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

/// Why a channel was not opened: its report layout is not the family's.
/// lib/errors.ts maps it to "this firmware is not supported".
pub const UNEXPECTED_LAYOUT: &str = "unsupported keyboard firmware: unexpected report layout";

/// A keyboard without backups, or a backup of another family's.
const OTHER_BACKUP: &str = "this keyboard has no backup to restore";

/// The keyboard's family is known, and nothing drives it yet.
const NO_DRIVER: &str = "unsupported keyboard: its command family has no driver";

/// An answer about a light that no longer waits for one.
pub const NO_LIGHT_TO_ANSWER: &str = "the light just saved no longer waits for an answer";

/// An unsupported keyboard that is not one of a family that can be asked
/// what it is ([`Ports::ask_kind`]).
const NOTHING_TO_ASK: &str = "this keyboard has nothing to tell about itself";

/// What a family's driver reports when an operation fails. Its text is the
/// family driver's own, unchanged: lib/errors.ts maps the "04 xx" texts
/// ("keyboard refused 0x13 …", "no valid echo …") and the "AA" ones to
/// messages.
#[derive(Debug)]
pub enum Error {
    Ff13(kb_core::sonix::DriverError),
    /// The "AA" driver's error.
    Aa(AaError),
    /// The "AA" screen channel failed. It is dropped with the upload; the
    /// command channel, and the quiet time after a cut upload it keeps,
    /// stay.
    AaScreen(AaError),
    /// Shinetek's.
    St(StError),
    /// Nothing was sent, and that is how it should be for now: live frames
    /// a keyboard doesn't have or that rest.
    Waits(&'static str),
    /// A step of the guide's that can't go now (guide.rs). Nothing was sent.
    NotNow,
    Spark(SparkError),
    /// Refused by the app before anything went to the keyboard (a
    /// read-only "AA" keyboard, a backup that could not be saved).
    Refused(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ff13(e) => e.fmt(f),
            Self::Aa(e) | Self::AaScreen(e) => e.fmt(f),
            Self::St(e) => e.fmt(f),
            Self::Waits(why) => f.write_str(why),
            Self::NotNow => f.write_str("the guide can't do this now"),
            Self::Spark(e) => e.fmt(f),
            Self::Refused(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {}

impl From<kb_core::sonix::DriverError> for Error {
    fn from(e: kb_core::sonix::DriverError) -> Self {
        Self::Ff13(e)
    }
}

impl From<StError> for Error {
    fn from(e: StError) -> Self {
        Self::St(e)
    }
}

impl Error {
    /// The command channel itself failed (unplugged, a write that timed
    /// out): the handle is dropped and the next operation opens it again
    /// ("AA": [`AaError::needs_reopen`], and reads everything again).
    pub fn is_transport(&self) -> bool {
        match self {
            Self::Ff13(e) => matches!(e, kb_core::sonix::DriverError::Transport(_)),
            Self::Aa(e) => e.needs_reopen(),
            Self::Spark(e) => e.needs_reopen(),
            Self::St(e) => e.needs_reopen(),
            Self::AaScreen(_) | Self::Waits(_) | Self::NotNow | Self::Refused(_) => false,
        }
    }

    /// The byte sum an "04 xx" keyboard answered a save with, when it isn't
    /// that of what was sent. 0: it echoed everything and took nothing, as for
    /// some seconds after a live frame (`kb_devices::Facts::rest_after_live`).
    pub fn wrong_sum(&self) -> Option<u16> {
        match self {
            Self::Ff13(kb_core::sonix::DriverError::Checksum { got, .. }) => Some(*got),
            _ => None,
        }
    }

    /// Why the test guide stops at it (guide.rs); `None` when nothing went
    /// wrong with the keyboard, the app itself refused.
    pub fn stops(&self) -> Option<StopReason> {
        match self {
            Self::St(e) => match e {
                StError::NoAnswer => Some(StopReason::NoAnswer),
                StError::OtherKeyboard { .. } | StError::Nameless => Some(StopReason::WrongAnswer),
                StError::NotOnCable(_) => Some(StopReason::WrongSwitch),
                StError::Reset => Some(StopReason::KeyboardReset),
                StError::Transport(_) | StError::ShortWrite { .. } | StError::Broken => Some(StopReason::WriteFailed),
                StError::Blocked(_)
                | StError::Invalid(_)
                | StError::Channel(_)
                | StError::LiveEnded
                | StError::Chosen
                | StError::Unclear
                | StError::NoJournal(_) => None,
            },
            Self::Spark(e) => crate::spark::stops(e),
            Self::Ff13(_) | Self::Aa(_) | Self::AaScreen(_) | Self::Waits(_) | Self::NotNow | Self::Refused(_) => None,
        }
    }

    /// The keyboard takes nothing on its command channel
    /// ([`kb_transport::TransportError::WriteStalled`]). Not a screen
    /// channel that stalls by itself: the keyboard still answers then. "04
    /// xx" commands are feature reports, so a stalled write there is the
    /// screen's.
    pub fn is_stalled(&self) -> bool {
        !matches!(self, Self::Ff13(_) | Self::AaScreen(_)) && kb_transport::stalled(&self.to_string())
    }

    /// A refusal that happens now and then and needs no warning: the "04 xx"
    /// keyboard refuses about one real-time frame in 100 (`FF` to `04 20`),
    /// and the next one goes 50 ms later; an "AA" keyboard takes no command
    /// for a few seconds after a cut screen upload, and the frames, mirror
    /// reads and device reads of that time are skipped.
    pub fn is_noise(&self) -> bool {
        match self {
            Self::Ff13(e) => matches!(e, kb_core::sonix::DriverError::Refused { op: 0x20, .. }),
            Self::Aa(e) => matches!(e, AaError::UploadInterrupted { .. }),
            // Somebody picked a light on the keyboard: theirs stays.
            Self::St(e) => matches!(e, StError::LiveEnded | StError::Chosen | StError::Unclear),
            Self::Waits(_) | Self::NotNow => true,
            Self::AaScreen(_) | Self::Spark(_) | Self::Refused(_) => false,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A screen upload that finished (for the log).
#[derive(Debug, Clone)]
pub struct ScreenUploaded {
    /// Pages (or parts) sent.
    pub pages: usize,
    /// The first bytes of the keyboard's answer to the end of the upload
    /// ("04 xx"; the "AA" family has none).
    pub commit_echo: Vec<u8>,
}

/// An "04 xx" command collection: the HID channel, or the simulator's in
/// debug builds.
pub struct Ff13Port(Box<dyn FeaturePort + Send>);

impl Ff13Port {
    pub fn new(port: impl FeaturePort + Send + 'static) -> Self {
        Self(Box::new(port))
    }
}

impl FeaturePort for Ff13Port {
    fn set_feature(&mut self, report: &[u8; kb_protocol::sonix::REPORT_LEN]) -> kb_core::sonix::Result<()> {
        self.0.set_feature(report)
    }
    fn get_feature(&mut self) -> kb_core::sonix::Result<Vec<u8>> {
        self.0.get_feature()
    }
}

/// An open command channel of one keyboard, in its family. `C` is the
/// "04 xx" channel (a fake in tests).
pub enum Driver<C: FeaturePort = Ff13Port> {
    /// SONiX "04 xx": 64-byte feature reports on FF13.
    Ff13(SonixFf13<C>),
    /// AJAZZ "AA": 64-byte output and input reports on FF68.
    Aa(Box<AaDriver>),
    /// Shinetek: 64-byte output and input reports on FF02, or its older
    /// board's on FF01.
    St(Box<StDriver>),
    /// SparkLink: 64-byte output and input reports on FFB0.
    Spark(Box<SparkDriver>),
}

/// An open screen channel, in its family.
pub enum Display<D: DisplayPort = HidChannel> {
    /// "04 xx": 4 KiB pages on FF68.
    Ff13(D),
    /// "AA": 4104-byte packets on FF67.
    Aa(AaPort),
}

/// What the app's record says a keyboard holds. Shinetek's can't be read, and
/// a macro of theirs is on its keys.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Held {
    /// One layer.
    pub keys: LayerMap,
    /// Macro `i` in slot `i`; empty: unused.
    pub macros: Vec<Vec<MacroStep>>,
}

/// [`Driver::page_down_goes_by`] where macros have a place of their own, and a
/// key plays one of them.
pub fn page_down_goes_by(plays: bool) -> Vec<UnlockStep> {
    if plays {
        vec![UnlockStep::Macros, UnlockStep::Keymap]
    } else {
        vec![UnlockStep::Keymap]
    }
}

impl<C: FeaturePort> Driver<C> {
    /// The command family this driver speaks.
    pub fn protocol(&self) -> Protocol {
        match self {
            Self::Ff13(_) => Protocol::SonixFf13,
            Self::Aa(_) => Protocol::AjazzAa,
            Self::St(d) => d.protocol(),
            Self::Spark(_) => Protocol::SparkLink,
        }
    }

    /// How a keyboard that is read when it is opened stands; `None` for a
    /// family that tells nothing.
    pub fn status(&self) -> Option<AaStatus> {
        match self {
            Self::Ff13(_) | Self::St(_) => None,
            Self::Aa(d) => Some(d.status()),
            Self::Spark(d) => Some(d.status()),
        }
    }

    /// The diagnostics report's section about such a keyboard.
    pub fn diagnostics(&self) -> Vec<String> {
        match self {
            Self::Ff13(_) | Self::St(_) => Vec::new(),
            Self::Aa(d) => d.diagnostics(),
            Self::Spark(d) => d.diagnostics(),
        }
    }

    /// What the keyboard told of its own looks, if it can make sense of it;
    /// `None` for a family whose drawing is in the model file.
    pub fn told(&self) -> Option<Option<kb_devices::drawn::Told>> {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::St(_) => None,
            Self::Spark(d) => Some(d.told()),
        }
    }

    /// The USB ids it was opened with, where backups go by them.
    pub fn usb(&self) -> Option<UsbIdentity> {
        match self {
            Self::Ff13(_) | Self::St(_) => None,
            Self::Aa(d) => Some(d.usb()),
            Self::Spark(d) => Some(d.usb()),
        }
    }

    /// The "AA" arm, for what only that family has.
    pub fn aa(&self) -> Option<&AaDriver> {
        match self {
            Self::Aa(d) => Some(d),
            Self::Ff13(_) | Self::Spark(_) | Self::St(_) => None,
        }
    }

    pub fn aa_mut(&mut self) -> Option<&mut AaDriver> {
        match self {
            Self::Aa(d) => Some(d),
            Self::Ff13(_) | Self::Spark(_) | Self::St(_) => None,
        }
    }

    /// What the test guide itself has this keyboard do (guide.rs); `None`
    /// where it watches what is saved on the pages.
    pub fn guide(&mut self) -> Option<&mut dyn Steps> {
        match self {
            Self::St(d) => Some(&mut **d),
            Self::Spark(d) => Some(&mut **d),
            Self::Ff13(_) | Self::Aa(_) => None,
        }
    }

    /// Whether the keyboard was reset to its factory state since this was
    /// last asked, where the driver alone hears of it ("AA" keeps what it
    /// reads, and reads again).
    pub fn take_reset(&mut self) -> bool {
        match self {
            Self::St(d) => d.take_reset(),
            Self::Ff13(_) | Self::Aa(_) | Self::Spark(_) => false,
        }
    }

    /// After how many tries in a row that sent something, and after which it
    /// was still to be put back, the actor has it [give up](Self::give_up).
    /// `None`: it puts nothing back by itself, or sees to that itself.
    pub fn gives_up_after(&self) -> Option<u8> {
        match self {
            Self::Spark(_) => Some(3),
            Self::Ff13(_) | Self::Aa(_) | Self::St(_) => None,
        }
    }

    /// What was to be put back got stuck twice: nothing goes to the keyboard
    /// until its cable was out.
    pub fn gave_up(&self) -> bool {
        match self {
            Self::St(d) => d.gave_up(),
            Self::Ff13(_) | Self::Aa(_) | Self::Spark(_) => false,
        }
    }

    /// An earlier connection [gave up](Self::gave_up) or this one is to
    /// ([`Self::gives_up_after`]), and the cable was not out since.
    pub fn give_up(&mut self) {
        match self {
            Self::St(d) => d.give_up(),
            Self::Spark(d) => d.give_up(),
            Self::Ff13(_) | Self::Aa(_) => {}
        }
    }

    /// The firmware version the keyboard tells when it is opened, where the
    /// one its USB descriptor gives may stay the same after an update.
    pub fn told_firmware(&self) -> Option<String> {
        match self {
            Self::Spark(d) => Some(d.firmware()),
            Self::Ff13(_) | Self::Aa(_) | Self::St(_) => None,
        }
    }

    /// Store a firmware effect. **Writes the keyboard's memory.**
    /// `swatch`: [`EffectRequest::swatch`].
    pub fn apply_effect(&mut self, settings: &EffectSettings, swatch: Option<u8>) -> Result<()> {
        match self {
            Self::Ff13(d) => Ok(d.apply_effect(settings)?),
            Self::Aa(d) => d.apply_effect(settings),
            Self::St(d) => d.apply_effect(settings),
            Self::Spark(d) => d.apply_effect(settings, swatch),
        }
    }

    /// Store per-key colours (LED colours, calibrated) and switch to the
    /// per-key mode. Keys missing from `colors` turn off. **Writes memory.**
    pub fn apply_per_key(&mut self, colors: Vec<(u8, Rgb)>, brightness: u8) -> Result<()> {
        match self {
            Self::Ff13(d) => Ok(d.apply_per_key(colors, brightness)?),
            Self::Aa(d) => d.apply_per_key(colors, brightness),
            Self::St(d) => d.apply_per_key(colors, brightness),
            Self::Spark(d) => d.apply_per_key(colors, brightness),
        }
    }

    /// Whether the last save of a light waits for its owner's word
    /// ([`AaDriver::odd_light`]).
    pub fn odd_light(&self) -> bool {
        matches!(self, Self::Aa(d) if d.odd_light())
    }

    /// Whether the last save of a light counts by its owner's word alone
    /// ([`AaDriver::by_owners_word`]).
    pub fn by_owners_word(&self) -> bool {
        matches!(self, Self::Aa(d) if d.by_owners_word())
    }

    /// The owner looked at that light ([`AaDriver::light_answer`]). Nothing
    /// is sent.
    pub fn light_answer(&mut self, right: bool, per_key: bool) -> Result<()> {
        match self {
            Self::Aa(d) => d.light_answer(right, per_key),
            _ => Err(Error::Refused(NO_LIGHT_TO_ANSWER.into())),
        }
    }

    /// Take the keys' own colours off, whoever gave them. They can't be
    /// brought back: only for an owner who said so. **Writes memory.**
    pub fn remove_key_colors(&mut self) -> Result<()> {
        match self {
            Self::Spark(d) => d.remove_key_colors(),
            Self::Ff13(_) | Self::Aa(_) | Self::St(_) => {
                Err(Error::Refused("the next effect takes the key colors away on this keyboard".into()))
            }
        }
    }

    /// Make one keymap layer what `map` says, keys by the app's key ids
    /// (the "04 xx" LED numbers); keys not in `map` go back to the default.
    /// "04 xx" writes the whole layer; "AA" changes only the keys that
    /// differ from a fresh read; Shinetek's only those that differ from
    /// `held`, what the app's record says the layer holds, and `held` then
    /// says what went out, also after an error. **Writes memory.**
    pub fn apply_keymap(&mut self, layer: Layer, map: &LayerMap, held: &mut Held) -> Result<()> {
        match self {
            Self::Ff13(d) => Ok(d.apply_keymap(layer, map.iter().map(|(&l, &a)| (l, a)))?),
            Self::Aa(d) => d.apply_keymap(layer, map),
            Self::St(d) => d.apply_keymap(layer, map, held),
            Self::Spark(d) => d.apply_keymap_from(layer, map, None).map(drop),
        }
    }

    /// Store every macro (slot `i` is macro `i`; empty: unused). Replaces
    /// all macros. Shinetek's has them on its keys: those of `held` that play
    /// one that changed are written. **Writes memory.**
    pub fn write_macros(&mut self, slots: &[Vec<MacroStep>], held: &Held) -> Result<()> {
        match self {
            Self::Ff13(d) => Ok(d.write_macros(slots)?),
            Self::Aa(d) => d.write_macros(slots),
            Self::St(d) => d.write_macros(slots, held),
            Self::Spark(d) => d.write_macros_from(slots, None),
        }
    }

    /// What a keyboard that is read back (`Facts::keys_read_back`) holds in
    /// its keys and macros, with its record id; `None` before a read that
    /// makes sense.
    pub fn contents(&self) -> Option<(String, AaContents)> {
        match self {
            Self::Ff13(_) | Self::St(_) => None,
            Self::Aa(d) => Some((d.record_id().to_string(), d.contents()?)),
            Self::Spark(d) => Some((d.record_id().to_string(), d.contents()?)),
        }
    }

    /// Read them from it again.
    pub fn reread_contents(&mut self) -> Result<()> {
        match self {
            Self::Ff13(_) | Self::St(_) => Ok(()),
            Self::Aa(d) => d.reread_contents(),
            Self::Spark(d) => d.reread_contents(),
        }
    }

    /// [`Self::apply_keymap`] for a layer the user changed: refused when the
    /// keyboard no longer holds what `base` names ([`AaContents::keys_source`]).
    /// `held`: see there. How many keys keep what they do although `map` asks for a change.
    pub fn apply_keymap_from(
        &mut self,
        layer: Layer,
        map: &LayerMap,
        base: Option<&str>,
        held: &mut Held,
    ) -> Result<usize> {
        match self {
            Self::Aa(d) => d.apply_keymap_from(layer, map, base),
            Self::Spark(d) => d.apply_keymap_from(layer, map, base),
            Self::Ff13(_) | Self::St(_) => self.apply_keymap(layer, map, held).map(|()| 0),
        }
    }

    /// [`Self::write_macros`], the same way ([`AaContents::macros_source`]).
    pub fn write_macros_from(&mut self, slots: &[Vec<MacroStep>], base: Option<&str>, held: &Held) -> Result<()> {
        match self {
            Self::Aa(d) => d.write_macros_from(slots, base),
            Self::Spark(d) => d.write_macros_from(slots, base),
            Self::Ff13(_) | Self::St(_) => self.write_macros(slots, held),
        }
    }

    /// The effects of a keyboard whose own they are (`Facts::own_effects`),
    /// where it has to say them itself. Else [`family::own_lights`] has them.
    pub fn own_effects(&self) -> Option<Vec<OwnEffect>> {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::St(_) => None,
            Self::Spark(d) => d.own_effects(),
        }
    }

    /// The colours they are chosen from, where they take no others.
    pub fn own_colors(&self) -> Option<ColorRow> {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::St(_) => None,
            Self::Spark(d) => d.own_colors(),
        }
    }

    /// The effect such a keyboard shows now, as far as it says so, in screen
    /// colours.
    pub fn own_effect_now(&self) -> Option<EffectRequest> {
        match self {
            Self::Ff13(_) | Self::Aa(_) => None,
            Self::St(d) => d.effect_now().map(Into::into),
            Self::Spark(d) => d.effect_now().map(|s| EffectRequest { swatch: d.swatch_now(), ..s.into() }),
        }
    }

    /// Store the keyboard settings page (sleep, key response, key locks):
    /// "04 xx" only, where it was measured (`04 17`); the keyboard echoes
    /// the page's byte sum, which is checked. `going` is called right before
    /// the page goes. An "AA" keyboard's are
    /// [`crate::aa::AaDriver::write_settings`]. **Writes memory.**
    pub fn write_settings(
        &mut self,
        settings: &kb_protocol::sonix::settings::KeyboardSettings,
        going: impl FnOnce(),
    ) -> Result<()> {
        match self {
            Self::Ff13(d) => Ok(d.write_settings(settings, going)?),
            Self::Aa(_) | Self::Spark(_) | Self::St(_) => {
                Err(Error::Refused("this keyboard has no known settings page".into()))
            }
        }
    }

    /// Set the keyboard clock.
    pub fn set_clock(&mut self, time: &ClockTime) -> Result<()> {
        match self {
            Self::Ff13(d) => Ok(d.set_clock(time)?),
            Self::Aa(d) => d.set_clock(time),
            Self::Spark(_) | Self::St(_) => Err(Error::Refused("this keyboard has no clock to set".into())),
        }
    }

    /// Before the first frame of a live stream on this handle (the actor
    /// calls it once, right before that frame; again only after
    /// [`Self::live_stopped`]). "04 xx" and "AA" show real-time frames over
    /// any effect: nothing is switched. Shinetek's has a mode for them,
    /// which the first frame opens.
    pub fn live_starting(&mut self) -> Result<()> {
        match self {
            Self::Ff13(_) => Ok(()),
            Self::Aa(d) => {
                d.live_starting();
                Ok(())
            }
            Self::Spark(_) => Err(Error::Waits(crate::spark::NO_LIVE)),
            Self::St(d) => {
                d.live_starting();
                Ok(())
            }
        }
    }

    /// Why nothing may be written to the keyboard now, if so. Each family
    /// answers for itself: only "AA" has such a state.
    pub fn read_only(&self) -> Option<ReadOnly> {
        match self {
            Self::Ff13(_) | Self::St(_) => None,
            Self::Aa(d) => d.read_only(),
            Self::Spark(d) => d.read_only(),
        }
    }

    /// Packets that change what the keyboard holds, sent so far: a save that
    /// failed without one left it as it was.
    pub fn pages_sent(&self) -> u64 {
        match self {
            Self::Ff13(d) => d.pages_sent(),
            Self::Aa(d) => d.pages_sent(),
            Self::St(d) => d.pages_sent(),
            Self::Spark(d) => d.packets_sent(),
        }
    }

    /// One live frame (LED colours, calibrated and dimmed): RAM only, gone
    /// once the stream stops. "AA": held back while the keyboard ignores
    /// writes (just switched on or reset; the UI says so).
    pub fn live_frame(&mut self, frame: Vec<(u8, Rgb)>) -> Result<bool> {
        match self {
            Self::Ff13(d) => {
                d.realtime_frame(frame)?;
                Ok(true)
            }
            Self::Aa(d) => d.live_frame(frame),
            Self::Spark(_) => Err(Error::Waits(crate::spark::NO_LIVE)),
            Self::St(d) => d.live_frame(frame).map(|()| true),
        }
    }

    /// The live stream that [`Self::live_starting`] began has ended: no
    /// frame is due any more (the preview and every light layer are gone,
    /// or a game asked for quiet). Called once per stream, on the same
    /// handle; not called when the handle was dropped meanwhile (the cable
    /// went, a transport error). "04 xx" and "AA" go back to their saved
    /// effect by themselves ("AA": about 5 s after the last frame);
    /// Shinetek's gets its light from before, **a write**.
    pub fn live_stopped(&mut self) -> Result<()> {
        match self {
            Self::Ff13(_) | Self::Spark(_) => Ok(()),
            Self::Aa(d) => {
                d.live_stopped();
                Ok(())
            }
            Self::St(d) => d.close_live(),
        }
    }

    /// [`Self::live_stopped`], after a stream that was there only for lights
    /// that come by themselves (alert_lights.rs).
    pub fn alerts_stopped(&mut self) -> Result<()> {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::Spark(_) => self.live_stopped(),
            Self::St(d) => d.close_alerts(),
        }
    }

    /// The light packets such a light costs; `None` where it costs none, or
    /// where there is no live light.
    pub fn alert_cost(&self) -> Option<Cost> {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::Spark(_) => None,
            Self::St(d) => d.alert_cost(),
        }
    }

    /// Its keys are painted, and each stream ends with a save of all their
    /// colours.
    pub fn is_painted(&self) -> bool {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::Spark(_) => false,
            Self::St(d) => d.is_painted(),
        }
    }

    /// The next frame can open a stream; `anew`: it is a new one's first.
    pub fn may_open_live(&self, anew: bool) -> bool {
        match self {
            Self::Ff13(_) | Self::Aa(_) => true,
            Self::Spark(_) => false,
            Self::St(d) => d.may_open_live(anew),
        }
    }

    /// It says by itself when another light is chosen on it, where nothing
    /// else tells.
    pub fn tells_its_light(&self) -> bool {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::Spark(_) => false,
            Self::St(d) => d.tells_its_light(),
        }
    }

    /// The keyboard's own light as one frame, as near as can be.
    pub fn own_light_frame(&self) -> Vec<(u8, Rgb)> {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::Spark(_) => Vec::new(),
            Self::St(d) => d.own_light_frame(),
        }
    }

    /// What has to be put back on the keyboard, by the steps of the guide
    /// that changed it: Shinetek's can't be asked, so the driver knows.
    /// SparkLink's: what a save left half done.
    pub fn left(&self) -> Vec<UnlockStep> {
        match self {
            Self::Ff13(_) | Self::Aa(_) => Vec::new(),
            Self::Spark(d) => d.left(),
            Self::St(d) => d.left(),
        }
    }

    /// [`Self::left`] as the pages name it: by what was changed.
    pub fn changed(&self) -> Vec<UnlockStep> {
        match self {
            Self::Ff13(_) | Self::Aa(_) => self.left(),
            Self::Spark(d) => d.changed(),
            Self::St(d) => d.changed(),
        }
    }

    /// Painted keys come back with a light that is put back.
    pub fn paints_again(&self) -> bool {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::Spark(_) => false,
            Self::St(d) => d.paints_again(),
        }
    }

    /// The ways of writing that give Page Down back after the guide's key
    /// step, or its macro step (`plays`).
    pub fn page_down_goes_by(&self, plays: bool, held: &Held) -> Vec<UnlockStep> {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::Spark(_) => page_down_goes_by(plays),
            Self::St(d) => vec![d.page_down_goes_by(held)],
        }
    }

    /// The guide's macro may still be on Page Down
    /// ([`GuideAction::MacroGone`](crate::guide::GuideAction::MacroGone)).
    pub fn macro_unseen(&self) -> bool {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::Spark(_) => false,
            Self::St(d) => d.macro_unseen(),
        }
    }

    /// It says by itself when its light is changed on it, and wants to be
    /// heard ([`Self::hear`]) now and then.
    pub fn speaks(&self) -> bool {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::Spark(_) => false,
            Self::St(d) => d.speaks(),
        }
    }

    /// What is [`Self::left`] waits for another profile of the keyboard's own,
    /// and for which (from 0), or for its other system (`Some(None)`).
    pub fn waits_elsewhere(&self) -> Option<Option<u8>> {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::St(_) => None,
            Self::Spark(d) => d.waits_elsewhere(),
        }
    }

    /// The guide took a backup of what the keyboard holds.
    pub fn backed_up(&self) -> bool {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::St(_) => false,
            Self::Spark(d) => d.backed_up(),
        }
    }

    /// Hear what its owner chose on the keyboard since the last time. Nothing
    /// is sent.
    pub fn hear(&mut self) -> Result<()> {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::Spark(_) => Ok(()),
            Self::St(d) => d.hear(),
        }
    }

    /// A live stream is open on the keyboard now, where that is a mode of its
    /// own: the next frame opens none.
    pub fn live_open(&self) -> bool {
        match self {
            Self::Ff13(_) | Self::Aa(_) | Self::Spark(_) => false,
            Self::St(d) => d.live_open(),
        }
    }

    /// When the driver has something to do on its own ("AA": read the
    /// keyboard again; Shinetek's: put back what was left behind); "04 xx":
    /// never.
    pub fn next_due(&self) -> Option<Instant> {
        match self {
            Self::Ff13(_) => None,
            Self::Aa(d) => d.next_due(),
            Self::St(d) => d.next_due(),
            Self::Spark(d) => d.next_due(),
        }
    }

    /// Do what [`Self::next_due`] said; `app_effect` (the app's lighting
    /// record) fills in a backup a read takes.
    pub fn run_due(&mut self, app_effect: &dyn Fn() -> Option<kb_core::aa::AaEffect>) -> Result<()> {
        match self {
            Self::Ff13(_) => Ok(()),
            Self::Aa(d) => d.run_due(app_effect),
            Self::St(d) => d.run_due(),
            Self::Spark(d) => d.run_due(),
        }
    }

    /// The colours the keys show now, as LED values (calibrated; the
    /// caller turns them back into UI colours). "04 xx": `expect` is what
    /// the app last saved, `indicators` the firmware's status lights (LED,
    /// colour when lit): the read-back (`04 F5`) reports red ambiguously
    /// and they resolve it ([`ff13_mirror`]). "AA" reports the colours
    /// themselves (`33`): nothing to resolve.
    pub fn mirror_colors(
        &mut self,
        expect: &MirrorExpect,
        calibration: LedCalibration,
        indicators: &[(u8, Rgb)],
    ) -> Result<Vec<(u8, Rgb)>> {
        match self {
            Self::Ff13(d) => {
                let raw = d.read_colors()?;
                Ok(ff13_mirror(&raw, expect, calibration, indicators))
            }
            Self::Aa(d) => d.mirror_colors(),
            // Not asked for (`Facts::colors_read_back`).
            Self::St(_) => Err(Error::Waits("this keyboard's colors are not read yet")),
            Self::Spark(d) => d.mirror_colors(),
        }
    }

    /// What the keyboard reports about itself (battery, charging, screen
    /// limits). "04 xx" reports nothing and nothing is sent: `None`. Asked
    /// only for a family that reports itself (`Facts::reports_itself`).
    pub fn device_info(&mut self) -> Result<Option<DeviceReport>> {
        match self {
            Self::Ff13(_) | Self::Spark(_) => Ok(None),
            Self::Aa(d) => d.device_info().map(Some),
            Self::St(d) => d.device_info(),
        }
    }

    /// Write an "AA" backup back ([`crate::aa::AaDriver::restore`]);
    /// `source`, the backup's file, is never pruned.
    pub fn restore(
        &mut self,
        backup: &kb_core::aa::AaSnapshot,
        color: Option<EffectColor>,
        app_effect: Option<kb_core::aa::AaEffect>,
        source: Option<&str>,
    ) -> Result<RestoreReport> {
        match self {
            Self::Aa(d) => d.restore(backup, color, app_effect, source),
            Self::Ff13(_) | Self::Spark(_) | Self::St(_) => Err(Error::Refused(OTHER_BACKUP.into())),
        }
    }

    /// The same for a SparkLink backup ([`SparkDriver::restore`]).
    pub fn restore_spark(
        &mut self,
        backup: &kb_core::spark::SparkSnapshot,
        source: Option<&str>,
    ) -> Result<kb_core::spark::Restored> {
        match self {
            Self::Spark(d) => d.restore(backup, source),
            Self::Ff13(_) | Self::Aa(_) | Self::St(_) => Err(Error::Refused(OTHER_BACKUP.into())),
        }
    }

    /// Upload an animation to the screen over `display` (the family's
    /// screen channel, [`Ports::open_display`]). **Writes the keyboard's
    /// memory**; `progress(done, total)` after each page or part. `cancel`
    /// stops an "AA" upload before its next part ("04 xx" has no way to
    /// stop and goes on).
    ///
    /// Nothing else reaches the keyboard meanwhile: the driver is borrowed
    /// for the whole upload, and `progress` gets only numbers. (The actor
    /// runs one request at a time, so live frames, the mirror, the clock
    /// and device reads wait until it returns.)
    pub fn upload_screen<D: DisplayPort>(
        &mut self,
        display: &mut Display<D>,
        anim: &ScreenAnimation,
        progress: impl FnMut(usize, usize),
        cancel: &AtomicBool,
    ) -> Result<ScreenUploaded> {
        match (self, display) {
            (Self::Ff13(d), Display::Ff13(display)) => {
                let r = d.upload_screen(display, anim, progress)?;
                Ok(ScreenUploaded { pages: r.pages, commit_echo: r.commit_echo })
            }
            (Self::Aa(d), Display::Aa(display)) => {
                let pages = d.upload_screen(display, anim, progress, cancel)?;
                Ok(ScreenUploaded { pages, commit_echo: Vec::new() })
            }
            _ => Err(Error::Refused("the screen channel is another family's".into())),
        }
    }
}

/// The "04 xx" mirror: resolve the red channel of a `04 F5` read-back with
/// what the app expects each LED to show, at the level the keyboard runs
/// at (`kb_core::readback`).
pub fn ff13_mirror(
    raw: &[(u8, Rgb)],
    expect: &MirrorExpect,
    cal: LedCalibration,
    indicators: &[(u8, Rgb)],
) -> Vec<(u8, Rgb)> {
    let level = expect.level.min(MAX_LEVEL);
    // The LED value a UI colour is driven with at this level.
    let driven = |c: Rgb| cal.apply(c).map(|v| scale_to_level(v, level));
    let expected = |led: u8| {
        if let Some((_, c)) = indicators.iter().find(|(l, _)| *l == led) {
            return Some(*c);
        }
        match &expect.colors {
            Expected::Unknown => None,
            Expected::Uniform(c) => Some(driven(*c)),
            Expected::PerKey(keys) => Some(keys.get(&led).map_or([0, 0, 0], |c| driven(*c))),
        }
    };
    let peak = scale_to_level(255, if level == 0 { MAX_LEVEL } else { level });
    readback::decode_frame(raw, expected, peak)
}

/// What opening a command channel needs to know about the keyboard.
pub struct OpenTarget<'a> {
    pub protocol: Protocol,
    pub model: &'a Model,
    /// Its record id (`DetectedKeyboard::record_id`).
    pub record_id: String,
    /// The firmware version its USB descriptor gives.
    pub firmware: Option<u16>,
    /// The app's data folder ("AA": backups and the live note).
    pub data_dir: Option<PathBuf>,
    /// The effect the app last stored, in the "AA" keyboard's values (its
    /// colour goes into the backup when the keyboard does not report one).
    pub app_effect: Option<AaEffect>,
}

/// Where keyboards and their channels come from.
pub enum Ports {
    /// The HID subsystem (`None`: it could not be started).
    Hid(Option<Hid>),
    /// A simulated keyboard and nothing else: no HID device is listed
    /// or opened, no radio is scanned (debug builds, `KEYMOTION_SIM`).
    #[cfg(any(test, feature = "sim"))]
    Sim(crate::sim::SimBoard),
}

impl Ports {
    /// The real HID subsystem.
    pub fn hid() -> Self {
        Self::Hid(Hid::new().map_err(|e| tracing::error!("HID init failed: {e}")).ok())
    }

    /// What a family takes no writes for yet may still go: the simulator, but
    /// for a test about exactly that.
    pub fn always_written(&self) -> bool {
        match self {
            Self::Hid(_) => false,
            #[cfg(any(test, feature = "sim"))]
            Self::Sim(board) => !board.as_if_real(),
        }
    }

    /// No real device is reached: Bluetooth is not scanned either.
    pub fn simulated(&self) -> bool {
        match self {
            Self::Hid(_) => false,
            #[cfg(any(test, feature = "sim"))]
            Self::Sim(_) => true,
        }
    }

    /// The simulator's paired Bluetooth devices (none for the real ports:
    /// Windows' events bring those).
    pub fn sim_peers(&self) -> Vec<kb_core::detect::BlePeer> {
        match self {
            Self::Hid(_) => Vec::new(),
            #[cfg(any(test, feature = "sim"))]
            Self::Sim(s) => s.peers(),
        }
    }

    /// The simulator's Bluetooth battery level.
    pub fn sim_battery(&self) -> Option<u8> {
        match self {
            Self::Hid(_) => None,
            #[cfg(any(test, feature = "sim"))]
            Self::Sim(s) => s.battery(),
        }
    }

    /// The modifier keys Windows sees held now (the stuck-key check before
    /// an "04 xx" write).
    pub fn held_modifiers(&self) -> Vec<kb_winsys::held::Modifier> {
        match self {
            Self::Hid(_) => kb_winsys::held::held_modifiers(),
            #[cfg(any(test, feature = "sim"))]
            Self::Sim(s) => s.held_modifiers(),
        }
    }

    /// Every HID collection there is now (listed again).
    pub fn interfaces(&mut self) -> Vec<HidInterface> {
        match self {
            Self::Hid(Some(h)) => {
                if let Err(e) = h.refresh() {
                    tracing::warn!("HID refresh failed: {e}");
                }
                h.interfaces()
            }
            Self::Hid(None) => Vec::new(),
            #[cfg(any(test, feature = "sim"))]
            Self::Sim(s) => s.interfaces(),
        }
    }

    /// A collection's report descriptor, as the OS keeps it (nothing is
    /// sent to the keyboard).
    pub fn report_descriptor_at(&self, path: &str) -> std::result::Result<Vec<u8>, String> {
        match self {
            Self::Hid(Some(h)) => h.report_descriptor_at(path).map_err(|e| e.to_string()),
            Self::Hid(None) => Err("HID unavailable".into()),
            #[cfg(any(test, feature = "sim"))]
            Self::Sim(s) => s.report_descriptor_at(path),
        }
    }

    /// Open the command channel at `path` in the keyboard's family. An "AA"
    /// keyboard is read whole before this returns (its driver's connect).
    /// Opening only ever asks: nothing is written to the keyboard, so it can
    /// be done twice (`Actor::with_open_as`).
    pub fn open_command(&self, path: &str, target: &OpenTarget<'_>) -> std::result::Result<Driver, String> {
        match (self, target.protocol) {
            (Self::Hid(Some(hid)), Protocol::SonixFf13) => {
                let channel = open_checked(hid, path, InterfaceRole::Command, Protocol::SonixFf13)?;
                Ok(Driver::Ff13(SonixFf13::new(Ff13Port::new(channel))))
            }
            (Self::Hid(Some(hid)), Protocol::AjazzAa) => {
                let (channel, usb) = open_aa(hid, path, InterfaceRole::Command)?;
                connect_aa(AaPort::new(channel), usb, target)
            }
            (Self::Hid(Some(hid)), Protocol::SparkLink) => {
                let all = hid.interfaces();
                let iface = all.iter().find(|i| i.path == path).ok_or("keyboard disconnected")?;
                let usb = UsbIdentity { vid: iface.vid, pid: iface.pid, release: iface.release };
                connect_spark(kb_core::spark::open(hid, iface, &all), usb, target)
            }
            (Self::Hid(Some(hid)), Protocol::ShinetekFf02 | Protocol::ShinetekFf01) => {
                let iface = hid.interfaces().into_iter().find(|i| i.path == path).ok_or("keyboard disconnected")?;
                open_shinetek(target, |journal| kb_core::shinetek::open(hid, &iface, journal))
            }
            (Self::Hid(None), _) => Err("HID unavailable".into()),
            #[cfg(any(test, feature = "sim"))]
            (Self::Sim(s), Protocol::ShinetekFf02 | Protocol::ShinetekFf01) => {
                let sim = s.shinetek(path)?;
                open_shinetek(target, |journal| Ok(sim.open_with(journal)))
            }
            #[cfg(any(test, feature = "sim"))]
            (Self::Sim(s), Protocol::AjazzAa) => {
                let port = s.command_port(path)?;
                connect_aa(port, s.usb(), target)
            }
            #[cfg(any(test, feature = "sim"))]
            (Self::Sim(s), Protocol::SonixFf13) => Ok(Driver::Ff13(SonixFf13::new(s.ff13_port(path)?))),
            #[cfg(any(test, feature = "sim"))]
            (Self::Sim(s), Protocol::SparkLink) => {
                let (sim, usb) = s.spark(path)?;
                connect_spark(sim.open(), usb, target)
            }
        }
    }

    /// Open the 2.4 GHz receiver's command collection at `path`, only if
    /// its report layout is the measured 32-byte one
    /// (kb_core::receiver::is_command_shape).
    pub fn open_receiver(&self, path: &str) -> std::result::Result<Box<dyn ReceiverPort>, String> {
        match self {
            Self::Hid(Some(hid)) => {
                let iface = hid.interfaces().into_iter().find(|i| i.path == path).ok_or("receiver unplugged")?;
                let channel = hid.open(&iface).map_err(|e| e.to_string())?;
                let desc = channel.report_descriptor().map_err(|e| e.to_string())?;
                if !kb_core::receiver::is_command_shape(&desc)
                    || channel.output_limit() != kb_protocol::receiver::WIRE_LEN
                {
                    tracing::warn!(shape = ?kb_core::shape::report_shape(&desc), "unexpected receiver layout; not used");
                    return Err(UNEXPECTED_LAYOUT.into());
                }
                Ok(Box::new(channel))
            }
            Self::Hid(None) => Err("HID unavailable".into()),
            #[cfg(any(test, feature = "sim"))]
            Self::Sim(s) => s.receiver_port(path),
        }
    }

    /// Open the receiver's `FFFF` collection at `path`, read for the notice
    /// that the keyboard joined the radio. Nothing is ever written to it.
    pub fn open_receiver_notices(&self, path: &str) -> std::result::Result<Box<dyn ReceiverPort>, String> {
        match self {
            Self::Hid(Some(hid)) => {
                let iface = hid.interfaces().into_iter().find(|i| i.path == path).ok_or("receiver unplugged")?;
                Ok(Box::new(ReadOnlyChannel(hid.open(&iface).map_err(|e| e.to_string())?)))
            }
            Self::Hid(None) => Err("HID unavailable".into()),
            #[cfg(any(test, feature = "sim"))]
            Self::Sim(s) => s.receiver_notices(path),
        }
    }

    /// Open an unsupported keyboard's "AA"-shaped command collection at
    /// `path` only to read its identity (catch.rs): its layout is checked
    /// first, and the keyboard is not connected as a driven one.
    pub fn open_identity(&self, path: &str) -> std::result::Result<crate::aa::AaPort, String> {
        match self {
            Self::Hid(Some(hid)) => open_aa(hid, path, InterfaceRole::Command).map(|(c, _)| crate::aa::AaPort::new(c)),
            Self::Hid(None) => Err("HID unavailable".into()),
            #[cfg(any(test, feature = "sim"))]
            Self::Sim(s) => s.command_port(path),
        }
    }

    /// Ask an unsupported keyboard whose family is known what it is
    /// (kinds.rs). `Ok`: the answers, or that none came; `Err`: its channel
    /// was not opened, and nothing was sent.
    pub fn ask_kind(&self, k: &kb_core::UnknownKeyboard) -> std::result::Result<String, String> {
        let (family, path) = k.speaks.zip(k.command_path()).ok_or(NOTHING_TO_ASK)?;
        match self {
            Self::Hid(Some(hid)) => {
                let all = hid.interfaces();
                let iface = all.iter().find(|i| i.path == path).ok_or("keyboard disconnected")?;
                match family {
                    // Nothing that has to be noted down happens here.
                    Protocol::ShinetekFf02 => kb_core::shinetek::open(hid, iface, kb_core::shinetek::Journal::none())
                        .map(crate::kinds::ask_shinetek)
                        .map_err(|e| e.to_string()),
                    Protocol::SparkLink => {
                        let limit = crate::kinds::SPARK_ASKING;
                        crate::kinds::ask_spark(kb_core::spark::open_to_ask(hid, iface, &all, limit))
                    }
                    Protocol::SonixFf13 | Protocol::AjazzAa | Protocol::ShinetekFf01 => Err(NOTHING_TO_ASK.into()),
                }
            }
            Self::Hid(None) => Err("HID unavailable".into()),
            #[cfg(any(test, feature = "sim"))]
            Self::Sim(s) => s.ask_kind(path).ok_or_else(|| NOTHING_TO_ASK.into()),
        }
    }

    /// Open the screen channel at `path` for a keyboard of `protocol`.
    pub fn open_display(&self, path: &str, protocol: Protocol) -> std::result::Result<Display, String> {
        match (self, protocol) {
            (Self::Hid(Some(hid)), Protocol::SonixFf13) => {
                open_checked(hid, path, InterfaceRole::Display, protocol).map(Display::Ff13)
            }
            (Self::Hid(Some(hid)), Protocol::AjazzAa) => {
                open_aa(hid, path, InterfaceRole::Display).map(|(channel, _)| Display::Aa(AaPort::new(channel)))
            }
            (_, Protocol::ShinetekFf02 | Protocol::ShinetekFf01 | Protocol::SparkLink) => Err(NO_DRIVER.into()),
            (Self::Hid(None), _) => Err("HID unavailable".into()),
            #[cfg(any(test, feature = "sim"))]
            (Self::Sim(s), Protocol::AjazzAa) => s.display_port(path).map(Display::Aa),
            #[cfg(any(test, feature = "sim"))]
            (Self::Sim(_), Protocol::SonixFf13) => Err(UNEXPECTED_LAYOUT.into()),
        }
    }
}

/// Whether keys whose save was cut off go back whole by themselves, as the
/// app's record has them: the AK820's list does.
pub fn puts_keys_back(protocol: Protocol) -> bool {
    match protocol {
        Protocol::ShinetekFf01 => true,
        Protocol::SonixFf13 | Protocol::AjazzAa | Protocol::ShinetekFf02 | Protocol::SparkLink => false,
    }
}

/// Whether an earlier connection left something on this keyboard that has to
/// be put back, as far as its family notes that down in the data folder.
pub fn left_behind(protocol: Protocol, data_dir: &std::path::Path, record_id: &str, firmware: Option<u16>) -> bool {
    use crate::shinetek;
    match protocol {
        Protocol::ShinetekFf02 | Protocol::ShinetekFf01 => {
            shinetek::left_behind(data_dir, &shinetek::notes_id(record_id, firmware))
        }
        Protocol::SparkLink => crate::spark::left_behind(data_dir, record_id),
        Protocol::SonixFf13 | Protocol::AjazzAa => false,
    }
}

/// [`Driver::macro_unseen`], from the data folder.
pub fn macro_unseen(protocol: Protocol, data_dir: &std::path::Path, record_id: &str, firmware: Option<u16>) -> bool {
    use crate::shinetek;
    match protocol {
        Protocol::ShinetekFf02 => shinetek::macro_unseen(data_dir, &shinetek::notes_id(record_id, firmware)),
        Protocol::ShinetekFf01 | Protocol::SparkLink | Protocol::SonixFf13 | Protocol::AjazzAa => false,
    }
}

/// Shinetek's driver on the channel `open` opens. Nothing is sent yet.
fn open_shinetek(
    target: &OpenTarget<'_>,
    open: impl FnOnce(kb_core::shinetek::Journal) -> kb_core::shinetek::Result<kb_core::shinetek::Keyboard>,
) -> std::result::Result<Driver, String> {
    let (dir, id) = (target.data_dir.as_deref(), crate::shinetek::notes_id(&target.record_id, target.firmware));
    let kb = open(crate::shinetek::journal(dir, &id)).map_err(|e| match e {
        StError::Channel(why) => {
            tracing::warn!("{why}; channel not used");
            UNEXPECTED_LAYOUT.to_string()
        }
        e => e.to_string(),
    })?;
    Ok(Driver::St(Box::new(StDriver::new(kb, target.protocol, &id, dir))))
}

/// The "AA" driver on `port`, after its first full read.
fn connect_aa(port: AaPort, usb: UsbIdentity, target: &OpenTarget<'_>) -> std::result::Result<Driver, String> {
    let aa = AaTarget { record_id: target.record_id.clone(), usb, data_dir: target.data_dir.clone() };
    let mut d = AaDriver::new(port, target.model, aa)?;
    d.connect(target.app_effect);
    // A channel the read left unusable is not kept: the next operation
    // opens it again.
    if let Some(e) = d.take_reopen() {
        return Err(e.to_string());
    }
    Ok(Driver::Aa(Box::new(d)))
}

/// The SparkLink driver of a keyboard that said what it is, after its first
/// full read.
fn connect_spark(
    opened: std::result::Result<Spark, SparkError>,
    usb: UsbIdentity,
    target: &OpenTarget<'_>,
) -> std::result::Result<Driver, String> {
    let kb = opened.map_err(|e| match e {
        SparkError::Channel(why) => {
            tracing::warn!("{why}; channel not used");
            UNEXPECTED_LAYOUT.to_string()
        }
        e => e.to_string(),
    })?;
    let target = Target { record_id: target.record_id.clone(), usb, data_dir: target.data_dir.clone() };
    let mut d = SparkDriver::new(kb, target);
    d.connect();
    match d.take_reopen() {
        Some(e) => Err(e.to_string()),
        None => Ok(Driver::Spark(Box::new(d))),
    }
}

/// Open an "AA" collection through `kb_core::aa::open_channel`, which checks
/// its name, layout and report sizes before anything is sent; with the USB
/// ids it reports.
fn open_aa(hid: &Hid, path: &str, role: InterfaceRole) -> std::result::Result<(HidChannel, UsbIdentity), String> {
    let iface = hid.interfaces().into_iter().find(|i| i.path == path).ok_or("keyboard disconnected")?;
    let usb = UsbIdentity { vid: iface.vid, pid: iface.pid, release: iface.release };
    match kb_core::aa::open_channel(hid, &iface, role) {
        Ok(channel) => Ok((channel, usb)),
        Err(AaError::Channel(why)) => {
            tracing::warn!(usage_page = format_args!("{:04X}", iface.usage_page), "{why}; channel not used");
            Err(UNEXPECTED_LAYOUT.into())
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Open a vendor channel only if its report layout is `protocol`'s for
/// `role` (`kb_core::shape::fits`): the same IDs also belong to boards that
/// speak another family, and nothing may be sent to those.
fn open_checked(
    hid: &Hid,
    path: &str,
    role: InterfaceRole,
    protocol: Protocol,
) -> std::result::Result<HidChannel, String> {
    let iface = hid.interfaces().into_iter().find(|i| i.path == path).ok_or("keyboard disconnected")?;
    let channel = hid.open(&iface).map_err(|e| e.to_string())?;
    let desc = channel.report_descriptor().map_err(|e| e.to_string())?;
    if !kb_core::shape::fits(protocol, role, &desc) {
        tracing::warn!(
            usage_page = format_args!("{:04X}", iface.usage_page),
            shape = ?kb_core::shape::report_shape(&desc),
            "unexpected report layout; channel not used"
        );
        return Err(UNEXPECTED_LAYOUT.into());
    }
    Ok(channel)
}

/// A collection the app only reads (the receiver's `FFFF` notices): its
/// writes are refused here, whatever asks.
struct ReadOnlyChannel(HidChannel);

impl ReceiverPort for ReadOnlyChannel {
    fn write(&mut self, _: &[u8]) -> kb_core::receiver::Result<usize> {
        Err(kb_transport::TransportError::Refused("nothing is written to the receiver's FFFF collection").into())
    }

    fn read(&mut self, timeout: std::time::Duration) -> kb_core::receiver::Result<Option<Vec<u8>>> {
        self.0.read(timeout)
    }
}

/// What is known of the lights of a keyboard whose effects are its own.
#[derive(Debug, Clone)]
pub struct OwnLights {
    pub effects: Vec<OwnEffect>,
    /// The colours they are chosen from, where they take no others.
    pub colors: Option<ColorRow>,
    /// It says by itself when another light is chosen with its own keys.
    pub tells: bool,
}

/// The limits of each command family's keyboards, as the app's controls use
/// them, and whose records an id names. What else is known about a family is
/// in kb-devices' table (`Protocol::facts`).
pub mod family {
    use super::OwnLights;
    use crate::alert_lights::Cost;
    use crate::dto::{DeviceReport, KeyActionSupport, KeyboardLimits, LevelRange, MacroBudgetRule, ScreenFrameLimits};
    use kb_devices::Protocol;
    use kb_protocol::sonix::{screen, EffectSettings, MAX_LEVEL};

    /// "04 xx": the firmware whose "while held" macros play until the key is
    /// pressed again (the AK980 PRO's 1.06).
    pub const FF13_HOLD_BROKEN: u16 = 0x0106;

    /// "04 xx": measured time per 4 KiB screen page (E1/E4, 2026-11-10).
    pub const FF13_PAGE_MS: u32 = 145;

    /// What a key of Shinetek's can become: another key, one of the maker's
    /// media keys, or a macro of keys that plays once or so many times.
    const SHINETEK_KEYS: KeyActionSupport = KeyActionSupport {
        disabled: false,
        hold_macro: false,
        hold_macro_broken: false,
        double_click: false,
        toggle_macro: false,
        mouse_in_macros: false,
        high_f_keys: false,
        media: Some(&crate::shinetek::MEDIA_KEYS),
        shortcuts: false,
        mouse: false,
        fn_layer: false,
        missing_keys: &crate::shinetek::NO_TARGETS,
    };

    /// The keyboard's limits as the app's controls use them. Brightness and
    /// speed are on the app's own scale in every family, 5 the keyboard's
    /// highest (a driver maps it); the "AA" family has no 0: its makers'
    /// drivers start at 1, and the app's 0 always went out as 1. The rest is
    /// the family's. `device` refines what the keyboard reports about itself.
    pub fn limits(protocol: Protocol, firmware: Option<u16>, device: Option<&DeviceReport>) -> KeyboardLimits {
        // "While held" is written as AJAZZ's driver writes it, but firmware
        // 1.06 plays it until the key is pressed again (Oturum B K4, M5 K2,
        // 2026-12-12): not offered there. Other "04 xx" firmware is untried
        // either way and keeps it.
        let hold_broken = firmware == Some(FF13_HOLD_BROKEN);
        let levels = LevelRange { min: protocol.facts().lowest_level, max: MAX_LEVEL };
        KeyboardLimits {
            brightness: levels,
            speed: levels,
            macro_budget: match protocol {
                Protocol::SonixFf13 => MacroBudgetRule::Ff13,
                Protocol::AjazzAa => MacroBudgetRule::Aa,
                Protocol::SparkLink => MacroBudgetRule::Steps,
                Protocol::ShinetekFf02 => MacroBudgetRule::Each,
                Protocol::ShinetekFf01 => MacroBudgetRule::Unknown,
            },
            screen: screen_limits(protocol, device),
            changed_keys: match protocol {
                Protocol::ShinetekFf01 => Some(kb_protocol::shinetek::table::MOST as u8),
                Protocol::SonixFf13 | Protocol::AjazzAa | Protocol::ShinetekFf02 | Protocol::SparkLink => None,
            },
            key_actions: match protocol {
                Protocol::SonixFf13 => KeyActionSupport {
                    hold_macro: !hold_broken,
                    hold_macro_broken: hold_broken,
                    ..KeyActionSupport::EVERY
                },
                // What its maker's page offers, and nothing else: a macro
                // plays once, so many times or while its key is held, and
                // how it carries a mouse button nobody has seen.
                Protocol::SparkLink => KeyActionSupport {
                    double_click: false,
                    toggle_macro: false,
                    mouse_in_macros: false,
                    high_f_keys: false,
                    media: Some(&kb_protocol::spark::keymap::MEDIA),
                    ..KeyActionSupport::EVERY
                },
                Protocol::ShinetekFf02 => SHINETEK_KEYS,
                // Nobody has seen the media keys work on the older board.
                Protocol::ShinetekFf01 => KeyActionSupport { media: Some(&[]), ..SHINETEK_KEYS },
                // "Disabled" is only inferred (`02 00 00 00`), "while held"
                // is not among the AA macro modes, and a double click is
                // not documented: hidden until the beta shows otherwise.
                Protocol::AjazzAa => KeyActionSupport {
                    disabled: false,
                    hold_macro: false,
                    double_click: false,
                    ..KeyActionSupport::EVERY
                },
            },
        }
    }

    /// The numbers of effects that are a keyboard's own
    /// (`crate::dto::OwnEffect::mode`): SparkLink's and Shinetek's.
    pub const fn is_own_effect(mode: u8) -> bool {
        crate::spark::pages::is_own_effect(mode) || crate::shinetek::is_own_effect(mode)
    }

    /// `s`, one of those, as its keyboards have it: what the effect doesn't
    /// use is set to one value. `None` when none of them takes it.
    pub fn own_effect(s: &EffectSettings) -> Option<EffectSettings> {
        if crate::spark::pages::is_own_effect(s.mode) {
            crate::spark::pages::as_taken(s)
        } else {
            crate::shinetek::as_taken(s)
        }
    }

    /// The lights of a keyboard whose effects are its own, as far as its
    /// model tells them: before it is open, and without asking it.
    pub fn own_lights(protocol: Protocol, usb: (u16, u16)) -> Option<OwnLights> {
        match protocol {
            Protocol::ShinetekFf02 | Protocol::ShinetekFf01 => crate::shinetek::own_lights(usb),
            // None of its own, or the open keyboard tells them.
            Protocol::SonixFf13 | Protocol::AjazzAa | Protocol::SparkLink => None,
        }
    }

    /// What a light that comes by itself costs on a keyboard whose owner
    /// tried nothing yet; `None`: see [`super::Driver::alert_cost`].
    pub fn alert_cost(protocol: Protocol, usb: (u16, u16)) -> Option<Cost> {
        match protocol {
            Protocol::ShinetekFf02 | Protocol::ShinetekFf01 => crate::shinetek::alert_cost(usb),
            Protocol::SonixFf13 | Protocol::AjazzAa | Protocol::SparkLink => None,
        }
    }

    /// Frames an upload may have, frames proven on the keyboard, and the
    /// time one page takes.
    pub fn screen_limits(protocol: Protocol, device: Option<&DeviceReport>) -> ScreenFrameLimits {
        let max = screen::MAX_FRAMES as u32;
        match protocol {
            Protocol::SonixFf13 => ScreenFrameLimits {
                max_frames: max,
                proven_frames: screen::PROVEN_FRAMES as u32,
                page_ms: FF13_PAGE_MS,
            },
            // The keyboard's own limit (`tftMaxFrames`), never above the
            // app's; nothing proven on an "AA" board yet; the time per part
            // is not measured, the "04 xx" one stands in.
            Protocol::AjazzAa | Protocol::ShinetekFf02 | Protocol::ShinetekFf01 | Protocol::SparkLink => {
                ScreenFrameLimits {
                    max_frames: device.and_then(|d| d.screen_max_frames).map_or(max, |n| n.min(max)),
                    proven_frames: 0,
                    page_ms: FF13_PAGE_MS,
                }
            }
        }
    }

    /// The family whose records `id` names: a known model's record id in a
    /// family the model has (its own or one of its modes').
    pub fn protocol_of_record(id: &str) -> Option<Protocol> {
        // A keyboard without a model file has a model made for it, under an
        // id of its own.
        if let Some(p) = kb_devices::family::protocol_of(id) {
            return Some(p);
        }
        let models = kb_devices::catalogue().ok()?;
        models.iter().find_map(|m| {
            std::iter::once(m.protocol)
                .chain(m.modes.iter().map(|mode| m.protocol_of(mode)))
                .find(|p| p.record_id(&m.id) == id)
        })
    }

    /// Whether `id` is the record id of a known model in a family it has.
    pub fn known_record(id: &str) -> bool {
        protocol_of_record(id).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kb_core::aa::sim::Sim;
    use kb_core::sonix::DriverError;
    use kb_protocol::sonix::keymap::KeyAction;
    use kb_protocol::sonix::macros::StepKind;
    use kb_protocol::sonix::{screen, REPORT_LEN};
    use std::collections::HashMap;
    use std::time::Duration;

    /// What an owner's log said (report 117) is told apart in every family
    /// whose commands are output reports, and nothing else is.
    #[test]
    fn a_keyboard_that_takes_nothing_is_told_apart() {
        use kb_transport::{hid::stalled_write, TransportError};
        assert!(Error::Aa(AaError::Transport(stalled_write())).is_stalled());
        assert!(Error::St(StError::Transport(stalled_write())).is_stalled());
        assert!(Error::Spark(SparkError::Transport(stalled_write())).is_stalled());
        assert!(!Error::Aa(AaError::Transport(TransportError::Refused("x"))).is_stalled());
        assert!(!Error::St(StError::NoAnswer).is_stalled());
        // Its screen's channel: the keyboard itself still answers.
        assert!(!Error::AaScreen(AaError::Transport(stalled_write())).is_stalled());
        assert!(!Error::Ff13(DriverError::Transport(stalled_write())).is_stalled());
    }

    /// A "04 xx" keyboard, as in kb-core's tests: the feature report holds
    /// the latest echo (headers echoed with status 01, data packets as they
    /// are, `04 02` with the byte sum of the data); every write is kept.
    #[derive(Default)]
    struct Fake {
        writes: Vec<[u8; REPORT_LEN]>,
        last: Option<Vec<u8>>,
        pending: usize,
        sum: u16,
        /// Refuse real-time frames (`FF` to `04 20`).
        refuse_live: bool,
        /// The colour table `04 F5` reads back: 9 data reports after its
        /// echo (status 01).
        colors: Option<Vec<Vec<u8>>>,
        /// Reports to read before the latest echo again.
        queued: std::collections::VecDeque<Vec<u8>>,
        /// Every operation fails as if the cable went.
        unplugged: bool,
    }

    fn sum(bytes: &[u8]) -> u16 {
        bytes.iter().fold(0u16, |s, &b| s.wrapping_add(b as u16))
    }

    impl FeaturePort for Fake {
        fn set_feature(&mut self, r: &[u8; REPORT_LEN]) -> kb_core::sonix::Result<()> {
            if self.unplugged {
                return Err(DriverError::Transport(kb_transport::TransportError::Timeout(1000)));
            }
            self.writes.push(*r);
            if self.pending > 0 {
                self.pending -= 1;
                self.sum = self.sum.wrapping_add(sum(&r[1..]));
                self.last = Some(r.to_vec());
                return Ok(());
            }
            if r[1] == 0x04 {
                let mut echo = r.to_vec();
                echo[4] = if r[2] == 0x20 && self.refuse_live { 0xFF } else { 0x01 };
                if r[2] == 0x02 {
                    echo[5..7].copy_from_slice(&self.sum.to_le_bytes());
                } else {
                    self.sum = 0;
                }
                // `04 F5` announces the reports the host reads: its echo,
                // then the table. The others announce what the host sends.
                if r[2] == 0xF5 {
                    if let Some(table) = self.colors.take() {
                        self.queued.push_back(echo.clone());
                        self.queued.extend(table.into_iter().map(|t| [vec![0], t].concat()));
                    }
                } else {
                    self.pending = r[9] as usize | (r[10] as usize) << 8;
                }
                self.last = Some(echo);
            }
            Ok(())
        }
        fn get_feature(&mut self) -> kb_core::sonix::Result<Vec<u8>> {
            if self.unplugged {
                return Err(DriverError::Transport(kb_transport::TransportError::Timeout(1000)));
            }
            if let Some(r) = self.queued.pop_front() {
                return Ok(r);
            }
            Ok(self.last.clone().unwrap_or_else(|| vec![0; REPORT_LEN]))
        }
    }

    /// A screen channel that acknowledges every page.
    #[derive(Default)]
    struct FakeDisplay {
        pages: usize,
    }

    impl DisplayPort for FakeDisplay {
        fn drain(&mut self) -> usize {
            0
        }
        fn write_page(&mut self, _: &[u8; screen::PAGE]) -> kb_core::sonix::Result<()> {
            self.pages += 1;
            Ok(())
        }
        fn read_ack(&mut self, _: Duration) -> kb_core::sonix::Result<Vec<u8>> {
            Ok(vec![0x01, 0x5A, 0x02, 0x00])
        }
    }

    /// The packets `op` sends through `Driver` and through `SonixFf13`
    /// directly, on fresh fakes.
    fn both<T: fmt::Debug>(
        via_driver: impl FnOnce(&mut Driver<Fake>) -> Result<T>,
        direct: impl FnOnce(&mut SonixFf13<Fake>) -> kb_core::sonix::Result<T>,
    ) -> (Vec<[u8; REPORT_LEN]>, Vec<[u8; REPORT_LEN]>) {
        let mut d = Driver::Ff13(SonixFf13::new(Fake::default()));
        via_driver(&mut d).unwrap();
        let Driver::Ff13(d) = d else { unreachable!("an \"04 xx\" driver") };
        let mut s = SonixFf13::new(Fake::default());
        direct(&mut s).unwrap();
        (d.into_inner().writes, s.into_inner().writes)
    }

    #[test]
    fn the_ff13_arm_sends_exactly_what_the_ff13_driver_sends() {
        let effect = EffectSettings::factory();
        let (a, b) = both(|d| d.apply_effect(&effect, None), |s| s.apply_effect(&effect));
        assert_eq!(a, b, "effect");
        assert!(!a.is_empty());

        let colors = vec![(1, [0, 255, 0]), (33, [9, 8, 7])];
        let (a, b) = both(|d| d.apply_per_key(colors.clone(), 4), |s| s.apply_per_key(colors.clone(), 4));
        assert_eq!(a, b, "per-key colours");

        let map = LayerMap::from([(33, KeyAction::key(0x04)), (34, KeyAction::Consumer(0xE9))]);
        let (a, b) =
            both(|d| d.apply_keymap(Layer::Fn, &map, &mut Held::default()), |s| s.apply_keymap(Layer::Fn, map.clone()));
        assert_eq!(a, b, "keymap");

        let slots = vec![vec![MacroStep::new(StepKind::KeyDown, 4, 20), MacroStep::new(StepKind::KeyUp, 4, 20)]];
        let (a, b) = both(|d| d.write_macros(&slots, &Held::default()), |s| s.write_macros(&slots));
        assert_eq!(a, b, "macros");

        let t = ClockTime { year: 2026, month: 11, day: 23, hour: 21, minute: 5, second: 0, weekday: 1 };
        let (a, b) = both(|d| d.set_clock(&t), |s| s.set_clock(&t));
        assert_eq!(a, b, "clock");

        let frame = vec![(1, [255, 0, 0]), (2, [0, 0, 255])];
        let (a, b) = both(|d| d.live_frame(frame.clone()).map(|_| ()), |s| s.realtime_frame(frame.clone()));
        assert_eq!(a, b, "live frame");
    }

    #[test]
    fn only_ff13_rests_the_mirror_after_live_lights() {
        let rest = |p: Protocol| p.facts().rest_after_live;
        assert_eq!(rest(Protocol::AjazzAa), None);
        // Measured: back 4.2 to 5.2 s after the last frame.
        assert!(rest(Protocol::SonixFf13).unwrap() > std::time::Duration::from_millis(5200));
    }

    #[test]
    fn the_ff13_hooks_send_nothing() {
        let mut d = Driver::Ff13(SonixFf13::new(Fake::default()));
        assert_eq!(d.protocol(), Protocol::SonixFf13);
        d.live_starting().unwrap();
        d.live_stopped().unwrap();
        assert!(d.device_info().unwrap().is_none(), "no device report");
        let Driver::Ff13(d) = d else { unreachable!("an \"04 xx\" driver") };
        assert!(d.into_inner().writes.is_empty(), "no packet for the hooks");
    }

    #[test]
    fn the_screen_upload_goes_through_unchanged() {
        let anim = ScreenAnimation::still(screen::test_pattern());
        let mut d = Driver::Ff13(SonixFf13::new(Fake::default()));
        let mut display = Display::Ff13(FakeDisplay::default());
        let mut seen = Vec::new();
        let cancel = AtomicBool::new(false);
        let done = d.upload_screen(&mut display, &anim, |n, total| seen.push((n, total)), &cancel).unwrap();
        let Display::Ff13(display) = display else { unreachable!("an \"04 xx\" screen channel") };
        assert_eq!((done.pages, display.pages), (16, 16));
        assert_eq!(seen.last(), Some(&(16, 16)));
        let Driver::Ff13(d) = d else { unreachable!("an \"04 xx\" driver") };
        let w = d.into_inner().writes;
        // START, 04 72, COMMIT on the command channel and nothing else:
        // no live frame, read or clock packet in between.
        let ops: Vec<u8> = w.iter().map(|r| r[2]).collect();
        assert_eq!(ops, vec![0x18, 0x72, 0x02]);
    }

    #[test]
    fn errors_keep_the_ff13_texts_and_kinds() {
        // lib/errors.ts matches these texts.
        let refused = Error::from(DriverError::Refused { op: 0x13, status: 0xFF });
        assert_eq!(refused.to_string(), "keyboard refused 0x13 (status 0xFF)");
        assert!(!refused.is_noise() && !refused.is_transport());
        assert_eq!(Error::from(DriverError::NoEcho(0x18)).to_string(), "no valid echo for 0x18");
        assert_eq!(
            Error::from(DriverError::Checksum { expected: 0x10, got: 0x11 }).to_string(),
            "keyboard received different data (checksum 0x0011, expected 0x0010)"
        );
        assert_eq!(
            Error::from(DriverError::Busy).to_string(),
            "keyboard stayed busy; no configuration session could be opened"
        );
        assert_eq!(
            Error::from(DriverError::ScreenPage { page: 3, total: 16, reason: "x".into() }).to_string(),
            "screen upload stopped at page 3 of 16: x"
        );
        let timeout = DriverError::Transport(kb_transport::TransportError::Timeout(1000));
        let text = timeout.to_string();
        let timeout = Error::from(timeout);
        assert_eq!(timeout.to_string(), text, "transport errors pass through as they are");
        assert!(timeout.is_transport());

        // A refused real-time frame is noise; it comes back as before.
        let mut d = Driver::Ff13(SonixFf13::new(Fake { refuse_live: true, ..Fake::default() }));
        let e = d.live_frame(vec![(1, [1, 2, 3])]).unwrap_err();
        assert!(e.is_noise(), "{e}");
        assert_eq!(e.to_string(), "keyboard refused 0x20 (status 0xFF)");

        let mut d = Driver::Ff13(SonixFf13::new(Fake { unplugged: true, ..Fake::default() }));
        assert!(d.apply_effect(&EffectSettings::factory(), None).unwrap_err().is_transport());
    }

    /// The colour table as `04 F5` sends it: 9 reports of 64 bytes,
    /// `(led, r, g, b)` from byte 4 on (`kb_protocol::sonix::parse_color_table`).
    fn table(leds: &[(u8, Rgb)]) -> Vec<Vec<u8>> {
        let mut bytes = vec![0u8; 9 * 64];
        for &(led, [r, g, b]) in leds {
            let i = led as usize * 4;
            bytes[i..i + 4].copy_from_slice(&[led, r, g, b]);
        }
        bytes.chunks(64).map(<[u8]>::to_vec).collect()
    }

    #[test]
    fn the_mirror_decodes_as_before() {
        // Red reads back as 2·r mod 256: 0xFE is 0x7F or 0xFF.
        let raw = vec![(5, [0xFE, 0, 0]), (6, [0xFE, 0xFF, 0xFF]), (96, [0xFE, 0, 0])];
        let cal = LedCalibration::RAW;
        let indicators = [(96u8, [255u8, 0u8, 0u8])];
        let unknown = MirrorExpect { level: MAX_LEVEL, colors: Expected::Unknown };
        let per_key = MirrorExpect { level: MAX_LEVEL, colors: Expected::PerKey(HashMap::from([(5, [127, 0, 0])])) };
        for expect in [&unknown, &per_key] {
            // The same call kb_core's read-back got in device.rs before.
            let level = expect.level.min(MAX_LEVEL);
            let driven = |c: Rgb| cal.apply(c).map(|v| scale_to_level(v, level));
            let expected = |led: u8| {
                if let Some((_, c)) = indicators.iter().find(|(l, _)| *l == led) {
                    return Some(*c);
                }
                match &expect.colors {
                    Expected::Unknown => None,
                    Expected::Uniform(c) => Some(driven(*c)),
                    Expected::PerKey(keys) => Some(keys.get(&led).map_or([0, 0, 0], |c| driven(*c))),
                }
            };
            let before = readback::decode_frame(&raw, expected, scale_to_level(255, MAX_LEVEL));
            assert_eq!(ff13_mirror(&raw, expect, cal, &indicators), before);
        }
        // The indicator is taken at its full colour, whatever the level.
        let dim = MirrorExpect { level: 1, colors: Expected::Unknown };
        assert_eq!(ff13_mirror(&raw, &dim, cal, &indicators)[2], (96, [0xFF, 0, 0]));
    }

    #[test]
    fn only_ff13_turns_its_screen_to_the_clock_when_the_clock_is_set() {
        assert!(Protocol::SonixFf13.facts().clock_turns_the_screen);
        assert!(!Protocol::AjazzAa.facts().clock_turns_the_screen, "not known on the AA family");
    }

    #[test]
    fn the_mirror_reads_through_the_driver() {
        let leds = [(1u8, [0x20u8, 0x40u8, 0x60u8]), (33, [0, 0x10, 0])];
        let fake = Fake { colors: Some(table(&leds)), ..Fake::default() };
        let mut d = Driver::Ff13(SonixFf13::new(fake));
        let expect = MirrorExpect { level: MAX_LEVEL, colors: Expected::Unknown };
        let shown = d.mirror_colors(&expect, LedCalibration::RAW, &[]).unwrap();
        // Green and blue are exact; red is one of the two values its byte
        // stands for.
        for (led, [r, g, b]) in leds {
            let [sr, sg, sb] = shown.iter().find(|(l, _)| *l == led).map(|(_, c)| *c).expect("shown");
            assert_eq!((sg, sb), (g, b), "LED {led}");
            assert!(kb_protocol::sonix::readback_red_candidates(r).contains(&sr), "LED {led}: {sr}");
        }
        let Driver::Ff13(d) = d else { unreachable!("an \"04 xx\" driver") };
        let ops: Vec<u8> = d.into_inner().writes.iter().map(|r| r[2]).collect();
        assert_eq!(ops, vec![0xF5, 0x02], "read, then close the session");
    }

    #[test]
    fn ff13_limits_are_todays_constants() {
        let l = family::limits(Protocol::SonixFf13, Some(0x0106), None);
        assert_eq!((l.brightness.min, l.brightness.max), (0, 5));
        assert_eq!((l.speed.min, l.speed.max), (0, 5));
        assert_eq!(l.macro_budget, crate::dto::MacroBudgetRule::Ff13);
        assert_eq!((l.screen.max_frames, l.screen.proven_frames, l.screen.page_ms), (140, 135, 145));
        assert!(l.key_actions.disabled && !l.key_actions.hold_macro && l.key_actions.double_click);
        assert!(l.key_actions.hold_macro_broken, "1.06 plays it until pressed again");
        // Another "04 xx" firmware is untried either way: offered as before.
        let other = family::limits(Protocol::SonixFf13, Some(0x0107), None).key_actions;
        assert!(other.hold_macro && !other.hold_macro_broken);
        assert!(family::limits(Protocol::SonixFf13, None, None).key_actions.hold_macro);
        // The same values the screen library hands the UI.
        let s = crate::dto::ScreenLimits::new();
        assert_eq!((s.max_frames, s.proven_frames, s.page_ms), (140, 135, 145));
        let facts = Protocol::SonixFf13.facts();
        assert!(facts.writable && facts.asks_about_held_keys && !facts.keys_read_back);
        assert!(!facts.battery_on_cable && !facts.reports_itself && !facts.upload_replaces_clock);
    }

    /// The record is brought up to date after a save for the "AA" driver only
    /// (device.rs `sync_aa_records`): another family that said the same would
    /// have its saves recorded nowhere.
    #[test]
    fn keys_are_read_back_into_the_record_where_the_driver_tells_them() {
        let read: Vec<Protocol> = Protocol::ALL.into_iter().filter(|p| p.facts().keys_read_back).collect();
        assert_eq!(read, [Protocol::AjazzAa, Protocol::SparkLink]);
    }

    #[test]
    fn aa_limits_follow_the_keyboards_report() {
        let report = |frames| DeviceReport { screen_max_frames: frames, ..DeviceReport::default() };
        let max = |d: Option<&DeviceReport>| family::screen_limits(Protocol::AjazzAa, d).max_frames;
        let facts = Protocol::AjazzAa.facts();
        assert!(facts.writable && !facts.asks_about_held_keys && facts.keys_read_back);
        assert_eq!(max(None), 140);
        assert_eq!(max(Some(&report(Some(120)))), 120);
        assert_eq!(max(Some(&report(Some(142)))), 140, "never above the app's limit");
        assert_eq!(max(Some(&report(Some(1)))), 1, "an untried firmware without a limit: a still picture");
        let l = family::limits(Protocol::AjazzAa, Some(0x0301), None);
        assert_eq!(l.macro_budget, crate::dto::MacroBudgetRule::Aa);
        // 1 to 5; to 4 where the maker's driver stops there. A sixth level is
        // the app's 5, not one more step.
        for (own, max) in [(None, 5), (Some(4), 4), (Some(6), 5)] {
            let l = l.on_lights(own);
            assert_eq!((l.brightness.min, l.brightness.max, l.speed.min, l.speed.max), (1, max, 1, max));
        }
    }

    #[test]
    fn record_ids_match_the_detected_keyboards() {
        assert_eq!(Protocol::SonixFf13.record_id("ajazz-ak980-pro"), "ajazz-ak980-pro");
        assert_eq!(Protocol::AjazzAa.record_id("ajazz-ak980-pro"), "ajazz-ak980-pro.aa");
        assert!(family::known_record("ajazz-ak980-pro"));
        assert_eq!(family::protocol_of_record("ajazz-ak980-pro"), Some(Protocol::SonixFf13));
        assert!(!family::known_record("unknown-model"));
        // The model file's "AA" modes give it an "AA" record.
        assert!(family::known_record("ajazz-ak980-pro.aa"));
        assert_eq!(family::protocol_of_record("ajazz-ak980-pro.aa"), Some(Protocol::AjazzAa));
        assert!(!family::known_record("unknown-model.aa"));
        assert_eq!(family::protocol_of_record("family-0c45-800a-aula-f75max"), Some(Protocol::SonixFf13));
        // The AK980 V2 PRO speaks only "AA": no "04 xx" record.
        assert_eq!(family::protocol_of_record("ajazz-ak980-v2-pro.aa"), Some(Protocol::AjazzAa));
        assert!(!family::known_record("ajazz-ak980-v2-pro"));
        // The same rule kb_core detects keyboards with.
        let iface = kb_transport::hid::HidInterface {
            vid: 0x0C45,
            pid: 0x8009,
            release: 0x0106,
            usage_page: 0xFF13,
            usage: 1,
            interface_number: -1,
            bus: kb_transport::hid::Bus::Usb,
            manufacturer: None,
            product: Some("AK980 PRO".into()),
            product_stored: false,
            serial: None,
            path: "p".into(),
        };
        let found = kb_core::detect(&[iface], &[]);
        let k = found.first().expect("a keyboard");
        assert_eq!((k.record_id().as_str(), k.protocol()), ("ajazz-ak980-pro", Protocol::SonixFf13));
    }

    #[test]
    fn an_aa_channel_the_first_read_left_dead_is_not_kept() {
        let sim = Sim::ak980();
        let target = OpenTarget {
            protocol: Protocol::AjazzAa,
            model: Sim::model(),
            record_id: "ajazz-ak980-pro.aa".into(),
            firmware: None,
            data_dir: None,
            app_effect: None,
        };
        let port = crate::aa::tests::Dying { port: sim.command(), left: 3 };
        let e = connect_aa(AaPort::new(port), Sim::usb(), &target).err().expect("not kept");
        assert!(e.contains("the handle died"), "{e}");
        // A channel that reads: kept.
        let sim = Sim::ak980();
        assert!(connect_aa(AaPort::new(sim.command()), Sim::usb(), &target).is_ok());
    }
}
