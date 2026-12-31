//! The listening itself: one hidden window that gets the raw reports, the
//! registered shortcuts, and Windows' word on locking, sleep and devices.

use crate::events::{watched_key, Seen, Shortcut, Way, What, PROGRAMS};
use kb_winsys::foreground::front_now;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidP_GetUsages, HidP_Input, HIDP_STATUS_SUCCESS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SendInput, HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_F24,
};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE,
    RAWINPUTHEADER, RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIDI_DEVICENAME, RIDI_PREPARSEDDATA, RID_INPUT, RIM_TYPEHID,
    RIM_TYPEKEYBOARD,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, PostMessageW, PostQuitMessage,
    RegisterClassW, SetTimer, TranslateMessage, GIDC_ARRIVAL, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND,
    SW_SHOWNORMAL, WINDOW_EX_STYLE, WM_APP, WM_DESTROY, WM_HOTKEY, WM_INPUT, WM_INPUT_DEVICE_CHANGE, WM_POWERBROADCAST,
    WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_OVERLAPPED, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};

/// The AJAZZ AK980 PRO: its cable, and its receiver and Bluetooth, which
/// share their ids.
const AK980_PRO: [(u16, u16); 2] = [(0x0C45, 0x8009), (0x0C45, 0xFEFE)];
/// Media keys (consumer control) and keyboard: usage page and usage.
const MEDIA: (u16, u16) = (0x0C, 0x01);
const KEYBOARD: (u16, u16) = (0x01, 0x06);

/// The shortcut the probe sends itself ([`Way::Own`]): F24, on no keyboard.
const OWN_ID: i32 = 1;
/// The first of the shortcuts asked for.
const FIRST_ID: i32 = 10;
/// Orders came in on standard input, or it ended.
const WM_ORDERS: u32 = WM_APP + 1;

const TICK_MS: u32 = 100;
/// How long an opened program has to come to the front.
const FRONT_WITHIN: Duration = Duration::from_secs(4);
/// Without `--json`: say it when this long nothing came.
const QUIET: Duration = Duration::from_secs(10);

/// Orders read from standard input, `None` once it ended.
static ORDERS: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());

