//! Raw Input's key reports of one keyboard, for [`crate::typing`], and the
//! processor time of this process.
//!
//! **For the branches `try/*` only.** Keymotion promises that it doesn't see
//! what is typed, and `kb-winsys/tests/typing_is_not_read.rs` refuses a file
//! like this one on develop, as it should. Here somebody types a sentence
//! they were given, into a measuring tool they started, and only numbers are
//! kept.

#![allow(unsafe_code)]

use crate::typing::Counts;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{FILETIME, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE,
    RAWINPUTHEADER, RIDEV_INPUTSINK, RIDI_DEVICENAME, RID_INPUT, RIM_TYPEKEYBOARD,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, PostMessageW, PostQuitMessage, RegisterClassW,
    HWND_MESSAGE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_DESTROY, WM_INPUT, WNDCLASSW,
};

/// Processor time of this process so far.
pub fn cpu_time() -> Duration {
    let (mut made, mut ended, mut kernel, mut user) = Default::default();
    // SAFETY: this process, and four FILETIMEs of ours.
    let got = unsafe { GetProcessTimes(GetCurrentProcess(), &mut made, &mut ended, &mut kernel, &mut user) };
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    if got.is_ok() {
        Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
    } else {
        Duration::ZERO
    }
}

struct State {
    ids: (u16, u16),
    counts: Arc<Mutex<Counts>>,
    /// By handle: whether it is the keyboard with `ids`.
    devices: HashMap<usize, bool>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Listens while it exists.
pub struct Listener {
    window: isize,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    /// Tell `counts` the keys of the keyboard with these USB ids.
    pub fn start(ids: (u16, u16), counts: Arc<Mutex<Counts>>) -> Result<Self, String> {
        let (ready, started) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            STATE.set(Some(State { ids, counts, devices: HashMap::new() }));
            let window = window();
            let ok = window.is_ok();
            let _ = ready.send(window.map(|w| w.0 as isize));
            let mut msg = MSG::default();
            // SAFETY: this thread's own message loop.
            while ok && unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                // SAFETY: the message just received.
                unsafe { DispatchMessageW(&msg) };
            }
        });
        let window = started.recv().map_err(|e| e.to_string())??;
        Ok(Self { window, thread: Some(thread) })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: the listener's window; gone already, the call only fails.
        let _ = unsafe { PostMessageW(Some(HWND(self.window as *mut c_void)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A window no one sees, which gets the key reports also while another
/// window is in front (this tool's is the console's).
fn window() -> Result<HWND, String> {
    let class =
        WNDCLASSW { lpfnWndProc: Some(window_proc), lpszClassName: w!("KeymotionLivePace"), ..Default::default() };
    // SAFETY: a class with a static name and an `extern "system"` procedure;
    // a second listener finds it registered.
    unsafe { RegisterClassW(&class) };
    // SAFETY: a message-only window of that class, used on this thread.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("KeymotionLivePace"),
            w!("Keymotion live pace"),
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
    .map_err(|e| e.message())?;
    let keys = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
    // SAFETY: one RAWINPUTDEVICE and its size.
    unsafe { RegisterRawInputDevices(&[keys], size_of::<RAWINPUTDEVICE>() as u32) }.map_err(|e| e.message())?;
    Ok(hwnd)
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_INPUT => on_input(HRAWINPUT(lp.0 as *mut c_void)),
        WM_DESTROY => {
            // SAFETY: ends this thread's own loop.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: the message as it came. WM_CLOSE destroys the window there.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn on_input(h: HRAWINPUT) {
    let at = Instant::now();
    let header = size_of::<RAWINPUTHEADER>() as u32;
    let mut size = size_of::<RAWINPUT>() as u32;
    let mut raw = RAWINPUT::default();
    // SAFETY: a RAWINPUT of ours and its size; a key's report fits in it, a
    // longer one is refused.
    let got = unsafe { GetRawInputData(h, RID_INPUT, Some((&raw mut raw).cast()), &mut size, header) };
    if got == 0 || got == u32::MAX || raw.header.dwType != RIM_TYPEKEYBOARD.0 {
        return;
    }
    // SAFETY: dwType says the union holds the keyboard member.
    let key = unsafe { raw.data.keyboard };
    // 0xFF: filler of a longer sequence.
    if key.VKey == 0xFF {
        return;
    }
    STATE.with_borrow_mut(|s| {
        let Some(s) = s else { return };
        let ids = s.ids;
        let device = raw.header.hDevice;
        if !*s.devices.entry(device.0 as usize).or_insert_with(|| is_keyboard(device, ids)) {
            return;
        }
        // Bit 0: up; bits 1 and 2: the key's code has a prefix.
        let code = key.MakeCode | (key.Flags & 0b110) << 8;
        s.counts.lock().unwrap_or_else(|e| e.into_inner()).key(code, key.VKey, key.Flags & 1 == 0, at);
    });
}

/// By the ids in the device's path (`…VID_0C45&PID_8009…`).
fn is_keyboard(device: HANDLE, (vid, pid): (u16, u16)) -> bool {
    let mut buf = [0u16; 512];
    let mut chars = buf.len() as u32;
    // SAFETY: a buffer of `chars` characters.
    let n = unsafe { GetRawInputDeviceInfoW(Some(device), RIDI_DEVICENAME, Some(buf.as_mut_ptr().cast()), &mut chars) };
    let n = if n == u32::MAX { 0 } else { (n as usize).min(buf.len()) };
    String::from_utf16_lossy(&buf[..n]).to_ascii_uppercase().contains(&format!("VID_{vid:04X}&PID_{pid:04X}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_starts_and_stops_and_time_goes_on() {
        let counts = Arc::new(Mutex::new(Counts::new("uzun")));
        for _ in 0..2 {
            drop(Listener::start((0x0C45, 0x8009), counts.clone()).unwrap());
        }
        assert_eq!(counts.lock().unwrap().letters, 0);
        let before = cpu_time();
        let until = Instant::now() + Duration::from_millis(200);
        while Instant::now() < until {}
        let used = cpu_time().saturating_sub(before);
        assert!(used > Duration::from_millis(50) && used < Duration::from_secs(30), "{used:?}");
    }
}
