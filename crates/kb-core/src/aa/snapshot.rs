//! Everything an "AA" keyboard lets the host read, as one backup
//! ([`AaSnapshot`]), and the sanity gate over it ([`check`]): the driver
//! writes nothing until a full read looks like the keyboard it knows.
//!
//! The gate looks at what firmware 769 really holds (protocol notes §F):
//! the per-key table may be all `00` (after a firmware update or a HID
//! reset) or all `FF` (never programmed), so its entries are not checked;
//! byte 32 of the device information is no field of that firmware, so it
//! is not either there. On any other firmware it is AJAZZ's "firmware
//! status": 1 makes AJAZZ's own driver stop and offer an update (8802 notes
//! §3.10), and anything but 0 closes the gate.
//!
//! Not every board of the family has every section ([`Section`]): one its
//! keyboard left unanswered is kept empty, is no reason to refuse the rest,
//! and is never written ([`AaSnapshot::lacks`]).

use super::UsbIdentity;
use kb_protocol::aa::effect::{self, AaEffect, EffectColor};
use kb_protocol::aa::info::{self, DeviceInfo};
use kb_protocol::aa::macros::{self, AaMacroEntry};
use kb_protocol::aa::{keymap, perkey};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Bytes stored as a lowercase hex string.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hex(pub Vec<u8>);

impl Hex {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Serialize for Hex {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut out = String::with_capacity(self.0.len() * 2);
        for b in &self.0 {
            out.push_str(&format!("{b:02x}"));
        }
        s.serialize_str(&out)
    }
}

impl<'de> Deserialize<'de> for Hex {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s.len() % 2 != 0 || !s.is_ascii() {
            return Err(serde::de::Error::custom("hex string of odd length"));
        }
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(serde::de::Error::custom))
            .collect::<Result<Vec<u8>, _>>()
            .map(Hex)
    }
}

/// The device information, field by field (for people reading a backup).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceRecord {
    pub rom_size: u8,
    /// Byte 1 ([`DeviceInfo::macro_space_flag`]); 0 in backups taken
    /// before it was recorded, as on firmware 769.
    #[serde(default)]
    pub macro_space_flag: u8,
    pub macro_space_size: u16,
    pub vid: u16,
    pub pid: u16,
    pub version: u16,
    pub sensor: u16,
    pub manufacturer: u16,
    pub product: u16,
    pub work_mode: u8,
    pub battery_level: u8,
    pub charge_status: u8,
    pub current_profile: u8,
    pub axis_info: u16,
    pub tft_max_frames: u16,
    pub gif_max_frames: u16,
    pub led_max_frames: u16,
    pub tft_direction: u8,
    pub rt_precision: u8,
    pub frame_version: u8,
    pub lighting_version: u8,
    pub firmware_status: u8,
    pub max_profile: u8,
    pub tft_color_byte_order: u8,
}

impl From<DeviceInfo> for DeviceRecord {
    fn from(i: DeviceInfo) -> Self {
        Self {
            rom_size: i.rom_size,
            macro_space_flag: i.macro_space_flag,
            macro_space_size: i.macro_space_size,
            vid: i.vid,
            pid: i.pid,
            version: i.version,
            sensor: i.sensor,
            manufacturer: i.manufacturer,
            product: i.product,
            work_mode: i.work_mode,
            battery_level: i.battery_level,
            charge_status: i.charge_status,
            current_profile: i.current_profile,
            axis_info: i.axis_info,
            tft_max_frames: i.tft_max_frames,
            gif_max_frames: i.gif_max_frames,
            led_max_frames: i.led_max_frames,
            tft_direction: i.tft_direction,
            rt_precision: i.rt_precision,
            frame_version: i.frame_version,
            lighting_version: i.lighting_version,
            firmware_status: i.firmware_status,
            max_profile: i.max_profile,
            tft_color_byte_order: i.tft_color_byte_order,
        }
    }
}

/// An effect colour and colour mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorRecord {
    pub color: [u8; 3],
    pub color_mode: u8,
}

impl From<EffectColor> for ColorRecord {
    fn from(c: EffectColor) -> Self {
        Self { color: c.color, color_mode: c.color_mode }
    }
}

