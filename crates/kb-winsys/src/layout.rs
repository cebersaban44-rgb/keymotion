//! Where a key sits on the user's keyboard layout, for shortcuts the
//! keyboard sends by itself: Windows reads Win + . as "the key that this
//! layout calls the period", and a keyboard can only say which position was
//! pressed. On a Turkish Q layout that is the key US keyboards print / on,
//! and on Turkish F or Dvorak the letters sit elsewhere too.

/// The key's position as a HID keyboard usage (page 0x07), for a Windows
/// key code (`VK_OEM_PERIOD`, `'D'`), on the layout in use in the window in
/// front. `None`: the layout has no such key, or Windows doesn't say.
pub fn usage_of(vk: u16) -> Option<u8> {
    usage_of_scan_code(sys::scan_code(vk)?)
}

/// The key that types `c` on the layout in use in the window in front, as a
/// HID keyboard usage, and whether Shift is held for it. `None`: no key does by
/// itself (another alphabet, AltGr, an accent that waits for the next letter).
pub fn typing(c: char) -> Option<(u8, bool)> {
    let (code, shift) = sys::typing(c)?;
    Some((usage_of_scan_code(code)?, shift))
}

/// The printing keys of the main block, by the scan code Windows uses (set
/// 1): the only ones a layout moves around.
fn usage_of_scan_code(code: u16) -> Option<u8> {
    /// Rows of consecutive scan codes: the first one, and the usages.
    const ROWS: [(u16, &[u8]); 5] = [
        (0x02, &[0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2D, 0x2E]),
        (0x10, &[0x14, 0x1A, 0x08, 0x15, 0x17, 0x1C, 0x18, 0x0C, 0x12, 0x13, 0x2F, 0x30]),
        (0x1E, &[0x04, 0x16, 0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F, 0x33, 0x34, 0x35]),
        (0x2B, &[0x31, 0x1D, 0x1B, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38]),
        (0x56, &[0x64]),
    ];
    ROWS.iter().find_map(|(first, usages)| usages.get(usize::from(code.checked_sub(*first)?)).copied())
}

