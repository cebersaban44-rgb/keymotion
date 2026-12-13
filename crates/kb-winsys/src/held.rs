//! Which modifier keys Windows sees held down now, for the stuck-key check
//! before a keymap or macro write (1.4.0 fix list, M5: a macro that kept
//! playing while the keys were written left Ctrl held, and with its key
//! gone nothing could stop it).
//!
//! `GetAsyncKeyState` is asked for the eight modifier keys only. It reports
//! what Windows' input state holds, from every keyboard; nothing is hooked
//! and no other key is read. While a window of a program running as
//! administrator is in front Windows may answer "up" for every key, which
//! only makes the check say nothing.

/// A modifier key, left or right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Modifier {
    LeftCtrl,
    LeftShift,
    LeftAlt,
    LeftWin,
    RightCtrl,
    RightShift,
    RightAlt,
    RightWin,
}

impl Modifier {
    pub const ALL: [Self; 8] = [
        Self::LeftCtrl,
        Self::LeftShift,
        Self::LeftAlt,
        Self::LeftWin,
        Self::RightCtrl,
        Self::RightShift,
        Self::RightAlt,
        Self::RightWin,
    ];

    /// The key's name as its cap says it, the same in every language.
    pub fn name(self) -> &'static str {
        match self {
            Self::LeftCtrl | Self::RightCtrl => "Ctrl",
            Self::LeftShift | Self::RightShift => "Shift",
            Self::LeftAlt | Self::RightAlt => "Alt",
            Self::LeftWin | Self::RightWin => "Win",
        }
    }
}

/// The modifier keys held down now, in [`Modifier::ALL`]'s order. Empty
/// off Windows.
pub fn held_modifiers() -> Vec<Modifier> {
    sys::held()
}

#[cfg(windows)]
mod sys {
    use super::Modifier;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VIRTUAL_KEY, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU, VK_RSHIFT,
        VK_RWIN,
    };

    fn vk(m: Modifier) -> VIRTUAL_KEY {
        match m {
            Modifier::LeftCtrl => VK_LCONTROL,
            Modifier::LeftShift => VK_LSHIFT,
            Modifier::LeftAlt => VK_LMENU,
            Modifier::LeftWin => VK_LWIN,
            Modifier::RightCtrl => VK_RCONTROL,
            Modifier::RightShift => VK_RSHIFT,
            Modifier::RightAlt => VK_RMENU,
            Modifier::RightWin => VK_RWIN,
        }
    }

    pub fn held() -> Vec<Modifier> {
        Modifier::ALL
            .into_iter()
            .filter(|&m| {
                // SAFETY: a plain query of the input state; no pointers.
                let state = unsafe { GetAsyncKeyState(i32::from(vk(m).0)) };
                // The high bit: down now.
                state < 0
            })
            .collect()
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn held() -> Vec<super::Modifier> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_modifier_has_a_cap_name() {
        let names: Vec<&str> = Modifier::ALL.iter().map(|m| m.name()).collect();
        assert_eq!(names, ["Ctrl", "Shift", "Alt", "Win", "Ctrl", "Shift", "Alt", "Win"]);
    }

    #[test]
    fn asking_never_fails() {
        // Whatever is held on the machine running the tests, the answer is
        // a subset of the eight.
        assert!(held_modifiers().len() <= Modifier::ALL.len());
    }
}
