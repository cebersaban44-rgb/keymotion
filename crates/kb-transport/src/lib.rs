//! Raw device access for keyboard control.
//!
//! * [`hid`]: enumerate HID interfaces and exchange feature/output/input
//!   reports. Used for the wired (USB) and 2.4G dongle command channels.
//! * [`descriptor`]: report lengths from a collection's report descriptor.
//! * [`ble`]: read-only Bluetooth LE access (battery level). The keyboard
//!   exposes no vendor command channel over Bluetooth, and its BLE OTA
//!   service must never be written to, so this module offers no write API
//!   at all.
//!
//! This crate moves bytes. Which bytes are safe to send is decided by the
//! protocol layer, never here.

pub mod descriptor;
pub mod hid;

#[cfg(windows)]
pub mod ble;

#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    #[error("HID error: {0}")]
    Hid(#[from] hidapi::HidError),
    #[error("device path contains an interior NUL byte")]
    BadPath,
    #[error("report of {len} bytes exceeds the {max}-byte limit")]
    ReportTooLong { len: usize, max: usize },
    #[error("timed out after {0} ms waiting for an input report")]
    Timeout(i32),
    /// The device is there and takes nothing: Windows still held the write
    /// after so many ms. Its own kind, as what helps is its own too (the
    /// cable out for some seconds; report 117).
    #[error("the keyboard took no report for {0} ms")]
    WriteStalled(u32),
    #[error("refused: {0}")]
    Refused(&'static str),
    #[error("write failed: {0}")]
    Io(#[from] std::io::Error),
    #[cfg(windows)]
    #[error("Windows error: {0}")]
    Windows(#[from] windows::core::Error),
    #[error("Bluetooth: {0}")]
    Bluetooth(String),
}

pub type Result<T> = std::result::Result<T, TransportError>;

/// Whether an error's text says [`TransportError::WriteStalled`]. A command
/// family's error carries it in words of its own, and the app keeps what
/// failed as text; this way every family's is known, a new one's too.
pub fn stalled(text: &str) -> bool {
    text.contains(STALLED)
}

/// An error's text in which [`TransportError::WriteStalled`] is only "no
/// answer": the keyboard answered when it was asked again.
pub fn only_once(text: &str) -> String {
    text.replace(STALLED, "no answer to a write for")
}

/// How [`TransportError::WriteStalled`] begins.
const STALLED: &str = "the keyboard took no report for";
