//! High-level keyboard operations shared by the desktop app and the CLI.

pub mod aa;
pub mod clock;
pub mod color;
pub mod conflicts;
pub mod detect;
pub mod keymap;
pub mod readback;
pub mod receiver;
pub mod screen_import;
pub mod shape;
pub mod shinetek;
pub mod sonix;
pub mod spark;

pub use detect::{
    app_capabilities, classify, classify_chosen, detect, mode_capabilities, unknown_keyboards, wired_count,
    DetectedKeyboard, Found, Reach, UnknownKeyboard,
};
