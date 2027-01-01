//! Presses of the keys that stand for something the app does.
//!
//! Such a key sends a media code no one has given a meaning (0x1D0–0x1EF of
//! HID's consumer page, [`code_of`]). Windows does nothing with one, no
//! program knows it, and with the app closed the key stays silent. The
//! app hears it through Raw Input.
//!
//! **What is listened to, and what never is.** Windows is asked for one
//! kind of report only: the consumer control collection ([`MEDIA_KEYS`]),
//! where volume and music keys travel. Letters, digits and every other key
//! of the typing part come in another collection (page 0x01, usage 0x06),
//! which this program must never ask for: the privacy page promises that
//! Keymotion does not see what is typed. No keyboard hook either. The test
//! `tests/typing_is_not_read.rs` keeps the whole source to that; a change
//! that needs more changes the promise first.
//!
//! A keyboard whose codes don't arrive has a second way: the key sends
//! Ctrl+Alt+Shift with one of F1–F11 ([`SHORTCUTS`]), and Windows is asked
//! to tell the app about that one combination (`RegisterHotKey`). Windows
//! says nothing about any other key that way. F12 is the debugger's, and
//! combinations with the Windows key are Windows' own.
//!
//! The window library underneath (tao) asks for the raw reports of mice and
//! keyboards by itself, while its window is in front; the app switches that
//! off when it starts (`DeviceEventFilter::Always` in the app's `lib.rs`).
//! [`registered`] says what the process is given at run time, and the tests
//! look at it.
//!
//! Of what does come, only the codes above leave this module: every other
//! media key, and every keyboard that is not one of ours, is dropped where
//! it is read. Nothing is stored or logged. The listener exists only while
//! the app holds one ([`Listener`]), which it does only while a key has an
//! action. Reading takes nothing away from other programs: the volume keys
//! and the knob work as before.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::mpsc::SyncSender;
use std::time::Instant;

/// The one collection asked for: HID usage page and usage of the media keys
/// ("consumer control").
pub const MEDIA_KEYS: (u16, u16) = (0x000C, 0x0001);

/// The first code, and how many there are. 0x1CC–0x1FF is free in the HID
/// usage tables; the codes after these stay in reserve.
pub const FIRST_CODE: u16 = 0x01D0;
pub const CODE_SLOTS: u8 = 32;

/// Every code a key can have.
pub const CODES: RangeInclusive<u16> = FIRST_CODE..=FIRST_CODE + CODE_SLOTS as u16 - 1;

/// The function keys of the second way as HID usages, F1 to F11.
pub const SHORTCUTS: RangeInclusive<u8> = 0x3A..=0x44;
/// What is held with them, as a keyboard's modifier bits: left Ctrl, Shift
/// and Alt.
pub const SHORTCUT_MODS: u8 = 0b0111;
const SHORTCUT_SLOTS: u8 = 11;

/// Every slot: the codes first, then the shortcuts.
pub const SLOTS: u8 = CODE_SLOTS + SHORTCUT_SLOTS;

/// The code of slot `slot`, `None` for a shortcut's and past the last one.
pub fn code_of(slot: u8) -> Option<u16> {
    (slot < CODE_SLOTS).then(|| FIRST_CODE + u16::from(slot))
}

/// The function key (HID usage) of slot `slot`, sent with
/// [`SHORTCUT_MODS`]; `None` for a code's slot.
pub fn shortcut_of(slot: u8) -> Option<u8> {
    (CODE_SLOTS..SLOTS).contains(&slot).then(|| SHORTCUTS.start() + (slot - CODE_SLOTS))
}

/// The slot the shortcut with function key `hid` stands for.
pub fn slot_of_shortcut(hid: u8) -> Option<u8> {
    SHORTCUTS.contains(&hid).then(|| CODE_SLOTS + (hid - SHORTCUTS.start()))
}

