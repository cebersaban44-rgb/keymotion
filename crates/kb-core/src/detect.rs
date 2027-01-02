//! Turn raw HID collections and paired BLE devices into a list of keyboards.

use kb_devices::choices::Pick;
use kb_devices::names::{keyboard_of_receiver, keyboard_words};
use kb_devices::{
    catalogue, match_ble_name, match_interface, match_interfaces, Bus, Capability, ConnectionKind, InterfaceMatch,
    InterfaceProbe, InterfaceRole, ModeSpec, Model, Protocol, UsbIds,
};
use kb_transport::descriptor::array_top;
use kb_transport::hid::{self, HidInterface};
use serde::Serialize;
use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::sync::Mutex;

/// Usage page and usage of a keyboard's collections: its keys, and its
/// media keys (consumer control).
const KEYBOARD: (u16, u16) = (0x0001, 0x0006);
const CONSUMER: (u16, u16) = (0x000C, 0x0001);

/// Minimal view of a paired Bluetooth LE device, independent of the
/// platform module that produced it.
#[derive(Debug, Clone, Serialize)]
pub struct BlePeer {
    pub name: String,
    pub address: u64,
    pub address_text: String,
    pub connected: bool,
}

/// One physical keyboard in one connection mode.
#[derive(Debug, Clone)]
pub struct DetectedKeyboard {
    pub model: &'static Model,
    /// The model file's mode it matched: one of `model.modes`, of kind
    /// `connection`. It names the command family ([`Self::protocol`]).
    pub mode: &'static ModeSpec,
    pub connection: ConnectionKind,
    /// USB product string when the OS reports a meaningful one.
    pub product: Option<String>,
    /// Vendor command channel (wired or dongle).
    pub command: Option<HidInterface>,
    /// Vendor display channel (wired only).
    pub display: Option<HidInterface>,
    /// Number of standard HID collections (keyboard, consumer, mouse...).
    pub standard_collections: usize,
    /// Of those, the ones Windows takes its keys and its media keys from
    /// ([`Self::reach`]).
    typing: Vec<HidInterface>,
    /// Matching paired BLE device, for Bluetooth connections.
    pub ble: Option<BlePeer>,
    /// Firmware version (USB `bcdDevice`) of a keyboard on the cable. Over
    /// the receiver or Bluetooth the OS reports the receiver's or the radio's
    /// version instead, so it is left out there.
    pub firmware: Option<u16>,
    /// Vendor channels found per role: (command, display). Identical
    /// keyboards on the same connection share one entry, and each brings its
    /// own channels, so these tell how many there are.
    channels: (usize, usize),
}

/// How far the codes in a keyboard's own reports go, in the connection it
/// was found on: Windows drops a code past the end, so a key set to one does
/// nothing. A code up to the end is one Windows would take, not one the
/// keyboard was seen to send. `None`: not known.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Reach {
    /// The last key code (HID usage page 0x07): 0x65 on some keyboards,
    /// which leaves F13–F24 (0x68–0x73) out, 0xFF on others.
    pub key: Option<u16>,
    /// The last media key code (usage page 0x0C).
    pub media: Option<u16>,
}

/// Features this app drives in `kind`, out of what the model file says the
/// keyboard offers there: [`mode_capabilities`] of the first mode of `kind`.
pub fn app_capabilities(model: &Model, kind: ConnectionKind) -> Vec<Capability> {
    model.mode(kind).map(|mode| mode_capabilities(model, mode)).unwrap_or_default()
}

/// Features this app drives in `mode` (one of `model`'s), out of what the
/// model file says the keyboard offers there.
///
/// - USB: the command and screen channels. Keyboard options (sleep, key
///   response) on the keyboards whose maker's program offers them
///   ([`ModeSpec::settings`]). The "04 xx" firmware has no battery reading
///   over USB; the "AA" family reports the battery in its device
///   information.
/// - Bluetooth: no vendor channel; only the standard GATT battery service.
/// - 2.4 GHz receiver: what the feature registry offers there
///   ([`kb_features::offered`]): the battery reading, and the clock and the
///   lighting effect once each is verified over the receiver. Nothing else
///   the model file lists for the receiver is driven yet.
pub fn mode_capabilities(model: &Model, mode: &ModeSpec) -> Vec<Capability> {
    let family = model.protocol_of(mode).facts();
    mode.capabilities
        .iter()
        .copied()
        .filter(|c| match mode.kind {
            ConnectionKind::Usb => match c {
                Capability::Options => family.own_settings && mode.settings.is_some(),
                Capability::Battery => family.battery_on_cable,
                _ => true,
            },
            ConnectionKind::Bluetooth => *c == Capability::Battery,
            ConnectionKind::Dongle => kb_features::offered(*c, ConnectionKind::Dongle),
        })
        .collect()
}

impl DetectedKeyboard {
    /// Take `model` in place of this one's: the same one with the drawing the
    /// keyboard told of itself (`kb_devices::drawn`).
    pub fn redraw(&mut self, model: &'static Model) {
        let at = self.model.modes.iter().position(|m| std::ptr::eq(m, self.mode));
        let same = model.id == self.model.id && model.modes.len() == self.model.modes.len();
        if let Some(mode) = at.filter(|_| same).and_then(|at| model.modes.get(at)) {
            (self.model, self.mode) = (model, mode);
        }
    }

    /// Features usable right now: what the app drives in the detected mode,
    /// given the interfaces the OS actually exposed.
    pub fn capabilities(&self) -> Vec<Capability> {
        mode_capabilities(self.model, self.mode)
            .into_iter()
            .filter(|c| match c {
                // Read only while Windows sees the keyboard connected.
                Capability::Battery if self.connection == ConnectionKind::Bluetooth => {
                    self.ble.as_ref().is_some_and(|b| b.connected)
                }
                Capability::Screen => self.display.is_some(),
                _ => self.command.is_some(),
            })
            .collect()
    }

    /// The command family of the detected mode.
    pub fn protocol(&self) -> Protocol {
        self.model.protocol_of(self.mode)
    }

    /// What the app keys this keyboard's stored records by: the model id in
    /// the "04 xx" family, `"<model id>.aa"` in the "AA" family, whose key
    /// indices, tables and limits differ.
    pub fn record_id(&self) -> String {
        self.protocol().record_id(&self.model.id)
    }

    /// Stable identity for UI keys and change detection: the record id and
    /// the connection.
    pub fn key(&self) -> String {
        format!("{}:{:?}", self.record_id(), self.connection)
    }

    /// How far its key and media key codes go, by the report descriptors of
    /// its collections (`descriptor`, as [`classify`] takes it; nothing is
    /// sent to the keyboard). One that can't be read, or two that say
    /// different things, leave it not known.
    pub fn reach(&self, mut descriptor: impl FnMut(&HidInterface) -> Option<Vec<u8>>) -> Reach {
        let mut end = |collection: (u16, u16), codes: u16| -> Option<u16> {
            let mut said = None;
            for i in self.typing.iter().filter(|i| (i.usage_page, i.usage) == collection) {
                let Some(top) = array_top(&descriptor(i)?, codes) else { continue };
                if said.is_some_and(|s| s != top) {
                    return None;
                }
                said = Some(top);
            }
            said
        };
        Reach { key: end(KEYBOARD, 0x07), media: end(CONSUMER, 0x0C) }
    }

    /// How many physical keyboards stand behind this entry (at least one):
    /// every keyboard has one command and one display channel at most.
    pub fn units(&self) -> usize {
        self.channels.0.max(self.channels.1).max(1)
    }
}

/// Keyboards on the USB cable, counting identical ones separately. Writes
/// go to one keyboard; with more than one on the cable the app cannot tell
/// which one the user means, so it must not write at all.
pub fn wired_count(found: &[DetectedKeyboard]) -> usize {
    found.iter().filter(|k| k.connection == ConnectionKind::Usb).map(DetectedKeyboard::units).sum()
}

/// Group matching HID collections per (model, connection, command family)
/// and attach BLE peers.
///
/// Each collection goes to the first mode it matches: without the report
/// descriptors, two families behind the same IDs and name cannot be told
/// apart ([`classify`] reads them).
///
/// Placeholder product strings that some Bluetooth stacks report
/// ("Model_Number") are dropped.
pub fn detect(interfaces: &[HidInterface], ble: &[BlePeer]) -> Vec<DetectedKeyboard> {
    let Ok(models) = catalogue() else {
        tracing::error!("embedded model catalogue failed to parse");
        return Vec::new();
    };
    detect_among(interfaces, ble, models)
}

fn detect_among(interfaces: &[HidInterface], ble: &[BlePeer], models: &'static [Model]) -> Vec<DetectedKeyboard> {
    let interfaces = &*without_bluetooth_mice(interfaces, ble, models);
    // Without the layouts, a name Windows stored proves nothing (`classify`
    // checks such a keyboard further).
    let chosen: Vec<_> =
        interfaces.iter().map(|i| if i.product_stored { None } else { match_interface(models, &probe(i)) }).collect();
    group(interfaces, &chosen, ble, models)
}

/// One keyboard family: model id, connection and command family. Detected
/// keyboards are grouped by it; [`classify`] judges layouts per family and
/// USB IDs.
type Family<'m> = (&'m str, ConnectionKind, Protocol);

fn family<'m>(m: &InterfaceMatch<'m>) -> Family<'m> {
    (m.model.id.as_str(), m.mode.kind, m.protocol)
}

/// Build the keyboards from the mode chosen for each collection (`chosen`,
/// same order as `interfaces`; `None` leaves the collection out) and attach
/// BLE peers.
fn group(
    interfaces: &[HidInterface],
    chosen: &[Option<InterfaceMatch<'static>>],
    ble: &[BlePeer],
    models: &'static [Model],
) -> Vec<DetectedKeyboard> {
    let mut out: Vec<DetectedKeyboard> = Vec::new();

    for (iface, m) in interfaces.iter().zip(chosen) {
        let Some(m) = m else { continue };
        let idx = match out
            .iter()
            .position(|k| k.model.id == m.model.id && k.connection == m.mode.kind && k.protocol() == m.protocol)
        {
            Some(i) => i,
            None => {
                out.push(DetectedKeyboard {
                    model: m.model,
                    mode: m.mode,
                    connection: m.mode.kind,
                    product: iface.product.clone().filter(|p| is_meaningful_product(p)),
                    command: None,
                    display: None,
                    standard_collections: 0,
                    typing: Vec::new(),
                    ble: None,
                    firmware: (m.mode.kind == ConnectionKind::Usb).then_some(iface.release),
                    channels: (0, 0),
                });
                out.len() - 1
            }
        };
        let k = &mut out[idx];
        match m.role {
            InterfaceRole::Command => {
                k.command = Some(iface.clone());
                k.channels.0 += 1;
            }
            InterfaceRole::Display => {
                k.display = Some(iface.clone());
                k.channels.1 += 1;
            }
            InterfaceRole::Standard => {
                k.standard_collections += 1;
                if [KEYBOARD, CONSUMER].contains(&(iface.usage_page, iface.usage)) {
                    k.typing.push(iface.clone());
                }
            }
        }
    }

    // A paired keyboard is listed whether or not Windows sees it connected:
    // on another channel, asleep or off it says so (`KeyboardInfo::
    // ble_connected`). Windows lists its HID collections only while it is
    // connected (measured 2026-12-12), so the paired entry is all there is.
    for peer in ble {
        let Some((model, mode)) = match_ble_name(models, &peer.name) else { continue };
        if let Some(k) = out.iter_mut().find(|k| k.model.id == model.id && k.connection == ConnectionKind::Bluetooth) {
            // Several channels of the keyboard paired with this PC
            // ("AK980 PRO-1", "-2"): the connected one tells.
            if k.ble.as_ref().is_none_or(|b| !b.connected) {
                k.ble = Some(peer.clone());
            }
        } else {
            out.push(DetectedKeyboard {
                model,
                mode,
                connection: ConnectionKind::Bluetooth,
                product: None,
                command: None,
                display: None,
                standard_collections: 0,
                typing: Vec::new(),
                ble: Some(peer.clone()),
                firmware: None,
                channels: (0, 0),
            });
        }
    }

    out.sort_by_key(|k| (k.model.id.clone(), k.connection as u8, k.protocol()));
    out
}

fn is_meaningful_product(p: &str) -> bool {
    let p = p.trim();
    !p.is_empty() && !p.eq_ignore_ascii_case("Model_Number") && !p.eq_ignore_ascii_case("Model Number")
}

/// SONiX's USB vendor id, which AJAZZ keyboards carry.
pub const SONIX_VID: u16 = 0x0C45;

/// A keyboard that looks like a SONiX or AJAZZ one but matches no model
/// file: the app can't drive it, and the user can ask for support.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownKeyboard {
    pub vid: u16,
    pub pid: u16,
    pub bus: hid::Bus,
    pub release: u16,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    /// Its HID collections (usage page, usage, USB interface number), in
    /// the order the OS lists them.
    pub collections: Vec<(u16, u16, i32)>,
    /// The OS paths of those collections, same order (for reading their
    /// descriptors; never shown or sent).
    pub paths: Vec<String>,
    /// It is a 2.4 GHz receiver ([`looks_like_receiver`]): the keyboard it
    /// came with has to be on the cable.
    pub receiver: bool,
    /// The command family its command channel is of, by the channel's usage
    /// and layout and, for a family that is not any maker's, by its USB ids
    /// (`Facts::usb_ids`). `None` for one we don't know, for a receiver, and
    /// for a SONiX "AA" board: it is listed anyway, and its layouts are read
    /// when needed.
    pub speaks: Option<Protocol>,
    /// It speaks a command family we know and is also among the keyboards
    /// the app drives, by the model made for it ([`kb_devices::family`]):
    /// its light effects can be tried. The rest waits for its details.
    pub family: bool,
    /// The app knows it, but nobody has tried it, and one it was tried on
    /// is on the cable too: only that one is driven. Its name in the model
    /// catalogue.
    pub waiting: Option<&'static str>,
}

impl UnknownKeyboard {
    /// Stable identity: ids and bus.
    pub fn key(&self) -> String {
        let bus = match self.bus {
            hid::Bus::Usb => "usb",
            hid::Bus::Bluetooth => "bluetooth",
            hid::Bus::Other => "other",
        };
        format!("{:04X}:{:04X}:{bus}", self.vid, self.pid)
    }

    /// The OS paths of the command channels it [`Self::speaks`] on: one for
    /// each keyboard with these ids and this name that is on the cable. They
    /// are one entry here, and nothing tells them apart.
    pub fn command_paths(&self) -> impl Iterator<Item = &str> {
        self.collections.iter().zip(&self.paths).filter_map(move |(&(page, usage, _), path)| {
            let speaks = self.speaks?;
            (crate::shape::command_usage(page, usage) == Some(speaks)).then_some(path.as_str())
        })
    }

    /// The first of [`Self::command_paths`].
    pub fn command_path(&self) -> Option<&str> {
        self.command_paths().next()
    }

    /// The name to show: the product string, else the maker's.
    pub fn name(&self) -> Option<&str> {
        self.product
            .as_deref()
            .filter(|p| is_meaningful_product(p))
            .or(self.manufacturer.as_deref())
            .map(str::trim)
            .filter(|n| !n.is_empty())
    }

    /// The keyboard this receiver came with, when its name says one the app
    /// knows ("AJAZZ AK820 MAX 2.4G"). Most say only "2.4G Dongle".
    pub fn receiver_of(&self) -> Option<&'static str> {
        self.product.as_deref().filter(|_| self.receiver).and_then(keyboard_of_receiver)
    }
}

/// The two vendor channels a 2.4 GHz receiver has, whatever ids and name it
/// carries: SONiX's receivers and HFD's, which all eleven receivers in
/// owners' reports are. Both together: `FF60/0061` alone is also where QMK
/// and VIA keyboards take their commands (the AJAZZ AK35I of report 79).
const RECEIVER_CHANNELS: [[(u16, u16); 2]; 2] =
    [[(0xFF60, 0x0061), (0xFF59, 0x0061)], [(0xFF70, 0x0071), (0xFF80, 0x0001)]];

/// Whether a device with the collections `has` says it has is a receiver by
/// its channels.
fn receiver_shaped(has: impl Fn((u16, u16)) -> bool) -> bool {
    RECEIVER_CHANNELS.iter().any(|pair| pair.iter().all(|&channel| has(channel)))
}

/// Whether an unknown device is a 2.4 GHz receiver rather than a keyboard:
/// by its channels, by one of SONiX's receiver ids (`0C45:FEF9` to `FEFE`;
/// `FE11` and `FE12`, the GK20 Pro's in its maker's web driver), or by
/// "Dongle", "2.4G" or "Receiver" in its name, in any case and spacing.
/// Never one on Bluetooth: receivers sit on USB.
fn looks_like_receiver(k: &UnknownKeyboard) -> bool {
    if k.bus == hid::Bus::Bluetooth {
        return false;
    }
    let ids = k.vid == SONIX_VID && matches!(k.pid, 0xFEF9..=0xFEFE | 0xFE11 | 0xFE12);
    let channels = receiver_shaped(|(page, usage)| k.collections.iter().any(|c| (c.0, c.1) == (page, usage)));
    let name: String = k.name().unwrap_or_default().to_lowercase().split_whitespace().collect();
    ids || channels || ["dongle", "2.4g", "receiver"].iter().any(|w| name.contains(w))
}

/// Names AJAZZ gives its keyboards, besides "AJAZZ" itself: some boards
/// carry another maker's USB ids (the AK650 and AF82 report Apple's
/// `05AC:024F`) and only their name tells (plan Konu 3.3).
pub const AJAZZ_NAMES: &[&str] =
    &["ajazz", "ak650", "ak680", "ak820", "ak870", "ak980", "ak992", "aks075", "mk87", "sk98"];

/// Whether a USB product or maker string is one of AJAZZ's.
fn names_ajazz(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    AJAZZ_NAMES.iter().any(|n| s.contains(n))
}

/// Whether a product string is one of AJAZZ's mice ("AJAZZ AJ139 V2 MC"):
/// "AJ" and a number of three digits. A gaming mouse has a keyboard
/// collection too, for its side buttons.
fn names_ajazz_mouse(s: &str) -> bool {
    s.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
        let w = w.as_bytes();
        w.len() == 5 && w[..2].eq_ignore_ascii_case(b"aj") && w[2..].iter().all(u8::is_ascii_digit)
    })
}