thread_local! {
    /// Only borrowed for a moment, never across a call that can run the
    /// window procedure again (opening a program does).
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct State {
    started: Instant,
    until: Option<Instant>,
    json: bool,
    wanted: Vec<(u16, u16)>,
    /// By handle; `None`: not the keyboard asked for.
    devices: HashMap<usize, Option<Device>>,
    shortcuts: Vec<(i32, String)>,
    front: String,
    /// What to open for the next press that comes this way.
    open: Option<(Way, String)>,
    opening: Option<Opening>,
    /// Presses seen, and when the last thing came.
    seen: usize,
    last: Instant,
}

#[derive(Clone)]
struct Device {
    /// `0C45:8009 MI_00 COL02`, with ` BT` over Bluetooth.
    name: String,
    /// Windows' reading of its report descriptor, to take the codes out of
    /// a report.
    layout: Vec<u64>,
}

struct Opening {
    way: Way,
    program: String,
    since: Instant,
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

fn say(what: What) {
    let Some((ms, json)) = with(|s| {
        if matches!(what, What::Media { .. } | What::Key { .. } | What::OtherKey { .. } | What::Shortcut { .. }) {
            s.seen += 1;
            s.last = Instant::now();
        }
        (s.started.elapsed().as_millis() as u64, s.json)
    }) else {
        return;
    };
    if json {
        if let Ok(line) = serde_json::to_string(&Seen { ms, what }) {
            println!("{line}");
        }
    } else {
        println!("{ms:>7} ms  {}", text(&what));
    }
}

/// `what` for a person at the terminal.
fn text(what: &What) -> String {
    let press = |down: bool| if down { "basıldı" } else { "bırakıldı" };
    match what {
        What::Ready { shortcuts, own } => {
            let mut out = "Dinliyor. Hiçbir klavyeye bir şey gönderilmiyor.".to_owned();
            for s in shortcuts {
                let taken = if s.taken { "alındı" } else { "ALINAMADI (başka bir program kullanıyor)" };
                out.push_str(&format!("\n            kısayol {}: {taken}", s.shortcut));
            }
            if !own {
                out.push_str("\n            kendi kısayolu (F24): ALINAMADI");
            }
            out
        }
        What::Media { from, bytes, codes } => {
            let codes = match codes {
                None => "Windows bu raporu çözemedi".to_owned(),
                Some(c) if c.is_empty() => "bırakıldı".to_owned(),
                Some(c) => c.iter().map(|c| format!("0x{c:03X}")).collect::<Vec<_>>().join(" "),
            };
            format!("MEDYA    {codes:<14} [{bytes}]  {from}")
        }
        What::Key { from, key, down } => format!("TUŞ      {key} {}  {from}", press(*down)),
        What::OtherKey { from, down } => format!("TUŞ      (hangisi olduğu yazılmaz) {}  {from}", press(*down)),
        What::Shortcut { shortcut } => format!("KISAYOL  {shortcut}"),
        What::Front { program } => format!("ÖNDE     {program}"),
        What::Lock { locked } => format!("EKRAN    {}", if *locked { "kilitlendi" } else { "açıldı" }),
        What::Sleep { asleep } => format!("UYKU     {}", if *asleep { "uyuyor" } else { "uyandı" }),
        What::Plugged { from, on } => format!("AYGIT    {}  {from}", if *on { "geldi" } else { "gitti" }),
        What::Opened { way, program, in_front, front, after_ms } => {
            let result = if *in_front { "öne geldi".to_owned() } else { format!("ARKADA KALDI (önde: {front})") };
            format!("AÇILDI   {program} ({}): {result}, {after_ms} ms", way.id())
        }
        What::Failed { error } => format!("HATA     {error}"),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

/// "ctrl+alt+k" → modifiers and virtual key (letters, digits, F1–F24).
fn parse_shortcut(spec: &str) -> Result<(HOT_KEY_MODIFIERS, u32), String> {
    let mut mods = MOD_NOREPEAT;
    let mut key = None;
    for part in spec.to_ascii_lowercase().split('+') {
        match part {
            "ctrl" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" => mods |= MOD_WIN,
            p if p.len() == 1 && p.as_bytes()[0].is_ascii_alphanumeric() => {
                key = Some(u32::from(p.as_bytes()[0].to_ascii_uppercase()));
            }
            p => {
                let n = p.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n));
                key = Some(0x6F + n.ok_or_else(|| format!("kısayolda bilinmeyen parça: {p}"))?);
            }
        }
    }
    key.map(|k| (mods, k)).ok_or_else(|| "kısayolda tuş yok".to_owned())
}

/// "0C45:8009" → vendor and product id.
fn parse_device(spec: &str) -> Result<(u16, u16), String> {
    spec.split_once(':')
        .and_then(|(v, p)| Some((u16::from_str_radix(v, 16).ok()?, u16::from_str_radix(p, 16).ok()?)))
        .ok_or_else(|| format!("aygıt VID:PID olmalı: {spec}"))
}

/// "code notepad" → the way and the program, one of [`PROGRAMS`].
fn parse_open(way: &str, program: &str) -> Result<(Way, String), String> {
    let way = Way::parse(way).ok_or_else(|| format!("bilinmeyen yol: {way}"))?;
    if file_of(program).is_none() {
        return Err(format!("açılabilecek programlardan değil: {program}"));
    }
    Ok((way, program.to_owned()))
}

/// The part of a device path that names it: its ids, and for people the
/// interface, the collection, and BT for Bluetooth LE (HID over GATT).
fn name_of(path: &str) -> Option<((u16, u16), String)> {
    let up = path.to_ascii_uppercase();
    let after = |key: &str, n: usize| {
        up.find(key).map(|i| up[i + key.len()..].chars().take(n).collect::<String>()).filter(|s| s.len() == n)
    };
    // Bluetooth writes `VID&020C45`: two digits say who gave the id.
    let vid = after("VID_", 4).or_else(|| after("VID&", 6).map(|s| s[2..].to_owned()))?;
    let pid = after("PID_", 4).or_else(|| after("PID&", 4))?;
    let ids = parse_device(&format!("{vid}:{pid}")).ok()?;
    let mut name = format!("{vid}:{pid}");
    if let Some(mi) = after("&MI_", 2) {
        name.push_str(&format!(" MI_{mi}"));
    }
    if let Some(col) = after("&COL", 2) {
        name.push_str(&format!(" COL{col}"));
    }
    if up.contains("{00001812") {
        name.push_str(" BT");
    }
    Some((ids, name))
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
    String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())]).trim_end_matches('\0').to_owned()
}

