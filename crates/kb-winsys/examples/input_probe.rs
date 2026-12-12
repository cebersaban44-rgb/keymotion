//! Knob and shortcut probe (measurement session A): what Windows lets an
//! ordinary program see of the keyboard's knob and shortcut keys. It only
//! listens; nothing is sent to any keyboard and nothing is kept.
//!
//! `cargo run -p kb-winsys --example input_probe -- [SECONDS] [--block-volume] [--hotkey ctrl+alt+k]`
//!
//! * Low-level keyboard hook: each key press Windows passes through it.
//!   Volume up/down/mute show whether the knob arrives here as keys; with
//!   `--block-volume` the hook swallows them, to see whether that stops the
//!   volume change.
//! * Raw Input in the background (keyboard, consumer control, system
//!   control, multi-axis controller): which device each report came from,
//!   so a knob turn can be tied to the AK980's own collection.
//! * `RegisterHotKey`: whether the shortcut still fires while an elevated
//!   window (an administrator terminal, Task Manager) is in front.
//!
//! The window in front is printed whenever it changes, so each line can be
//! read against it.

#![allow(unsafe_code)]

#[cfg(not(windows))]
fn main() {
    eprintln!("input_probe only runs on Windows");
}

#[cfg(windows)]
fn main() {
    if let Err(e) = probe::run() {
        eprintln!("hata: {e}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
mod probe {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::OnceLock;
    use std::time::Instant;
    use windows::core::w;
    use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
    };
    use windows::Win32::UI::Input::{
        GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE,
        RAWINPUTHEADER, RIDEV_INPUTSINK, RIDI_DEVICEINFO, RIDI_DEVICENAME, RID_DEVICE_INFO, RID_INPUT, RIM_TYPEHID,
        RIM_TYPEKEYBOARD,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
        GetMessageW, GetWindowTextW, PostQuitMessage, RegisterClassW, SetTimer, SetWindowsHookExW, TranslateMessage,
        UnhookWindowsHookEx, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, WH_KEYBOARD_LL, WINDOW_EX_STYLE,
        WM_DESTROY, WM_HOTKEY, WM_INPUT, WM_KEYDOWN, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WS_OVERLAPPED,
    };

    static START: OnceLock<Instant> = OnceLock::new();
    static BLOCK_VOLUME: AtomicBool = AtomicBool::new(false);
    static SECONDS: AtomicU64 = AtomicU64::new(60);

    thread_local! {
        static DEVICES: RefCell<HashMap<usize, String>> = RefCell::new(HashMap::new());
        static FRONT: RefCell<String> = const { RefCell::new(String::new()) };
    }

    const VK_VOLUME_MUTE: u32 = 0xAD;
    const VK_VOLUME_DOWN: u32 = 0xAE;
    const VK_VOLUME_UP: u32 = 0xAF;

    fn ms() -> u128 {
        START.get().map_or(0, |s| s.elapsed().as_millis())
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
    }

    fn vk_name(vk: u32) -> String {
        match vk {
            VK_VOLUME_MUTE => "Sessiz".into(),
            VK_VOLUME_DOWN => "Ses-".into(),
            VK_VOLUME_UP => "Ses+".into(),
            0xB0 => "Sonraki parça".into(),
            0xB1 => "Önceki parça".into(),
            0xB2 => "Durdur".into(),
            0xB3 => "Oynat/Duraklat".into(),
            0x5B | 0x5C => "Win".into(),
            0x7C..=0x87 => format!("F{}", vk - 0x7C + 13),
            0x70..=0x7B => format!("F{}", vk - 0x70 + 1),
            0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk).map(String::from).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// "ctrl+alt+k" → modifiers and virtual key (letters, digits, F1–F24).
    fn parse_hotkey(spec: &str) -> Result<(HOT_KEY_MODIFIERS, u32), String> {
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
                p if p.starts_with('f') && p[1..].parse::<u32>().is_ok_and(|n| (1..=24).contains(&n)) => {
                    key = Some(0x70 + p[1..].parse::<u32>().unwrap_or(1) - 1);
                }
                p => return Err(format!("kısayolda bilinmeyen parça: {p}")),
            }
        }
        key.map(|k| (mods, k)).ok_or_else(|| "kısayolda tuş yok".to_owned())
    }

    /// The part of a device path that names it: VID/PID, interface and
    /// collection, and BT for Bluetooth LE (HID over GATT).
    fn short_path(path: &str) -> String {
        let up = path.to_ascii_uppercase();
        let after = |key: &str, n: usize| up.find(key).map(|i| up[i + key.len()..].chars().take(n).collect::<String>());
        let vid = after("VID_", 4).or_else(|| after("VID&02", 4));
        let pid = after("PID_", 4).or_else(|| after("PID&", 4));
        let mut s = match (vid, pid) {
            (Some(v), Some(p)) => format!("{v}:{p}"),
            _ => "?".to_owned(),
        };
        if let Some(mi) = after("&MI_", 2) {
            s.push_str(&format!(" MI_{mi}"));
        }
        if let Some(col) = after("&COL", 2) {
            s.push_str(&format!(" COL{col}"));
        }
        if up.contains("{00001812") {
            s.push_str(" BT");
        }
        s
    }

    /// A label for the device behind a raw input report, looked up once.
    fn device_label(h: HANDLE) -> String {
        let key = h.0 as usize;
        if let Some(s) = DEVICES.with(|d| d.borrow().get(&key).cloned()) {
            return s;
        }
        let mut chars = 0u32;
        // SAFETY: a size query (no buffer), then a buffer of the size Windows asked for.
        let name = unsafe {
            GetRawInputDeviceInfoW(Some(h), RIDI_DEVICENAME, None, &mut chars);
            let mut buf = vec![0u16; chars as usize + 1];
            let n = GetRawInputDeviceInfoW(Some(h), RIDI_DEVICENAME, Some(buf.as_mut_ptr().cast()), &mut chars);
            if n == u32::MAX {
                String::new()
            } else {
                String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())]).trim_end_matches('\0').to_owned()
            }
        };
        let mut label = short_path(&name);
        let mut info = RID_DEVICE_INFO { cbSize: size_of::<RID_DEVICE_INFO>() as u32, ..Default::default() };
        let mut size = info.cbSize;
        // SAFETY: `info` is a RID_DEVICE_INFO with cbSize set, `size` its size.
        let n = unsafe { GetRawInputDeviceInfoW(Some(h), RIDI_DEVICEINFO, Some((&raw mut info).cast()), &mut size) };
        if n != u32::MAX && info.dwType == RIM_TYPEHID {
            // SAFETY: dwType says the union holds the HID member.
            let hid = unsafe { info.Anonymous.hid };
            label.push_str(&format!(" UP=0x{:04X} U=0x{:04X}", hid.usUsagePage, hid.usUsage));
        }
        DEVICES.with(|d| d.borrow_mut().insert(key, label.clone()));
        label
    }

    fn on_raw_input(lp: LPARAM) {
        let h = HRAWINPUT(lp.0 as *mut c_void);
        let header = size_of::<RAWINPUTHEADER>() as u32;
        let mut size = 0u32;
        // SAFETY: size query without a buffer.
        unsafe { GetRawInputData(h, RID_INPUT, None, &mut size, header) };
        if size == 0 {
            return;
        }
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: the buffer holds `size` bytes, 8-byte aligned.
        let got = unsafe { GetRawInputData(h, RID_INPUT, Some(buf.as_mut_ptr().cast()), &mut size, header) };
        if got == 0 || got == u32::MAX {
            return;
        }
        let raw = buf.as_ptr().cast::<RAWINPUT>();
        // SAFETY: Windows filled a RAWINPUT of `got` bytes into the buffer.
        let hdr = unsafe { (*raw).header };
        let dev = device_label(hdr.hDevice);
        let t = ms();
        if hdr.dwType == RIM_TYPEKEYBOARD.0 {
            // SAFETY: dwType says the union holds the keyboard member.
            let k = unsafe { (*raw).data.keyboard };
            if k.Flags & 1 == 0 {
                println!("{t:>7} ms RAW   tuş vk=0x{:02X} {:<14} {dev}", k.VKey, vk_name(u32::from(k.VKey)));
            }
        } else if hdr.dwType == RIM_TYPEHID.0 {
            // SAFETY: dwType says the union holds the HID member; the report
            // bytes follow it, clamped to what Windows wrote.
            let bytes = unsafe {
                let hid = (*raw).data.hid;
                let p = (&raw const (*raw).data.hid.bRawData).cast::<u8>();
                let offset = p as usize - buf.as_ptr() as usize;
                let len = ((hid.dwSizeHid * hid.dwCount) as usize).min((got as usize).saturating_sub(offset));
                std::slice::from_raw_parts(p, len).to_vec()
            };
            println!("{t:>7} ms RAW   HID {:<26} {dev}", hex(&bytes));
        }
    }

    fn front_window_title() -> String {
        let mut buf = [0u16; 256];
        // SAFETY: plain query of the foreground window and its title.
        let n = unsafe { GetWindowTextW(GetForegroundWindow(), &mut buf) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    fn on_timer(hwnd: HWND) {
        let title = front_window_title();
        let changed = FRONT.with(|f| {
            let mut f = f.borrow_mut();
            (*f != title).then(|| *f = title.clone()).is_some()
        });
        if changed {
            println!("{:>7} ms ÖNDE  {}", ms(), if title.is_empty() { "(adsız pencere)" } else { &title });
        }
        if ms() >= u128::from(SECONDS.load(Ordering::Relaxed)) * 1000 {
            // SAFETY: our own window.
            let _ = unsafe { DestroyWindow(hwnd) };
        }
    }

    unsafe extern "system" fn keyboard_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 && (wp.0 as u32 == WM_KEYDOWN || wp.0 as u32 == WM_SYSKEYDOWN) {
            // SAFETY: for WH_KEYBOARD_LL, lParam points to a KBDLLHOOKSTRUCT.
            let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
            let volume = matches!(k.vkCode, VK_VOLUME_MUTE | VK_VOLUME_DOWN | VK_VOLUME_UP);
            let block = volume && BLOCK_VOLUME.load(Ordering::Relaxed);
            println!(
                "{:>7} ms KANCA tuş vk=0x{:02X} {:<14} tarama=0x{:02X}{}{}",
                ms(),
                k.vkCode,
                vk_name(k.vkCode),
                k.scanCode,
                if (k.flags & LLKHF_INJECTED).0 != 0 { " (programdan)" } else { "" },
                if block { " ENGELLENDİ" } else { "" },
            );
            if block {
                return LRESULT(1);
            }
        }
        // SAFETY: pass the event on, as every hook must.
        unsafe { CallNextHookEx(None, code, wp, lp) }
    }

    unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_INPUT => {
                on_raw_input(lp);
                // SAFETY: Windows asks for DefWindowProc after WM_INPUT, to clean up.
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            }
            WM_HOTKEY => {
                println!("{:>7} ms KISAYOL tetiklendi (önde: {})", ms(), front_window_title());
                LRESULT(0)
            }
            WM_TIMER => {
                on_timer(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                // SAFETY: ends this thread's message loop.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            // SAFETY: default handling of every other message.
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    pub fn run() -> Result<(), String> {
        let mut seconds = 60u64;
        let mut hotkey_spec = "ctrl+alt+k".to_owned();
        let mut args = std::env::args().skip(1);
        while let Some(a) = args.next() {
            match a.as_str() {
                "--block-volume" => BLOCK_VOLUME.store(true, Ordering::Relaxed),
                "--hotkey" => hotkey_spec = args.next().ok_or("--hotkey bir değer ister")?,
                s => seconds = s.parse().map_err(|_| format!("bilinmeyen değişken: {s}"))?,
            }
        }
        let (mods, vk) = parse_hotkey(&hotkey_spec)?;
        SECONDS.store(seconds.max(1), Ordering::Relaxed);
        START.get_or_init(Instant::now);

        // SAFETY: Win32 setup on this thread; every handle is ours and used
        // only here, the hook and window procedures are `extern "system"`.
        unsafe {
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
            let devices = [(0x01, 0x06), (0x0C, 0x01), (0x01, 0x80), (0x01, 0x0E)].map(|(page, usage)| {
                RAWINPUTDEVICE { usUsagePage: page, usUsage: usage, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd }
            });
            RegisterRawInputDevices(&devices, size_of::<RAWINPUTDEVICE>() as u32)
                .map_err(|e| format!("Raw Input kaydı: {e}"))?;
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), Some(instance), 0)
                .map_err(|e| format!("klavye kancası: {e}"))?;
            let hotkey = RegisterHotKey(Some(hwnd), 1, mods, vk);
            SetTimer(Some(hwnd), 1, 300, None);

            println!("Topuz ve kısayol denemesi, {seconds} sn. Hiçbir klavyeye bir şey gönderilmiyor.");
            println!(
                "  kanca: açık{}",
                if BLOCK_VOLUME.load(Ordering::Relaxed) {
                    ", ses tuşları ENGELLENİYOR"
                } else {
                    " (yalnız izliyor)"
                }
            );
            println!("  Raw Input: klavye, medya tuşları, sistem tuşları, çok eksenli denetleyici (arka planda)");
            match &hotkey {
                Ok(()) => println!("  kısayol: {hotkey_spec} kaydedildi"),
                Err(e) => {
                    println!("  kısayol: {hotkey_spec} kaydedilemedi ({e}); başka bir program kullanıyor olabilir")
                }
            }
            println!("  Satır türleri: KANCA (düşük seviye kanca), RAW (Raw Input, hangi aygıttan), KISAYOL, ÖNDE (öndeki pencere)");

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if hotkey.is_ok() {
                let _ = UnregisterHotKey(Some(hwnd), 1);
            }
            let _ = UnhookWindowsHookEx(hook);
        }
        println!("Bitti.");
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn hotkeys_parse() {
            assert_eq!(parse_hotkey("ctrl+alt+k").unwrap(), (MOD_NOREPEAT | MOD_CONTROL | MOD_ALT, 0x4B));
            assert_eq!(parse_hotkey("shift+f13").unwrap().1, 0x7C);
            assert!(parse_hotkey("ctrl+alt").is_err());
            assert!(parse_hotkey("ctrl+foo").is_err());
        }

        #[test]
        fn device_paths_shorten() {
            let usb = r"\\?\HID#VID_0C45&PID_8009&MI_01&Col03#7&abcdef&0&0002#{884b96c3-56ef-11d1-bc8c-00a0c91405dd}";
            assert_eq!(short_path(usb), "0C45:8009 MI_01 COL03");
            let ble = r"\\?\HID#{00001812-0000-1000-8000-00805f9b34fb}_Dev_VID&020c45_PID&fefe_REV&0138_001122334455&Col02#8&1#{4d1e55b2}";
            assert_eq!(short_path(ble), "0C45:FEFE COL02 BT");
        }
    }
}
