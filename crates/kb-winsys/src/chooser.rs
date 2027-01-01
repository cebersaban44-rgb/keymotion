//! Windows' own window to choose a file or a folder. The web page's one
//! gives the file's content, not where it is, and a key needs the place.

/// What the user chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub path: String,
    /// As Explorer shows it.
    pub name: String,
}

/// Ask for a file, or a folder, over the window `owner` (its handle).
/// `None`: the user left it. Returns when they are done: not on the UI
/// thread. A shortcut gives the file it names.
pub fn choose(owner: isize, folder: bool) -> Result<Option<Chosen>, String> {
    sys::choose(owner, folder)
}

/// What Explorer calls the file or folder at `path`: Windows' own folders
/// ("Downloads") have a name in the user's language.
pub fn shown_name(path: &str) -> Option<String> {
    sys::shown_name(path)
}

#[cfg(windows)]
mod sys {
    use super::Chosen;
    use crate::launch::sys::{text, Com};
    use std::ffi::c_void;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
    use windows::Win32::System::Com::{CoCreateInstance, IBindCtx, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, FOS_DONTADDTORECENT,
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
        SIGDN_NORMALDISPLAY,
    };

    pub fn choose(owner: isize, folder: bool) -> Result<Option<Chosen>, String> {
        let _com = Com::new();
        let owner = (owner != 0).then_some(HWND(owner as *mut c_void));
        let ask = || -> windows::core::Result<Option<IShellItem>> {
            // SAFETY: the shell's own dialog, made, shown and read on this
            // thread; COM runs on it (above).
            unsafe {
                let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
                let mut options = dialog.GetOptions()?
                    | FOS_FORCEFILESYSTEM
                    | FOS_FILEMUSTEXIST
                    | FOS_PATHMUSTEXIST
                    | FOS_NOCHANGEDIR
                    | FOS_DONTADDTORECENT;
                if folder {
                    options |= FOS_PICKFOLDERS;
                }
                dialog.SetOptions(options)?;
                match dialog.Show(owner) {
                    Ok(()) => dialog.GetResult().map(Some),
                    Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(None),
                    Err(e) => Err(e),
                }
            }
        };
        let item = ask().map_err(|e| format!("file window: {}", e.message()))?;
        Ok(item.and_then(|item| {
            let path = text(&item, SIGDN_FILESYSPATH)?;
            let name = text(&item, SIGDN_NORMALDISPLAY).unwrap_or_else(|| path.clone());
            Some(Chosen { path, name })
        }))
    }

    pub fn shown_name(path: &str) -> Option<String> {
        let _com = Com::new();
        // SAFETY: a NUL-terminated path that outlives the call; no bind
        // context.
        let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None::<&IBindCtx>) }.ok()?;
        text(&item, SIGDN_NORMALDISPLAY)
    }
}

#[cfg(not(windows))]
mod sys {
    use super::Chosen;

    pub fn choose(_owner: isize, _folder: bool) -> Result<Option<Chosen>, String> {
        Err("only available on Windows".into())
    }

    pub fn shown_name(_path: &str) -> Option<String> {
        None
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_called_what_explorer_calls_it() {
        let dir = std::env::temp_dir().join(format!("kb-winsys chooser {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = shown_name(&dir.to_string_lossy()).unwrap();
        assert_eq!(name, dir.file_name().unwrap().to_string_lossy());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(shown_name(&dir.to_string_lossy()), None);
    }
}
