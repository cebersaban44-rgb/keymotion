//! Whether somebody can be at the desktop: for what must not happen behind a
//! locked screen.

/// Somebody can be at the desktop. `false` while Windows is locked, a screen
/// saver is on or another user is signed in in front: keys do arrive while
/// it is locked (measured, 2027-01-01). Two questions are asked: the session
/// itself, whether it is locked, and the older one for notifications. Where
/// the session does not say, the older answer decides; `false` when neither
/// says anything.
pub fn somebody_there() -> bool {
    there(sys::locked(), crate::sys::notification_state())
}

/// `locked`: what the session says of itself; `state`: a `QUNS_…` value
/// (`SHQueryUserNotificationState`), 1 being "not present".
fn there(locked: Option<bool>, state: Option<i32>) -> bool {
    const NOT_PRESENT: i32 = 1;
    match (locked, state) {
        (Some(true), _) | (_, Some(NOT_PRESENT)) => false,
        (Some(false), _) | (None, Some(_)) => true,
        (None, None) => false,
    }
}

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;
    use std::ptr;

    /// `WTSINFOEXW` as far as it is read: the level, then the level's data,
    /// aligned for the times further on in it.
    #[repr(C)]
    struct Info {
        level: u32,
        data: Level1,
    }

    #[repr(C, align(8))]
    struct Level1 {
        _session: u32,
        _state: i32,
        flags: i32,
    }

    /// `WTSSessionInfoEx` and the session of this process.
    const SESSION_INFO_EX: i32 = 25;
    const CURRENT_SESSION: u32 = u32::MAX;

    // Declared here rather than through the `windows` crate, whose
    // `Win32_System_RemoteDesktop` feature is large (as in `pipe.rs`).
    #[link(name = "wtsapi32")]
    extern "system" {
        fn WTSQuerySessionInformationW(
            server: *mut c_void,
            session: u32,
            class: i32,
            buffer: *mut *mut c_void,
            bytes: *mut u32,
        ) -> i32;
        fn WTSFreeMemory(memory: *mut c_void);
    }

    /// The session is locked; `None` when Windows does not say.
    pub fn locked() -> Option<bool> {
        let mut buffer: *mut c_void = ptr::null_mut();
        let mut bytes = 0u32;
        // SAFETY: a null server is this computer; valid out pointers.
        let asked = unsafe {
            WTSQuerySessionInformationW(ptr::null_mut(), CURRENT_SESSION, SESSION_INFO_EX, &mut buffer, &mut bytes)
        };
        if asked == 0 || buffer.is_null() {
            return None;
        }
        // SAFETY: Windows wrote `bytes` bytes there, read only when they hold
        // what is read; freed once, right after.
        let flags = unsafe {
            let whole = bytes as usize >= size_of::<Info>();
            let info = buffer.cast::<Info>();
            let flags = (whole && (*info).level == 1).then(|| (*info).data.flags);
            WTSFreeMemory(buffer);
            flags
        };
        // WTS_SESSIONSTATE_LOCK and _UNLOCK; anything else is "unknown".
        match flags {
            Some(0) => Some(true),
            Some(1) => Some(false),
            _ => None,
        }
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn locked() -> Option<bool> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsure_is_nobody() {
        assert!(!there(Some(true), Some(5)), "locked, whatever else Windows says");
        assert!(!there(Some(false), Some(1)), "a screen saver, another user");
        assert!(!there(None, Some(1)));
        assert!(!there(None, None), "no answer at all");
        assert!(there(Some(false), Some(5)) && there(Some(false), None) && there(None, Some(2)));
    }

    /// Whatever it is on the computer that runs the tests: asking is fine.
    #[test]
    fn windows_can_be_asked() {
        let _ = (sys::locked(), somebody_there());
    }
}