impl From<ColorRecord> for EffectColor {
    fn from(c: ColorRecord) -> Self {
        Self { color: c.color, color_mode: c.color_mode }
    }
}

/// One stored macro: its slot, its address and its bytes (header and
/// entries).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroBlock {
    pub slot: u8,
    pub addr: u32,
    pub bytes: Hex,
}

/// A full read of the keyboard: device information, options, both keymap
/// layers and the factory Fn layer, the effect, the per-key table and the
/// macros, byte for byte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AaSnapshot {
    /// [`AaSnapshot::FORMAT`].
    pub format: u32,
    /// `10`: 48 bytes.
    pub info: Hex,
    /// The same, parsed.
    pub device: DeviceRecord,
    /// `11`: 56 bytes (never written back).
    pub options: Hex,
    /// `12`: 512 bytes.
    pub keymap: Hex,
    /// `16`: 512 bytes.
    pub fn_keymap: Hex,
    /// `1C`: 512 bytes (read only).
    pub default_fn: Hex,
    /// `13`: 16 bytes, as read back. The colour and colour mode in them
    /// are not reliable ([`effect::READBACK_QUIRK`]), nor is a mode of 0
    /// (modes 0, 20, 21 and 128 all read back so: [`Self::effect_mode`]).
    pub effect: Hex,
    /// The effect's colour and colour mode, when the driver knew them: it
    /// had written them itself, or the read-back was not the quirk. `None`
    /// = unknown; a restore then needs the colour from the caller.
    #[serde(default)]
    pub effect_color: Option<ColorRecord>,
    /// The effect mode when the read-back says 0 and the driver knew which
    /// mode that is (it wrote it, or the app's record said so): 0, 20, 21
    /// or 128. `None` with a read-back of 0: the keyboard was off or in one
    /// of the per-key modes, and nothing tells which.
    #[serde(default)]
    pub effect_mode: Option<u8>,
    /// `14`: 512 bytes.
    pub per_key: Hex,
    /// `15` addresses 0–399.
    pub macro_table: Hex,
    /// Every block the table points to.
    pub macro_blocks: Vec<MacroBlock>,
    /// `17`: 1,024 bytes, what magnetic switches are set to
    /// ([`kb_protocol::aa::magnetic`]). Never written back. Empty on every
    /// other keyboard, where the keyboard doesn't give them, and in backups
    /// from before 1.4.3.
    #[serde(default, skip_serializing_if = "Hex::is_empty")]
    pub magnetic: Hex,
}

/// A part of a full read some keyboards of the family do not have: their
/// firmware never answers the command that reads it. The maker's web driver
/// leaves the Fn layer, the lights or the macros out for such keyboards, and
/// goes on when only the factory Fn layer stays unanswered (an Epomaker
/// HE80, firmware 1.16, measured by its owner in December 2026).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// The Fn layer (`16`) or its factory state (`1C`): without the second,
    /// nothing tells which of its keys are the keyboard's own functions (a
    /// factory reset among them), so the layer is not changed.
    FnLayer,
    /// The effect (`13`) and the per-key table (`14`).
    Lights,
    /// The macros (`15`).
    Macros,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::FnLayer, Section::Lights, Section::Macros];
}

impl AaSnapshot {
    pub const FORMAT: u32 = 1;

    /// Whether the keyboard left `section` unanswered (it is empty here) or
    /// answered with something that is not what this driver knows
    /// ([`Self::strange`]): nothing of it is written.
    pub fn lacks(&self, section: Section) -> bool {
        let empty = match section {
            Section::FnLayer => self.fn_keymap.0.is_empty() || self.default_fn.0.is_empty(),
            Section::Lights => self.effect.0.is_empty() || self.per_key.0.is_empty(),
            Section::Macros => self.macro_table.0.is_empty(),
        };
        empty || self.strange(section)
    }

    /// Whether the answer for `section` is not the table this driver knows:
    /// a layer of entries nobody knows ([`STRANGE_SLOTS`]), or a macro that
    /// isn't where macros are. Read as none, the next save of macros would
    /// wipe one that may be real.
    pub fn strange(&self, section: Section) -> bool {
        match section {
            Section::FnLayer => is_strange(&self.fn_keymap.0) || is_strange(&self.default_fn.0),
            Section::Lights => false,
            Section::Macros => self.device_info().is_some_and(|i| {
                let mut why = Vec::new();
                if !self.macro_table.0.is_empty() {
                    macro_reasons(self, &i, &mut why);
                }
                !why.is_empty()
            }),
        }
    }

