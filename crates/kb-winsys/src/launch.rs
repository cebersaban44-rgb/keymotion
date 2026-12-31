//! Opening what the user gave a key: a program from the Start menu, a file
//! or a folder. (Web pages: [`crate::shell::open_url`].)
//!
//! * One thing, no more: there is no place for arguments or a command line.
//!   A path travels to Windows whole, never inside a line something parses.
//! * Files that run commands or change Windows are refused
//!   ([`blocked_type`]), whatever the file chooser or an imported backup
//!   says; looked at again each time, right before opening.
//! * Always the plain "open" verb: never as administrator. A program that
//!   needs it asks by itself, in Windows' own window. Should Keymotion
//!   itself run as administrator, Explorer opens it instead, so the program
//!   does not inherit that.
//! * Start menu programs are kept by the id Windows gives them, not by a
//!   path: a path with a version in it (`app-1.0.9165`) is gone after the
//!   program's next update. Only an id on today's list is opened.

use std::path::{Component, Path, Prefix};

/// A program in the Start menu's list of all apps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Windows' id of it (an "application user model id").
    pub id: String,
    pub name: String,
}

/// Why something was not opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// It is not there (any more).
    Missing,
    /// A type of file a key may not open: its ending (`.bat`), empty when
    /// it has none.
    Blocked(String),
    /// The user said no to Windows' question.
    Declined,
    Failed(String),
}

/// Endings of files that run commands or scripts, install something, change
/// Windows' settings, or point at another file: all Windows runs or follows
/// on a double click, `.exe` alone left out (a program is what a key is
/// for). Shortcuts are here too: the file chooser gives the file they name.
#[rustfmt::skip]
const BLOCKED: [&str; 67] = [
    "appinstaller", "application", "appref-ms", "appx", "appxbundle", "bat", "chm", "cmd", "com", "cpl", "diagcab",
    "diagcfg", "dll", "gadget", "hlp", "hta", "img", "inf", "ins", "iso", "isp", "jar", "jnlp", "js", "jse",
    "library-ms", "lnk", "mht", "mhtml", "mmc", "msc", "msh", "msh1", "msh2", "msi", "msix", "msixbundle", "msp",
    "mst", "msu", "ocx", "pif", "ps1", "ps1xml", "ps2", "psc1", "psd1", "psm1", "py", "pyw", "reg", "scf", "scr",
    "sct", "search-ms", "settingcontent-ms", "shb", "shs", "url", "vbe", "vbs", "vhd", "vhdx", "wsc", "wsf", "wsh",
    "xbap",
];

/// The ending of a file a key may not open (`.bat`), as Windows would read
/// the name: dots and spaces at the end do not count, and what follows a
/// colon names a part of the file. A name without an ending is refused as
/// well (`Some("")`): Windows may run `tool.bat` for `tool`.
pub fn blocked_type(path: &Path) -> Option<String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if name.contains(':') {
        return Some(String::new());
    }
    let name = name.trim_end_matches(['.', ' ']);
    let Some((_, ending)) = name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()) else {
        return Some(String::new());
    };
    let ending = ending.to_lowercase();
    BLOCKED.contains(&ending.as_str()).then(|| format!(".{ending}"))
}

/// A whole path as a person's file chooser gives it: on a drive
/// (`C:\…`) or a shared folder (`\\server\share\…`), without `..` and
/// without Windows' special forms (`\\?\`, `\\.\`).
pub fn plain_path(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if text.chars().any(|c| c.is_control() || c == '"') {
        return false;
    }
    let mut parts = path.components();
    let on_a_drive = match parts.next() {
        Some(Component::Prefix(p)) => matches!(p.kind(), Prefix::Disk(_) | Prefix::UNC(..)),
        _ => false,
    };
    on_a_drive && path.is_absolute() && !parts.any(|c| c == Component::ParentDir)
}

/// Open the file or folder at `path` with the program Windows has for it.
pub fn open_path(path: &Path) -> Result<(), OpenError> {
    if !plain_path(path) {
        return Err(OpenError::Failed("not a whole path".into()));
    }
    let meta = std::fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => OpenError::Missing,
        _ => OpenError::Failed(e.to_string()),
    })?;
    if meta.is_dir() {
        // With a separator at the end it can only be the folder, never a
        // program of the same name beside it.
        return sys::open(&path.join(""), None);
    }
    match blocked_type(path) {
        Some(ending) => Err(OpenError::Blocked(ending)),
        None => sys::open(path, path.parent()),
    }
}

/// Every program in the Start menu's list, by name. Asks the shell: takes
/// up to a second, so not on the UI thread.
pub fn apps() -> Result<Vec<App>, String> {
    let mut apps = sys::apps()?;
    apps.retain(|a| app_id(&a.id) && !a.name.trim().is_empty());
    apps.sort_by_key(|a| (a.name.to_lowercase(), a.id.clone()));
    apps.dedup();
    Ok(apps)
}