fn device_layout(h: HANDLE) -> Vec<u64> {
    let mut bytes = 0u32;
    // SAFETY: a size query (no buffer).
    unsafe { GetRawInputDeviceInfoW(Some(h), RIDI_PREPARSEDDATA, None, &mut bytes) };
    let mut buf = vec![0u64; (bytes as usize).div_ceil(8)];
    if buf.is_empty() {
        return buf;
    }
    // SAFETY: the buffer holds `bytes` bytes, 8-byte aligned.
    let n = unsafe { GetRawInputDeviceInfoW(Some(h), RIDI_PREPARSEDDATA, Some(buf.as_mut_ptr().cast()), &mut bytes) };
    if n == 0 || n == u32::MAX {
        buf.clear();
    }
    buf
}

/// The device behind a report when it is the keyboard asked for, looked up
/// once.
fn device(h: HANDLE) -> Option<Device> {
    let key = h.0 as usize;
    if let Some(known) = with(|s| s.devices.get(&key).cloned()).flatten() {
        return known;
    }
    let found = name_of(&device_path(h))
        .filter(|(ids, _)| with(|s| s.wanted.contains(ids)).unwrap_or(false))
        .map(|(_, name)| Device { name, layout: device_layout(h) });
    with(|s| s.devices.insert(key, found.clone()));
    found
}

/// The media codes held down in `report`, as Windows reads it.
fn media_codes(layout: &[u64], report: &[u8]) -> Option<Vec<u16>> {
    if layout.is_empty() {
        return None;
    }
    let mut codes = [0u16; 16];
    let mut n = codes.len() as u32;
    let mut report = report.to_vec();
    // SAFETY: `layout` is what Windows gave for this device, `codes` holds
    // `n` codes, and the report is a copy of the one that came.
    let status = unsafe {
        HidP_GetUsages(
            HidP_Input,
            MEDIA.0,
            None,
            codes.as_mut_ptr(),
            &mut n,
            PHIDP_PREPARSED_DATA(layout.as_ptr() as isize),
            &mut report,
        )
    };
    (status == HIDP_STATUS_SUCCESS)
        .then(|| codes[..(n as usize).min(codes.len())].iter().copied().filter(|&c| c != 0).collect())
}

fn on_raw_input(lp: LPARAM) {
    let h = HRAWINPUT(lp.0 as *mut c_void);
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
    // Another keyboard: not looked at any further.
    let Some(dev) = device(hdr.hDevice) else { return };
    if hdr.dwType == RIM_TYPEKEYBOARD.0 {
        // SAFETY: dwType says the union holds the keyboard member.
        let k = unsafe { (*raw).data.keyboard };
        // Flags: 1 let go, 2 the E0 prefix.
        let (down, extended) = (k.Flags & 1 == 0, k.Flags & 2 != 0);
        say(match watched_key(k.VKey, extended) {
            Some(key) => What::Key { from: dev.name, key: key.to_owned(), down },
            None => What::OtherKey { from: dev.name, down },
        });
    } else if hdr.dwType == RIM_TYPEHID.0 {
        // SAFETY: dwType says the union holds the HID member; the reports
        // follow it, clamped to what Windows wrote.
        let (one, bytes) = unsafe {
            let (one, count) = ((*raw).data.hid.dwSizeHid as usize, (*raw).data.hid.dwCount as usize);
            let p = (&raw const (*raw).data.hid.bRawData).cast::<u8>();
            let offset = p as usize - buf.as_ptr() as usize;
            let len = (one * count).min((got as usize).saturating_sub(offset));
            (one, std::slice::from_raw_parts(p, len).to_vec())
        };
        for report in bytes.chunks_exact(one.max(1)) {
            let codes = media_codes(&dev.layout, report);
            let pressed = codes.as_ref().is_some_and(|c| c.iter().any(|c| !known_to_windows(*c)));
            say(What::Media { from: dev.name.clone(), bytes: hex(report), codes });
            if pressed {
                on_code();
            }
        }
    }
}

