//! Ctrl+C and the closing of a console program's window, for `kb measure`:
//! it has put test assignments on the keyboard's keys and must put the
//! owner's back before it ends.

use std::sync::OnceLock;

/// How a console program is being ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// Ctrl+C or Ctrl+Break: the program goes on, and ends when it is done.
    Interrupt,
    /// The window is closed, or the user signs out or shuts the PC down:
    /// Windows ends the program once the handler returns, or after about
    /// five seconds.
    Closing,
}

type Handler = Box<dyn Fn(Ending) + Send + Sync>;

static HANDLER: OnceLock<Handler> = OnceLock::new();

/// Call `f` (on a thread of Windows' own) instead of ending the program.
/// Once per program.
pub fn on_ending(f: impl Fn(Ending) + Send + Sync + 'static) -> Result<(), String> {
    HANDLER.set(Box::new(f)).map_err(|_| "already asked for".to_owned())?;
    sys::listen()
}

#[cfg(windows)]
mod sys {
    use super::{Ending, HANDLER};
    use windows::core::BOOL;
    use windows::Win32::System::Console::{SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_C_EVENT};

    unsafe extern "system" fn handler(event: u32) -> BOOL {
        let Some(f) = HANDLER.get() else { return false.into() };
        f(match event {
            CTRL_C_EVENT | CTRL_BREAK_EVENT => Ending::Interrupt,
            _ => Ending::Closing,
        });
        true.into()
    }

    pub fn listen() -> Result<(), String> {
        // SAFETY: a handler that lives as long as the program.
        unsafe { SetConsoleCtrlHandler(Some(handler), true) }.map_err(|e| e.message())
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn listen() -> Result<(), String> {
        Err("only available on Windows".into())
    }
}