    pub fn device_info(&self) -> Option<DeviceInfo> {
        DeviceInfo::parse(&self.info.0).ok()
    }

    /// The effect as read back, with its mode as known
    /// ([`Self::effect_mode`]; the colour: [`Self::effect_color`]).
    pub fn effect(&self) -> Option<AaEffect> {
        let e = AaEffect::decode(&self.effect.0).ok()?;
        Some(AaEffect { mode: self.effect_mode.unwrap_or(e.mode), ..e })
    }

    /// Whether [`Self::effect`]'s mode is the keyboard's: the read-back was
    /// not 0, or the mode behind the 0 is known.
    pub fn effect_mode_known(&self) -> bool {
        self.effect_mode.is_some() || self.effect.0.first().is_some_and(|&m| m != 0)
    }

    /// The stored macros, slot by slot (100 slots; empty = none). A slot
    /// whose pointer leads nowhere ([`broken_macros`]) is empty.
    pub fn macros(&self) -> Vec<Vec<AaMacroEntry>> {
        let mut slots = vec![Vec::new(); macros::MAX_MACROS];
        for b in &self.macro_blocks {
            if let Some(s) = slots.get_mut(usize::from(b.slot)) {
                *s = macros::decode_entries(b.bytes.0.get(4..).unwrap_or_default());
            }
        }
        slots
    }
}

/// Highest macro address the driver reads, and the end of the memory a
/// macro write may reach ([`macros::area`]): what the keyboard reports
/// where it vouches for it (and on firmware 769), else the table and the
/// 512 bytes AJAZZ's WebHID driver writes. A block past it is a reason not
/// to write ([`check`]), so reads, the gate and writes agree on one memory.
pub(crate) fn macro_limit(info: &DeviceInfo) -> u64 {
    macros::area(info) as u64
}

/// Whether a block of `len` bytes at `addr` lies inside the macro memory
/// (no arithmetic can overflow).
pub(crate) fn block_fits(addr: u32, len: usize, limit: u64) -> bool {
    u64::from(addr) >= u64::from(macros::BLOCKS_AT) && u64::from(addr) + len as u64 <= limit
}

/// Macro slots (slot, address) a macro write that stopped part-way can
/// leave (the table goes first): a pointer into the table itself (below
/// [`macros::BLOCKS_AT`]) or to erased flash (a block header of `FF FF`).
/// They read as empty slots and are no reason to refuse writes: the next
/// macro save writes the whole image and repairs the table. Shown in the
/// log and the report.
///
/// A pointer past the macro memory is not among them: no write of the
/// driver leaves one (its pointers stay inside, and programming over a page
/// that was not erased only lowers a value), so it comes from another
/// format or a misread. It stays a reason ([`check`]): read as empty, the
/// first macro save would wipe macros that may be real.
pub fn broken_macros(s: &AaSnapshot) -> Vec<(u8, u32)> {
    let pointers = macros::pointers(&s.macro_table.0);
    pointers
        .iter()
        .enumerate()
        .filter(|&(_, &p)| !macros::is_none(p))
        .filter(|&(slot, &p)| {
            if p < u32::from(macros::BLOCKS_AT) {
                return true;
            }
            let block = s.macro_blocks.iter().find(|b| usize::from(b.slot) == slot && b.addr == p);
            block.is_some_and(|b| b.bytes.0.get(..2) == Some(&[0xFF, 0xFF][..]))
        })
        .map(|(slot, &p)| (slot as u8, p))
        .collect()
}

/// Highest brightness and speed a read may show (what is written stops at the
/// keyboard's own highest).
pub const READ_LEVEL_MAX: u8 = 6;