#[cfg(windows)]
mod sys {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardLayout, MapVirtualKeyExW, ToUnicodeEx, HKL, MAPVK_VK_TO_VSC_EX, MAPVK_VSC_TO_VK_EX, VK_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    fn in_front() -> HKL {
        // SAFETY: plain queries. No window in front gives thread 0, which
        // asks about the calling thread.
        unsafe { GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None)) }
    }

    pub fn scan_code(vk: u16) -> Option<u16> {
        scan_code_on(vk, in_front())
    }

    pub fn typing(c: char) -> Option<(u16, bool)> {
        typing_on(c, in_front())
    }

    /// Each key is asked what it types. `VkKeyScanExW` answers with any way to
    /// a character: for the i of a Turkish Q layout that is AltGr + ı.
    pub fn typing_on(c: char, layout: HKL) -> Option<(u16, bool)> {
        let keys = || (0..0x60).filter(|code| super::usage_of_scan_code(*code).is_some());
        let found = |shift| keys().find(|code| types(*code, shift, layout) == Some(c)).map(|code| (code, shift));
        found(false).or_else(|| found(true))
    }

    /// What the key types by itself; `None` for an accent that waits for the
    /// next letter.
    fn types(code: u16, shift: bool, layout: HKL) -> Option<char> {
        /// The keyboard's state stays as it is (ToUnicodeEx, since Windows 10
        /// 1607).
        const ONLY_ASK: u32 = 1 << 2;
        let mut held = [0u8; 256];
        held[usize::from(VK_SHIFT.0)] = if shift { 0x80 } else { 0 };
        let mut typed = [0u16; 8];
        // SAFETY: plain queries of a layout Windows has loaded, into a buffer
        // of its own length.
        let count = unsafe {
            let vk = MapVirtualKeyExW(u32::from(code), MAPVK_VSC_TO_VK_EX, Some(layout));
            ToUnicodeEx(vk, u32::from(code), &held, &mut typed, ONLY_ASK, Some(layout))
        };
        (count == 1).then(|| char::from_u32(u32::from(typed[0]))).flatten()
    }

    pub fn scan_code_on(vk: u16, layout: HKL) -> Option<u16> {
        // SAFETY: a plain query of a layout Windows has loaded.
        let code = unsafe { MapVirtualKeyExW(u32::from(vk), MAPVK_VK_TO_VSC_EX, Some(layout)) };
        u16::try_from(code).ok().filter(|&c| c != 0)
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn scan_code(_vk: u16) -> Option<u16> {
        None
    }

    pub fn typing(_c: char) -> Option<(u16, bool)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_codes_are_positions() {
        // Q, A, Z, the period and slash of a US keyboard, the key beside
        // the left Shift.
        for (code, usage) in [(0x10, 0x14), (0x1E, 0x04), (0x2C, 0x1D), (0x34, 0x37), (0x35, 0x38), (0x56, 0x64)] {
            assert_eq!(usage_of_scan_code(code), Some(usage), "{code:#x}");
        }
        // Escape, Enter, Ctrl, Shift, Space, an E0 key.
        for code in [0x00, 0x01, 0x0E, 0x1C, 0x1D, 0x2A, 0x36, 0x39, 0x55, 0x57, 0xE01C] {
            assert_eq!(usage_of_scan_code(code), None, "{code:#x}");
        }
        let all: std::collections::BTreeSet<_> = (0..0x60).filter_map(usage_of_scan_code).collect();
        assert_eq!(all.len(), 48, "every printing key once");
    }

    /// Windows' own layouts: the reason this module is here.
    #[cfg(windows)]
    #[test]
    fn the_period_moves_with_the_layout() {
        use windows::core::HSTRING;
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetKeyboardLayoutList, LoadKeyboardLayoutW, UnloadKeyboardLayout, HKL, KLF_NOTELLSHELL,
        };
        let mut own = [HKL(std::ptr::null_mut()); 32];
        // SAFETY: a buffer of its own length.
        let n = unsafe { GetKeyboardLayoutList(Some(&mut own)) };
        let own = &own[..(n.max(0) as usize).min(own.len())];
        /// What `ask` says of one of the layouts Windows ships with.
        fn asked<T>(id: &str, own: &[HKL], ask: impl Fn(HKL) -> T) -> T {
            // SAFETY: a layout by its id; taken off again unless the user
            // of this computer has it.
            unsafe {
                let layout = LoadKeyboardLayoutW(&HSTRING::from(id), KLF_NOTELLSHELL).unwrap();
                let answer = ask(layout);
                if !own.contains(&layout) {
                    let _ = UnloadKeyboardLayout(layout);
                }
                answer
            }
        }
        let on = |id: &str, vk: u16| asked(id, own, |l| sys::scan_code_on(vk, l).and_then(usage_of_scan_code));
        let types = |id: &str, c: char| {
            asked(id, own, |l| sys::typing_on(c, l).and_then(|(code, shift)| Some((usage_of_scan_code(code)?, shift))))
        };
        const PERIOD: u16 = 0xBE;
        let letter_d = u16::from(b'D');
        assert_eq!(on("00000409", PERIOD), Some(0x37), "US");
        assert_eq!(on("0000041F", PERIOD), Some(0x38), "Turkish Q: the key US calls slash");
        assert_eq!(on("00000419", PERIOD), Some(0x37), "Russian: the key that types ю");
        assert_eq!(on("0000041F", letter_d), Some(0x07));
        assert_ne!(on("0001041F", letter_d), Some(0x07), "Turkish F has its letters elsewhere");

        // By what they type: Turkish Q has both an i and an ı, and its capital
        // I belongs to the second.
        assert_eq!(types("0000041F", 'i'), Some((0x34, false)), "not AltGr + ı, which types it too");
        assert_eq!(types("0000041F", 'ı'), Some((0x0C, false)));
        assert_eq!(types("0000041F", 'I'), Some((0x0C, true)));
        assert_eq!(types("0000041F", 'ş'), Some((0x33, false)));
        assert_eq!(types("0000041F", '/'), Some((0x24, true)), "Shift + 7");
        assert_eq!(types("0000041F", '@'), None, "AltGr + Q");
        assert_eq!(types("00000407", 'z'), Some((0x1C, false)), "German");
        assert_eq!(types("00000407", '^'), None, "waits for a letter");
        assert_eq!(types("00000419", 'g'), None, "Russian has no Latin letters");
        assert_eq!(types("00000419", 'п'), Some((0x0A, false)));
        assert_eq!(types("00000409", '/'), Some((0x38, false)));
    }
}
