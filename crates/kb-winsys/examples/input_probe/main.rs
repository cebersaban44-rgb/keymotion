//! Which presses of our own keyboard reach an ordinary program, and by
//! which road (keymotion-notes: surum-1-4-3/03-tus-eylemleri.md, M1–M7).
//! It only listens; nothing is sent to any keyboard and nothing is kept.
//!
//! `cargo run -p kb-winsys --example input_probe -- [options]`
//!
//! * `--device 0C45:8009` (again for more): the keyboard to listen to; the
//!   reports of every other one are dropped unread. Without it: the AJAZZ
//!   AK980 PRO's cable, receiver and Bluetooth.
//! * `--shortcut ctrl+alt+shift+f8` (again for more): register it with
//!   Windows (`RegisterHotKey`) and say when it arrives. Without it: that
//!   one and `f20`.
//! * `--seconds 60`: how long.
//! * `--open code:notepad`: open the program when the way (`code`,
//!   `shortcut` or `own`) is used once, and say whether its window came to
//!   the front.
//! * `--json`: one JSON object per line ([`events`]), for `kb measure`. It
//!   then takes orders on its input (`open code notepad`, `open off`) and
//!   ends when that input ends, so it never outlives the program using it.
//!
//! It asks Windows for the raw reports of the media keys (0x0C/0x01) and
//! the keyboard (0x01/0x06) while other programs are in front. Of the
//! keyboard's keys it names only the ones the measurement is about
//! ([`events::watched_key`]); for any other it says that a key was pressed,
//! never which, so the owner can type a password with it running. The app
//! itself must never ask for the keyboard's own reports: this is a tool for
//! one measurement, and it is in no release.

#![allow(unsafe_code)]

mod events;
#[cfg(windows)]
mod probe;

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