/// No other program holds the shortcut of `slot`: Windows gives one to one
/// program at a time. Asked by taking it for a moment, so not for one the
/// app's own listener holds.
pub fn shortcut_free(slot: u8) -> bool {
    shortcut_of(slot).is_some_and(sys::shortcut_free)
}

/// The slot `code` stands for, `None` for every other media key.
pub fn slot_of(code: u16) -> Option<u8> {
    CODES.contains(&code).then(|| (code - FIRST_CODE) as u8)
}

/// A key went down or up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Press {
    pub slot: u8,
    pub down: bool,
    /// When Windows gave it, not when someone gets to it.
    pub at: Instant,
    /// The vendor and product id of the keyboard on its cable, or of its
    /// receiver. `None` for a shortcut, where Windows does not say, and over
    /// Bluetooth, where the ids are others than on the cable and any keyboard
    /// may have them.
    pub from: Option<Ids>,
}

/// A vendor and a product id.
pub type Ids = (u16, u16);

/// A slot, and whether its key went down or up.
type Change = (u8, bool);

/// The kinds of raw reports this process is given now: HID usage page and
/// usage, `(0x01, 0x06)` being the keys that type.
pub fn registered() -> Vec<(u16, u16)> {
    sys::registered()
}

/// Which slots are held down on each device, from the codes of its reports:
/// a report lists every code held, so a key held or repeated is one press,
/// and one missing from the next report was let go.
#[derive(Debug, Default)]
struct Held(HashMap<usize, u32>);

impl Held {
    fn report(&mut self, device: usize, codes: &[u16]) -> Vec<Change> {
        let now = codes.iter().filter_map(|&c| slot_of(c)).fold(0u32, |bits, slot| bits | 1 << slot);
        let before = self.0.insert(device, now).unwrap_or(0);
        changes(before, now)
    }

    /// The device is gone: what it held is let go.
    fn gone(&mut self, device: usize) -> Vec<Change> {
        changes(self.0.remove(&device).unwrap_or(0), 0)
    }
}

fn changes(before: u32, now: u32) -> Vec<Change> {
    (0..CODE_SLOTS)
        .filter(|slot| (before ^ now) & (1 << slot) != 0)
        .map(|slot| (slot, now & (1 << slot) != 0))
        .collect()
}

/// The vendor and product id in a device's path, over USB (`VID_0C45&PID_…`)
/// and Bluetooth, where digits before them say who gave the id: two with
/// Low Energy (`VID&020C45_PID&…`), four without (`VID&00020C45_PID&…`).
fn ids_in(path: &str) -> Option<Ids> {
    let up = path.to_ascii_uppercase();
    let hex = |key: &str| {
        let rest = &up[up.find(key)? + key.len()..];
        let digits = &rest[..rest.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(rest.len())];
        let id = digits.get(digits.len().checked_sub(4)?..)?;
        u16::from_str_radix(id, 16).ok()
    };
    Some((hex("VID_").or_else(|| hex("VID&"))?, hex("PID_").or_else(|| hex("PID&"))?))
}

/// The path is a USB device's: a keyboard on its cable, or a receiver.
fn over_usb(path: &str) -> bool {
    path.to_ascii_uppercase().contains("VID_")
}

/// What to listen to: only what some action needs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    /// The media keys' reports, for the codes.
    pub codes: bool,
    /// The slots of the shortcuts to ask Windows for.
    pub shortcuts: Vec<u8>,
}

impl Wanted {
    /// For the actions in `slots`.
    pub fn of(slots: impl IntoIterator<Item = u8>) -> Self {
        let mut out = Self::default();
        for slot in slots {
            if code_of(slot).is_some() {
                out.codes = true;
            } else if shortcut_of(slot).is_some() {
                out.shortcuts.push(slot);
            }
        }
        out.shortcuts.sort_unstable();
        out.shortcuts.dedup();
        out
    }

    pub fn is_empty(&self) -> bool {
        !self.codes && self.shortcuts.is_empty()
    }
}

