//! Typing a text the user saved, where their cursor is, for a key that
//! stands for it (`SendInput`).
//!
//! The text goes as characters, not as keys (`KEYEVENTF_UNICODE`): the
//! keyboard layout does not matter. Never a key press: no Enter, no Tab, so
//! nothing is sent or left by itself. The clipboard is not touched. Nothing
//! is read either: which window is in front is asked, not what is in it.
//!
//! What a program makes of a letter is its own matter: with no text field
//! active some take one for a command (a mail program's "e"), and Windows'
//! own message boxes press the button with that letter. Where Windows tells
//! that a button or a menu has the keys, nothing is typed
//! ([`TypeError::NoField`]); a program that draws its own can't be known.
//!
//! Windows lets no program type into one that has more rights
//! (administrator), and does not say so: that is looked at first
//! ([`TypeError::Elevated`]). Whether the field is one for a password can't
//! be known; the app says beside the text not to save one.

/// Characters handed to Windows at once. Programs that draw slowly lose
/// some of a long text that comes in one piece.
const AT_ONCE: usize = 40;

/// Why a text was not typed, or not to its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeError {
    /// The program in front has more rights than this one.
    Elevated,
    /// A button or an open menu has the keys, no field for text, or the
    /// window is not in front any more. Nothing was typed.
    NoField,
    /// Ctrl, Shift, Alt or Win is down. Nothing was typed.
    Held,
    /// Another window came to the front in the middle of it, or one of
    /// those keys went down: the rest was left out.
    Left,
    Failed(String),
}

/// `text` without what would be a key press: line ends and tabs become one
/// space, other control characters go.
pub fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\n' | '\r' | '\t' | '\u{0B}' | '\u{0C}' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else if !c.is_control() {
            out.push(c);
        }
    }
    out.trim().to_owned()
}

/// Type `text` ([`one_line`] of it) into `window`, the one in front
/// ([`crate::foreground::front_window`]), and into no other. Ctrl, Shift,
/// Alt and Win must be up. Takes a moment for a long text.
pub fn type_text(text: &str, window: isize) -> Result<(), TypeError> {
    sys::type_text(&one_line(text), window)
}

/// The text in pieces of whole characters: an emoji's two halves never come
/// apart.
fn pieces(text: &str) -> Vec<Vec<u16>> {
    let chars: Vec<char> = text.chars().collect();
    chars.chunks(AT_ONCE).map(|c| c.iter().collect::<String>().encode_utf16().collect()).collect()
}