/// Whether a name says that the device is a mouse. Not when it names a
/// keyboard as well, whatever else it says: "AK" and a number, or the name of
/// one of `models`.
fn says_mouse(name: &str, models: &[Model]) -> bool {
    let lower = name.to_lowercase();
    if !(lower.contains("mouse") || names_ajazz_mouse(name)) || lower.contains("keyboard") {
        return false;
    }
    let ak = |w: &str| w.strip_prefix("ak").is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()));
    let named = |known: &str| known.len() >= 4 && lower.contains(&known.to_lowercase());
    let known = |m: &Model| {
        let over_bluetooth = m.modes.iter().filter_map(|q| q.ble_name_prefix.as_deref()).any(named);
        over_bluetooth || keyboard_words(&m.name).is_some_and(|n| named(&n))
    };
    !lower.split(|c: char| !c.is_ascii_alphanumeric()).any(ak) && !models.iter().any(known)
}

/// The address in the path of a Bluetooth LE device's HID collection, as
/// Windows writes it:
/// `\\?\HID#{00001812-…}_Dev_VID&010c45_PID&fefe_REV&0138_001122334455&Col01#…`
fn bluetooth_address(path: &str) -> Option<u64> {
    let hex = |p: &&str| p.len() == 12 && p.bytes().all(|b| b.is_ascii_hexdigit());
    u64::from_str_radix(path.split(['_', '&', '#']).find(hex)?, 16).ok()
}

/// `interfaces` without the mice on Bluetooth. SONiX's radio is in mice too,
/// with the keyboards' ids ("BT5.0MOUSE2" on `0C45:FEFE`, report 121). Their
/// collections give no name there; the paired device they belong to does.
fn without_bluetooth_mice<'a>(
    interfaces: &'a [HidInterface],
    ble: &[BlePeer],
    models: &[Model],
) -> Cow<'a, [HidInterface]> {
    let mouse = |i: &HidInterface| {
        if i.bus != hid::Bus::Bluetooth {
            return false;
        }
        let paired = bluetooth_address(&i.path).and_then(|a| ble.iter().find(|p| p.address == a));
        let mut names = [i.product.as_deref(), paired.map(|p| p.name.as_str())].into_iter().flatten();
        names.any(|n| says_mouse(n, models))
    };
    let (mice, others): (Vec<&HidInterface>, Vec<&HidInterface>) = interfaces.iter().partition(|&i| mouse(i));
    if mice.is_empty() {
        return Cow::Borrowed(interfaces);
    }
    mice.iter().for_each(|i| tell_once(i.vid, i.pid));
    others.into_iter().cloned().collect()
}

/// Say in the log that a mouse is left out: once, every look finds it again.
/// By its ids: its name is its owner's.
fn tell_once(vid: u16, pid: u16) {
    static TOLD: Mutex<BTreeSet<(u16, u16)>> = Mutex::new(BTreeSet::new());
    if TOLD.lock().is_ok_and(|mut told| told.insert((vid, pid))) {
        let ids = format!("{vid:04X}:{pid:04X}");
        tracing::info!(%ids, "a mouse on Bluetooth, left out of the keyboards");
    }
}

/// Whether a device is a mouse, or a mouse's receiver, by its first
/// interface: a pointer there and the keyboard, for its side buttons, on
/// another ("AJAZZ 2.4G" on 3151:504B, 3151:402D and A8A5:2255 in owners'
/// reports). A keyboard starts with its keyboard, and SONiX's receivers,
/// which keyboards come with, are left to the user.
fn is_mouse(k: &UnknownKeyboard) -> bool {
    let first = |usage| k.collections.contains(&(0x0001, usage, 0));
    k.bus == hid::Bus::Usb && k.vid != SONIX_VID && first(0x0002) && !first(0x0006)
}

/// Keyboards that look like SONiX or AJAZZ ones (SONiX's vendor id, or
/// "AJAZZ" in their names) but match no model, and the 2.4 GHz receivers of
/// such keyboards, which carry other makers' ids too (AULA's and EPOMAKER's
/// come on Apple's `05AC:024F` and say "2.4G Dongle"). Only devices with a
/// standard keyboard collection count, so a SONiX webcam's buttons don't.
pub fn unknown_keyboards(interfaces: &[HidInterface]) -> Vec<UnknownKeyboard> {
    let Ok(models) = catalogue() else { return Vec::new() };
    let status: Vec<Status> = interfaces
        .iter()
        .map(|i| match match_interface(models, &probe(i)) {
            Some(_) => Status::Driven,
            None => Status::Unmatched,
        })
        .collect();
    unknown_among(interfaces, &status, &[])
}

/// How one HID collection relates to the model catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    /// Part of a keyboard the app drives.
    Driven,
    /// Its IDs and name match a model, but every family that could own it
    /// was rejected by a report layout.
    Rejected,
    /// No model matches it.
    Unmatched,
}

/// The keyboards among `interfaces` the app does not drive; `status` says
/// how each collection (same order) matched the catalogue, `family` the USB
/// ids of boards whose command channel is one of ours by its layout.
fn unknown_among(interfaces: &[HidInterface], status: &[Status], family: &[(u16, u16)]) -> Vec<UnknownKeyboard> {
    let named = |s: &Option<String>| s.as_deref().is_some_and(names_ajazz);
    let mouse = |s: &Option<String>| s.as_deref().is_some_and(names_ajazz_mouse);
    let one =
        |a: &HidInterface, b: &HidInterface| (a.vid, a.pid, a.bus, &a.product) == (b.vid, b.pid, b.bus, &b.product);
    let receiver = |a: &HidInterface| {
        let has = |channel| interfaces.iter().any(|b| one(a, b) && (b.usage_page, b.usage) == channel);
        a.bus == hid::Bus::Usb && receiver_shaped(has)
    };
    // Each keyboard, and whether it matched a model whose shape it lacks:
    // that one is a keyboard for sure, keyboard collection or not.
    let mut out: Vec<(UnknownKeyboard, bool)> = Vec::new();
    for (iface, status) in interfaces.iter().zip(status) {
        let rejected_model = match status {
            Status::Rejected => true,
            Status::Driven => continue,
            Status::Unmatched => false,
        };
        if !rejected_model {
            let ours = iface.bus == hid::Bus::Usb && family.contains(&(iface.vid, iface.pid));
            let maker =
                || iface.vid == SONIX_VID || named(&iface.product) || named(&iface.manufacturer) || receiver(iface);
            if !ours && (mouse(&iface.product) || !maker()) {
                continue;
            }
        }
        let same = |k: &UnknownKeyboard| {
            k.vid == iface.vid && k.pid == iface.pid && k.bus == iface.bus && k.product == iface.product
        };
        let (k, known) = match out.iter().position(|(k, _)| same(k)) {
            Some(i) => &mut out[i],
            None => {
                out.push((
                    UnknownKeyboard {
                        vid: iface.vid,
                        pid: iface.pid,
                        bus: iface.bus,
                        release: iface.release,
                        manufacturer: iface.manufacturer.clone(),
                        product: iface.product.clone(),
                        collections: Vec::new(),
                        paths: Vec::new(),
                        receiver: false,
                        speaks: None,
                        family: false,
                        waiting: None,
                    },
                    false,
                ));
                out.last_mut().expect("just pushed")
            }
        };
        *known |= rejected_model;
        k.collections.push((iface.usage_page, iface.usage, iface.interface_number));
        k.paths.push(iface.path.clone());
    }
    // Generic desktop (0x01), keyboard (0x06).
    let has = |k: &UnknownKeyboard, page: u16, usage: u16| k.collections.iter().any(|c| (c.0, c.1) == (page, usage));
    let mut out: Vec<UnknownKeyboard> = out
        .into_iter()
        .filter(|(k, known)| *known || has(k, 0x0001, 0x0006))
        // Some receivers start with a pointer too: their channels tell.
        .filter(|(k, known)| *known || !is_mouse(k) || receiver_shaped(|(page, usage)| has(k, page, usage)))
        .map(|(k, _)| UnknownKeyboard { receiver: looks_like_receiver(&k), ..k })
        .collect();
    out.sort_by_key(UnknownKeyboard::key);
    out
}

/// What the app can drive, and what it can only offer "Request support" for.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub keyboards: Vec<DetectedKeyboard>,
    pub unknown: Vec<UnknownKeyboard>,
}

/// [`detect`] and [`unknown_keyboards`] in one go, with the vendor channels
/// of every keyboard on the cable checked against its command family's
/// report layout ([`crate::shape`]).
///
/// Other boards share the AK980 PRO's IDs, and some could share its name
/// too (another firmware, another command family). One whose command or
/// screen channel has another layout is not that mode of the model: nothing
/// may be sent to it. When the model lists a mode of another family behind
/// the same IDs and name, and the channels have that family's layout, it is
/// that mode; otherwise it is listed with the unknown keyboards, where the
/// user can ask for support, instead of as a keyboard every action fails on.
///
/// Families are judged one by one (model, connection, command family, USB
/// IDs): a channel whose layout does not fit, or a channel of another of
/// the model's families with that family's layout, rejects that family
/// behind those IDs only, never another family of the same model. Each
/// collection then goes to a family that could own it: a cable family when
/// its IDs and name match one (never a receiver mode with the same IDs),
/// not rejected, with the most channels whose layout fits, the first in
/// the model files on a tie.
///
/// A keyboard that gave no name when asked, but whose name Windows stored
/// when it was plugged in (`HidInterface::product_stored`), is that model
/// only when it is there in full: a standard keyboard collection, and a
/// command or screen channel whose layout was read and fits. A bootloader
/// can keep the keyboard's IDs, and maybe the stored name, but not those.
///
/// Boards of the two command families under other makers' IDs (AULA's,
/// MSI's, Apple's) are found by their command channel's layout
/// ([`crate::shape::command_family`]) and listed with the unknown keyboards.
/// One of the "04 xx" family that gives its name is driven too, by a model
/// made for it ([`kb_devices::family`]), for what needs no key layout.
///
/// `descriptor` gives a collection's report descriptor, as the OS keeps it
/// (reading it sends nothing to the keyboard). `None` (it could not be
/// read) leaves the keyboard as found, in the first family that matches:
/// opening the channel checks the layout again before anything is sent.
pub fn classify(
    interfaces: &[HidInterface],
    ble: &[BlePeer],
    descriptor: impl FnMut(&HidInterface) -> Option<Vec<u8>>,
) -> Found {
    classify_chosen(interfaces, ble, &[], false, descriptor)
}

/// [`classify`], with the keyboards the user said theirs are
/// ([`kb_devices::choices`]): one of them is a candidate like a match by
/// name, and its channels must have its family's layout all the same.
pub fn classify_chosen(
    interfaces: &[HidInterface],
    ble: &[BlePeer],
    chosen: &[Pick],
    radio: bool,
    descriptor: impl FnMut(&HidInterface) -> Option<Vec<u8>>,
) -> Found {
    let Ok(models) = catalogue() else {
        tracing::error!("embedded model catalogue failed to parse");
        return Found::default();
    };
    classify_with(interfaces, ble, models, chosen, radio, descriptor)
}

#[cfg(test)]
fn classify_among(
    interfaces: &[HidInterface],
    ble: &[BlePeer],
    models: &'static [Model],
    picked: &[Pick],
    descriptor: impl FnMut(&HidInterface) -> Option<Vec<u8>>,
) -> Found {
    classify_with(interfaces, ble, models, picked, false, descriptor)
}