/// One of the media codes Windows gives a key of its own (the 18 the app
/// offers): never the measurement's.
fn known_to_windows(code: u16) -> bool {
    matches!(
        code,
        0xB5 | 0xB6 | 0xB7 | 0xCD | 0xE2 | 0xE9 | 0xEA | 0x183 | 0x18A | 0x192 | 0x194 | 0x221 | 0x223..=0x227 | 0x22A
    )
}

/// A code no program knows arrived: what was to be opened for it, once.
fn on_code() {
    match with(|s| s.open.take_if(|(way, _)| matches!(way, Way::Code | Way::Own))).flatten() {
        Some((Way::Own, program)) => {
            // Put back: the shortcut that comes next takes it.
            with(|s| s.open = Some((Way::Own, program)));
            send_own();
        }
        Some((way, program)) => open(way, program),
        None => {}
    }
}

fn on_shortcut(id: i32) {
    if id == OWN_ID {
        if let Some((way, program)) = with(|s| s.open.take_if(|(way, _)| *way == Way::Own)).flatten() {
            open(way, program);
        }
        return;
    }
    let Some(name) = with(|s| s.shortcuts.iter().find(|(i, _)| *i == id).map(|(_, n)| n.clone())).flatten() else {
        return;
    };
    say(What::Shortcut { shortcut: name });
    if let Some((way, program)) = with(|s| s.open.take_if(|(way, _)| *way == Way::Shortcut)).flatten() {
        open(way, program);
    }
}

/// Press and let go of F24, which this program registered.
fn send_own() {
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_F24, dwFlags: flags, ..Default::default() } },
    };
    let press = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
    // SAFETY: two keyboard inputs and the size of one.
    let sent = unsafe { SendInput(&press, size_of::<INPUT>() as i32) };
    if sent != press.len() as u32 {
        say(What::Failed { error: "kendi kısayolu gönderilemedi".into() });
    }
}

/// The program's file, by its name in [`PROGRAMS`].
fn file_of(program: &str) -> Option<&'static str> {
    PROGRAMS.iter().find(|(name, _)| *name == program).map(|(_, file)| *file)
}