/// One reason the sanity gate gives: what is wrong, where (a section, a
/// slot, a macro) and the value found. [`Reason::kind`] names the kind, so
/// a report can group them; the text is [`std::fmt::Display`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// A section read is not the length it should be.
    Length {
        section: &'static str,
        got: usize,
        want: usize,
    },
    /// A backup of another format.
    Format {
        got: u32,
    },
    /// The parsed device information differs from its bytes (a backup).
    DeviceRecord,
    /// Neither the USB device's vendor id nor SONiX's.
    VendorId {
        got: u16,
        usb: u16,
    },
    ProductId {
        got: u16,
        usb: u16,
    },
    Version {
        got: u16,
        usb: u16,
    },
    /// Byte 32 of the device information is not 0 on a firmware other than
    /// 769: the keyboard waits for a firmware update.
    FirmwareStatus {
        status: u8,
    },
    /// A keymap slot holds a page this driver does not know.
    UnknownPage {
        layer: &'static str,
        slot: u8,
        page: u8,
    },
    EffectMode {
        mode: u8,
    },
    EffectLevels {
        brightness: u8,
        speed: u8,
    },
    EffectDirection {
        direction: u8,
        color_mode: u8,
    },
    /// The remembered effect colour mode is not 0 or 1 (a backup).
    RememberedColorMode {
        color_mode: u8,
    },
    /// The remembered mode behind a read-back of 0 is not one of those
    /// that read so, or the read-back is not 0 (a backup).
    RememberedMode {
        mode: u8,
        read: u8,
    },
    /// A macro block that does not hold what its header says, or a pointer
    /// past the macro memory; a pointer into the table or to erased flash
    /// is no reason ([`broken_macros`]).
    MacroBlock {
        slot: u8,
        addr: u32,
    },
    /// A stored block no table entry names (a backup).
    StrayBlock {
        slot: u8,
    },
}

/// The parts of a keyboard's answers a [`Reason`] is about.
pub const PARTS: [&str; 5] = ["identity", "keys", "macros", "light", "length"];

impl Reason {
    /// Which of [`PARTS`] it is about: all that usage data says of it.
    pub fn part(&self) -> &'static str {
        match self {
            Self::Length { .. } => "length",
            Self::Format { .. }
            | Self::DeviceRecord
            | Self::VendorId { .. }
            | Self::ProductId { .. }
            | Self::Version { .. }
            | Self::FirmwareStatus { .. } => "identity",
            Self::UnknownPage { .. } => "keys",
            Self::EffectMode { .. }
            | Self::EffectLevels { .. }
            | Self::EffectDirection { .. }
            | Self::RememberedColorMode { .. }
            | Self::RememberedMode { .. } => "light",
            Self::MacroBlock { .. } | Self::StrayBlock { .. } => "macros",
        }
    }

    /// The kind, for grouping (`"unknown-page"`, `"macro-block"` …).
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Length { .. } => "length",
            Self::Format { .. } => "format",
            Self::DeviceRecord => "device-record",
            Self::VendorId { .. } => "vendor-id",
            Self::ProductId { .. } => "product-id",
            Self::Version { .. } => "version",
            Self::FirmwareStatus { .. } => "firmware-status",
            Self::UnknownPage { .. } => "unknown-page",
            Self::EffectMode { .. } => "effect-mode",
            Self::EffectLevels { .. } => "effect-levels",
            Self::EffectDirection { .. } => "effect-direction",
            Self::RememberedColorMode { .. } => "remembered-colour-mode",
            Self::RememberedMode { .. } => "remembered-mode",
            Self::MacroBlock { .. } => "macro-block",
            Self::StrayBlock { .. } => "stray-block",
        }
    }
}

impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Length { section, got, want } => write!(f, "the {section} read is {got} bytes, expected {want}"),
            Self::Format { got } => write!(f, "backup format {got} is not {}", AaSnapshot::FORMAT),
            Self::DeviceRecord => write!(f, "the parsed device information does not match its bytes"),
            Self::VendorId { got, usb } => write!(f, "vendor id {got:04X}, but the USB device is {usb:04X}"),
            Self::ProductId { got, usb } => write!(f, "product id {got:04X}, but the USB device is {usb:04X}"),
            Self::Version { got, usb } => {
                write!(f, "firmware version {got:04X}, but the USB device reports {usb:04X}")
            }
            Self::FirmwareStatus { status } => write!(
                f,
                "the keyboard says it is waiting for a firmware update (device information byte 32 is {status}, \
                 not 0); AJAZZ's own software stops there too and offers the update"
            ),
            Self::UnknownPage { layer, slot, page } => {
                write!(f, "{layer} slot {slot}: unknown entry page 0x{page:02X}")
            }
            Self::EffectMode { mode } => write!(f, "unknown effect mode {mode}"),
            Self::EffectLevels { brightness, speed } => {
                write!(f, "effect brightness {brightness} / speed {speed} outside 0–{READ_LEVEL_MAX}")
            }
            Self::EffectDirection { direction, color_mode } => {
                write!(f, "effect direction {direction} / colour mode {color_mode}")
            }
            Self::RememberedColorMode { color_mode } => {
                write!(f, "the remembered effect colour mode {color_mode} is not 0 or 1")
            }
            Self::RememberedMode { mode, read } => {
                write!(f, "the remembered effect mode {mode} does not read back as {read}")
            }
            Self::MacroBlock { slot, addr } => {
                write!(f, "macro slot {slot} at address {addr} does not hold what its header says")
            }
            Self::StrayBlock { slot } => write!(f, "macro slot {slot}: a stored block is not in the table"),
        }
    }
}

/// The sanity gate: does this read look like the keyboard the driver
/// knows, on the cable with these USB ids? `Err` lists every reason not to
/// write to it ([`closing_reasons`], as text).
pub fn check(s: &AaSnapshot, usb: UsbIdentity) -> Result<(), Vec<String>> {
    let why = closing_reasons(s, usb);
    if why.is_empty() {
        Ok(())
    } else {
        Err(why.iter().map(ToString::to_string).collect())
    }
}

/// From so many entries of a page nobody knows on, a layer is not the table
/// this driver knows. Fewer are somebody else's entries: kept as they are,
/// like any the app can't show.
pub const STRANGE_SLOTS: usize = 8;

fn is_strange(layer: &[u8]) -> bool {
    layer.chunks_exact(4).filter(|e| !keymap::is_known_page(e[0])).count() >= STRANGE_SLOTS
}

/// The reasons not to write anything to the keyboard: it is another one, a
/// part of the read is missing, or its base layer is not the table this
/// driver knows. Whatever else looks odd costs its own part alone
/// ([`AaSnapshot::lacks`]), and the light costs nothing: what it reads as is
/// the firmware's own affair (the makers' programs go by it in no write).
pub fn closing_reasons(s: &AaSnapshot, usb: UsbIdentity) -> Vec<Reason> {
    let mut why = check_reasons(s, usb);
    let strange = is_strange(&s.keymap.0);
    why.retain(|r| match r {
        Reason::UnknownPage { layer, .. } => strange && *layer == BASE_LAYER,
        r => matches!(r.part(), "identity" | "length"),
    });
    why
}

const BASE_LAYER: &str = "base layer";