#[cfg(windows)]
mod sys {
    use super::{pieces, TypeError};
    use std::time::Duration;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
        VIRTUAL_KEY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, GUITHREADINFO, GUI_INMENUMODE,
        GUI_POPUPMENUMODE, GUI_SYSTEMMENUMODE,
    };

    /// Between two pieces.
    const PAUSE: Duration = Duration::from_millis(15);

    /// The window in front, by its handle.
    fn front() -> isize {
        // SAFETY: no arguments.
        unsafe { GetForegroundWindow() }.0 as isize
    }

    /// The process has administrator rights; `None` when Windows does not
    /// let this one look, as it does for a program with more rights.
    fn elevated(process: HANDLE) -> Option<bool> {
        let mut token = HANDLE::default();
        let mut info = TOKEN_ELEVATION::default();
        let mut size = 0u32;
        // SAFETY: a live process handle; the token is closed below; the
        // buffer is a TOKEN_ELEVATION and its size.
        unsafe {
            OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
            let asked = GetTokenInformation(
                token,
                TokenElevation,
                Some((&raw mut info).cast()),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut size,
            );
            let _ = CloseHandle(token);
            asked.ok()?;
        }
        Some(info.TokenIsElevated != 0)
    }

    /// The program of window `hwnd` has more rights than this one.
    fn above_us(hwnd: isize) -> bool {
        // SAFETY: the pseudo handle of this process needs no closing.
        if elevated(unsafe { GetCurrentProcess() }) == Some(true) {
            return false;
        }
        let mut pid = 0u32;
        // SAFETY: a window handle Windows gave (gone already, the call
        // gives no process) and an out pointer.
        unsafe { GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid)) };
        // SAFETY: the least right there is, to ask one question; closed
        // right after.
        let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
            return true;
        };
        let above = elevated(process).unwrap_or(true);
        // SAFETY: opened just above.
        let _ = unsafe { CloseHandle(process) };
        above
    }

    /// A button or an open menu of `window` has the keys.
    fn no_field(window: isize) -> bool {
        // SAFETY: a window handle Windows gave; gone already, there is no
        // thread and the question below only fails.
        let thread = unsafe { GetWindowThreadProcessId(HWND(window as *mut _), None) };
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        // SAFETY: a valid out pointer with its size set.
        if thread == 0 || unsafe { GetGUIThreadInfo(thread, &mut info) }.is_err() {
            return false;
        }
        if info.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0 | GUI_SYSTEMMENUMODE.0) != 0 {
            return true;
        }
        let mut name = [0u16; 32];
        // SAFETY: a handle Windows just gave (or none: no name), and a
        // buffer whose length the call is given.
        let len = unsafe { GetClassNameW(info.hwndFocus, &mut name) };
        String::from_utf16_lossy(&name[..usize::try_from(len).unwrap_or(0)]).eq_ignore_ascii_case("Button")
    }

    /// A character's half, down or up: never a key.
    fn unit(unit: u16, up: KEYBD_EVENT_FLAGS) -> INPUT {
        let ki = KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: unit, dwFlags: KEYEVENTF_UNICODE | up, ..Default::default() };
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
    }

    pub fn type_text(text: &str, window: isize) -> Result<(), TypeError> {
        if above_us(window) {
            return Err(TypeError::Elevated);
        }
        if no_field(window) {
            return Err(TypeError::NoField);
        }
        for (n, piece) in pieces(text).into_iter().enumerate() {
            if n > 0 {
                std::thread::sleep(PAUSE);
            }
            let held = !crate::held::held_modifiers().is_empty();
            if held || front() != window {
                return Err(if n > 0 {
                    TypeError::Left
                } else if held {
                    TypeError::Held
                } else {
                    TypeError::NoField
                });
            }
            let inputs: Vec<INPUT> =
                piece.iter().flat_map(|&u| [unit(u, KEYBD_EVENT_FLAGS(0)), unit(u, KEYEVENTF_KEYUP)]).collect();
            // SAFETY: a list of whole INPUTs and the size of one.
            let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
            if sent as usize != inputs.len() {
                return Err(TypeError::Failed(format!("Windows took {sent} of {} inputs", inputs.len())));
            }
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn type_text(_text: &str, _window: isize) -> Result<(), super::TypeError> {
        Err(super::TypeError::Failed("only available on Windows".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Enter would send a message half written, Tab would leave the field.
    #[test]
    fn nothing_in_a_text_is_a_key_press() {
        assert_eq!(one_line("  Hello,\r\n\r\n\tthere \u{8}\u{1B}you\n"), "Hello, there you");
        assert_eq!(one_line("a\u{2028}b\u{85}c"), "a b c");
        assert_eq!(one_line("\n\t "), "");
        let kept = "ğüşİ Привет 你好 🙂👨\u{200D}👩\u{200D}👧";
        assert_eq!(one_line(kept), kept);
    }

    #[test]
    fn a_character_is_never_split() {
        let text = "🙂".repeat(AT_ONCE + 1);
        let parts = pieces(&text);
        assert_eq!(parts.iter().map(Vec::len).collect::<Vec<_>>(), [AT_ONCE * 2, 2]);
        let whole: String = parts.iter().map(|p| String::from_utf16(p).unwrap()).collect();
        assert_eq!(whole, text);
        assert!(pieces("").is_empty());
    }
}