/// `id` can be a program's id. The list also holds web pages and documents
/// someone put in the Start menu: those are not programs.
fn app_id(id: &str) -> bool {
    !id.is_empty()
        && id.chars().count() <= 512
        && !id.contains("://")
        && !id.chars().any(|c| c.is_control() || matches!(c, '"' | '/' | '*' | '?' | '<' | '>' | '|'))
        && !id.split('\\').any(|part| part == "..")
}

/// Open the Start menu's program `id`, one of `among` ([`apps`]).
pub fn open_app(id: &str, among: &[App]) -> Result<(), OpenError> {
    if !among.iter().any(|a| a.id == id) || !app_id(id) {
        return Err(OpenError::Missing);
    }
    sys::open(Path::new(&format!(r"shell:AppsFolder\{id}")), None)
}

#[cfg(windows)]
mod sys {
    use super::{App, OpenError};
    use std::path::Path;
    use windows::core::{w, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HANDLE,
    };
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, IEnumShellItems, IShellItem, SHCreateItemFromParsingName, ShellExecuteExW, SEE_MASK_FLAG_NO_UI,
        SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    /// COM for the calling thread, given back when dropped.
    struct Com(bool);

    impl Com {
        fn new() -> Self {
            // SAFETY: paired with CoUninitialize below when it took.
            Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok())
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: this thread's CoInitializeEx succeeded.
                unsafe { CoUninitialize() };
            }
        }
    }

    /// Keymotion itself runs as administrator.
    fn elevated() -> bool {
        let mut token = HANDLE::default();
        // SAFETY: this process's own token, closed below; the buffer is a
        // TOKEN_ELEVATION and its size.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }
            let mut info = TOKEN_ELEVATION::default();
            let mut size = 0u32;
            let asked = GetTokenInformation(
                token,
                TokenElevation,
                Some((&raw mut info).cast()),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut size,
            );
            let _ = CloseHandle(token);
            asked.is_ok() && info.TokenIsElevated != 0
        }
    }

    pub fn open(what: &Path, folder: Option<&Path>) -> Result<(), OpenError> {
        if elevated() {
            let explorer = crate::shell::neutral_dir().join("explorer.exe");
            // A separator before the closing quote would swallow it.
            let what = what.to_string_lossy();
            let what = what.trim_end_matches('\\');
            return crate::shell::run_alone(&explorer, what, std::time::Duration::ZERO).map_err(OpenError::Failed);
        }
        let _com = Com::new();
        let file = HSTRING::from(what.as_os_str());
        let folder = folder.map(|f| HSTRING::from(f.as_os_str()));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // No error window of the shell's: the app says what happened.
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: w!("open"),
            lpFile: PCWSTR(file.as_ptr()),
            lpDirectory: folder.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: the strings are NUL-terminated and outlive the call; no
        // parameters, no window, no handle asked for.
        unsafe { ShellExecuteExW(&mut info) }.map_err(|e| {
            let is = |code: windows::Win32::Foundation::WIN32_ERROR| e.code() == code.to_hresult();
            if is(ERROR_FILE_NOT_FOUND) || is(ERROR_PATH_NOT_FOUND) {
                OpenError::Missing
            } else if is(ERROR_CANCELLED) {
                OpenError::Declined
            } else {
                OpenError::Failed(format!("{} (0x{:08X})", e.message(), e.code().0))
            }
        })
    }

    pub fn apps() -> Result<Vec<App>, String> {
        let _com = Com::new();
        let text = |item: &IShellItem, form: SIGDN| -> Option<String> {
            // SAFETY: the shell allocates the string; read, then freed once.
            unsafe {
                let raw: PWSTR = item.GetDisplayName(form).ok()?;
                let text = raw.to_string().ok();
                CoTaskMemFree(Some(raw.0 as *const _));
                text
            }
        };
        // SAFETY: COM objects used on this thread only, released when
        // dropped; no bind context.
        let list = || -> windows::core::Result<Vec<App>> {
            let folder: IShellItem = unsafe { SHCreateItemFromParsingName(w!("shell:AppsFolder"), None::<&IBindCtx>) }?;
            let items: IEnumShellItems = unsafe { folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems) }?;
            let mut out = Vec::new();
            loop {
                let mut one = [None];
                let mut got = 0u32;
                // At the end Windows gives no item, and no error.
                if unsafe { items.Next(&mut one, Some(&mut got)) }.is_err() || got == 0 {
                    break;
                }
                let Some(item) = one[0].take() else { break };
                if let (Some(name), Some(id)) =
                    (text(&item, SIGDN_NORMALDISPLAY), text(&item, SIGDN_PARENTRELATIVEPARSING))
                {
                    out.push(App { id, name });
                }
            }
            Ok(out)
        };
        list().map_err(|e| format!("Start menu not read: {}", e.message()))
    }
}