/// Everything in this read that looks odd, whether it closes something
/// ([`closing_reasons`]) or not: for the log and the report.
pub fn check_reasons(s: &AaSnapshot, usb: UsbIdentity) -> Vec<Reason> {
    let mut why = Vec::new();
    // Empty: the keyboard does not have it ([`AaSnapshot::lacks`]). A
    // keyboard known to have every section never gets here without one: its
    // read fails instead (`AaLayout::may_lack`).
    let lengths = [
        ("device information", s.info.0.len(), info::LEN, false),
        ("options", s.options.0.len(), 56, false),
        (BASE_LAYER, s.keymap.0.len(), keymap::LEN, false),
        ("Fn layer", s.fn_keymap.0.len(), keymap::LEN, true),
        ("factory Fn layer", s.default_fn.0.len(), keymap::LEN, true),
        ("effect", s.effect.0.len(), effect::LEN, true),
        ("per-key table", s.per_key.0.len(), perkey::LEN, true),
        ("macro table", s.macro_table.0.len(), macros::TABLE_LEN, true),
    ];
    for (section, got, want, may_lack) in lengths {
        if got != want && !(may_lack && got == 0) {
            why.push(Reason::Length { section, got, want });
        }
    }
    if s.format != AaSnapshot::FORMAT {
        why.push(Reason::Format { got: s.format });
    }
    if !why.is_empty() {
        return why;
    }

    let i = DeviceInfo::parse(&s.info.0).expect("length checked");
    if DeviceRecord::from(i) != s.device {
        why.push(Reason::DeviceRecord);
    }
    // Many keyboards of the family carry their brand's own vendor id.
    if !usb.names_vendor(i.vid) {
        why.push(Reason::VendorId { got: i.vid, usb: usb.vid });
    }
    if i.pid != usb.pid {
        why.push(Reason::ProductId { got: i.pid, usb: usb.pid });
    }
    if i.version != usb.release {
        why.push(Reason::Version { got: i.version, usb: usb.release });
    }
    // 769's byte 32 is a fixed 0 of its flash (§F.7): no field there.
    if i.firmware_status != 0 && !i.is_firmware_769() {
        why.push(Reason::FirmwareStatus { status: i.firmware_status });
    }

    for (layer, table) in [(BASE_LAYER, &s.keymap), ("Fn layer", &s.fn_keymap), ("factory Fn layer", &s.default_fn)] {
        if table.0.is_empty() {
            continue;
        }
        for slot in 0..keymap::SLOTS as u8 {
            let page = keymap::entry(&table.0, slot)[0];
            if !keymap::is_known_page(page) {
                why.push(Reason::UnknownPage { layer, slot, page });
            }
        }
    }

    if let Ok(e) = AaEffect::decode(&s.effect.0) {
        check_effect(s, &e, &mut why);
    }

    // The per-key table is not checked: all 00 and all FF are normal, and
    // an entry without its own index only leaves its LED dark.

    macro_reasons(s, &i, &mut why);
    why
}

/// What is odd about the macros: a pointer out of their memory, a block that
/// is not where the table says.
fn macro_reasons(s: &AaSnapshot, i: &DeviceInfo, why: &mut Vec<Reason>) {
    let limit = macro_limit(i);
    let broken = broken_macros(s);
    for (slot, &p) in macros::pointers(&s.macro_table.0).iter().enumerate() {
        if macros::is_none(p) || broken.contains(&(slot as u8, p)) {
            continue;
        }
        let block = s.macro_blocks.iter().find(|b| usize::from(b.slot) == slot && b.addr == p);
        let ok = block.is_some_and(|b| {
            b.bytes.0.len() >= 4
                && b.bytes.0.len() == 4 + 4 * macros::header_entries(&b.bytes.0)
                && block_fits(p, b.bytes.0.len(), limit)
        });
        if !ok {
            why.push(Reason::MacroBlock { slot: slot as u8, addr: p });
        }
    }
    let pointers = macros::pointers(&s.macro_table.0);
    for b in &s.macro_blocks {
        if pointers.get(usize::from(b.slot)) != Some(&b.addr) {
            why.push(Reason::StrayBlock { slot: b.slot });
        }
    }
}

/// The gate's look at the effect.
fn check_effect(s: &AaSnapshot, e: &AaEffect, why: &mut Vec<Reason>) {
    if !effect::is_known_mode(e.mode) {
        why.push(Reason::EffectMode { mode: e.mode });
    }
    // Levels other tools leave on this family (0–5 in the web hub and
    // AK980-Manager, 6 on some siblings) are plausible to read; an MK87 gave
    // 255 for 0. Writes stop at the keyboard's own highest. Off (mode 0) may
    // hold anything.
    let plausible = 0..=READ_LEVEL_MAX;
    if e.mode != 0 && (!plausible.contains(&e.brightness) || !plausible.contains(&e.speed)) {
        why.push(Reason::EffectLevels { brightness: e.brightness, speed: e.speed });
    }
    if e.direction > effect::MAX_DIRECTION || e.color_mode > 1 {
        why.push(Reason::EffectDirection { direction: e.direction, color_mode: e.color_mode });
    }
    if let Some(c) = s.effect_color.filter(|c| c.color_mode > 1) {
        why.push(Reason::RememberedColorMode { color_mode: c.color_mode });
    }
    if let Some(m) = s.effect_mode.filter(|&m| !effect::READS_AS_OFF.contains(&m) || e.mode != 0) {
        why.push(Reason::RememberedMode { mode: m, read: e.mode });
    }
}