fn open(way: Way, program: String) {
    let Some(file) = file_of(&program) else { return };
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
    let path = HSTRING::from(format!(r"{root}\System32\{file}"));
    let since = Instant::now();
    with(|s| s.opening = Some(Opening { way, program, since }));
    // SAFETY: NUL-terminated strings that outlive the call; a program of
    // Windows' own from the fixed list, no parameters.
    let result = unsafe { ShellExecuteW(None, w!("open"), &path, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    let code = result.0 as isize;
    if code <= 32 {
        with(|s| s.opening = None);
        say(What::Failed { error: format!("{file} açılamadı (Windows kodu {code})") });
    }
}

fn on_timer(hwnd: HWND) {
    let front = front_now().map(|f| f.name).unwrap_or_default();
    if with(|s| s.front != front) == Some(true) {
        with(|s| s.front.clone_from(&front));
        say(What::Front { program: if front.is_empty() { "?".into() } else { front.clone() } });
    }
    let done = with(|s| {
        let (file, waited) = s.opening.as_ref().map(|o| (file_of(&o.program), o.since.elapsed()))?;
        let in_front = file.is_some_and(|f| front.eq_ignore_ascii_case(f));
        if !in_front && waited < FRONT_WITHIN {
            return None;
        }
        s.opening.take().map(|o| (o, in_front))
    })
    .flatten();
    if let Some((o, in_front)) = done {
        let after_ms = o.since.elapsed().as_millis() as u64;
        say(What::Opened { way: o.way, program: o.program, in_front, front, after_ms });
    }
    let quiet = with(|s| {
        let long = !s.json && s.last.elapsed() >= QUIET;
        if long {
            s.last = Instant::now();
        }
        long
    });
    if quiet == Some(true) {
        println!("            {} saniyedir bu klavyeden hiçbir şey gelmedi.", QUIET.as_secs());
    }
    if with(|s| s.until.is_some_and(|t| Instant::now() >= t)) == Some(true) {
        // SAFETY: our own window.
        let _ = unsafe { DestroyWindow(hwnd) };
    }
}

fn on_orders(hwnd: HWND) {
    let orders = std::mem::take(&mut *ORDERS.lock().unwrap_or_else(|e| e.into_inner()));
    for order in orders {
        let Some(order) = order else {
            // SAFETY: our own window.
            let _ = unsafe { DestroyWindow(hwnd) };
            return;
        };
        let mut words = order.split_whitespace();
        match (words.next(), words.next(), words.next()) {
            (Some("open"), Some("off"), None) => {
                with(|s| s.open = None);
            }
            (Some("open"), Some(way), Some(program)) => match parse_open(way, program) {
                Ok(open) => {
                    with(|s| s.open = Some(open));
                }
                Err(error) => say(What::Failed { error }),
            },
            _ => say(What::Failed { error: format!("bilinmeyen istek: {order}") }),
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_INPUT => {
            on_raw_input(lp);
            // SAFETY: Windows asks for DefWindowProc after WM_INPUT, to clean up.
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        WM_INPUT_DEVICE_CHANGE => {
            let on = wp.0 as u32 == GIDC_ARRIVAL;
            let h = HANDLE(lp.0 as *mut c_void);
            if let Some(dev) = device(h) {
                say(What::Plugged { from: dev.name, on });
            }
            if !on {
                // Windows may give the handle to another device later.
                with(|s| s.devices.remove(&(h.0 as usize)));
            }
        }
        WM_HOTKEY => on_shortcut(wp.0 as i32),
        WM_TIMER => on_timer(hwnd),
        WM_ORDERS => on_orders(hwnd),
        WM_WTSSESSION_CHANGE => match wp.0 as u32 {
            WTS_SESSION_LOCK => say(What::Lock { locked: true }),
            WTS_SESSION_UNLOCK => say(What::Lock { locked: false }),
            _ => {}
        },
        WM_POWERBROADCAST => {
            match wp.0 as u32 {
                PBT_APMSUSPEND => say(What::Sleep { asleep: true }),
                PBT_APMRESUMEAUTOMATIC => say(What::Sleep { asleep: false }),
                _ => {}
            }
            return LRESULT(1);
        }
        // SAFETY: ends this thread's message loop.
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        // SAFETY: default handling of every other message.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

pub fn run() -> Result<(), String> {
    let (mut json, mut seconds) = (false, 60u64);
    let (mut wanted, mut specs, mut open) = (Vec::new(), Vec::<String>::new(), None);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{a} bir değer ister"));
        match a.as_str() {
            "--json" => json = true,
            "--seconds" => seconds = value()?.parse().map_err(|_| "--seconds bir sayı ister".to_owned())?,
            "--device" => wanted.push(parse_device(&value()?)?),
            "--shortcut" => specs.push(value()?),
            "--open" => {
                let v = value()?;
                let (way, program) = v.split_once(':').ok_or("--open YOL:PROGRAM ister (code:notepad)")?;
                open = Some(parse_open(way, program)?);
            }
            other => return Err(format!("bilinmeyen değişken: {other}")),
        }
    }
    if wanted.is_empty() {
        wanted.extend(AK980_PRO);
    }
    if specs.is_empty() {
        specs.extend(["ctrl+alt+shift+f8".to_owned(), "f20".to_owned()]);
    }
    let parsed = specs.iter().map(|s| parse_shortcut(s)).collect::<Result<Vec<_>, _>>()?;
    let now = Instant::now();
    STATE.set(Some(State {
        started: now,
        until: (!json).then(|| now + Duration::from_secs(seconds.max(1))),
        json,
        wanted,
        devices: HashMap::new(),
        shortcuts: Vec::new(),
        front: String::new(),
        open,
        opening: None,
        seen: 0,
        last: now,
    }));

    // SAFETY: Win32 setup on this thread; every handle is ours and used
    // only here, and the window procedure is `extern "system"`.
    unsafe {
        // Opening a program goes through the shell, which wants COM.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let module = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let instance = HINSTANCE(module.0);
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: w!("KeymotionInputProbe"),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err("pencere sınıfı kaydedilemedi".into());
        }
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("KeymotionInputProbe"),
            w!("Keymotion input probe"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
        .map_err(|e| e.to_string())?;
        let mut shortcuts = Vec::new();
        for ((spec, (mods, vk)), id) in specs.into_iter().zip(parsed).zip(FIRST_ID..) {
            let taken = RegisterHotKey(Some(hwnd), id, mods, vk).is_ok();
            if taken {
                with(|s| s.shortcuts.push((id, spec.clone())));
            }
            shortcuts.push(Shortcut { shortcut: spec, taken });
        }
        let own = RegisterHotKey(Some(hwnd), OWN_ID, MOD_NOREPEAT, u32::from(VK_F24.0)).is_ok();
        let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        say(What::Ready { shortcuts, own });

        // In the background too (INPUTSINK), and word of devices that come
        // and go (DEVNOTIFY; the ones already there are told at once).
        let devices = [MEDIA, KEYBOARD].map(|(page, usage)| RAWINPUTDEVICE {
            usUsagePage: page,
            usUsage: usage,
            dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
            hwndTarget: hwnd,
        });
        RegisterRawInputDevices(&devices, size_of::<RAWINPUTDEVICE>() as u32)
            .map_err(|e| format!("Raw Input kaydı: {e}"))?;
        SetTimer(Some(hwnd), 1, TICK_MS, None);

        if json {
            let window = hwnd.0 as isize;
            std::thread::spawn(move || {
                let order = |o: Option<String>| {
                    ORDERS.lock().unwrap_or_else(|e| e.into_inner()).push(o);
                    let _ = PostMessageW(Some(HWND(window as *mut c_void)), WM_ORDERS, WPARAM(0), LPARAM(0));
                };
                for line in std::io::stdin().lines() {
                    match line {
                        Ok(l) if l.trim().is_empty() => {}
                        Ok(l) => order(Some(l)),
                        Err(_) => break,
                    }
                }
                order(None);
            });
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if let Some((false, seen)) = with(|s| (s.json, s.seen)) {
        println!(
            "{}",
            if seen == 0 {
                "Bitti. Bu klavyeden hiçbir şey gelmedi.".to_owned()
            } else {
                format!("Bitti: {seen} satır.")
            }
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_parse() {
        assert_eq!(parse_shortcut("ctrl+alt+k").unwrap(), (MOD_NOREPEAT | MOD_CONTROL | MOD_ALT, 0x4B));
        assert_eq!(parse_shortcut("shift+f13").unwrap().1, 0x7C);
        assert_eq!(parse_shortcut("f1").unwrap().1, 0x70);
        assert_eq!(parse_shortcut("f20").unwrap().1, 0x83);
        assert!(parse_shortcut("ctrl+alt").is_err());
        assert!(parse_shortcut("ctrl+foo").is_err());
        assert!(parse_shortcut("f25").is_err());
    }

    #[test]
    fn a_device_is_known_by_its_path() {
        let usb = r"\\?\HID#VID_0C45&PID_8009&MI_01&Col03#7&abcdef&0&0002#{884b96c3-56ef-11d1-bc8c-00a0c91405dd}";
        assert_eq!(name_of(usb), Some(((0x0C45, 0x8009), "0C45:8009 MI_01 COL03".into())));
        let ble = r"\\?\HID#{00001812-0000-1000-8000-00805f9b34fb}_Dev_VID&020c45_PID&fefe_REV&0138_001122334455&Col02#8&1#{4d1e55b2}";
        assert_eq!(name_of(ble), Some(((0x0C45, 0xFEFE), "0C45:FEFE COL02 BT".into())));
        assert_eq!(name_of(r"\\?\ACPI#MSF0001#4&1#{884b96c3}"), None, "a laptop's own keyboard has no ids");
        assert_eq!(name_of(""), None);
    }

    #[test]
    fn only_the_listed_programs_open() {
        assert_eq!(parse_open("code", "notepad"), Ok((Way::Code, "notepad".into())));
        assert!(parse_open("code", "cmd").is_err());
        assert!(parse_open("later", "notepad").is_err());
    }

    #[test]
    fn the_test_codes_are_not_windows_own() {
        for code in [0x1D0, 0x1EF, 0x2E0] {
            assert!(!known_to_windows(code));
        }
        assert!(known_to_windows(0xE9) && known_to_windows(0x192) && known_to_windows(0x225));
    }
}