#[cfg(not(windows))]
mod sys {
    use super::{App, OpenError};
    use std::path::Path;

    pub fn open(_what: &Path, _folder: Option<&Path>) -> Result<(), OpenError> {
        Err(OpenError::Failed("only available on Windows".into()))
    }

    pub fn apps() -> Result<Vec<App>, String> {
        Err("only available on Windows".into())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn commands_and_scripts_are_blocked_however_they_are_written() {
        for name in [
            "a.bat",
            "a.CMD",
            "a.ps1",
            "a.psm1",
            "a.vbs",
            "a.vbe",
            "a.js",
            "a.jse",
            "a.wsf",
            "a.wsh",
            "a.hta",
            "a.msi",
            "a.msp",
            "a.reg",
            "a.scr",
            "a.cpl",
            "a.msc",
            "a.com",
            "a.pif",
            "a.jar",
            "a.lnk",
            "a.url",
            "photo.jpg.bat",
        ] {
            let ending = blocked_type(&Path::new(r"C:\x").join(name)).expect(name);
            assert_eq!(ending, format!(".{}", name.rsplit('.').next().unwrap().to_lowercase()));
        }
        // Windows drops these at the end of a name.
        for name in ["a.bat.", "a.bat ", "a.bat. ."] {
            assert_eq!(blocked_type(&Path::new(r"C:\x").join(name)).as_deref(), Some(".bat"), "{name:?}");
        }
        // No ending: `tool` may run `tool.bat`. A part of a file.
        for name in ["tool", ".bat", "a.txt:b.bat"] {
            assert_eq!(blocked_type(&Path::new(r"C:\x").join(name)).as_deref(), Some(""), "{name:?}");
        }
        for name in ["Spotify.exe", "Budget 2027.xlsx", "photo.jpg", "a.pdf", "notes.txt", "song.mp3", "a.bat.txt"] {
            assert_eq!(blocked_type(&Path::new(r"C:\x").join(name)), None, "{name}");
        }
    }

    #[test]
    fn the_list_of_blocked_types_is_in_order() {
        assert!(BLOCKED.windows(2).all(|w| w[0] < w[1]), "sorted, nothing twice");
        assert!(BLOCKED.iter().all(|e| *e == e.to_lowercase() && !e.starts_with('.')));
    }

    #[test]
    fn only_whole_plain_paths_are_opened() {
        for good in [r"C:\Program Files\A B\x.exe", r"D:\", r"\\nas\share\a.pdf", r"C:\ğüşİ\Привет 你好.txt"]
        {
            assert!(plain_path(Path::new(good)), "{good}");
        }
        for bad in [
            "",
            "x.exe",
            r"..\x.exe",
            r"C:x.exe",
            r"\x.exe",
            r"C:\a\..\b.exe",
            r"\\?\C:\x.exe",
            r"\\.\PhysicalDrive0",
            "C:\\a\" b.exe",
            "C:\\a\nb.exe",
            "https://x.y/",
            "shell:AppsFolder",
        ] {
            assert!(!plain_path(Path::new(bad)), "{bad:?}");
        }
        assert!(matches!(open_path(Path::new("calc.exe")), Err(OpenError::Failed(_))));
    }

    #[test]
    fn what_is_missing_or_blocked_is_said_and_not_opened() {
        let dir = std::env::temp_dir().join(format!("kb-winsys launch {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(open_path(&dir.join("gone.pdf")), Err(OpenError::Missing));
        let script = dir.join("x.bat");
        std::fs::write(&script, "exit 1").unwrap();
        assert_eq!(open_path(&script), Err(OpenError::Blocked(".bat".into())));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_programs_on_the_list_open() {
        assert_eq!(open_app("Nobody.App_1234!App", &[]), Err(OpenError::Missing));
        let listed = [App { id: r"..\x".into(), name: "x".into() }];
        assert_eq!(open_app(r"..\x", &listed), Err(OpenError::Missing));
        for good in ["Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", r"{6D809377-6AF0}\Adobe\Photoshop.exe", "Chrome"]
        {
            assert!(app_id(good), "{good}");
        }
        for bad in ["", "https://example.com", r"a\..\b", "a\"b", "a/b"] {
            assert!(!app_id(bad), "{bad}");
        }
    }

    /// Reads the test computer's own Start menu; opens nothing.
    #[test]
    fn the_start_menu_lists_programs() {
        let apps = apps().unwrap();
        eprintln!("{} programs, the first: {:?}", apps.len(), apps.iter().take(3).collect::<Vec<_>>());
        assert!(!apps.is_empty());
        assert!(apps.iter().all(|a| app_id(&a.id)));
    }
}