fn classify_with(
    interfaces: &[HidInterface],
    ble: &[BlePeer],
    models: &'static [Model],
    picked: &[Pick],
    radio: bool,
    mut descriptor: impl FnMut(&HidInterface) -> Option<Vec<u8>>,
) -> Found {
    let interfaces = &*without_bluetooth_mice(interfaces, ble, models);
    /// What the cable's vendor channels say about one family.
    #[derive(Default)]
    struct Verdict {
        rejected: bool,
        /// Channels whose layout was read and fits.
        fitting: usize,
        /// Known only by the name Windows stored, and not there in full.
        unproven: bool,
    }
    // A family is judged per USB ID: boards with other IDs never share a
    // collection with it.
    type Judged = (Family<'static>, u16, u16);
    let judged = |m: &InterfaceMatch<'static>| -> Judged { (family(m), m.mode.vid, m.mode.pid) };
    let candidates: Vec<Vec<InterfaceMatch<'static>>> = interfaces
        .iter()
        .map(|i| {
            let mut c = match_interfaces(models, &probe(i));
            c.extend(picked.iter().filter_map(|&p| kb_devices::choices::match_chosen(p, &probe(i))));
            c
        })
        .collect();
    let mut verdicts: Vec<(Judged, Verdict)> = Vec::new();
    for m in candidates.iter().flatten() {
        if !verdicts.iter().any(|(k, _)| *k == judged(m)) {
            verdicts.push((judged(m), Verdict::default()));
        }
    }
    let at = |verdicts: &[(Judged, Verdict)], m: &InterfaceMatch<'static>| {
        verdicts.iter().position(|(k, _)| *k == judged(m)).expect("every candidate has a verdict")
    };

    // Collections whose layout was read: a vendor channel of some family.
    let mut judged_channel = vec![false; interfaces.len()];
    // Screen channels of the makers' list with a layout of their own: the
    // AK820 MAX's (`0C45:80B1`, reports of December 2026) takes 4096 bytes
    // without the "AA" header and answers nothing. The rest of such a
    // keyboard speaks "AA"; its screen is left alone.
    let mut other_screen = vec![false; interfaces.len()];
    for (i, (iface, candidates)) in interfaces.iter().zip(&candidates).enumerate() {
        // Only the cable's vendor channels have a layout to check: nothing
        // is sent to the receiver or over Bluetooth yet.
        let usb: Vec<&InterfaceMatch<'static>> =
            candidates.iter().filter(|m| m.mode.kind == ConnectionKind::Usb).collect();
        let is_channel = usb.iter().any(|m| m.role != InterfaceRole::Standard);
        if !is_channel || usb.iter().all(|m| verdicts[at(&verdicts, m)].1.rejected) {
            continue;
        }
        let Some(desc) = descriptor(iface) else { continue };
        judged_channel[i] = true;
        for m in &usb {
            let fits = if m.role == InterfaceRole::Standard {
                // Not a channel of this family, but maybe one of another
                // family of the same model: a board that carries it, with
                // that family's layout, is not purely this family.
                !usb.iter().any(|o| {
                    o.model.id == m.model.id
                        && o.protocol != m.protocol
                        && o.role != InterfaceRole::Standard
                        && crate::shape::fits(o.protocol, o.role, &desc)
                })
            } else {
                crate::shape::fits(m.protocol, m.role, &desc)
            };
            let from_list = m.model.listed() || m.model.by_choice;
            if !fits && from_list && (m.protocol, m.role) == (Protocol::AjazzAa, InterfaceRole::Display) {
                other_screen[i] = true;
                continue;
            }
            let i = at(&verdicts, m);
            let v = &mut verdicts[i].1;
            if fits {
                v.fitting += usize::from(m.role != InterfaceRole::Standard);
            } else if !v.rejected {
                // Every enumeration finds it again; the app logs the change.
                tracing::debug!(
                    model = %m.model.id,
                    protocol = %m.protocol,
                    usage_page = format_args!("{:04X}", iface.usage_page),
                    shape = ?crate::shape::report_shape(&desc),
                    "name matches, report layout does not: this family is ruled out"
                );
                v.rejected = true;
            }
        }
    }

    for (key, v) in &mut verdicts {
        let of_family = || {
            interfaces.iter().zip(&candidates).filter_map(|(i, c)| c.iter().find(|m| judged(m) == *key).map(|m| (i, m)))
        };
        if of_family().any(|(i, _)| i.product_stored) {
            let types = of_family().any(|(i, _)| (i.usage_page, i.usage) == (0x0001, 0x0006));
            // A receiver's layout is not read: its command channel has to
            // be there.
            let channel = match key.0 .1 {
                ConnectionKind::Usb => v.fitting > 0,
                _ => of_family().any(|(_, m)| m.role == InterfaceRole::Command),
            };
            v.unproven = !(types && channel);
        }
    }

    // Boards of our families the ids and names say nothing about, with the
    // model made for the ones that can be driven without a model file.
    let mut family_boards: Vec<FamilyBoard> = Vec::new();
    // A board is of the first family found on it, in whatever order Windows
    // lists its channels: the one its ids are known for, then the two that
    // come under any ids, then one that comes under other ids.
    let turn = |i: &HidInterface| {
        crate::shape::command_usage(i.usage_page, i.usage).map(|p| match p.facts().usb_ids {
            UsbIds::Any => 1,
            ids => 2 * u8::from(!ids.has(i.vid, i.pid)),
        })
    };
    let mut in_turn: Vec<_> = interfaces.iter().zip(&candidates).collect();
    in_turn.sort_by_key(|(i, _)| turn(i));
    for (iface, c) in in_turn {
        let ids = (iface.vid, iface.pid);
        let name = iface.product.as_deref().filter(|p| is_meaningful_product(p));
        // A SONiX board without a name may be in its bootloader: it is
        // listed as it is, and nothing about it is read.
        let candidate = iface.bus == hid::Bus::Usb && (iface.vid != SONIX_VID || name.is_some());
        let ours = |p: Protocol| p.facts().usb_ids.has(iface.vid, iface.pid);
        let channel = match crate::shape::command_usage(iface.usage_page, iface.usage) {
            Some(Protocol::SonixFf13) => true,
            // An "AA" board needs its model file to be driven; one with
            // SONiX's ids is listed anyway, so its layout has nothing to add.
            Some(Protocol::AjazzAa) => iface.vid != SONIX_VID,
            // Not even its layout is read on a keyboard of another maker.
            // All of these gave their name in owners' reports; one that
            // doesn't may be in its bootloader.
            Some(p @ (Protocol::ShinetekFf02 | Protocol::ShinetekFf01 | Protocol::SparkLink)) => {
                (ours(p) || !c.is_empty()) && name.is_some() && !iface.product_stored
            }
            None => false,
        };
        if !candidate || !channel || family_boards.iter().any(|b| b.ids == ids) {
            continue;
        }
        let Some(desc) = descriptor(iface) else { continue };
        let Some(protocol) = crate::shape::command_family(iface.usage_page, iface.usage, &desc) else { continue };
        // One the ids and name do say something about has a model, unless
        // the makers' list knows only its version for the other family (the
        // AULA S75 Pro is sold with both): then this one is a board like
        // any other.
        let known = |m: &InterfaceMatch<'static>| {
            !m.model.listed() || m.protocol == protocol || verdicts[at(&verdicts, m)].1.unproven
        };
        // A channel of a family that is not for these ids says nothing on a
        // listed keyboard that has one of its own, whatever that one's layout
        // is. Without any, this is not the listed keyboard (AULA is said to
        // sell an F104ProV2 on SparkLink's chip under the ids of the "AA"
        // one).
        let own = || {
            interfaces.iter().filter(|i| i.bus == hid::Bus::Usb && (i.vid, i.pid) == ids).any(|i| {
                crate::shape::command_usage(i.usage_page, i.usage).is_some_and(|p| p.facts().usb_ids == UsbIds::Any)
            })
        };
        if c.iter().any(known) || (!c.is_empty() && !ours(protocol) && own()) {
            continue;
        }
        let speaks = ours(protocol).then_some(protocol);
        let mut board = FamilyBoard { ids, name: name.map(str::to_owned), protocol, speaks, model: None };
        let (mut screen, mut types) = (false, false);
        for i in interfaces.iter().filter(|i| board.has(i)) {
            types |= (i.usage_page, i.usage) == (0x0001, 0x0006);
            // The "04 xx" family's screen channel; the "AA" family's
            // commands use the same usage, in another layout.
            if (i.usage_page, i.usage) == (0xFF68, 0x0061) {
                screen |= descriptor(i).is_some_and(|d| crate::shape::is_display_shape(&d));
            }
        }
        if let (true, Some(product)) = (types, name) {
            let (vid, pid) = ids;
            board.model = kb_devices::family::model(kb_devices::family::Board { protocol, vid, pid, product, screen });
        }
        family_boards.push(board);
    }

    let verdict = |m: &InterfaceMatch<'static>| &verdicts[at(&verdicts, m)].1;
    let mut chosen: Vec<Option<InterfaceMatch<'static>>> = Vec::with_capacity(interfaces.len());
    let mut status: Vec<Status> = Vec::with_capacity(interfaces.len());
    let read = judged_channel.iter().zip(&other_screen);
    for ((iface, c), (&judged, &other_screen)) in interfaces.iter().zip(&candidates).zip(read) {
        // A collection whose IDs and name match a cable mode belongs to a
        // cable mode or to none: a receiver mode behind the same IDs is
        // never the fallback for a rejected cable family.
        let cable = c.iter().any(|m| m.mode.kind == ConnectionKind::Usb);
        // `min_by_key` keeps the first of equals: the model file's order.
        let pick = c
            .iter()
            .filter(|m| !cable || m.mode.kind == ConnectionKind::Usb)
            // Its command channel is another family's.
            .filter(|m| !(m.model.listed() && family_boards.iter().any(|b| b.has(iface) && b.protocol != m.protocol)))
            .filter(|m| !verdict(m).rejected && !verdict(m).unproven)
            // A vendor channel whose layout was read is not another family's
            // plain collection unless that family has a channel that fits:
            // a "04 xx" command channel with the wrong layout does not make
            // an "AA" keyboard without channels appear.
            .filter(|m| !judged || m.role != InterfaceRole::Standard || verdict(m).fitting > 0)
            .min_by_key(|m| Reverse(verdict(m).fitting))
            .copied()
            .map(|m| if other_screen { InterfaceMatch { role: InterfaceRole::Standard, ..m } } else { m });
        status.push(match (&pick, c.is_empty()) {
            (Some(_), _) => Status::Driven,
            // Not a keyboard we can speak of yet: the next look may find it.
            (None, false) if c.iter().all(|m| verdict(m).unproven) => Status::Unmatched,
            (None, false) => Status::Rejected,
            (None, true) => Status::Unmatched,
        });
        chosen.push(pick);
    }
    // Every keyboard with SONiX's radio has the same ids over Bluetooth, and
    // most give no name there. The paired device's name tells: another
    // keyboard's is not this model.
    let other = chosen.iter().flatten().any(|m| m.mode.kind == ConnectionKind::Bluetooth);
    let other = other.then(|| other_bluetooth_keyboard(ble, models)).flatten();
    if other.is_some() {
        for (slot, status) in chosen.iter_mut().zip(&mut status) {
            if slot.is_some_and(|m| m.mode.kind == ConnectionKind::Bluetooth) {
                *slot = None;
                *status = Status::Rejected;
            }
        }
    }
    // The app writes to one keyboard, and to none while two are on the
    // cable. One nobody has tried does not take that away from one that was:
    // it waits, listed with those that are not driven, until it is alone.
    // Nor from one that answers over its receiver (`radio`). One other
    // owners tried comes before one nobody did, and after one this project
    // tried.
    let mut waiting: Vec<((u16, u16), Option<String>, &'static Model)> = Vec::new();
    let radio = radio
        && chosen
            .iter()
            .flatten()
            .any(|m| m.mode.kind == ConnectionKind::Dongle && m.model.tested() && m.role == InterfaceRole::Command);
    let cable = |m: &InterfaceMatch<'static>| m.mode.kind == ConnectionKind::Usb;
    let ours =
        radio || chosen.iter().flatten().any(|m| cable(m) && m.model.tested() && m.role == InterfaceRole::Command);
    let on = |m: &InterfaceMatch<'static>, tried: bool| {
        cable(m) && (m.model.tested() || (!ours && kb_devices::proofs::any(m.model))) == tried
    };
    if radio || chosen.iter().flatten().any(|m| on(m, true) && m.role == InterfaceRole::Command) {
        for ((iface, slot), status) in interfaces.iter().zip(&mut chosen).zip(&mut status) {
            if let Some(m) = slot.filter(|m| on(m, false)) {
                waiting.push(((iface.vid, iface.pid), iface.product.clone(), m.model));
                *slot = None;
                *status = Status::Rejected;
            }
        }
    }
    // A family board is driven by the model made for it, and stays on the
    // list of keyboards whose details help. One at a time, and never beside
    // a keyboard with a model file: with two on the cable the app would not
    // know which one to write to, and would write to neither.
    let on_cable = chosen.iter().flatten().any(|m| m.mode.kind == ConnectionKind::Usb);
    let driven = family_boards.iter().find(|b| !on_cable && !radio && b.model.is_some());
    if let Some((board, m)) = driven.and_then(|b| Some((b, b.model?))) {
        let mode = &m.modes[0];
        for (iface, slot) in interfaces.iter().zip(&mut chosen) {
            if slot.is_none() && board.has(iface) {
                let command = Some(iface.usage_page) == mode.command_usage_page;
                let role = if command { InterfaceRole::Command } else { InterfaceRole::Standard };
                *slot = Some(InterfaceMatch { model: m, mode, role, protocol: m.protocol });
            }
        }
    }
    let ids: Vec<(u16, u16)> = family_boards.iter().map(|b| b.ids).collect();
    let mut unknown = unknown_among(interfaces, &status, &ids);
    for k in &mut unknown {
        let types = k.collections.iter().any(|c| (c.0, c.1) == (0x0001, 0x0006));
        let board = family_boards
            .iter()
            .find(|b| k.bus == hid::Bus::Usb && types && !k.receiver && b.ids == (k.vid, k.pid) && b.name == k.product);
        k.speaks = board.and_then(|b| b.speaks);
        k.family = k.bus == hid::Bus::Usb && driven.is_some_and(|b| b.ids == (k.vid, k.pid) && b.name == k.product);
        if k.bus == hid::Bus::Usb {
            let same = waiting.iter().find(|(ids, product, _)| *ids == (k.vid, k.pid) && *product == k.product);
            k.waiting = same.map(|&(_, _, m)| m.name.as_str());
        } else if k.product.as_deref().is_none_or(|p| !is_meaningful_product(p)) {
            k.product = other.map(str::to_owned).or(k.product.take());
        }
    }
    Found { keyboards: group(interfaces, &chosen, ble, models), unknown }
}

/// The name of a keyboard connected over Bluetooth that is none of `models`'
/// Bluetooth modes, while none of theirs is connected. Only a name known for
/// a keyboard: headphones and mice are paired too.
fn other_bluetooth_keyboard<'a>(ble: &'a [BlePeer], models: &[Model]) -> Option<&'a str> {
    let connected = || ble.iter().filter(|p| p.connected).map(|p| p.name.as_str());
    // One of ours, however it was renamed around its own name.
    let ours = |name: &str| {
        let name = name.to_lowercase();
        let own = models.iter().flat_map(|m| &m.modes).filter_map(|q| q.ble_name_prefix.as_ref());
        own.map(|p| p.to_lowercase()).any(|p| name.contains(&p))
    };
    if connected().any(ours) {
        return None;
    }
    // The name on the cable says so ("KG991W USB keyboard"), the one over
    // Bluetooth doesn't ("KG991W BT1").
    let listed = |name: &str| {
        let name = name.to_lowercase();
        let starts = |p: &str| p.len() >= 4 && name.starts_with(&p.to_lowercase());
        let mut products = models.iter().flat_map(|m| &m.modes).flat_map(|q| &q.product_is);
        products.any(|p| starts(p.trim()) || keyboard_words(p).is_some_and(|p| starts(&p)))
    };
    connected().find(|&name| (names_ajazz(name) && !names_ajazz_mouse(name)) || listed(name))
}

/// A board on the cable whose command channel has one of our families'
/// layouts, and whose IDs and name match no model file.
struct FamilyBoard {
    ids: (u16, u16),
    name: Option<String>,
    protocol: Protocol,
    /// The same, when its USB ids say so too ([`UnknownKeyboard::speaks`]).
    speaks: Option<Protocol>,
    /// The model made for it ([`kb_devices::family`]).
    model: Option<&'static Model>,
}

impl FamilyBoard {
    /// Whether `iface` is one of its collections. One that gave no name
    /// belongs to it by its IDs.
    fn has(&self, iface: &HidInterface) -> bool {
        iface.bus == hid::Bus::Usb
            && self.ids == (iface.vid, iface.pid)
            && (iface.product == self.name || !iface.product.as_deref().is_some_and(is_meaningful_product))
    }
}