/// Listens while it exists; dropping it stops listening.
#[derive(Debug)]
pub struct Listener {
    pub wanted: Wanted,
    /// Shortcuts another program has: their keys are not heard.
    pub refused: Vec<u8>,
    window: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Listener {
    /// Send the presses `wanted` names to `tx`; of the codes, those of
    /// keyboards `ours` says are ours (vendor and product id). With `tx`
    /// full they are dropped: nobody waits for what a stuck key says next.
    pub fn start(wanted: Wanted, ours: fn(u16, u16) -> bool, tx: SyncSender<Press>) -> Result<Self, String> {
        let (window, refused, thread) = sys::start(wanted.clone(), ours, tx)?;
        Ok(Self { wanted, refused, window, thread: Some(thread) })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            sys::stop(self.window);
            let _ = thread.join();
        }
    }
}

#[cfg(windows)]
mod sys {
    use super::{ids_in, over_usb, shortcut_of, Held, Ids, Press, Wanted, CODE_SLOTS, MEDIA_KEYS, SHORTCUTS, SLOTS};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::mpsc::{self, SyncSender};
    use std::thread::JoinHandle;
    use std::time::Instant;
    use windows::core::w;
    use windows::Win32::Devices::HumanInterfaceDevice::{
        HidP_GetUsages, HidP_Input, HIDP_STATUS_SUCCESS, PHIDP_PREPARSED_DATA,
    };
    use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_F1,
    };
    use windows::Win32::UI::Input::{
        GetRawInputData, GetRawInputDeviceInfoW, GetRegisteredRawInputDevices, RegisterRawInputDevices, HRAWINPUT,
        RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICE_FLAGS, RAWINPUTHEADER, RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIDEV_REMOVE,
        RIDI_DEVICENAME, RIDI_PREPARSEDDATA, RID_INPUT, RIM_TYPEHID,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, PostMessageW, PostQuitMessage, RegisterClassW,
        GIDC_REMOVAL, HWND_MESSAGE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_DESTROY, WM_HOTKEY, WM_INPUT,
        WM_INPUT_DEVICE_CHANGE, WNDCLASSW,
    };

    struct Keyboard {
        /// For [`Press::from`].
        ids: Option<Ids>,
        /// Windows' reading of its report layout.
        layout: Vec<u64>,
    }

    struct State {
        ours: fn(u16, u16) -> bool,
        tx: SyncSender<Press>,
        /// By handle; `None`: not one of ours.
        devices: HashMap<usize, Option<Keyboard>>,
        held: Held,
    }

    fn send(tx: &SyncSender<Press>, from: Option<Ids>, changes: Vec<super::Change>) {
        let at = Instant::now();
        for (slot, down) in changes {
            let _ = tx.try_send(Press { slot, down, at, from });
        }
    }

    pub fn registered() -> Vec<(u16, u16)> {
        let one = size_of::<RAWINPUTDEVICE>() as u32;
        let mut count = 0u32;
        // SAFETY: a count query (no buffer).
        unsafe { GetRegisteredRawInputDevices(None, &mut count, one) };
        let mut list = vec![RAWINPUTDEVICE::default(); count as usize];
        if list.is_empty() {
            return Vec::new();
        }
        // SAFETY: `list` holds `count` entries of the size given.
        let got = unsafe { GetRegisteredRawInputDevices(Some(list.as_mut_ptr()), &mut count, one) };
        let got = if got == u32::MAX { 0 } else { got as usize };
        list.iter().take(got).map(|d| (d.usUsagePage, d.usUsage)).collect()
    }

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    /// Ask for (`RIDEV_INPUTSINK`: also while another program is in front)
    /// or give back the media keys' reports. The only registration in the
    /// app's own code, and the only collection in it.
    fn register(flags: RAWINPUTDEVICE_FLAGS, target: HWND) -> windows::core::Result<()> {
        let (page, usage) = MEDIA_KEYS;
        let media = RAWINPUTDEVICE { usUsagePage: page, usUsage: usage, dwFlags: flags, hwndTarget: target };
        // SAFETY: one RAWINPUTDEVICE and its size.
        unsafe { RegisterRawInputDevices(&[media], size_of::<RAWINPUTDEVICE>() as u32) }
    }

    /// The one combination of the second way with function key `hid`; held
    /// down it comes once.
    fn ask_for(window: Option<HWND>, id: i32, hid: u8) -> windows::core::Result<()> {
        const HELD: HOT_KEY_MODIFIERS = HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0 | MOD_NOREPEAT.0);
        let key = u32::from(VK_F1.0) + u32::from(hid - SHORTCUTS.start());
        // SAFETY: a window of this thread, or none: the thread itself.
        unsafe { RegisterHotKey(window, id, HELD, key) }
    }

    pub fn shortcut_free(hid: u8) -> bool {
        let id = i32::from(SLOTS) + i32::from(hid);
        let free = ask_for(None, id, hid).is_ok();
        if free {
            // SAFETY: registered for this thread just now.
            let _ = unsafe { UnregisterHotKey(None, id) };
        }
        free
    }

    type Started = (isize, Vec<u8>, JoinHandle<()>);

    pub fn start(wanted: Wanted, ours: fn(u16, u16) -> bool, tx: SyncSender<Press>) -> Result<Started, String> {
        let (ready_tx, ready) = mpsc::channel::<Result<(isize, Vec<u8>), String>>();
        let thread = std::thread::Builder::new()
            .name("action-keys".into())
            .spawn(move || {
                STATE.set(Some(State { ours, tx, devices: HashMap::new(), held: Held::default() }));
                let hwnd = match window(wanted.codes) {
                    Ok(hwnd) => hwnd,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let asked =
                    |&slot: &u8| shortcut_of(slot).is_some_and(|hid| ask_for(Some(hwnd), i32::from(slot), hid).is_ok());
                let (got, refused): (Vec<u8>, Vec<u8>) = wanted.shortcuts.iter().copied().partition(asked);
                let _ = ready_tx.send(Ok((hwnd.0 as isize, refused)));
                let mut msg = MSG::default();
                // SAFETY: this thread's own message loop.
                while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                    // SAFETY: the message just received.
                    unsafe { DispatchMessageW(&msg) };
                }
                for slot in got {
                    // SAFETY: registered above; with the window gone Windows
                    // has given it back already, and the call only fails.
                    let _ = unsafe { UnregisterHotKey(Some(hwnd), i32::from(slot)) };
                }
                if wanted.codes {
                    if let Err(e) = register(RIDEV_REMOVE, HWND::default()) {
                        tracing::debug!("media keys not given back: {e}");
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        match ready.recv() {
            Ok(Ok((window, refused))) => Ok((window, refused, thread)),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err("the listener ended at once".into()),
        }
    }

    pub fn stop(window: isize) {
        // SAFETY: the listener's window; gone already, the call only fails.
        let _ = unsafe { PostMessageW(Some(HWND(window as *mut c_void)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }

    /// A window no one sees, for the reports (`codes`) and the shortcuts.
    fn window(codes: bool) -> Result<HWND, String> {
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            lpszClassName: w!("KeymotionActionKeys"),
            ..Default::default()
        };
        // SAFETY: a class with a static name and an `extern "system"`
        // procedure. A second listener finds it registered: that is fine.
        unsafe { RegisterClassW(&class) };
        // SAFETY: a message-only window of that class, used on this thread.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("KeymotionActionKeys"),
                w!("Keymotion action keys"),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .map_err(|e| format!("no window for the media keys: {}", e.message()))?;
        if codes {
            register(RIDEV_INPUTSINK | RIDEV_DEVNOTIFY, hwnd)
                .map_err(|e| format!("media keys not available: {}", e.message()))?;
        }
        Ok(hwnd)
    }

    unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_INPUT => on_input(HRAWINPUT(lp.0 as *mut c_void)),
            // Windows says that it was pressed, not when it is let go.
            WM_HOTKEY => STATE.with_borrow(|s| {
                let slot = u8::try_from(wp.0).ok().filter(|slot| (CODE_SLOTS..SLOTS).contains(slot));
                if let (Some(s), Some(slot)) = (s, slot) {
                    send(&s.tx, None, vec![(slot, true), (slot, false)]);
                }
            }),
            WM_INPUT_DEVICE_CHANGE if wp.0 as u32 == GIDC_REMOVAL => {
                let device = lp.0 as usize;
                STATE.with_borrow_mut(|s| {
                    if let Some(s) = s {
                        // Windows may give the handle to another device.
                        let was = s.devices.remove(&device).flatten();
                        send(&s.tx, was.and_then(|k| k.ids), s.held.gone(device));
                    }
                });
            }
            // SAFETY: ends this thread's message loop.
            WM_DESTROY => unsafe { PostQuitMessage(0) },
            _ => {}
        }
        // SAFETY: default handling; WM_INPUT asks for it too, to clean up,
        // and it destroys the window on WM_CLOSE.
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    fn device_path(h: HANDLE) -> String {
        let mut chars = 0u32;
        // SAFETY: a size query (no buffer).
        unsafe { GetRawInputDeviceInfoW(Some(h), RIDI_DEVICENAME, None, &mut chars) };
        let mut buf = vec![0u16; chars as usize + 1];
        let mut len = buf.len() as u32;
        // SAFETY: `len` is the size of `buf` in characters, as this query asks.
        let n = unsafe { GetRawInputDeviceInfoW(Some(h), RIDI_DEVICENAME, Some(buf.as_mut_ptr().cast()), &mut len) };
        if n == u32::MAX {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())])
    }

    fn device_layout(h: HANDLE) -> Option<Vec<u64>> {
        let mut bytes = 0u32;
        // SAFETY: a size query (no buffer).
        unsafe { GetRawInputDeviceInfoW(Some(h), RIDI_PREPARSEDDATA, None, &mut bytes) };
        if bytes == 0 {
            return None;
        }
        let mut buf = vec![0u64; (bytes as usize).div_ceil(8)];
        // SAFETY: the buffer holds `bytes` bytes, 8-byte aligned.
        let n =
            unsafe { GetRawInputDeviceInfoW(Some(h), RIDI_PREPARSEDDATA, Some(buf.as_mut_ptr().cast()), &mut bytes) };
        (n != 0 && n != u32::MAX).then_some(buf)
    }

    /// The media codes held down in `report`, as Windows reads it.
    fn codes(layout: &[u64], report: &[u8]) -> Option<Vec<u16>> {
        let mut codes = [0u16; 16];
        let mut n = codes.len() as u32;
        let mut report = report.to_vec();
        // SAFETY: `layout` is what Windows gave for this device, `codes`
        // holds `n` codes, and the report is a copy of the one that came.
        let status = unsafe {
            HidP_GetUsages(
                HidP_Input,
                MEDIA_KEYS.0,
                None,
                codes.as_mut_ptr(),
                &mut n,
                PHIDP_PREPARSED_DATA(layout.as_ptr() as isize),
                &mut report,
            )
        };
        (status == HIDP_STATUS_SUCCESS).then(|| codes[..(n as usize).min(codes.len())].to_vec())
    }

    fn on_input(h: HRAWINPUT) {
        let header = size_of::<RAWINPUTHEADER>() as u32;
        let mut size = 0u32;
        // SAFETY: a size query without a buffer.
        unsafe { GetRawInputData(h, RID_INPUT, None, &mut size, header) };
        if size == 0 {
            return;
        }
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: the buffer holds `size` bytes, 8-byte aligned.
        let got = unsafe { GetRawInputData(h, RID_INPUT, Some(buf.as_mut_ptr().cast()), &mut size, header) };
        if got == u32::MAX || (got as usize) < size_of::<RAWINPUTHEADER>() {
            return;
        }
        let raw = buf.as_ptr().cast::<RAWINPUT>();
        // SAFETY: Windows filled a RAWINPUT of `got` bytes into the buffer.
        let hdr = unsafe { (*raw).header };
        if hdr.dwType != RIM_TYPEHID.0 {
            return;
        }
        let device = hdr.hDevice.0 as usize;
        STATE.with_borrow_mut(|s| {
            let Some(s) = s else { return };
            let ours = s.ours;
            let keyboard = s.devices.entry(device).or_insert_with(|| {
                let path = device_path(hdr.hDevice);
                let ids = ids_in(&path).filter(|&(vid, pid)| ours(vid, pid))?;
                Some(Keyboard { ids: over_usb(&path).then_some(ids), layout: device_layout(hdr.hDevice)? })
            });
            // Another keyboard: not read any further.
            let Some(keyboard) = keyboard else { return };
            // SAFETY: dwType says the union holds the HID member; the
            // reports follow it, clamped to what Windows wrote.
            let (one, bytes) = unsafe {
                let (one, count) = ((*raw).data.hid.dwSizeHid as usize, (*raw).data.hid.dwCount as usize);
                let p = (&raw const (*raw).data.hid.bRawData).cast::<u8>();
                let offset = p as usize - buf.as_ptr() as usize;
                let len = (one * count).min((got as usize).saturating_sub(offset));
                (one, std::slice::from_raw_parts(p, len))
            };
            for report in bytes.chunks_exact(one.max(1)) {
                // A report Windows does not read as media keys (another
                // report of the same collection) says nothing about them.
                let Some(codes) = codes(&keyboard.layout, report) else { continue };
                send(&s.tx, keyboard.ids, s.held.report(device, &codes));
            }
        });
    }
}

#[cfg(not(windows))]
mod sys {
    use super::{Press, Wanted};
    use std::sync::mpsc::SyncSender;
    use std::thread::JoinHandle;

    type Started = (isize, Vec<u8>, JoinHandle<()>);

    pub fn registered() -> Vec<(u16, u16)> {
        Vec::new()
    }

    pub fn start(_wanted: Wanted, _ours: fn(u16, u16) -> bool, _tx: SyncSender<Press>) -> Result<Started, String> {
        Err("only available on Windows".into())
    }

    pub fn shortcut_free(_hid: u8) -> bool {
        false
    }

    pub fn stop(_window: isize) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn down(slot: u8) -> Change {
        (slot, true)
    }

    fn up(slot: u8) -> Change {
        (slot, false)
    }

    #[test]
    fn codes_and_slots_agree() {
        assert_eq!((code_of(0), code_of(31), code_of(32)), (Some(0x1D0), Some(0x1EF), None));
        for slot in 0..CODE_SLOTS {
            assert_eq!(slot_of(code_of(slot).unwrap()), Some(slot));
        }
        assert_eq!((slot_of(0x1CF), slot_of(0x1F0)), (None, None));
    }

    /// F1 to F11 and no other key: F12 is the debugger's.
    #[test]
    fn shortcuts_have_the_slots_after_the_codes() {
        assert_eq!((shortcut_of(31), shortcut_of(32), shortcut_of(42)), (None, Some(0x3A), Some(0x44)));
        assert_eq!((shortcut_of(43), SLOTS), (None, 43));
        assert_eq!((slot_of_shortcut(0x39), slot_of_shortcut(0x45)), (None, None));
        for slot in CODE_SLOTS..SLOTS {
            assert_eq!(code_of(slot), None);
            assert_eq!(slot_of_shortcut(shortcut_of(slot).unwrap()), Some(slot));
        }
    }

    #[test]
    fn only_what_an_action_needs_is_listened_to() {
        assert!(Wanted::of([]).is_empty());
        assert_eq!(Wanted::of([3, 0]), Wanted { codes: true, shortcuts: vec![] });
        assert_eq!(Wanted::of([40, 33, 40]), Wanted { codes: false, shortcuts: vec![33, 40] });
        assert!(Wanted::of([99]).is_empty(), "no such slot");
    }

    /// The keys everyone uses: nothing leaves this module for them.
    #[test]
    fn ordinary_media_keys_are_dropped() {
        // The 18 the app offers (kb-protocol, `CONSUMER`), and a release.
        let ordinary = [
            0xCD, 0xB5, 0xB6, 0xB7, 0xE9, 0xEA, 0xE2, 0x183, 0x18A, 0x192, 0x194, 0x223, 0x224, 0x225, 0x226, 0x227,
            0x22A, 0x221, 0,
        ];
        let mut held = Held::default();
        for code in ordinary {
            assert_eq!(held.report(1, &[code]), [], "{code:#x}");
        }
    }

    #[test]
    fn a_held_key_is_one_press() {
        let mut held = Held::default();
        assert_eq!(held.report(1, &[0x1D3]), [down(3)]);
        assert_eq!(held.report(1, &[0x1D3]), [], "repeated by the keyboard");
        assert_eq!(held.report(1, &[]), [up(3)]);
        assert_eq!(held.report(1, &[0x1D3]), [down(3)], "and again");
        // Two at once, one let go, a volume turn in between.
        assert_eq!(held.report(1, &[0x1D3, 0x1D0]), [down(0)]);
        assert_eq!(held.report(1, &[0x1D0, 0xE9]), [up(3)]);
    }

    #[test]
    fn devices_are_apart_and_let_go_when_unplugged() {
        let mut held = Held::default();
        assert_eq!(held.report(1, &[0x1D0]), [down(0)]);
        assert_eq!(held.report(2, &[]), [], "the other keyboard's silence is not a release");
        assert_eq!(held.gone(1), [up(0)]);
        assert_eq!(held.gone(1), []);
    }

    #[test]
    fn a_keyboard_is_known_by_its_path() {
        let usb = r"\\?\HID#VID_0C45&PID_8009&MI_00&Col02#7&abcdef&0&0001#{4d1e55b2}";
        assert_eq!(ids_in(usb), Some((0x0C45, 0x8009)));
        let ble =
            r"\\?\HID#{00001812-0000-1000-8000-00805f9b34fb}_Dev_VID&020c45_PID&fefe_REV&0138_001122334455&Col02#8";
        assert_eq!(ids_in(ble), Some((0x0C45, 0xFEFE)));
        let classic = r"\\?\HID#{00001124-0000-1000-8000-00805f9b34fb}_VID&000205ac_PID&024f&Col02#9&1";
        assert_eq!(ids_in(classic), Some((0x05AC, 0x024F)));
        assert!(over_usb(usb) && !over_usb(ble) && !over_usb(classic));
        for other in ["", r"\\?\ACPI#MSF0001#4&1#{884b96c3}", "VID_0C", "VID_0C45"] {
            assert_eq!(ids_in(other), None, "{other}");
        }
    }

    /// The real thing on the test computer: it starts, stops, and starts
    /// again, and what Windows gives the process meanwhile is the media
    /// keys' reports alone. No key is pressed.
    #[cfg(windows)]
    #[test]
    fn it_starts_and_stops_and_hears_nothing_else() {
        assert_eq!(registered(), []);
        for wanted in [Wanted::of([0]), Wanted::of([0, 42]), Wanted::of([42])] {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let listener = Listener::start(wanted.clone(), |_, _| true, tx).unwrap();
            assert_eq!(listener.wanted, wanted);
            assert_eq!(registered(), if wanted.codes { vec![MEDIA_KEYS] } else { vec![] });
            if !wanted.shortcuts.is_empty() && listener.refused.is_empty() {
                assert!(!shortcut_free(42), "held by the listener");
            }
            drop(listener);
            assert_eq!(registered(), [], "given back");
            assert!(rx.recv().is_err(), "the thread is gone, and its sender with it");
        }
    }
}
