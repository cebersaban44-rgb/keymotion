//! What this app has open on a keyboard, kept on disk.
//!
//! The keyboard stays in its live mode, or between the parts of a table of
//! colours, when the app goes down there. It cannot be asked about either,
//! so the app has to remember: the note is on disk **before** the first
//! packet goes out, and gone once an effect has closed it. Without a note no
//! live mode is opened and nothing is painted.

use super::{Light, Result, StError};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;

/// What was left open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOpen {
    /// The live mode, and the light to go back to.
    Live(Light),
    /// A table of colours: some of it may be stored, `0A` was not seen to go
    /// out.
    Painting,
}

/// [`LeftOpen`] as it is written down.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Note {
    Live { effect: u8, brightness: u8, speed: u8, reversed: bool, color: u8 },
    Painting,
}

impl From<LeftOpen> for Note {
    fn from(open: LeftOpen) -> Self {
        match open {
            LeftOpen::Live(l) => Self::Live {
                effect: l.effect,
                brightness: l.brightness,
                speed: l.speed,
                reversed: l.reversed,
                color: l.color,
            },
            LeftOpen::Painting => Self::Painting,
        }
    }
}

impl From<Note> for LeftOpen {
    fn from(note: Note) -> Self {
        match note {
            Note::Live { effect, brightness, speed, reversed, color } => {
                Self::Live(Light { effect, brightness, speed, reversed, color })
            }
            Note::Painting => Self::Painting,
        }
    }
}

/// The note about one keyboard.
#[derive(Debug, Default)]
pub struct Journal {
    /// `None`: nothing can be kept.
    path: Option<PathBuf>,
}

impl Journal {
    /// Kept in the file `path`, one for each keyboard. Its folder is made
    /// when it is needed.
    pub fn at(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    /// Nothing is kept: for a connection that only asks questions or sets an
    /// effect. Live light and painting are refused on it.
    pub fn none() -> Self {
        Self::default()
    }

    /// What a connection before this one left open. A note that can't be
    /// read was still written for something: [`LeftOpen::Painting`], which
    /// any effect closes.
    pub(super) fn read(&self) -> Option<LeftOpen> {
        let text = match std::fs::read_to_string(self.path.as_ref()?) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => {
                tracing::warn!("note about an open light not read: {e}");
                return Some(LeftOpen::Painting);
            }
        };
        match serde_json::from_str::<Note>(&text) {
            Ok(note) => Some(note.into()),
            Err(e) => {
                tracing::warn!("note about an open light makes no sense: {e}");
                Some(LeftOpen::Painting)
            }
        }
    }

    /// Write `open` down. An error means: don't open it.
    pub(super) fn write(&self, open: LeftOpen) -> Result<()> {
        let path = self.path.as_ref().ok_or_else(|| StError::NoJournal("nowhere to keep it".into()))?;
        let failed = |e: std::io::Error| StError::NoJournal(e.to_string());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(failed)?;
        }
        let text = serde_json::to_string(&Note::from(open)).map_err(|e| StError::NoJournal(e.to_string()))?;
        // Whole or not at all, and on the disk before the first packet: a
        // half-written note would lose the light, and one Windows still
        // held back would be gone with the power.
        let new = path.with_extension("new");
        let written = std::fs::File::create(&new).and_then(|mut f| {
            f.write_all(text.as_bytes())?;
            f.sync_all()
        });
        written.and_then(|()| std::fs::rename(&new, path)).map_err(failed)
    }

    /// An effect has closed it.
    pub(super) fn clear(&self) {
        let Some(path) = &self.path else { return };
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            // The next connection then sets the light once more than needed.
            Err(e) => tracing::warn!("note about an open light not removed: {e}"),
        }
    }
}