/// What the model catalogue needs to know about one HID collection.
fn probe(iface: &HidInterface) -> InterfaceProbe<'_> {
    InterfaceProbe {
        vid: iface.vid,
        pid: iface.pid,
        usage_page: iface.usage_page,
        product: iface.product.as_deref(),
        bus: match iface.bus {
            hid::Bus::Usb => Bus::Usb,
            hid::Bus::Bluetooth => Bus::Bluetooth,
            hid::Bus::Other => Bus::Other,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iface(pid: u16, up: u16, bus: hid::Bus, product: &str) -> HidInterface {
        HidInterface {
            vid: 0x0C45,
            pid,
            release: 0x0138,
            usage_page: up,
            usage: 1,
            interface_number: -1,
            bus,
            manufacturer: None,
            product: Some(product.into()),
            product_stored: false,
            serial: None,
            path: format!("path-{pid:x}-{up:x}"),
        }
    }

    /// The AK980 PRO's 2.4 GHz receiver's product string (AJAZZ's driver
    /// settings).
    const RECEIVER: &str = "AJAZZ AK980 PRO 2.4G";

    #[test]
    fn wired_reports_firmware() {
        let list = [iface(0x8009, 0xFF13, hid::Bus::Usb, "SONiX AK980 PRO")];
        assert_eq!(detect(&list, &[])[0].firmware, Some(0x0138));
        // The receiver's own version is not the keyboard's.
        let list = [iface(0xFEFE, 0xFF60, hid::Bus::Usb, RECEIVER)];
        assert_eq!(detect(&list, &[])[0].firmware, None);
    }

    #[test]
    fn two_identical_keyboards_on_the_cable_are_counted() {
        let one = [
            iface(0x8009, 0x0001, hid::Bus::Usb, "SONiX AK980 PRO"),
            iface(0x8009, 0xFF13, hid::Bus::Usb, "SONiX AK980 PRO"),
            iface(0x8009, 0xFF68, hid::Bus::Usb, "SONiX AK980 PRO"),
        ];
        assert_eq!(wired_count(&detect(&one, &[])), 1);

        // A second keyboard of the same model: same IDs, other paths. It
        // merges into the same entry, so only the channel count shows it.
        let second = one.clone().map(|mut i| {
            i.path.push_str("-second");
            i
        });
        let both: Vec<_> = one.iter().chain(second.iter()).cloned().collect();
        let found = detect(&both, &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].units(), 2);
        assert_eq!(wired_count(&found), 2);

        // The receiver and Bluetooth do not count: nothing is written there.
        let mut mixed = one.to_vec();
        mixed.push(iface(0xFEFE, 0xFF60, hid::Bus::Usb, RECEIVER));
        assert_eq!(wired_count(&detect(&mixed, &[])), 1);

        // A keyboard whose vendor channels did not show up still counts once.
        let bare = [iface(0x8009, 0x0001, hid::Bus::Usb, "SONiX AK980 PRO")];
        assert_eq!(wired_count(&detect(&bare, &[])), 1);
    }

    #[test]
    fn wired_groups_command_and_display() {
        let list = [
            iface(0x8009, 0x0001, hid::Bus::Usb, "SONiX AK980 PRO"),
            iface(0x8009, 0xFF13, hid::Bus::Usb, "SONiX AK980 PRO"),
            iface(0x8009, 0xFF68, hid::Bus::Usb, "SONiX AK980 PRO"),
        ];
        let found = detect(&list, &[]);
        assert_eq!(found.len(), 1);
        let k = &found[0];
        assert_eq!(k.connection, ConnectionKind::Usb);
        assert!(k.command.is_some() && k.display.is_some());
        assert_eq!(k.standard_collections, 1);
        assert!(k.capabilities().contains(&Capability::Screen));
    }

    #[test]
    fn bluetooth_merges_ble_peer_and_hides_placeholder_name() {
        let list = [iface(0xFEFE, 0x0001, hid::Bus::Bluetooth, "Model_Number")];
        let peer = BlePeer {
            name: "AK980 PRO-1".into(),
            address: 0xAABBCCDDEEFF,
            address_text: "AA:BB:CC:DD:EE:FF".into(),
            connected: true,
        };
        let found = detect(&list, &[peer]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].product, None);
        assert_eq!(found[0].capabilities(), vec![Capability::Battery]);
    }

    /// Another keyboard on the same ids was shown as the AK980 PRO.
    #[test]
    fn another_keyboard_over_bluetooth_is_not_an_ak980_pro() {
        let list = [iface(0xFEFE, 0x0001, hid::Bus::Bluetooth, "Model_Number")];
        let peer = |name: &str, connected| BlePeer {
            name: name.into(),
            address: name.len() as u64,
            address_text: String::new(),
            connected,
        };
        let see = |peers: &[BlePeer]| classify(&list, peers, |_| None);
        // The last two say "Womier-L98 USB" and "EPOMAKER TH99 Keyboard" on
        // the cable, and only their own name here.
        for name in ["AK820-1", "AJAZZ AK35I V3", "AULA F75Max-2", "Womier-L98 BT1", "EPOMAKER TH99-1"] {
            let found = see(&[peer(name, true), peer("MX Master 3", true)]);
            assert!(found.keyboards.is_empty(), "{name}");
            assert_eq!(found.unknown.iter().map(UnknownKeyboard::name).collect::<Vec<_>>(), [Some(name)]);
        }
        // Ours, or nothing that says otherwise.
        let ours = [peer("AK980 PRO-1", true), peer("AK820-1", true)];
        for peers in [
            &ours[..],
            &[peer("My AJAZZ ak980 pro", true)],
            &[peer("AK820-1", false)],
            &[peer("MX Master 3", true), peer("AJAZZ AJ139", true)],
            &[],
        ] {
            let found = see(peers);
            assert_eq!(found.keyboards.len(), 1, "{peers:?}");
            assert!(found.unknown.is_empty(), "{peers:?}");
        }
    }

    /// Report 121: a mouse with the radio of SONiX's keyboards was listed as
    /// an AK980 PRO. Which paired device a collection belongs to is in its
    /// path.
    #[test]
    fn a_bluetooth_mouse_is_not_a_keyboard() {
        let (keyboard, mouse) = (0x0011_2233_4455, 0xA0B1_C2D3_E4F5);
        let collection = |address: u64, page, product| {
            let mut i = iface(0xFEFE, page, hid::Bus::Bluetooth, product);
            let service = "{00001812-0000-1000-8000-00805f9b34fb}";
            i.path =
                format!(r"\\?\HID#{service}_Dev_VID&010c45_PID&fefe_REV&0138_{address:012x}&Col01#9&2cd9bc6c&0&0000");
            i
        };
        let peer =
            |name: &str, address| BlePeer { name: name.into(), address, address_text: String::new(), connected: true };
        let see = |list: &[HidInterface], peers: &[BlePeer]| {
            let found = classify(list, peers, |_| None);
            assert_eq!(detect(list, peers).len(), found.keyboards.len());
            assert!(found.unknown.is_empty(), "{:?}", found.unknown);
            found.keyboards.into_iter().map(|k| (k.connection, k.standard_collections)).collect::<Vec<_>>()
        };
        for name in ["BT5.0MOUSE2", "Wireless Mouse", "AJAZZ AJ139 V2 MC"] {
            let of_the_mouse = [collection(mouse, 1, "Model_Number"), collection(mouse, 0x000C, "")];
            assert!(see(&of_the_mouse, &[peer(name, mouse)]).is_empty(), "{name}");
            // The keyboard beside it stays, whatever its owner calls it.
            for own in ["AK980 PRO-1", "Mine"] {
                let both = [&of_the_mouse[..], &[collection(keyboard, 1, "Model_Number")]].concat();
                let peers = [peer(name, mouse), peer(own, keyboard)];
                assert_eq!(see(&both, &peers), [(ConnectionKind::Bluetooth, 1)], "{name}, {own}");
            }
        }
        // By its own name too.
        assert!(see(&[iface(0xFEFE, 1, hid::Bus::Bluetooth, "BT5.0MOUSE2")], &[]).is_empty());
        // A name with a keyboard in it stays one, whatever else it says.
        let mouse = |name| says_mouse(name, catalogue().unwrap());
        assert!(mouse("BT5.0MOUSE2") && mouse("Mouse 870") && mouse("Teak 2 mouse"));
        for name in [
            "AK980 PRO-1",
            "AK980 PRO mouse keys",
            "my ak820-mouse",
            "AK999MOUSE",
            "AULA F75 Max mouse layer",
            "Keyboard and mouse set",
        ] {
            assert!(!mouse(name), "{name}");
        }
    }

    /// Konu 5b.1: the receiver and Bluetooth come with the same ids
    /// (0C45:FEFE, measured 2026-12-12); only the connection path (the bus
    /// Windows reports) tells them apart, both at once included.
    #[test]
    fn the_receiver_and_bluetooth_share_ids_and_differ_by_path() {
        let list = [
            iface(0xFEFE, 0x0001, hid::Bus::Usb, "AJAZZ AK980 PRO 2.4G"),
            iface(0xFEFE, 0xFF60, hid::Bus::Usb, "AJAZZ AK980 PRO 2.4G"),
            iface(0xFEFE, 0x0001, hid::Bus::Bluetooth, ""),
            iface(0xFEFE, 0x000C, hid::Bus::Bluetooth, ""),
        ];
        let peer = BlePeer { name: "AK980 PRO-1".into(), address: 1, address_text: String::new(), connected: true };
        let found = detect(&list, &[peer]);
        let kinds: Vec<ConnectionKind> = found.iter().map(|k| k.connection).collect();
        assert_eq!(kinds, [ConnectionKind::Dongle, ConnectionKind::Bluetooth]);
        let bt = &found[1];
        assert_eq!(bt.standard_collections, 2, "both Bluetooth collections, none of the receiver's");
        assert!(bt.command.is_none(), "no vendor channel over Bluetooth");
        assert!(found[0].command.is_some() && found[0].ble.is_none());
        // On the other path alone, the other connection.
        assert_eq!(detect(&list[..2], &[])[0].connection, ConnectionKind::Dongle);
        assert_eq!(detect(&list[2..], &[])[0].connection, ConnectionKind::Bluetooth);
    }

    /// A paired keyboard Windows does not see connected (another channel,
    /// asleep, off): its HID collections are gone, the paired entry stays,
    /// and the keyboard is still listed, with nothing usable.
    #[test]
    fn a_paired_keyboard_that_is_not_connected_is_listed() {
        let peer = BlePeer { name: "AK980 PRO-1".into(), address: 1, address_text: String::new(), connected: false };
        let found = detect(&[], std::slice::from_ref(&peer));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].connection, ConnectionKind::Bluetooth);
        assert!(!found[0].ble.as_ref().unwrap().connected);
        assert_eq!(found[0].standard_collections, 0);
        assert!(found[0].capabilities().is_empty(), "no battery reading while away");
        // Two channels paired, the connected one listed first: it still tells.
        let other_channel = BlePeer { name: "AK980 PRO-2".into(), address: 2, ..peer.clone() };
        let connected = BlePeer { connected: true, ..peer.clone() };
        for order in [[connected.clone(), other_channel.clone()], [other_channel.clone(), connected.clone()]] {
            let found = detect(&[], &order);
            assert_eq!(found.len(), 1);
            assert!(found[0].ble.as_ref().unwrap().connected, "{order:?}");
            assert_eq!(found[0].capabilities(), vec![Capability::Battery]);
        }
        // Another paired device is not a keyboard of ours.
        let other = BlePeer { name: "Some Mouse".into(), ..peer };
        assert!(detect(&[], &[other]).is_empty());
    }

    /// A keyboard's own settings are offered on its cable only, and only
    /// where its maker's program offers them.
    #[test]
    fn keyboard_options_only_on_the_cable() {
        let models = catalogue().unwrap();
        let ak = models.iter().find(|m| m.id == "ajazz-ak980-pro").unwrap();
        let ff13 = ak.modes.iter().find(|m| m.kind == ConnectionKind::Usb && ak.protocol_of(m) == Protocol::SonixFf13);
        assert!(mode_capabilities(ak, ff13.unwrap()).contains(&Capability::Options));
        for m in models.iter().flat_map(|m| m.modes.iter().map(move |mode| (m, mode))) {
            let (model, mode) = m;
            if mode.kind != ConnectionKind::Usb {
                assert!(!mode_capabilities(model, mode).contains(&Capability::Options), "{} {:?}", model.id, mode.kind);
            } else {
                let offered = mode_capabilities(model, mode).contains(&Capability::Options);
                assert_eq!(offered, mode.settings.is_some(), "{}", model.id);
            }
        }
    }

    #[test]
    fn wired_offers_only_what_the_app_drives() {
        let list = [
            iface(0x8009, 0xFF13, hid::Bus::Usb, "SONiX AK980 PRO"),
            iface(0x8009, 0xFF68, hid::Bus::Usb, "SONiX AK980 PRO"),
        ];
        let caps = detect(&list, &[])[0].capabilities();
        assert!(caps.contains(&Capability::Options), "the settings page (04 17)");
        assert!(!caps.contains(&Capability::Battery), "no battery reading over USB");
        assert!(caps.contains(&Capability::Lighting) && caps.contains(&Capability::Clock));
    }

    #[test]
    fn the_receiver_offers_what_the_registry_offers_there() {
        // The battery reading; the clock and the lighting effect only once
        // the registry lists the receiver for them (K4); nothing else.
        let list = [iface(0xFEFE, 0xFF60, hid::Bus::Usb, RECEIVER)];
        let found = detect(&list, &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].connection, ConnectionKind::Dongle);
        assert!(found[0].command.is_some());
        let caps = found[0].capabilities();
        assert!(caps.contains(&Capability::Battery));
        for c in &caps {
            assert!(kb_features::offered(*c, ConnectionKind::Dongle), "{c:?}");
        }
        for c in
            [Capability::PerKeyRgb, Capability::Keymap, Capability::Macros, Capability::Screen, Capability::Options]
        {
            assert!(!caps.contains(&c), "{c:?}");
        }
    }

    fn collection(pid: u16, page: u16, usage: u16, product: &str) -> HidInterface {
        HidInterface { usage, ..iface(pid, page, hid::Bus::Usb, product) }
    }

    #[test]
    fn unknown_sonix_and_ajazz_keyboards_are_found() {
        // An AK820 PRO shares the AK980's ids but not its name.
        let ak820 = [
            collection(0x8009, 0x0001, 0x0006, "SONiX AK820 PRO"),
            collection(0x8009, 0x000C, 0x0001, "SONiX AK820 PRO"),
            collection(0x8009, 0xFF13, 0x0001, "SONiX AK820 PRO"),
        ];
        let found = unknown_keyboards(&ak820);
        assert_eq!(found.len(), 1);
        let k = &found[0];
        assert_eq!(k.key(), "0C45:8009:usb");
        assert_eq!(k.name(), Some("SONiX AK820 PRO"));
        assert_eq!(k.collections, vec![(0x0001, 0x0006, -1), (0x000C, 0x0001, -1), (0xFF13, 0x0001, -1)]);
        assert_eq!(k.paths.len(), 3);

        // Another maker's id with AJAZZ in the name.
        let other = HidInterface { vid: 0x3151, ..collection(0x4011, 0x0001, 0x0006, "AJAZZ AK35") };
        assert_eq!(unknown_keyboards(&[other])[0].key(), "3151:4011:usb");

        // Apple's ids with an AJAZZ keyboard's name (the AK650).
        let ak650 = HidInterface { vid: 0x05AC, ..collection(0x024F, 0x0001, 0x0006, "AK650 X") };
        assert_eq!(unknown_keyboards(&[ak650])[0].key(), "05AC:024F:usb");
        // An Apple keyboard is not one.
        let apple = HidInterface { vid: 0x05AC, ..collection(0x024F, 0x0001, 0x0006, "Magic Keyboard") };
        assert!(unknown_keyboards(&[apple]).is_empty());
    }

    #[test]
    fn supported_and_non_keyboard_devices_are_not_unknown() {
        let ak980 = [
            collection(0x8009, 0x0001, 0x0006, "SONiX AK980 PRO"),
            collection(0x8009, 0xFF13, 0x0001, "SONiX AK980 PRO"),
        ];
        assert!(unknown_keyboards(&ak980).is_empty());
        // A SONiX webcam's button collection is not a keyboard.
        let camera = collection(0x6366, 0x000C, 0x0001, "USB Camera");
        assert!(unknown_keyboards(&[camera]).is_empty());
        // Other makers' keyboards are none of our business.
        let other = HidInterface { vid: 0x046D, ..collection(0xC31C, 0x0001, 0x0006, "USB Keyboard") };
        assert!(unknown_keyboards(&[other]).is_empty());
    }

    #[test]
    fn an_ak980_by_another_name_asks_for_support() {
        // Same ids as the AK980 PRO, but not its name: an AK980 without the
        // screen, another generation, another firmware.
        let ak980 = [collection(0x8009, 0x0001, 0x0006, "AK980"), collection(0x8009, 0xFF13, 0x0001, "AK980")];
        assert!(detect(&ak980, &[]).is_empty());
        let found = unknown_keyboards(&ak980);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name(), Some("AK980"));
        // The name the owner's keyboard reports is the model.
        let pro = ak980.clone().map(|i| HidInterface { product: Some("AK980 PRO".into()), ..i });
        assert_eq!(detect(&pro, &[]).len(), 1);
        assert!(unknown_keyboards(&pro).is_empty());
    }

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    // The owner's AK980 PRO (fw 0x0106), as in shape.rs.
    const FF13: &str = "06 13 ff 09 01 a1 01 09 02 15 00 26 ff 00 75 08 95 40 81 02 09 03 15 00 26 ff 00 75 08 \
                        95 40 91 02 0a 00 ff 15 00 26 ff 00 75 08 95 40 b1 02 c0";
    const FF68: &str = "06 68 ff 09 61 a1 01 09 62 15 00 26 ff 00 75 08 95 40 81 02 09 63 15 00 26 ff 00 75 08 \
                        96 00 10 91 02 c0";
    // The "AA" family's FF68: 64-byte commands, no 4096-byte pages.
    const AA_FF68: &str = "06 68 ff 09 61 a1 01 15 00 26 ff 00 75 08 95 40 09 62 81 02 95 40 09 63 91 02 c0";

    fn ak980_pro() -> [HidInterface; 3] {
        [
            collection(0x8009, 0x0001, 0x0006, "AK980 PRO"),
            collection(0x8009, 0xFF13, 0x0001, "AK980 PRO"),
            collection(0x8009, 0xFF68, 0x0061, "AK980 PRO"),
        ]
    }

    /// Descriptors by usage page; the keyboard collection is never read.
    fn descriptors(ff13: &'static str, ff68: &'static str) -> impl FnMut(&HidInterface) -> Option<Vec<u8>> {
        move |i| match i.usage_page {
            0xFF13 => Some(hex(ff13)),
            0xFF68 => Some(hex(ff68)),
            page => panic!("collection {page:04X} has no vendor layout to check"),
        }
    }

    #[test]
    fn the_right_layout_is_the_model() {
        let found = classify(&ak980_pro(), &[], descriptors(FF13, FF68));
        assert_eq!(found.keyboards.len(), 1);
        let k = &found.keyboards[0];
        assert_eq!(k.connection, ConnectionKind::Usb);
        assert_eq!(k.protocol(), Protocol::SonixFf13);
        assert_eq!(k.mode.command_usage_page, Some(0xFF13));
        assert_eq!(k.command.as_ref().unwrap().usage_page, 0xFF13);
        assert_eq!(k.display.as_ref().unwrap().usage_page, 0xFF68);
        assert_eq!(k.record_id(), "ajazz-ak980-pro");
        assert_eq!(k.key(), "ajazz-ak980-pro:Usb", "the app's key for this keyboard is unchanged");
        assert!(found.unknown.is_empty());
    }

    // Another family's layout is not the model: neither of its families
    // fits these channels.
    #[test]
    fn a_name_match_with_another_layout_asks_for_support() {
        // Another command family behind the same ids and name: its screen
        // channel takes 64-byte commands. Nothing may be sent to it, and the
        // user gets "Request support" with every collection's details.
        let found = classify(&ak980_pro(), &[], descriptors(FF13, AA_FF68));
        assert!(found.keyboards.is_empty(), "not driven as the AK980 PRO");
        assert_eq!(found.unknown.len(), 1);
        let k = &found.unknown[0];
        assert_eq!(k.key(), "0C45:8009:usb");
        assert_eq!(k.name(), Some("AK980 PRO"));
        assert_eq!(k.collections.len(), 3);
        assert_eq!(k.paths.len(), 3);

        // The command channel alone is enough to tell.
        let found = classify(&ak980_pro(), &[], descriptors(FF68, FF68));
        assert!(found.keyboards.is_empty());
        assert_eq!(found.unknown.len(), 1);

        // Listed even when the OS shows no keyboard collection for it: its
        // ids and name already say it is a keyboard.
        let vendor_only = [collection(0x8009, 0xFF13, 0x0001, "AK980 PRO")];
        let found = classify(&vendor_only, &[], descriptors(FF68, FF68));
        assert!(found.keyboards.is_empty());
        assert_eq!(found.unknown.len(), 1);
    }

    #[test]
    fn an_unreadable_layout_leaves_the_keyboard_as_found() {
        // Opening the channel checks again before anything is sent.
        let found = classify(&ak980_pro(), &[], |_| None);
        assert_eq!(found.keyboards.len(), 1);
        assert!(found.unknown.is_empty());
    }

    // The keyboard collections in owners' "Request support" reports: the key
    // array ends at 0x65 or 0xFF, the bitmap beside it at 0x77 on both.
    const KEYS_65: &str = "05 01 09 06 A1 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 75 08 95 01 81 03 19 00 \
                           29 65 15 00 26 FF 00 75 08 95 06 81 00 05 08 19 01 29 05 15 00 25 01 75 01 95 05 91 02 75 \
                           03 95 01 91 03 C0";
    const KEYS_FF: &str = "05 01 09 06 A1 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 75 08 95 01 81 03 19 00 \
                           29 FF 15 00 26 FF 00 75 08 95 06 81 00 05 08 19 01 29 05 15 00 25 01 75 01 95 05 91 02 75 \
                           03 95 01 91 03 C0";
    const BITMAP: &str = "05 01 09 06 A1 01 85 01 05 07 19 00 29 77 15 00 25 01 75 01 95 78 81 02 C0";
    const MEDIA: &str = "05 0C 09 01 A1 01 85 03 19 00 2A 3C 03 15 00 26 3C 03 75 10 95 01 81 00 C0";

    /// How far the codes of a keyboard with these collections go. Each is
    /// (page, usage, descriptor), the descriptor `None` when Windows doesn't
    /// give it.
    fn reach_of(collections: &[(u16, u16, Option<&str>)]) -> Reach {
        let list: Vec<HidInterface> = collections
            .iter()
            .enumerate()
            .map(|(n, &(page, usage, _))| HidInterface {
                path: n.to_string(),
                ..collection(0x8009, page, usage, "AK980 PRO")
            })
            .collect();
        let found = detect(&list, &[]);
        assert_eq!(found.len(), 1);
        found[0].reach(|i| {
            assert!(i.usage_page < 0xFF00, "a vendor channel has nothing to say about it");
            collections[i.path.parse::<usize>().unwrap()].2.map(hex)
        })
    }

    #[test]
    fn how_far_the_key_codes_go_is_the_arrays_word() {
        let board = |keys| {
            [
                (0x0001, 0x0006, Some(keys)),
                (0x000C, 0x0001, Some(MEDIA)),
                (0x0001, 0x0006, Some(BITMAP)),
                (0xFF13, 0x0001, None),
            ]
        };
        assert_eq!(reach_of(&board(KEYS_65)), Reach { key: Some(0x65), media: Some(0x33C) });
        assert_eq!(reach_of(&board(KEYS_FF)), Reach { key: Some(0xFF), media: Some(0x33C) });
        // Windows lists them in any order.
        let mut turned = board(KEYS_65);
        turned.reverse();
        assert_eq!(reach_of(&turned), Reach { key: Some(0x65), media: Some(0x33C) });
    }

    #[test]
    fn what_cannot_be_read_is_not_known() {
        let command = (0xFF13, 0x0001, None);
        // No collection of the kind (still plugging in), or only the bitmap.
        assert_eq!(reach_of(&[command]), Reach::default());
        assert_eq!(reach_of(&[command, (0x0001, 0x0006, Some(BITMAP))]), Reach::default());
        // Windows gives one of them no descriptor.
        let keys = (0x0001, 0x0006, Some(KEYS_65));
        assert_eq!(reach_of(&[command, (0x0001, 0x0006, None), (0x000C, 0x0001, Some(MEDIA))]).key, None);
        assert_eq!(reach_of(&[command, keys, (0x0001, 0x0006, None)]).key, None);
        assert_eq!(reach_of(&[command, keys, (0x000C, 0x0001, None)]), Reach { key: Some(0x65), media: None });
        // Two keyboards of one name, or two arrays: only what both say.
        assert_eq!(reach_of(&[command, keys, keys]).key, Some(0x65));
        assert_eq!(reach_of(&[command, keys, (0x0001, 0x0006, Some(KEYS_FF))]).key, None);
        // Paired over Bluetooth but away: Windows lists no collections.
        let peer = BlePeer {
            name: "AK980 PRO-1".into(),
            address: 1,
            address_text: "00:00:00:00:00:01".into(),
            connected: false,
        };
        assert_eq!(detect(&[], &[peer])[0].reach(|_| panic!("nothing to read")), Reach::default());
    }

    #[test]
    fn only_the_cable_channels_are_checked() {
        // The receiver and Bluetooth have no layout to check (nothing is sent
        // there), so their descriptors are never read.
        let list = [iface(0xFEFE, 0xFF60, hid::Bus::Usb, RECEIVER), iface(0xFEFE, 0x0001, hid::Bus::Bluetooth, "")];
        let found = classify(&list, &[], |i| panic!("read {:04X}", i.usage_page));
        assert_eq!(found.keyboards.len(), 2);
        assert!(found.unknown.is_empty());
    }

    // ---- Two command families behind the same IDs and name -------------

    /// The AK980 PRO with an "AA" mode next to its "04 xx" one, on its old
    /// PID (AJAZZ's tools know "AA" firmware there too) and on firmware
    /// 769's, with other capabilities than the shipped model file's.
    const TWO_FAMILIES: &str = r#"
        id = "test-ak980"
        name = "AK980 PRO (test)"
        vendor = "AJAZZ"
        protocol = "sonix-ff13"
        layout = "98"
        key_count = 0
        has_knob = true
        has_side_light = false

        [[modes]]
        kind = "usb"
        vid = 0x0C45
        pid = 0x8009
        product_contains = "AK980 PRO"
        command_usage_page = 0xFF13
        display_usage_page = 0xFF68
        capabilities = ["lighting", "per-key-rgb", "options", "screen", "clock", "battery"]
        settings = { sleep = [1, 5, 30] }
        verified = true

        [[modes]]
        kind = "usb"
        protocol = "ajazz-aa"
        vid = 0x0C45
        pid = 0x8009
        product_contains = "AK980 PRO"
        command_usage_page = 0xFF68
        display_usage_page = 0xFF67
        capabilities = ["lighting", "keymap", "options", "screen", "battery"]
        verified = false

        [[modes]]
        kind = "usb"
        protocol = "ajazz-aa"
        vid = 0x0C45
        pid = 0x8039
        product_contains = "AK980 PRO"
        command_usage_page = 0xFF68
        display_usage_page = 0xFF67
        capabilities = ["lighting", "keymap", "options", "screen", "battery"]
        verified = false
    "#;

    fn two_families() -> &'static [Model] {
        static MODELS: std::sync::OnceLock<Vec<Model>> = std::sync::OnceLock::new();
        MODELS.get_or_init(|| vec![toml::from_str(TWO_FAMILIES).expect("test model parses")])
    }

    // An AK980 PRO on firmware 769, from its "Request support" report
    // (issue #154): the same descriptors as in shape.rs.
    const AA_769_FF68: &str = "06 68 FF 09 61 A1 01 09 62 15 00 26 FF 00 75 08 95 40 81 02 09 63 15 00 26 FF 00 75 08 \
                               95 40 91 02 C0";
    const AA_769_FF67: &str = "06 67 FF 09 61 A1 01 09 64 15 00 26 FF 00 75 08 95 40 81 02 09 63 15 00 26 FF 00 75 08 \
                               96 08 10 91 02 09 62 15 00 26 FF 00 75 08 95 40 B1 02 C0";

    /// The collections of an "AA" AK980 PRO with USB product id `pid`, as
    /// in #154 (the keyboard, consumer, system, NKRO and mouse collections
    /// folded into two), at release 0x0301.
    fn aa_board(pid: u16) -> Vec<HidInterface> {
        [(0x0001, 0x0006), (0x000C, 0x0001), (0xFFFF, 0x0001), (0xFF68, 0x0061), (0xFF67, 0x0061)]
            .into_iter()
            .map(|(page, usage)| HidInterface { release: 0x0301, ..collection(pid, page, usage, "AK980 PRO") })
            .collect()
    }

    /// Descriptors of both families' vendor channels, told apart by
    /// release; a standard collection is never read.
    fn either_family(i: &HidInterface) -> Option<Vec<u8>> {
        let aa = i.release == 0x0301;
        Some(hex(match (i.usage_page, aa) {
            (0xFF13, false) => FF13,
            (0xFF68, false) => FF68,
            (0xFF68, true) => AA_769_FF68,
            (0xFF67, true) => AA_769_FF67,
            (page, _) => panic!("collection {page:04X} has no vendor layout to check"),
        }))
    }

    #[test]
    fn an_ff13_board_is_the_ff13_mode() {
        let found = classify_among(&ak980_pro(), &[], two_families(), &[], either_family);
        assert!(found.unknown.is_empty());
        assert_eq!(found.keyboards.len(), 1, "the \"AA\" mode of the same ids is ruled out");
        let k = &found.keyboards[0];
        assert_eq!(k.protocol(), Protocol::SonixFf13);
        assert_eq!(k.command.as_ref().unwrap().usage_page, 0xFF13);
        assert_eq!(k.display.as_ref().unwrap().usage_page, 0xFF68);
        assert_eq!(k.standard_collections, 1);
        assert_eq!(k.record_id(), "test-ak980");
        // Capabilities come from the detected mode: no battery on the cable
        // in this family, though its mode lists one.
        let caps = k.capabilities();
        assert!(caps.contains(&Capability::Clock) && caps.contains(&Capability::PerKeyRgb));
        assert!(!caps.contains(&Capability::Battery));
        assert!(caps.contains(&Capability::Options), "the settings page, where the mode lists it");
    }

    #[test]
    fn an_aa_board_is_the_aa_mode_when_the_model_has_one() {
        for pid in [0x8009, 0x8039] {
            let found = classify_among(&aa_board(pid), &[], two_families(), &[], either_family);
            assert!(found.unknown.is_empty(), "{pid:04X}: the \"04 xx\" family's rejection hides nothing");
            assert_eq!(found.keyboards.len(), 1, "{pid:04X}");
            let k = &found.keyboards[0];
            assert_eq!(k.protocol(), Protocol::AjazzAa);
            assert_eq!(k.mode.pid, pid);
            assert_eq!(k.command.as_ref().unwrap().usage_page, 0xFF68);
            assert_eq!(k.display.as_ref().unwrap().usage_page, 0xFF67);
            assert_eq!(k.standard_collections, 3);
            assert_eq!(k.firmware, Some(0x0301));
            assert_eq!(k.record_id(), "test-ak980.aa");
            assert_eq!(k.key(), "test-ak980.aa:Usb");
            // The "AA" mode's capabilities, battery included, not the first
            // USB mode's (no clock, no per-key table listed there).
            let caps = k.capabilities();
            assert!(caps.contains(&Capability::Battery) && caps.contains(&Capability::Keymap));
            assert!(caps.contains(&Capability::Screen));
            assert!(!caps.contains(&Capability::Clock) && !caps.contains(&Capability::PerKeyRgb));
            assert!(!caps.contains(&Capability::Options), "its mode does not say what they are");
        }
    }

    #[test]
    fn an_aa_battery_needs_the_command_channel() {
        let bare: Vec<HidInterface> = aa_board(0x8039).into_iter().filter(|i| i.usage_page != 0xFF68).collect();
        let found = classify_among(&bare, &[], two_families(), &[], either_family);
        let k = &found.keyboards[0];
        assert_eq!(k.protocol(), Protocol::AjazzAa, "the screen channel alone tells the family");
        assert_eq!(k.capabilities(), vec![Capability::Screen]);
    }

    /// The shipped AK980 PRO without its "AA" modes: the model file as it
    /// was before the "AA" driver.
    fn ff13_only() -> &'static [Model] {
        let mut m = shipped_ak980();
        let ff13: Vec<ModeSpec> =
            m.modes.iter().filter(|mode| m.protocol_of(mode) == Protocol::SonixFf13).cloned().collect();
        m.modes = ff13;
        catalogue_of(vec![m])
    }

    #[test]
    fn an_aa_board_on_the_old_pid_asks_for_support_without_an_aa_mode() {
        // Only the "04 xx" mode behind 0x8009.
        let found = classify_among(&aa_board(0x8009), &[], ff13_only(), &[], either_family);
        assert!(found.keyboards.is_empty());
        assert_eq!(found.unknown.len(), 1);
        let k = &found.unknown[0];
        assert_eq!(k.key(), "0C45:8009:usb");
        assert_eq!(k.release, 0x0301);
        assert_eq!(k.collections.len(), 5, "every collection's details for the request");
        // On firmware 769's own id it matches no model at all.
        let found = classify_among(&aa_board(0x8039), &[], ff13_only(), &[], |i| panic!("read {:04X}", i.usage_page));
        assert!(found.keyboards.is_empty());
        assert_eq!(found.unknown.len(), 1);
        assert_eq!(found.unknown[0].key(), "0C45:8039:usb");
    }

    #[test]
    fn the_shipped_model_drives_both_families_by_their_layouts() {
        // Firmware 769 on its own id, and "AA" firmware on the old one.
        for pid in [0x8039, 0x8009] {
            let found = classify(&aa_board(pid), &[], either_family);
            assert!(found.unknown.is_empty(), "{pid:04X}");
            assert_eq!(found.keyboards.len(), 1, "{pid:04X}");
            let k = &found.keyboards[0];
            assert_eq!((k.protocol(), k.mode.pid), (Protocol::AjazzAa, pid));
            assert_eq!(k.command.as_ref().unwrap().usage_page, 0xFF68);
            assert_eq!(k.display.as_ref().unwrap().usage_page, 0xFF67);
            assert_eq!(k.record_id(), "ajazz-ak980-pro.aa");
            assert_eq!(k.firmware, Some(0x0301));
            assert!(!k.mode.verified && !k.mode.firmware_verified(0x0301), "nothing tried on this firmware");
            let caps = k.capabilities();
            for c in [
                Capability::Lighting,
                Capability::PerKeyRgb,
                Capability::Keymap,
                Capability::Macros,
                Capability::Screen,
                Capability::Clock,
                Capability::Battery,
            ] {
                assert!(caps.contains(&c), "{pid:04X}: {c:?}");
            }
            assert_eq!(caps.contains(&Capability::Options), pid == 0x8039, "where AJAZZ's web driver offers them");
        }
        // The owner's "04 xx" board on 0x8009 still wins on its layouts,
        // with today's record id and capabilities.
        let found = classify(&ak980_pro(), &[], either_family);
        assert!(found.unknown.is_empty());
        assert_eq!(found.keyboards.len(), 1);
        let k = &found.keyboards[0];
        assert_eq!(k.protocol(), Protocol::SonixFf13);
        assert_eq!((k.record_id(), k.key()), ("ajazz-ak980-pro".to_string(), "ajazz-ak980-pro:Usb".to_string()));
        assert_eq!(k.command.as_ref().unwrap().usage_page, 0xFF13);
        assert_eq!(k.display.as_ref().unwrap().usage_page, 0xFF68);
        assert!(!k.capabilities().contains(&Capability::Battery));
        // Unreadable layouts: the first mode in the model file, the
        // "04 xx" one, as before (opening checks the layout again).
        let found = classify(&ak980_pro(), &[], |_| None);
        assert_eq!(found.keyboards.len(), 1);
        assert_eq!(found.keyboards[0].protocol(), Protocol::SonixFf13);
        // Both on the cable: two keyboards, so nothing is written.
        let both: Vec<HidInterface> = ak980_pro().into_iter().chain(aa_board(0x8039)).collect();
        let found = classify(&both, &[], either_family);
        assert_eq!(found.keyboards.len(), 2);
        assert_eq!(wired_count(&found.keyboards), 2);
    }

    #[test]
    fn an_unreadable_layout_keeps_the_first_family() {
        // As with one family: the first mode in the model file, and opening
        // the channel checks the layout before anything is sent.
        for board in [ak980_pro().to_vec(), aa_board(0x8009)] {
            let found = classify_among(&board, &[], two_families(), &[], |_| None);
            assert!(found.unknown.is_empty());
            assert_eq!(found.keyboards.len(), 1);
            assert_eq!(found.keyboards[0].protocol(), Protocol::SonixFf13);
        }
        // `detect` reads no layout: the same choice.
        let found = detect_among(&aa_board(0x8009), &[], two_families());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].protocol(), Protocol::SonixFf13);
        // Firmware 769's id has only the "AA" mode.
        let found = classify_among(&aa_board(0x8039), &[], two_families(), &[], |_| None);
        assert_eq!(found.keyboards[0].protocol(), Protocol::AjazzAa);
    }

    #[test]
    fn rejecting_one_family_hides_no_other_board() {
        // A "04 xx" board on 0x8009 rules out the "AA" mode behind 0x8009,
        // not the "AA" board on 0x8039 next to it.
        let both: Vec<HidInterface> = ak980_pro().into_iter().chain(aa_board(0x8039)).collect();
        let found = classify_among(&both, &[], two_families(), &[], either_family);
        assert!(found.unknown.is_empty());
        let families: Vec<_> = found.keyboards.iter().map(|k| (k.protocol(), k.mode.pid, k.key())).collect();
        assert_eq!(
            families,
            [
                (Protocol::SonixFf13, 0x8009, "test-ak980:Usb".to_string()),
                (Protocol::AjazzAa, 0x8039, "test-ak980.aa:Usb".to_string())
            ]
        );
        assert_eq!(wired_count(&found.keyboards), 2, "two keyboards on the cable: no writes");
    }

    #[test]
    fn a_board_without_a_name_is_never_driven() {
        // A bootloader (ISP mode) can keep the keyboard's PID and report no
        // product string: neither family's mode matches, no layout is read,
        // and nothing is offered.
        for product in [None, Some(String::new())] {
            let nameless = |board: Vec<HidInterface>| -> Vec<HidInterface> {
                board.into_iter().map(|i| HidInterface { product: product.clone(), ..i }).collect()
            };
            let boards = [nameless(ak980_pro().to_vec()), nameless(aa_board(0x8009)), nameless(aa_board(0x8039))];
            for board in &boards {
                for models in [catalogue().unwrap(), two_families()] {
                    let found = classify_among(board, &[], models, &[], |i| panic!("read {:04X}", i.usage_page));
                    assert!(found.keyboards.is_empty(), "{product:?}");
                    assert!(detect_among(board, &[], models).is_empty(), "{product:?}");
                }
            }
        }
    }

    #[test]
    fn a_mix_of_both_families_asks_for_support() {
        // The "04 xx" command channel next to an "AA" command channel on
        // FF68: the "04 xx" family lacks its screen layout, and the "AA"
        // family would leave another family's channel on the board. Neither
        // is driven.
        let mixed = [
            collection(0x8009, 0x0001, 0x0006, "AK980 PRO"),
            collection(0x8009, 0xFF13, 0x0001, "AK980 PRO"),
            collection(0x8009, 0xFF68, 0x0061, "AK980 PRO"),
        ];
        let found = classify_among(&mixed, &[], two_families(), &[], descriptors(FF13, AA_769_FF68));
        assert!(found.keyboards.is_empty());
        assert_eq!(found.unknown.len(), 1);
        assert_eq!(found.unknown[0].collections.len(), 3);

        // An "AA" board on 0x8009 whose FF68 did not show up: its FF67, an
        // "AA" screen, rules the "04 xx" family out on its own.
        let mut aa = aa_board(0x8009);
        aa.retain(|i| i.usage_page != 0xFF68);
        let found = classify_among(&aa, &[], two_families(), &[], either_family);
        assert_eq!(found.keyboards.len(), 1);
        assert_eq!(found.keyboards[0].protocol(), Protocol::AjazzAa);
        assert!(found.unknown.is_empty());
    }

    // ---- Several modes or model files behind the same IDs and name -------

    /// A test-only catalogue (leaked: tests only).
    fn catalogue_of(models: Vec<Model>) -> &'static [Model] {
        Box::leak(models.into_boxed_slice())
    }

    fn shipped_ak980() -> Model {
        catalogue().unwrap().iter().find(|m| m.id == "ajazz-ak980-pro").unwrap().clone()
    }

    /// A model whose receiver mode reports the same IDs as its cable mode
    /// and names no product (no model file does this yet).
    const RECEIVER_SAME_IDS: &str = r#"
        id = "test-same-ids"
        name = "Same IDs (test)"
        vendor = "AJAZZ"
        protocol = "sonix-ff13"
        layout = "98"
        key_count = 0
        has_knob = false
        has_side_light = false

        [[modes]]
        kind = "usb"
        vid = 0x0C45
        pid = 0x8009
        product_contains = "AK980 PRO"
        command_usage_page = 0xFF13
        display_usage_page = 0xFF68
        capabilities = ["lighting", "screen"]
        verified = false

        [[modes]]
        kind = "dongle"
        vid = 0x0C45
        pid = 0x8009
        command_usage_page = 0xFF68
        capabilities = ["lighting"]
        verified = false
    "#;

    #[test]
    fn a_rejected_cable_family_never_falls_back_to_the_receiver() {
        let models = catalogue_of(vec![toml::from_str(RECEIVER_SAME_IDS).unwrap()]);
        // An "AA" board on 0x8009: the cable mode's layout does not fit, and
        // the receiver mode behind the same IDs must not take it instead.
        let found = classify_among(&aa_board(0x8009), &[], models, &[], either_family);
        assert!(found.keyboards.is_empty(), "driven as {:?}", found.keyboards.first().map(|k| k.connection));
        assert_eq!(found.unknown.len(), 1, "\"Request support\" instead");
        assert_eq!(found.unknown[0].key(), "0C45:8009:usb");
        assert_eq!(found.unknown[0].collections.len(), 5);
        // The right layout is the cable mode, as before.
        let found = classify_among(&ak980_pro(), &[], models, &[], either_family);
        assert_eq!(found.keyboards.len(), 1);
        assert_eq!(found.keyboards[0].connection, ConnectionKind::Usb);
        assert!(found.unknown.is_empty());
    }

    /// Another model file with the AK980 PRO's IDs and name, whose vendor
    /// channel sits on another usage page: none of the board's channels is
    /// its.
    const OTHER_PAGES: &str = r#"
        id = "test-other-pages"
        name = "Other pages (test)"
        vendor = "AJAZZ"
        protocol = "sonix-ff13"
        layout = "98"
        key_count = 0
        has_knob = false
        has_side_light = false

        [[modes]]
        kind = "usb"
        vid = 0x0C45
        pid = 0x8009
        product_contains = "AK980 PRO"
        command_usage_page = 0xFF99
        capabilities = ["lighting"]
        verified = false
    "#;

    #[test]
    fn the_model_file_whose_channels_fit_wins() {
        // Listed first, the other model file would own every collection; the
        // AK980 PRO's has two fitting channels on this board, it has none.
        let models = catalogue_of(vec![toml::from_str(OTHER_PAGES).unwrap(), shipped_ak980()]);
        let found = classify_among(&ak980_pro(), &[], models, &[], descriptors(FF13, FF68));
        assert_eq!(found.keyboards.len(), 1);
        let k = &found.keyboards[0];
        assert_eq!(k.model.id, "ajazz-ak980-pro");
        assert!(k.command.is_some() && k.display.is_some());
        assert_eq!(k.standard_collections, 1);
        assert!(found.unknown.is_empty());
        // Without layouts the first model file keeps them, like `detect`.
        let found = classify_among(&ak980_pro(), &[], models, &[], |_| None);
        assert_eq!(found.keyboards.len(), 1);
        assert_eq!(found.keyboards[0].model.id, "test-other-pages");
        assert_eq!(detect_among(&ak980_pro(), &[], models)[0].model.id, "test-other-pages");
    }

    #[test]
    fn identical_model_files_tie_to_the_first() {
        let twin = Model { id: "test-twin".into(), ..shipped_ak980() };
        for (models, first) in [
            (catalogue_of(vec![twin.clone(), shipped_ak980()]), "test-twin"),
            (catalogue_of(vec![shipped_ak980(), twin]), "ajazz-ak980-pro"),
        ] {
            let found = classify_among(&ak980_pro(), &[], models, &[], descriptors(FF13, FF68));
            assert_eq!(found.keyboards.len(), 1, "one keyboard, not one per model file");
            assert_eq!(found.keyboards[0].model.id, first);
            assert!(found.keyboards[0].command.is_some() && found.keyboards[0].display.is_some());
        }
    }

    // ---- The AK980 V2 PRO, and the receiver's name ------------------------

    // An AK980 V2 PRO (USB 0C45:8802, release 0x0129), from its "Request
    // support" report (issue #221), as in shape.rs: FF68 as on 769, FF67
    // with its input and output usages swapped.
    const V2PRO_FF68: &str = "06 68 FF 09 61 A1 01 09 62 15 00 26 FF 00 75 08 95 40 81 02 09 63 15 00 26 FF 00 75 08 \
                              95 40 91 02 C0";
    const V2PRO_FF67: &str = "06 67 FF 09 61 A1 01 09 63 15 00 26 FF 00 75 08 95 40 81 02 09 64 15 00 26 FF 00 75 08 \
                              96 08 10 91 02 09 62 15 00 26 FF 00 75 08 95 40 B1 02 C0";

    /// #221's seven collections (usage page, usage, interface) with USB
    /// product id `pid` and product string `product`, at release 0x0129.
    fn v2_pro_board(pid: u16, product: &str) -> Vec<HidInterface> {
        [
            (0xFF68, 0x0061, 2),
            (0x0001, 0x0006, 0),
            (0x0001, 0x0006, 1),
            (0xFF67, 0x0061, 3),
            (0x000C, 0x0001, 1),
            (0x0001, 0x0080, 1),
            (0x0001, 0x0002, 1),
        ]
        .into_iter()
        .map(|(page, usage, interface_number)| HidInterface {
            release: 0x0129,
            interface_number,
            manufacturer: Some("SONiX.".into()),
            path: format!("path-{pid:x}-{page:x}-{usage:x}-{interface_number}"),
            ..collection(pid, page, usage, product)
        })
        .collect()
    }

    /// #221's vendor channels; a standard collection is never read.
    fn v2_pro_layouts(i: &HidInterface) -> Option<Vec<u8>> {
        Some(hex(match i.usage_page {
            0xFF68 => V2PRO_FF68,
            0xFF67 => V2PRO_FF67,
            page => panic!("collection {page:04X} has no vendor layout to check"),
        }))
    }

    #[test]
    fn the_v2_pro_is_its_own_unverified_aa_model() {
        // #221's keyboard, and the same name on the second id AJAZZ's
        // driver lists (its descriptors taken to be the same).
        for pid in [0x8802, 0x8803] {
            let board = v2_pro_board(pid, "AJAZZ AK980 V2 PRO");
            let found = classify(&board, &[], v2_pro_layouts);
            assert!(found.unknown.is_empty(), "{pid:04X}");
            assert_eq!(found.keyboards.len(), 1, "{pid:04X}");
            let k = &found.keyboards[0];
            assert_eq!((k.model.id.as_str(), k.protocol(), k.mode.pid), ("ajazz-ak980-v2-pro", Protocol::AjazzAa, pid));
            assert_eq!(k.record_id(), "ajazz-ak980-v2-pro.aa");
            assert_eq!(k.key(), "ajazz-ak980-v2-pro.aa:Usb");
            assert_eq!(k.command.as_ref().unwrap().usage_page, 0xFF68);
            assert_eq!(k.display.as_ref().unwrap().usage_page, 0xFF67);
            assert_eq!(k.standard_collections, 5);
            assert_eq!(k.product.as_deref(), Some("AJAZZ AK980 V2 PRO"));
            assert_eq!(wired_count(&found.keyboards), 1);
            // Firmware 0x0129 was never tried: the first write asks
            // (device.rs `FirmwareCheck`).
            assert_eq!(k.firmware, Some(0x0129));
            assert!(!k.mode.verified && !k.mode.firmware_verified(0x0129));
            let caps = k.capabilities();
            for c in [
                Capability::Lighting,
                Capability::PerKeyRgb,
                Capability::Keymap,
                Capability::Macros,
                Capability::Screen,
                Capability::Clock,
                Capability::Battery,
            ] {
                assert!(caps.contains(&c), "{pid:04X}: {c:?}");
            }
            assert_eq!(caps.contains(&Capability::Options), pid == 0x8803, "where AJAZZ's web driver offers them");
            // Layouts not read: the same mode, and opening the channels
            // checks them before anything is sent.
            assert_eq!(classify(&board, &[], |_| None).keyboards[0].model.id, "ajazz-ak980-v2-pro");
            assert_eq!(detect(&board, &[])[0].model.id, "ajazz-ak980-v2-pro");
        }
    }

    #[test]
    fn a_v2_pro_with_another_layout_asks_for_support() {
        // The name and the ids, but the "04 xx" family's channels: nothing
        // may be sent to it.
        let board = v2_pro_board(0x8802, "AJAZZ AK980 V2 PRO");
        let found = classify(&board, &[], |i| Some(hex(if i.usage_page == 0xFF68 { FF68 } else { FF13 })));
        assert!(found.keyboards.is_empty());
        assert_eq!(found.unknown.len(), 1);
        assert_eq!(found.unknown[0].key(), "0C45:8802:usb");
        assert_eq!(found.unknown[0].collections.len(), 7);
    }

    #[test]
    fn other_boards_on_the_v2_pros_ids_still_ask_for_support() {
        // Keyboards on these ids that are on no list of ours. No model
        // matches them: they are listed for "Request support" with every
        // collection, FF67 included (the app shows an AK980 PRO with that
        // channel as one on a new AJAZZ firmware), and no layout is read.
        for (pid, name) in [(0x8802, "AK980 PRO X"), (0x8803, "AJAZZ KEYBOARD X"), (0x8802, "AJAZZ X")] {
            let board = v2_pro_board(pid, name);
            let found = classify(&board, &[], |i| panic!("{name}: read {:04X}", i.usage_page));
            assert!(found.keyboards.is_empty(), "{name}");
            assert_eq!(found.unknown.len(), 1, "{name}");
            let k = &found.unknown[0];
            assert_eq!((k.key(), k.name()), (format!("0C45:{pid:04X}:usb"), Some(name)));
            assert_eq!(k.release, 0x0129);
            assert_eq!(k.collections.len(), 7);
            assert!(k.collections.iter().any(|&(page, _, _)| page == 0xFF67));
            assert!(detect(&board, &[]).is_empty(), "{name}");
        }
    }

    #[test]
    fn boards_ajazzs_driver_lists_on_the_v2_pros_ids_are_their_own_models() {
        for (pid, name, keys) in [(0x8802, "AK980 PRO", 97), (0x8802, "AJAZZ KEYBOARD", 87)] {
            let found = classify(&v2_pro_board(pid, name), &[], v2_pro_layouts);
            assert_eq!((found.keyboards.len(), found.unknown.len()), (1, 0), "{name}");
            let k = &found.keyboards[0];
            assert!(k.model.id.starts_with("board-"), "{name}: {}", k.model.id);
            assert_eq!((k.model.key_count, k.model.tested()), (keys, false), "{name}");
        }
    }

    /// A 2.4 GHz receiver on `0C45:FEFE` with a keyboard collection and a
    /// vendor one, reporting `product`.
    fn receiver(product: Option<&str>) -> [HidInterface; 2] {
        [(0x0001, 0x0006), (0xFF60, 0x0061)].map(|(page, usage)| HidInterface {
            product: product.map(Into::into),
            ..collection(0xFEFE, page, usage, "")
        })
    }

    #[test]
    fn only_the_ak980_pros_receiver_is_shown_as_one() {
        let found = classify(&receiver(Some(RECEIVER)), &[], |i| panic!("read {:04X}", i.usage_page));
        assert!(found.unknown.is_empty());
        assert_eq!(found.keyboards.len(), 1);
        let k = &found.keyboards[0];
        assert_eq!((k.model.id.as_str(), k.connection), ("ajazz-ak980-pro", ConnectionKind::Dongle));
        assert!(
            k.capabilities().iter().all(|c| kb_features::offered(*c, ConnectionKind::Dongle)),
            "only what the registry offers over the receiver"
        );
        // Other makers' receivers on the same ids, AJAZZ's for other
        // boards, one that names nothing: offered "Request support", not
        // shown as an AK980 PRO.
        for other in [Some("AULA NOVA98 Dongle"), Some("2.4G Dongle"), Some("Womier L98 2.4G"), Some(""), None] {
            let list = receiver(other);
            let found = classify(&list, &[], |i| panic!("read {:04X}", i.usage_page));
            assert!(found.keyboards.is_empty(), "{other:?}");
            assert_eq!(found.unknown.len(), 1, "{other:?}");
            assert_eq!(found.unknown[0].key(), "0C45:FEFE:usb");
            assert_eq!(found.unknown[0].collections.len(), 2);
            assert!(detect(&list, &[]).is_empty(), "{other:?}");
            assert_eq!(unknown_keyboards(&list).len(), 1, "{other:?}");
        }
        // Over Bluetooth the keyboard's advertised name is what counts.
        let peer = BlePeer {
            name: "AK980 PRO-1".into(),
            address: 1,
            address_text: "00:00:00:00:00:01".into(),
            connected: true,
        };
        let ble = [iface(0xFEFE, 0x0001, hid::Bus::Bluetooth, "")];
        let found = detect(&ble, &[peer]);
        assert_eq!((found.len(), found[0].connection), (1, ConnectionKind::Bluetooth));
    }

    /// `board` after the keyboard stopped answering when asked its name:
    /// every collection carries the one Windows stored.
    fn stored(board: impl IntoIterator<Item = HidInterface>) -> Vec<HidInterface> {
        board.into_iter().map(|i| HidInterface { product_stored: true, ..i }).collect()
    }

    #[test]
    fn a_keyboard_that_did_not_give_its_name_is_known_by_the_stored_one() {
        // Usage data, December 2026: the same AK980 PRO, some days by name,
        // some days "SONiX" without one.
        let found = classify(&stored(ak980_pro()), &[], descriptors(FF13, FF68));
        assert_eq!(found.keyboards.len(), 1);
        assert_eq!(found.keyboards[0].record_id(), "ajazz-ak980-pro");
        assert_eq!(found.keyboards[0].product.as_deref(), Some("AK980 PRO"));
        assert!(found.unknown.is_empty());
        // Only some of its collections did not answer: one keyboard, not a
        // known one beside an unknown one.
        let [keyboard, command, display] = ak980_pro();
        let mixed = [HidInterface { product_stored: true, ..keyboard }, command, display];
        let found = classify(&mixed, &[], descriptors(FF13, FF68));
        assert_eq!((found.keyboards.len(), found.unknown.len()), (1, 0));
        assert_eq!(found.keyboards[0].standard_collections, 1);
    }

    #[test]
    fn a_stored_name_alone_makes_no_keyboard() {
        // A bootloader that kept the ids, with the name from before: no
        // keyboard collection, or channels with another layout, or layouts
        // that cannot be read.
        let [_, command, display] = ak980_pro();
        let found = classify(&stored([command, display]), &[], descriptors(FF13, FF68));
        assert!(found.keyboards.is_empty() && found.unknown.is_empty());
        let found = classify(&stored(ak980_pro()), &[], |_| None);
        assert!(found.keyboards.is_empty());
        let found = classify(&stored(ak980_pro()), &[], descriptors("06 13 ff 09 01 a1 01 c0", FF68));
        assert!(found.keyboards.is_empty());
        // Without the layouts it is not taken for one either.
        assert!(detect(&stored(ak980_pro()), &[]).is_empty());
        // The receiver: known while its command channel is there.
        let link = classify(&stored(receiver(Some(RECEIVER))), &[], |_| None);
        assert_eq!((link.keyboards.len(), link.keyboards[0].connection), (1, ConnectionKind::Dongle));
        let [keyboard, _] = receiver(Some(RECEIVER));
        assert!(classify(&stored([keyboard]), &[], |_| None).keyboards.is_empty());
    }

    type Collections = &'static [(u16, u16, i32)];

    /// The new families' keyboards as their owners' reports list them:
    /// ids, name, and each collection (usage page, usage, interface).
    const NEW_KINDS: [(u16, u16, &str, Protocol, Collections); 6] = {
        const SHINETEK: Collections = &[
            (0xFF02, 0x0002, 0),
            (0x0001, 0x0006, 1),
            (0x0001, 0x0006, 2),
            (0x0001, 0x0080, 2),
            (0x000C, 0x0001, 2),
            (0xFF01, 0xFF01, 2),
        ];
        const OLDER: Collections = &[
            (0x0001, 0x0006, 0),
            (0x000C, 0x0001, 1),
            (0x0001, 0x0080, 1),
            (0xFF00, 0x0001, 1),
            (0x0001, 0x0006, 1),
            (0xFF01, 0x0001, 1),
        ];
        [
            (0x1A2C, 0xA036, "AK820MAX", Protocol::ShinetekFf02, SHINETEK),
            (0x1A2C, 0xA036, "AK820", Protocol::ShinetekFf02, SHINETEK),
            (0x1A2C, 0xA143, "AJAZZ Keyboard", Protocol::ShinetekFf02, SHINETEK),
            (0x1A2C, 0x6E81, "AK820", Protocol::ShinetekFf01, OLDER),
            (
                0x1CA6,
                0x5405,
                "AJAZZ Keyboard",
                Protocol::SparkLink,
                &[
                    (0x0001, 0x0006, 0),
                    (0x0001, 0x0006, 1),
                    (0x000C, 0x0001, 1),
                    (0x0001, 0x0080, 1),
                    (0x0001, 0x0002, 1),
                    (0xFFB0, 0x0001, 2),
                ],
            ),
            (
                0x1CA6,
                0x090E,
                "AJAZZ AK820 V2",
                Protocol::SparkLink,
                &[
                    (0x0001, 0x0006, 2),
                    (0xFFB0, 0x0001, 3),
                    (0x0001, 0x0006, 1),
                    (0xFFF0, 0x0001, 0),
                    (0x000C, 0x0001, 2),
                    (0x0001, 0x0002, 2),
                ],
            ),
        ]
    };

    fn on_usb(vid: u16, pid: u16, name: &str, collections: &[(u16, u16, i32)]) -> Vec<HidInterface> {
        collections
            .iter()
            .map(|&(page, usage, interface_number)| HidInterface {
                vid,
                interface_number,
                path: format!("{vid:04x}-{pid:04x}-{page:04x}-{usage:04x}"),
                ..collection(pid, page, usage, name)
            })
            .collect()
    }

    /// The layouts of the new families' vendor collections; reading any
    /// other is a mistake.
    fn new_layouts(i: &HidInterface) -> Option<Vec<u8>> {
        Some(hex(match (i.usage_page, i.usage) {
            (0xFF02, 0x0002) => "06 02 FF 09 02 A1 01 75 08 95 40 09 03 81 00 09 04 91 00 C0",
            (0xFF01, 0x0001) => "06 01 FF 09 01 A1 01 85 07 75 08 95 3F 09 04 91 02 09 03 B1 02 C0",
            (0xFFB0, 0x0001) => "06 B0 FF 09 01 A1 01 75 08 95 40 09 02 81 02 09 03 91 02 C0",
            other => panic!("the layout of {other:04X?} was read"),
        }))
    }

    /// Shinetek's three with a model file are those keyboards, by their ids
    /// and the names their owners' gave; what is written to them, their
    /// owner opens in the guide.
    #[test]
    fn shineteks_keyboards_are_told_by_ids_and_name() {
        for ((vid, pid, name, speaks, collections), id) in
            NEW_KINDS.into_iter().zip(["ajazz-ak820-max", "ajazz-ak820-max", "ajazz-ak108-v2", "ajazz-ak820"])
        {
            let found = classify(&on_usb(vid, pid, name, collections), &[], new_layouts);
            let [k] = &found.keyboards[..] else { panic!("{name}: {:?}", found.unknown) };
            assert_eq!((k.model.id.as_str(), k.protocol()), (id, speaks));
            let usage = k.command.as_ref().map(|i| (i.usage_page, i.usage));
            assert!(usage.is_some_and(|(p, u)| crate::shape::command_usage(p, u) == Some(speaks)), "{name}");
            assert!(k.display.is_none() && found.unknown.is_empty());
            assert!(speaks.facts().writable && !speaks.facts().results_carry, "only its owner opens it");
            // Every key's light is the one the family's own table has.
            let board = kb_protocol::shinetek::Board::from_usb(vid, pid).unwrap();
            let keys = &k.model.geometry.as_ref().unwrap().keys;
            let of = |hid| if hid == kb_protocol::shinetek::FN_KEY { 0xAF } else { hid };
            let lights: std::collections::BTreeMap<u8, u8> = board.leds().map(|(led, hid)| (led, of(hid))).collect();
            assert_eq!(keys.iter().map(|k| (k.led, k.hid)).collect::<std::collections::BTreeMap<_, _>>(), lights);
        }
    }

    /// SparkLink's two with a model file are those keyboards. They have no
    /// drawing until they have told theirs.
    #[test]
    fn sparklinks_keyboards_are_told_by_ids_and_name() {
        let of_it = NEW_KINDS.into_iter().filter(|k| k.3 == Protocol::SparkLink);
        for ((vid, pid, name, speaks, collections), id) in of_it.zip(["ajazz-ak980-max", "ajazz-ak820-v2"]) {
            let found = classify(&on_usb(vid, pid, name, collections), &[], new_layouts);
            let [k] = &found.keyboards[..] else { panic!("{name}: {:?}", found.unknown) };
            assert_eq!((k.model.id.as_str(), k.protocol(), k.record_id()), (id, speaks, format!("{id}.spark")));
            assert_eq!(k.command.as_ref().map(|i| (i.usage_page, i.usage)), Some((0xFFB0, 0x0001)), "{name}");
            assert!(k.display.is_none() && found.unknown.is_empty());
            assert!(k.model.magnetic && k.model.geometry.is_none());
            assert!(speaks.facts().writable && !speaks.facts().results_carry, "only its owner opens it");
        }
    }

    /// Known, listed with what it speaks, and not driven: no channel of it is
    /// among the ones the app opens, under a name nobody gave yet.
    #[test]
    fn the_new_families_are_known_and_not_driven() {
        for (vid, pid, name, speaks, collections) in NEW_KINDS {
            assert!(!name.contains("K87"));
            let name = "K87 Max";
            let found = classify(&on_usb(vid, pid, name, collections), &[], new_layouts);
            assert!(found.keyboards.is_empty(), "{name}");
            let [k] = &found.unknown[..] else { panic!("{name}: {:?}", found.unknown) };
            assert_eq!((k.vid, k.pid, k.name(), k.speaks), (vid, pid, Some(name), Some(speaks)));
            assert!(!k.family && !k.receiver && k.waiting.is_none());
            let channel = match speaks {
                Protocol::ShinetekFf02 => "ff02-0002",
                Protocol::ShinetekFf01 => "ff01-0001",
                _ => "ffb0-0001",
            };
            assert!(k.command_path().is_some_and(|p| p.ends_with(channel)), "{name}");
            // Two of them are one entry, which still counts them.
            let mut two = on_usb(vid, pid, name, collections);
            two.extend(
                on_usb(vid, pid, name, collections)
                    .into_iter()
                    .map(|i| HidInterface { path: format!("second-{}", i.path), ..i }),
            );
            let found = classify(&two, &[], new_layouts);
            let [k] = &found.unknown[..] else { panic!("{name}: {:?}", found.unknown) };
            let paths: Vec<&str> = k.command_paths().collect();
            assert!(paths.len() == 2 && k.command_path() == Some(paths[0]), "{name}: {paths:?}");
            assert!(paths[1].starts_with("second-") && paths[1].ends_with(channel), "{name}: {paths:?}");
        }
        // Another brand's keyboard of SparkLink's is known too.
        let (.., collections) = NEW_KINDS[4];
        let found = classify(&on_usb(0x1CA6, 0x3009, "SU66 Max", collections), &[], new_layouts);
        assert_eq!(found.unknown[0].speaks, Some(Protocol::SparkLink));
        // Beside a keyboard the app drives.
        let mut both = ak980_pro().to_vec();
        both.extend(on_usb(0x1CA6, 0x3009, "SU66 Max", collections));
        let found = classify(&both, &[], |i| if i.vid == 0x1CA6 { new_layouts(i) } else { descriptors(FF13, FF68)(i) });
        assert_eq!((found.keyboards.len(), found.unknown.len()), (1, 1));
        assert_eq!(found.keyboards[0].record_id(), "ajazz-ak980-pro");
    }

    /// The families' own modules and the table of the families name the same
    /// keyboards.
    #[test]
    fn the_new_families_modules_and_the_table_agree() {
        use kb_protocol::shinetek::{Board, Dialect, VID};
        for b in Board::ALL {
            let speaks = match b.dialect() {
                Dialect::Ff02 => Protocol::ShinetekFf02,
                Dialect::Ff01 => Protocol::ShinetekFf01,
            };
            for p in [Protocol::ShinetekFf02, Protocol::ShinetekFf01] {
                assert_eq!(p.facts().usb_ids.has(VID, b.pid()), p == speaks, "{b:?}");
            }
            let (page, usage) = b.dialect().usage();
            assert_eq!(crate::shape::command_usage(page, usage), Some(speaks));
        }
        assert!((0..=u16::MAX).all(|pid| {
            let known = Board::from_usb(VID, pid).is_some();
            [Protocol::ShinetekFf02, Protocol::ShinetekFf01].iter().any(|p| p.facts().usb_ids.has(VID, pid)) == known
        }));
        let spark = Protocol::SparkLink.facts().usb_ids;
        assert!(spark.has(crate::spark::VID, 0x5405) && crate::spark::OTHER_IDS.iter().all(|&(v, p)| spark.has(v, p)));
        let usage = crate::shape::command_usage(crate::spark::COMMAND_USAGE_PAGE, crate::spark::COMMAND_USAGE);
        assert_eq!(usage, Some(Protocol::SparkLink));
    }

    /// The same channel on a keyboard these commands are not for: its layout
    /// is not even read.
    #[test]
    fn a_new_familys_commands_are_for_its_own_keyboards_only() {
        fn never(i: &HidInterface) -> Option<Vec<u8>> {
            panic!("the layout of {:04X} was read", i.usage_page)
        }
        let (.., shinetek) = NEW_KINDS[0];
        let (.., older) = NEW_KINDS[3];
        let (.., spark) = NEW_KINDS[4];
        for (vid, pid, name, collections) in [
            // Shinetek's others: one of them resets itself under a header of
            // its own on this channel.
            (0x1A2C, 0xA037, "AK820 Pro", shinetek),
            (0x1A2C, 0xA144, "AJAZZ Keyboard", shinetek),
            (0x1A2C, 0x6E82, "AK820", older),
            // FFB0 is any maker's page to use.
            (0x1038, 0x1610, "AJAZZ lookalike", spark),
            (0x3CA2, 0x1201, "AK680", spark),
            (0x1CA4, 0x0602, "AJAZZ Keyboard", spark),
        ] {
            let found = classify(&on_usb(vid, pid, name, collections), &[], never);
            assert!(found.keyboards.is_empty(), "{vid:04X}:{pid:04X}");
            assert!(found.unknown.iter().all(|k| k.speaks.is_none()), "{vid:04X}:{pid:04X}");
        }
        // SteelSeries' own page, where SparkLink's first question restarts
        // the keyboard: not one of ours at all.
        let steel = on_usb(0x1038, 0x1610, "SteelSeries Apex", &[(0x0001, 0x0006, 0), (0xFFC0, 0x0001, 1)]);
        assert!(classify(&steel, &[], never).unknown.is_empty());
        // Without a name it may be in its bootloader; a stored name is not
        // one it gave. (A model's counts where its layout is there in full.)
        let nameless: Vec<_> =
            on_usb(0x1CA6, 0x5405, "", spark).into_iter().map(|i| HidInterface { product: None, ..i }).collect();
        assert!(classify(&nameless, &[], never).unknown.iter().all(|k| k.speaks.is_none()));
        let from_before = stored(on_usb(0x1CA6, 0x5405, "K87 Max", spark));
        assert!(classify(&from_before, &[], never).unknown.iter().all(|k| k.speaks.is_none()));
        // A mouse of the same maker, and a receiver, are not asked.
        let mouse = on_usb(0x1CA6, 0x2001, "AJ199", &[(0x0001, 0x0002, 0), (0x0001, 0x0006, 1), (0xFFB0, 0x0001, 2)]);
        assert!(classify(&mouse, &[], new_layouts).unknown.iter().all(|k| k.speaks.is_none()));
        let receiver = classify(&on_usb(0x1CA6, 0x5406, "AJAZZ 2.4G", spark), &[], new_layouts);
        assert!(receiver.unknown.iter().all(|k| k.receiver && k.speaks.is_none()));
        // The right ids and usage, another layout.
        let found = classify(&on_usb(0x1CA6, 0x5405, "AJAZZ Keyboard", spark), &[], |_| {
            Some(hex("06 B0 FF 09 01 A1 01 85 05 75 08 95 40 09 02 81 02 09 03 91 02 C0"))
        });
        assert!(found.unknown.iter().all(|k| k.speaks.is_none()));
    }

    /// A keyboard of the list ("AA") that comes with SparkLink's channel and
    /// without its own is another board under the same ids and name: offered
    /// "Send keyboard details" instead of shown as a keyboard nothing works
    /// on, and asked nothing.
    #[test]
    fn a_listed_keyboard_on_another_makers_chip_is_not_the_listed_one() {
        let listed = |p: &str| {
            let all = catalogue().unwrap().iter();
            all.flat_map(|m| m.modes.iter().map(move |q| (m, q))).find(|(_, q)| q.product_is.iter().any(|n| n == p))
        };
        let (m, mode) = listed("AULA F104ProV2").expect("on the list");
        assert_eq!(m.protocol_of(mode), Protocol::AjazzAa);
        let (.., spark) = NEW_KINDS[4];
        let found = classify(&on_usb(mode.vid, mode.pid, "AULA F104ProV2", spark), &[], new_layouts);
        assert!(found.keyboards.is_empty());
        assert_eq!((found.unknown.len(), found.unknown[0].speaks), (1, None));
        // With its own channel it is the listed one, whatever else is there.
        let own = [(0x0001, 0x0006, 0), (0xFFB0, 0x0001, 2), (0xFF68, 0x0061, 3), (0xFF67, 0x0061, 4)];
        let found = classify(&on_usb(mode.vid, mode.pid, "AULA F104ProV2", &own), &[], |i| match i.usage_page {
            0xFF68 => Some(hex(AA_769_FF68)),
            0xFF67 => Some(hex(AA_769_FF67)),
            _ => new_layouts(i),
        });
        assert_eq!(found.keyboards.first().map(|k| k.model.id.as_str()), Some(m.id.as_str()));
        assert!(found.unknown.is_empty());

        // A channel of its own whose layout is another one's, or can't be
        // read: as if SparkLink's were not there. So is one of the "04 xx"
        // family, which wins in whatever order the two are listed.
        let listed_as = |f: &Found| {
            let keyboards: Vec<String> = f.keyboards.iter().map(|k| k.model.id.clone()).collect();
            let unknown: Vec<_> = f.unknown.iter().map(|k| (k.key(), k.speaks, k.family)).collect();
            (keyboards, unknown)
        };
        for (page, usage, layout) in
            [(0xFF68, 0x0061, None), (0xFF68, 0x0061, Some(FF68)), (0xFF13, 0x0001, None), (0xFF13, 0x0001, Some(FF13))]
        {
            let found = |collections: &[(u16, u16, i32)]| {
                let on_usb = on_usb(mode.vid, mode.pid, "AULA F104ProV2", collections);
                let found = classify(&on_usb, &[], |i| match i.usage_page {
                    p if p == page => layout.map(hex),
                    _ => new_layouts(i),
                });
                listed_as(&found)
            };
            let (keys, own, other) = ((0x0001, 0x0006, 0), (page, usage, 1), (0xFFB0, 0x0001, 2));
            let without = found(&[keys, own]);
            assert!(without.0.len() + without.1.len() > 0, "{page:04X}");
            assert_eq!(found(&[keys, own, other]), without, "{page:04X}");
            assert_eq!(found(&[keys, other, own]), without, "{page:04X}, listed after SparkLink's");
            let ff13 = (page, layout.is_some()) == (0xFF13, true);
            assert_eq!(without.0.first().is_some_and(|id| id.starts_with("family-")), ff13, "{page:04X}");
        }
    }

    #[test]
    fn boards_of_our_families_are_found_under_any_makers_ids() {
        let board = |vid: u16, pid: u16, name: &str, page: u16, usage: u16| {
            [(0x0001, 0x0006), (0x000C, 0x0001), (page, usage)]
                .map(|(p, u)| HidInterface { vid, ..collection(pid, p, u, name) })
                .to_vec()
        };
        let layouts = |i: &HidInterface| match i.usage_page {
            0xFF13 => Some(hex(FF13)),
            0xFF68 => Some(hex(AA_FF68)),
            page => panic!("collection {page:04X} is not a command channel"),
        };
        for (vid, pid, name, page, usage) in [
            (0x0DB0, 0xEA47, "MSI FORGE GK600 GAMING KEYBOARD", 0xFF13, 0x0001),
            (0x05AC, 0x024F, "GMK67", 0xFF13, 0x0001),
            (0x38A6, 0x2747, "NOVA Q87", 0xFF68, 0x0061),
        ] {
            let found = classify(&board(vid, pid, name, page, usage), &[], layouts);
            // Only the "04 xx" family is driven without a model file.
            assert_eq!(found.keyboards.len(), usize::from(page == 0xFF13), "{name}");
            assert_eq!(found.unknown.len(), 1, "{name}");
            assert_eq!(found.unknown[0].name(), Some(name));
            assert_eq!(found.unknown[0].family, page == 0xFF13, "{name}");
            assert_eq!(found.unknown[0].collections.len(), 3, "{name}: with its keyboard collection");
        }
        // The usage with another layout, or one that cannot be read, is
        // somebody else's keyboard; so is one without such a channel, whose
        // layouts are never read.
        let other = board(0x3434, 0x0001, "Q1", 0xFF13, 0x0001);
        assert!(classify(&other, &[], |_| Some(hex("06 13 ff 09 01 a1 01 c0"))).unknown.is_empty());
        assert!(classify(&other, &[], |_| None).unknown.is_empty());
        let plain = board(0x046D, 0xC31C, "USB Keyboard", 0xFF00, 0x0001);
        assert!(classify(&plain, &[], |i| panic!("read {:04X}", i.usage_page)).unknown.is_empty());
        // No keyboard collection: not a keyboard.
        let lone = [HidInterface { vid: 0x0DB0, ..collection(0xEA47, 0xFF13, 0x0001, "X") }];
        assert!(classify(&lone, &[], layouts).unknown.is_empty());
    }

    #[test]
    fn the_users_pick_is_driven_when_its_layout_fits() {
        let board = |name: &str| {
            [(0x0001, 0x0006), (0xFF13, 0x0001), (0xFF68, 0x0061)]
                .map(|(p, u)| HidInterface { vid: 0x05AC, ..collection(0x024F, p, u, name) })
        };
        let choices = |name| kb_devices::choices::of(0x05AC, 0x024F, name, |page| page == 0xFF13);
        let pick = |model| Pick { model, vid: 0x05AC, pid: 0x024F };

        // Nobody said which: only what needs no layout, and its details help.
        let generic = board("Gaming Keyboard");
        let found = classify_chosen(&generic, &[], &[], false, descriptors(FF13, FF68));
        assert!(found.keyboards[0].model.id.starts_with("family-") && found.unknown.len() == 1);

        // The AC100 MAX says no name at all; its owner may pick it too.
        for (interfaces, name) in [(generic.clone(), Some("Gaming Keyboard")), (board(""), None)] {
            for m in choices(name) {
                let found = classify_chosen(&interfaces, &[], &[pick(m)], false, descriptors(FF13, FF68));
                assert_eq!((found.keyboards.len(), found.unknown.len()), (1, 0), "{}", m.id);
                let k = &found.keyboards[0];
                assert_eq!((k.model.id.as_str(), k.standard_collections), (m.id.as_str(), 1));
                assert!(k.command.is_some() && k.display.is_some());
                // Channels with another layout are not this family's.
                let other =
                    classify_chosen(&interfaces, &[], &[pick(m)], false, |_| Some(hex("06 13 ff 09 01 a1 01 c0")));
                assert!(other.keyboards.is_empty(), "{}", m.id);
            }
        }
        // A pick says nothing about another keyboard.
        let pick = pick(choices(Some("Gaming Keyboard"))[0]);
        assert!(classify_chosen(&board("Q1 X"), &[], &[pick], false, descriptors(FF13, FF68)).keyboards[0]
            .model
            .id
            .starts_with("family-"));
    }

    /// The AK820 MAX as three owners reported it: its screen channel is not
    /// the "AA" family's, and its lights are.
    #[test]
    fn a_screen_channel_of_its_own_is_left_alone() {
        const SCREEN: &str =
            "06 67 ff 09 61 a1 01 09 63 15 00 26 ff 00 75 08 96 00 10 91 02 09 62 15 00 26 ff 00 75 08 \
                              95 40 b1 02 c0";
        for pid in [0x8033, 0x80B1] {
            let board =
                [(0x0001, 0x0006), (0xFF67, 0x0061), (0xFF68, 0x0061)].map(|(p, u)| collection(pid, p, u, "AK820MAX"));
            let layouts = |i: &HidInterface| match i.usage_page {
                0xFF67 => Some(hex(SCREEN)),
                0xFF68 => Some(hex(AA_FF68)),
                _ => None,
            };
            let found = classify(&board, &[], layouts);
            assert!(found.unknown.is_empty(), "{pid:04X}");
            let k = &found.keyboards[0];
            assert!(k.model.listed() && k.command.is_some() && k.display.is_none(), "{pid:04X}");
            let caps = k.capabilities();
            assert!(caps.contains(&Capability::Lighting) && !caps.contains(&Capability::Screen));
        }
    }

    /// A name the list knows for the "AA" family only, on a "04 xx" board:
    /// so came the AULA S75 Pro in the reports of 2026-12-21, before its
    /// keys were on the list.
    #[test]
    fn a_name_known_for_the_other_family_leaves_the_light_effects() {
        let board =
            [(0x0001, 0x0006), (0xFF13, 0x0001), (0xFF68, 0x0061)].map(|(p, u)| collection(0x800A, p, u, "ALU85A"));
        let listed = match_interface(catalogue().unwrap(), &probe(&board[0])).expect("on the list");
        assert_eq!(listed.protocol, Protocol::AjazzAa);
        let found = classify(&board, &[], descriptors(FF13, FF68));
        assert_eq!(
            found.keyboards.iter().map(|k| k.model.id.as_str()).collect::<Vec<_>>(),
            ["family-0c45-800a-alu85a"]
        );
        assert!(found.keyboards[0].command.is_some());
        assert!(found.unknown.len() == 1 && found.unknown[0].family, "its details still help");
        // Without the screen's channel too: nothing there speaks "AA".
        let found = classify(&board[..2], &[], descriptors(FF13, FF68));
        assert_eq!(found.keyboards[0].model.id, "family-0c45-800a-alu85a");
    }

    /// A keyboard nobody has tried does not stop the writes of one that was.
    #[test]
    fn an_untried_keyboard_waits_beside_a_tried_one() {
        // On the list, by its own name (boards.json).
        let m = catalogue().unwrap().iter().find(|m| m.id.starts_with("board-") && m.protocol == Protocol::SonixFf13);
        let m = m.unwrap();
        let mode = &m.modes[0];
        let listed = [(0x0001, 0x0006), (0xFF13, 0x0001), (0xFF68, 0x0061)]
            .map(|(p, u)| HidInterface { vid: mode.vid, ..collection(mode.pid, p, u, &mode.product_is[0]) });
        let alone = classify(&listed, &[], descriptors(FF13, FF68));
        assert_eq!((alone.keyboards[0].model.id.as_str(), alone.unknown.len()), (m.id.as_str(), 0));

        let both: Vec<HidInterface> = listed.iter().cloned().chain(ak980_pro()).collect();
        let found = classify(&both, &[], descriptors(FF13, FF68));
        assert_eq!(found.keyboards.iter().map(|k| k.model.id.as_str()).collect::<Vec<_>>(), ["ajazz-ak980-pro"]);
        assert_eq!(wired_count(&found.keyboards), 1, "it is written to as ever");
        assert_eq!(found.unknown.iter().map(|k| k.waiting).collect::<Vec<_>>(), [Some(m.name.as_str())]);
        // The same for a tried one that answers over its receiver, and only
        // while it does.
        let receiver = [(0x0001, 0x0006), (0xFF60, 0x0061)].map(|(p, u)| collection(0xFEFE, p, u, RECEIVER));
        let both: Vec<HidInterface> = listed.iter().cloned().chain(receiver).collect();
        let see = |radio| classify_chosen(&both, &[], &[], radio, descriptors(FF13, FF68));
        let found = see(true);
        assert_eq!((found.keyboards.len(), found.keyboards[0].connection), (1, ConnectionKind::Dongle));
        assert_eq!(found.unknown[0].waiting, Some(m.name.as_str()));
        assert!(see(false).keyboards.iter().any(|k| k.model.id == m.id));
        // One other owners tried waits beside this project's own too, and
        // comes before one nobody did.
        let ak820 =
            [(0x0001, 0x0006), (0xFF13, 0x0001), (0xFF68, 0x0061)].map(|(p, u)| collection(0x800A, p, u, "AK820"));
        let with = |other: Vec<HidInterface>| {
            let both: Vec<HidInterface> = ak820.iter().cloned().chain(other).collect();
            let found = classify(&both, &[], descriptors(FF13, FF68));
            found.keyboards.iter().map(|k| k.model.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(with(ak980_pro().to_vec()), ["ajazz-ak980-pro"]);
        assert_eq!(with(listed.to_vec()), ["ajazz-ak820-pro"]);
        // Without its command channel it can't be written to, and keeps no
        // place.
        let plain = ak980_pro().into_iter().filter(|i| i.usage_page < 0xFF00);
        let quiet: Vec<HidInterface> = listed.iter().cloned().chain(plain).collect();
        assert!(classify(&quiet, &[], descriptors(FF13, FF68)).keyboards.iter().any(|k| k.model.id == m.id));
    }

    #[test]
    fn an_ajazz_mouse_is_not_an_unknown_keyboard() {
        // Usage data, December 2026.
        let mouse = HidInterface { vid: 0xA8A4, ..collection(0x2255, 0x0001, 0x0006, "AJAZZ AJ139 V2 MC") };
        assert!(unknown_keyboards(&[mouse]).is_empty());
        // A gaming mouse's receiver (reports 30, 73 and 75): the pointer first,
        // the keyboard for its side buttons on another interface.
        let part = |usage, n, vid| HidInterface {
            vid,
            interface_number: n,
            ..collection(0x504B, 0x0001, usage, "AJAZZ 2.4G")
        };
        assert!(unknown_keyboards(&[part(0x0002, 0, 0x3151), part(0x0006, 1, 0x3151)]).is_empty());
        // A keyboard with a pointer of its own, and SONiX's receivers, stay.
        assert_eq!(unknown_keyboards(&[part(0x0006, 0, 0x3151), part(0x0002, 0, 0x3151)]).len(), 1);
        assert_eq!(unknown_keyboards(&[part(0x0002, 0, SONIX_VID), part(0x0006, 1, SONIX_VID)]).len(), 1);
        for keyboard in ["AJAZZ AK820", "AJAZZ KEYBOARD", "AJAZZ AK029", "AJAZZ"] {
            let k = HidInterface { vid: 0x3151, ..collection(0x4011, 0x0001, 0x0006, keyboard) };
            assert_eq!(unknown_keyboards(&[k]).len(), 1, "{keyboard}");
        }
    }

    /// A device in an owner's report: ids, name, and its collections (page,
    /// usage, interface).
    type Reported<'a> = (u16, u16, &'a str, &'a [(u16, u16, i32)]);

    fn reported(&(vid, pid, product, collections): &Reported) -> Vec<HidInterface> {
        collections
            .iter()
            .map(|&(page, usage, n)| HidInterface { vid, interface_number: n, ..collection(pid, page, usage, product) })
            .collect()
    }

    // SONiX's receivers. Windows lists the collections in an order of its
    // own on each computer.
    const SONIX_RX: &[(u16, u16, i32)] = &[
        (0x0001, 0x0006, 0),
        (0x0001, 0x0002, 1),
        (0x000C, 0x0001, 2),
        (0x0001, 0x0080, 2),
        (0x0001, 0x0006, 2),
        (0x0001, 0x000E, 2),
        (0xFFFF, 0x0001, 2),
        (0xFF60, 0x0061, 3),
        (0xFF59, 0x0061, 4),
    ];
    // HFD's: release 0x0115, and 0x0113, whose first interface is a pointer.
    const HFD_RX: &[(u16, u16, i32)] = &[
        (0x0001, 0x0006, 0),
        (0x0001, 0x0002, 1),
        (0x0001, 0x0006, 2),
        (0x000C, 0x0001, 2),
        (0x0001, 0x0080, 2),
        (0xFF80, 0x0001, 3),
        (0xFF70, 0x0071, 4),
    ];
    const HFD_RX_POINTER: &[(u16, u16, i32)] = &[
        (0x0001, 0x0002, 0),
        (0x0001, 0x0006, 1),
        (0x0001, 0x0006, 1),
        (0x000C, 0x0001, 1),
        (0x0001, 0x0080, 1),
        (0xFF80, 0x0001, 2),
        (0xFF70, 0x0071, 3),
    ];
    const RECEIVERS: [(u16, Reported); 11] = [
        (32, (0x05AC, 0x024F, "AJAZZ AK820 MAX 2.4G", SONIX_RX)),
        (51, (0x0C45, 0xFDFD, "2.4G Dongle", SONIX_RX)),
        (55, (0x0C45, 0xFEFE, "2.4G Dongle", SONIX_RX)),
        (66, (0x0C45, 0xFEFC, "HS USB Dongle", HFD_RX)),
        (67, (0x0C45, 0xFDFD, "2.4G Dongle", SONIX_RX)),
        (76, (0x0C45, 0xFEFE, "2.4G Dongle", SONIX_RX)),
        (81, (0x0C45, 0xFDFD, "2.4G Dongle", SONIX_RX)),
        (83, (0x0C45, 0xFDFD, "2.4G Dongle", SONIX_RX)),
        (84, (0x0C45, 0xFEFE, "2.4G Dongle", SONIX_RX)),
        (85, (0x0C45, 0xFEFC, "AJAZZ AK820MAX", HFD_RX_POINTER)),
        (102, (0x0C45, 0xFEFC, "HS USB Dongle", HFD_RX_POINTER)),
    ];

    /// Every receiver owners reported, by its channels alone: under any ids
    /// and any name it is one device on the list, and nothing of it is read.
    #[test]
    fn a_receiver_is_known_by_its_channels() {
        for (report, device) in RECEIVERS {
            let mut list = reported(&device);
            for _ in 0..2 {
                let found = classify(&list, &[], |i| panic!("report {report}: read {:04X}", i.usage_page));
                assert!(found.keyboards.is_empty(), "report {report}");
                assert_eq!(found.unknown.len(), 1, "report {report}");
                assert!(found.unknown[0].receiver, "report {report}");
                list.reverse();
            }
            // The same receiver as AULA and EPOMAKER sell it: Apple's ids, no
            // brand in its name.
            for name in ["2.4G Dongle", "2.4G Wireless Receiver", "Keyboard", ""] {
                let found = unknown_keyboards(&reported(&(0x05AC, 0x024F, name, device.3)));
                assert_eq!(found.len(), 1, "report {report}, {name:?}");
                assert!(found[0].receiver && found[0].key() == "05AC:024F:usb", "report {report}, {name:?}");
            }
        }
        let of = |report| {
            let (_, device) = RECEIVERS.iter().find(|r| r.0 == report).unwrap();
            unknown_keyboards(&reported(device))[0].receiver_of()
        };
        assert_eq!((of(32), of(85)), (Some("AJAZZ AK820 MAX"), Some("AJAZZ AK820 MAX")));
        assert_eq!((of(51), of(66)), (None, None), "a name that says no keyboard");
    }

    /// One of the two channels alone is no receiver: report 79's AK35I takes
    /// its commands on `FF60/0061`, as QMK and VIA keyboards do.
    #[test]
    fn a_keyboard_with_one_of_a_receivers_channels_is_a_keyboard() {
        const AK35I: &[(u16, u16, i32)] = &[
            (0x0001, 0x0006, 0),
            (0xFF60, 0x0061, 1),
            (0x0001, 0x0006, 2),
            (0x0001, 0x0002, 2),
            (0x0001, 0x0080, 2),
            (0x000C, 0x0001, 2),
        ];
        let found = unknown_keyboards(&reported(&(0x36B0, 0x30AE, "AJAZZ AK35I", AK35I)));
        assert_eq!(found.len(), 1);
        assert!(!found[0].receiver && found[0].receiver_of().is_none());
        // Another maker's, with nothing of AJAZZ in its name: not ours to list.
        assert!(unknown_keyboards(&reported(&(0x3434, 0x0321, "Keychron V1", AK35I))).is_empty());
        // Two devices with one of the channels each are two keyboards.
        let half = |pid, channel| (0x36B0, pid, "AJAZZ AK35I", [(0x0001, 0x0006, 0), (channel, 0x0061, 1)]);
        let [a, b] = [half(0x30AE, 0xFF60), half(0x30AF, 0xFF59)];
        let both: Vec<HidInterface> = [reported(&(a.0, a.1, a.2, &a.3[..])), reported(&(b.0, b.1, b.2, &b.3[..]))]
            .into_iter()
            .flatten()
            .collect();
        let found = unknown_keyboards(&both);
        assert_eq!(found.iter().map(|k| k.receiver).collect::<Vec<_>>(), [false, false]);
    }

    /// The gaming mice's receivers of reports 30, 73 and 75 say "2.4G" too.
    #[test]
    fn a_mouses_receiver_is_not_listed() {
        const YJX: &[(u16, u16, i32)] = &[
            (0x0001, 0x0002, 0),
            (0x000C, 0x0001, 0),
            (0x0001, 0x0080, 0),
            (0xFFA5, 0x0088, 0),
            (0x0001, 0x0006, 1),
            (0x000C, 0x0001, 1),
            (0x0001, 0x0080, 1),
            (0xFF05, 0x0002, 1),
            (0xFF06, 0x0002, 1),
            (0xFF01, 0x0010, 2),
        ];
        const OTHER: &[(u16, u16, i32)] = &[
            (0x0001, 0x0002, 0),
            (0x000C, 0x0001, 1),
            (0x0001, 0x0080, 1),
            (0x0001, 0x0006, 1),
            (0xFFFF, 0x0001, 1),
            (0xFFFF, 0x0002, 2),
        ];
        let mice: [(u16, Reported); 3] = [
            (30, (0xA8A5, 0x2255, "AJAZZ 2.4G", YJX)),
            (73, (0x3151, 0x402D, "AJAZZ 2.4G 8K", OTHER)),
            (75, (0x3151, 0x504B, "AJAZZ 2.4G", OTHER)),
        ];
        for (report, mouse) in mice {
            assert!(unknown_keyboards(&reported(&mouse)).is_empty(), "report {report}");
        }
        // A mouse that gives its own name stays out on any channels.
        assert!(unknown_keyboards(&reported(&(0x05AC, 0x024F, "AJAZZ AJ139 V2 MC", SONIX_RX))).is_empty());
    }

    /// Without the channels (older details, another maker's), the ids and
    /// the name still tell.
    #[test]
    fn a_receiver_is_known_by_its_ids_or_its_name_too() {
        let of = |vid, pid, product: Option<&str>, maker: Option<&str>, bus| {
            let k = HidInterface {
                vid,
                bus,
                manufacturer: maker.map(Into::into),
                product: product.map(Into::into),
                ..collection(pid, 0x0001, 0x0006, "")
            };
            let mut found = unknown_keyboards(&[k]);
            assert_eq!(found.len(), 1, "{vid:04X}:{pid:04X} {product:?}");
            found.remove(0).receiver
        };
        let usb = |vid, pid, product, maker| of(vid, pid, product, maker, hid::Bus::Usb);
        // SONiX's receiver ids, whatever the name; the GK20 Pro's give no hint.
        for pid in [0xFEF9, 0xFEFA, 0xFEFB, 0xFEFC, 0xFEFD, 0xFEFE, 0xFE11, 0xFE12] {
            assert!(usb(SONIX_VID, pid, Some("GK20 Pro 96"), None) && usb(SONIX_VID, pid, None, None), "{pid:04X}");
        }
        // A name that says so, any case and spacing.
        for name in ["HS USB Dongle", "AULA 2.4 GHz Wireless", "Wireless RECEIVER", "AK980 PRO 2.4g"] {
            assert!(usb(SONIX_VID, 0x7000, Some(name), None), "{name}");
            assert!(usb(0x258A, 0x0049, Some(name), Some("AJAZZ")), "{name}");
        }
        assert!(usb(SONIX_VID, 0x8009, None, Some("2.4G Keyboard")), "the maker's name stands in");
        // Keyboards, and ids beside the receivers'.
        for (vid, pid, name) in [
            (SONIX_VID, 0x8009, Some("SONiX AK820 PRO")),
            (SONIX_VID, 0xFEF8, Some("AK980 PRO")),
            (SONIX_VID, 0xFEFF, None),
            (SONIX_VID, 0xFE10, None),
            (0x258A, 0xFEFE, Some("AJAZZ Gaming Keyboard")),
        ] {
            assert!(!usb(vid, pid, name, None), "{vid:04X}:{pid:04X} {name:?}");
        }
        // Never a device on Bluetooth: receivers sit on USB.
        assert!(!of(SONIX_VID, 0xFEFC, Some("HS USB Dongle"), None, hid::Bus::Bluetooth));
    }

    #[test]
    fn a_family_board_without_a_model_file_is_driven_by_its_own_model() {
        // A keyboard in no list of ours.
        let q75 = |name: &str| {
            [(0x0001, 0x0006), (0x000C, 0x0001), (0xFF13, 0x0001), (0xFF68, 0x0061)]
                .map(|(page, usage)| collection(0x800A, page, usage, name))
        };
        let found = classify(&q75("NOVA Q75"), &[], descriptors(FF13, FF68));
        assert_eq!(found.keyboards.len(), 1);
        let k = &found.keyboards[0];
        assert_eq!((k.model.name.as_str(), k.connection), ("NOVA Q75", ConnectionKind::Usb));
        assert_eq!(k.protocol(), Protocol::SonixFf13);
        assert_eq!(k.command.as_ref().unwrap().usage_page, 0xFF13);
        assert!(k.display.is_none(), "its screen's size is not known: the channel is not used");
        assert_eq!(k.capabilities(), vec![Capability::Lighting, Capability::Clock]);
        assert!(!k.model.tested(), "every way of writing starts locked");
        assert_eq!(k.record_id(), "family-0c45-800a-nova-q75");
        // Its details are still wanted.
        assert_eq!((found.unknown.len(), found.unknown[0].family), (1, true));
        assert_eq!(found.unknown[0].collections.len(), 4);
        // Without the screen channel, no clock.
        let [keyboard, consumer, command, _] = q75("NOVA Q98");
        let found = classify(&[keyboard, consumer, command], &[], descriptors(FF13, FF68));
        assert_eq!(found.keyboards[0].capabilities(), vec![Capability::Lighting]);
        // A model file comes first.
        let found = classify(&ak980_pro(), &[], descriptors(FF13, FF68));
        assert_eq!((found.keyboards[0].model.id.as_str(), found.unknown.len()), ("ajazz-ak980-pro", 0));
    }

    #[test]
    fn a_family_board_needs_its_layout_a_name_and_keys() {
        let board = |name: &str| [(0x0001, 0x0006), (0xFF13, 0x0001)].map(|(p, u)| collection(0x800A, p, u, name));
        assert_eq!(classify(&board("NOVA Q87"), &[], descriptors(FF13, FF68)).keyboards.len(), 1);
        // Another layout, or one that cannot be read.
        for desc in [Some(hex("06 13 ff 09 01 a1 01 c0")), None] {
            let found = classify(&board("NOVA Q87"), &[], |_| desc.clone());
            assert!(found.keyboards.is_empty());
            assert_eq!((found.unknown.len(), found.unknown[0].family), (1, false));
        }
        // No name: it may be in its bootloader, and nothing is read.
        for nameless in ["", "Model_Number"] {
            let found = classify(&board(nameless), &[], |i| panic!("read {:04X}", i.usage_page));
            assert!(found.keyboards.is_empty(), "{nameless:?}");
        }
        // No keyboard collection.
        let [_, command] = board("NOVA Q87");
        assert!(classify(&[command], &[], descriptors(FF13, FF68)).keyboards.is_empty());
        // Two boards on the same ids: the first is driven, the other is
        // still asked about.
        let two = [board("NOVA Q87"), board("KG991W USB keyboard")].concat();
        let found = classify(&two, &[], descriptors(FF13, FF68));
        assert_eq!(found.keyboards.len(), 1);
        assert_eq!(found.unknown.iter().map(|k| k.family).collect::<Vec<_>>().len(), 2);
    }

    #[test]
    fn a_family_board_never_stops_the_keyboard_beside_it() {
        let q87 = [(0x0001, 0x0006), (0xFF13, 0x0001)].map(|(p, u)| collection(0x800A, p, u, "NOVA Q87"));
        // Beside an AK980 PRO: one keyboard on the cable, writes go on.
        let both = [ak980_pro().to_vec(), q87.to_vec()].concat();
        let found = classify(&both, &[], descriptors(FF13, FF68));
        assert_eq!((found.keyboards.len(), wired_count(&found.keyboards)), (1, 1));
        assert_eq!(found.keyboards[0].model.id, "ajazz-ak980-pro");
        assert_eq!((found.unknown.len(), found.unknown[0].family), (1, false));
        // Two family boards: the first.
        let q98 = [(0x0001, 0x0006), (0xFF13, 0x0001)].map(|(p, u)| collection(0x8006, p, u, "NOVA Q98"));
        let found = classify(&[q87, q98].concat(), &[], descriptors(FF13, FF68));
        assert_eq!((found.keyboards.len(), wired_count(&found.keyboards)), (1, 1));
        assert_eq!(found.keyboards[0].model.name, "NOVA Q87");
        assert_eq!(found.unknown.iter().filter(|k| k.family).count(), 1);
    }

    /// Keyboards known from their makers' own drivers: found by name, and
    /// by which family's layout answers behind the same ids.
    #[test]
    fn a_listed_board_is_known_in_the_family_it_speaks() {
        let board = |pid, name: &str| {
            [(0x0001, 0x0006), (0xFF13, 0x0001), (0xFF68, 0x0061)].map(|(p, u)| collection(pid, p, u, name))
        };
        let found = classify(&board(0x8009, "AKS075"), &[], descriptors(FF13, FF68));
        assert_eq!((found.keyboards.len(), found.unknown.len()), (1, 0));
        let k = &found.keyboards[0];
        assert_eq!((k.model.name.as_str(), k.protocol()), ("AKS075", Protocol::SonixFf13));
        assert!(!k.model.tested(), "every way of writing starts locked");
        assert!(k.capabilities().contains(&Capability::PerKeyRgb), "its keys are known");
        assert!(k.capabilities().contains(&Capability::Screen), "its screen's size is known");
        let screen = k.model.screen.as_ref().unwrap();
        assert_eq!((screen.width, screen.height, screen.max_frames), (128, 128, Some(255)));
        assert_eq!(k.record_id(), k.model.id);
    }
}
