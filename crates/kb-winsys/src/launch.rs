//! Opening what the user gave a key: a program from the Start menu, a file
//! or a folder. (Web pages: [`crate::shell::open_url`].)
//!
//! * One thing, no more: there is no place for arguments or a command line.
//!   A path travels to Windows whole, never inside a line something parses.
//! * Files that run commands or change Windows are refused
//!   ([`blocked_type`]), whatever the file chooser or an imported backup
//!   says; looked at again each time, right before opening.
//! * Always the plain "open" verb: never as administrator. A program that
//!   needs it asks by itself, in Windows' own window.
//! * What is opened is Explorer's child, not Keymotion's, where that makes a
//!   difference (`for_explorer`): Keymotion run as administrator would hand
//!   that on, and what the Store copy starts may be kept inside its package,
//!   files and all. Microsoft's documents say that such a child runs outside
//!   (UpdateProcThreadAttribute, "desktop app policy"), but a packaged app's
//!   children were seen inside (`crate::package::identity`): this way it
//!   does not matter who is right.
//! * Start menu programs are kept by the id Windows gives them, not by a
//!   path: a path with a version in it (`app-1.0.9165`) is gone after the
//!   program's next update. Only an id on today's list is opened.

use std::path::{Component, Path, PathBuf, Prefix};

/// A program in the Start menu's list of all apps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Windows' id of it (an "application user model id").
    pub id: String,
    pub name: String,
    /// The program file behind it; a Store app has none here.
    pub target: Option<String>,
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
/// What this computer runs besides (`PATHEXT`) and what Windows itself
/// calls dangerous (`AssocIsDangerous`) are blocked as well.
#[rustfmt::skip]
const BLOCKED: [&str; 83] = [
    "ahk", "appinstaller", "application", "appref-ms", "appx", "appxbundle", "bat", "chm", "cmd", "com", "cpl",
    "deskthemepack", "diagcab", "diagcfg", "diagpkg", "dll", "gadget", "hlp", "hta", "img", "inf", "ins", "iso",
    "isp", "jar", "jnlp", "js", "jse", "library-ms", "lnk", "mht", "mhtml", "mmc", "msc", "msh", "msh1", "msh2",
    "msi", "msix", "msixbundle", "msp", "mst", "msu", "ocx", "pif", "ppkg", "ps1", "ps1xml", "ps2", "psc1", "psd1",
    "psm1", "py", "pyc", "pyw", "pyz", "pyzw", "rdp", "reg", "scf", "scr", "sct", "search-ms", "searchconnector-ms",
    "settingcontent-ms", "sh", "shb", "shs", "theme", "themepack", "url", "vbe", "vbs", "vhd", "vhdx", "vsto",
    "website", "wsb", "wsc", "wsf", "wsh", "xbap", "xll",
];

/// This computer runs files with this ending by their name alone.
fn runs_by_name(ending: &str) -> bool {
    std::env::var("PATHEXT")
        .is_ok_and(|all| all.split(';').any(|e| e.trim().trim_start_matches('.').eq_ignore_ascii_case(ending)))
}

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
    let blocked = BLOCKED.contains(&ending.as_str()) || runs_by_name(&ending) || sys::dangerous(&ending);
    (ending != "exe" && blocked).then(|| format!(".{ending}"))
}

/// `path` as a person's file chooser gives it, `None` for anything else: a
/// whole path on a drive (`C:\…`) or a shared folder (`\\server\share\…`),
/// without `..` and without Windows' special forms (`\\?\`, `\\.\`).
/// Windows takes `/` for `\`, so `//?/C:/x` is such a form as well.
pub fn plain_path(path: &Path) -> Option<PathBuf> {
    let text = path.to_str()?.replace('/', r"\");
    if text.chars().any(|c| c.is_control() || c == '"') {
        return None;
    }
    let path = PathBuf::from(text);
    let mut parts = path.components();
    let on_a_drive = match parts.next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(_) => true,
            Prefix::UNC(server, share) => !share.is_empty() && !["?", "."].iter().any(|s| server == *s),
            _ => false,
        },
        _ => false,
    };
    (on_a_drive && path.is_absolute() && !parts.any(|c| c == Component::ParentDir)).then_some(path)
}

/// `path` leads to another computer: a shared folder, or a drive letter
/// that stands for one. Found out without asking it, which could take half
/// a minute and tells it who asks.
pub fn on_another_computer(path: &Path) -> bool {
    use crate::local::{drive, Drive};
    let Some(Component::Prefix(p)) = path.components().next() else { return false };
    match p.kind() {
        Prefix::Disk(letter) => match drive(letter as char) {
            Drive::Remote => true,
            // `subst`: the letter of the folder's own drive says it.
            Drive::Folder(folder) => {
                !folder.as_bytes()[0].eq_ignore_ascii_case(&letter) && on_another_computer(Path::new(&folder))
            }
            Drive::Local | Drive::Missing => false,
        },
        _ => true,
    }
}

/// Open the file or folder at `path` with the program Windows has for it.
pub fn open_path(path: &Path) -> Result<(), OpenError> {
    let Some(path) = &plain_path(path) else {
        return Err(OpenError::Failed("not a whole path".into()));
    };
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

/// Open a web page in the user's browser ([`crate::shell::open_url`]'s
/// rules for the address).
pub fn open_web(url: &str) -> Result<(), OpenError> {
    if !crate::shell::web_address(url) {
        return Err(OpenError::Failed("only web pages are opened".into()));
    }
    sys::open(Path::new(url), None)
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

/// The program files with a window on the desktop now, for the order of a
/// list. No window's title is read, only whether it has one.
pub fn open_programs() -> Vec<String> {
    sys::open_programs()
}

/// `app` is one of the `open` ones ([`open_programs`]).
pub fn is_open(app: &App, open: &[String]) -> bool {
    // Explorer is always open, and everything it shows would be.
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b) && !a.to_lowercase().ends_with(r"\explorer.exe");
    if let Some(target) = &app.target {
        return open.iter().any(|path| same(path, target));
    }
    // A Store app: `Name_publisher!App` here, and its programs in
    // `…\WindowsApps\Name_1.2.3.0_x64__publisher\`.
    let Some((name, publisher)) = app.id.split('!').next().and_then(|family| family.rsplit_once('_')) else {
        return false;
    };
    open.iter().any(|path| {
        path.split('\\').any(|part| {
            let mut parts = part.split('_');
            parts.next().is_some_and(|n| n.eq_ignore_ascii_case(name))
                && parts.next_back().is_some_and(|p| p.eq_ignore_ascii_case(publisher))
        })
    })
}

/// The icon the Start menu shows for `id`, `size`×`size` pixels, as RGBA
/// (straight alpha, rows top to bottom).
pub fn app_icon(id: &str, size: u32) -> Option<Vec<u8>> {
    ((16..=64).contains(&size) && app_id(id)).then(|| crate::icon::app_icon(id, size)).flatten()
}

/// Open the Start menu's program `id`, one of `among` ([`apps`]).
pub fn open_app(id: &str, among: &[App]) -> Result<(), OpenError> {
    if !among.iter().any(|a| a.id == id) || !app_id(id) {
        return Err(OpenError::Missing);
    }
    // Explorer does not say whether it was there: look again just before.
    if sys::asks_explorer() && !apps().map_err(OpenError::Failed)?.iter().any(|a| a.id == id) {
        return Err(OpenError::Missing);
    }
    sys::open(Path::new(&format!(r"shell:AppsFolder\{id}")), None)
}

#[cfg(windows)]
pub(crate) mod sys {
    use super::{App, OpenError};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    use windows::core::{w, Interface, BOOL, BSTR, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HANDLE, HWND, LPARAM, PROPERTYKEY,
    };
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx, IDispatch, IServiceProvider,
        CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::{
        AssocIsDangerous, BHID_EnumItems, IEnumShellItems, IShellBrowser, IShellDispatch2, IShellFolderViewDual,
        IShellItem, IShellItem2, IShellWindows, SHCreateItemFromParsingName, SID_STopLevelBrowser, ShellExecuteExW,
        ShellWindows, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SIGDN, SIGDN_NORMALDISPLAY,
        SIGDN_PARENTRELATIVEPARSING, SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
        ASFW_ANY, SW_SHOWNORMAL,
    };

    /// `System.Link.TargetParsingPath`: the file a Start menu entry opens.
    const TARGET: PROPERTYKEY =
        PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };

    /// How long Explorer may take. Windows' question for administrator
    /// rights may be part of it.
    const EXPLORER_WITHIN: Duration = Duration::from_secs(30);

    /// Windows calls files with this ending dangerous: it asks before it
    /// opens one from the internet.
    pub fn dangerous(ending: &str) -> bool {
        let ending = HSTRING::from(format!(".{ending}"));
        // SAFETY: a NUL-terminated string that outlives the call.
        unsafe { AssocIsDangerous(&ending) }.as_bool()
    }

    /// COM for the calling thread, given back when dropped.
    pub struct Com(bool);

    impl Com {
        pub fn new() -> Self {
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

    /// Have Explorer open it, as if the user had clicked it on the desktop:
    /// with the user's own rights, outside every package. Explorer says
    /// nothing about what became of it.
    fn for_explorer(what: &str, folder: Option<&str>) -> windows::core::Result<()> {
        // SAFETY: COM objects of Explorer, used on this thread only (COM
        // runs on it) and released when dropped; every VARIANT outlives its
        // call, and an empty one stands for "none", the arguments too.
        unsafe {
            let shells: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
            let (desktop, none) = (VARIANT::from(0i32), VARIANT::default());
            let mut hwnd = 0i32;
            let desktop = shells.FindWindowSW(&desktop, &none, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)?;
            let browser: IShellBrowser = desktop.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
            let background: IDispatch = browser.QueryActiveShellView()?.GetItemObject(SVGIO_BACKGROUND)?;
            let shell: IShellDispatch2 = background.cast::<IShellFolderViewDual>()?.Application()?.cast()?;
            // The new window may come to the front, if this process may.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let folder = folder.map(VARIANT::from).unwrap_or_default();
            shell.ShellExecute(
                &BSTR::from(what),
                &none,
                &folder,
                &VARIANT::from("open"),
                &VARIANT::from(SW_SHOWNORMAL.0),
            )
        }
    }

    /// What is opened must not be Keymotion's child (`for_explorer`).
    pub fn asks_explorer() -> bool {
        elevated() || crate::package::current().is_some()
    }

    /// [`for_explorer`] on a thread of its own: an Explorer that hangs must
    /// not hold up every other key. What it still does after the time is up
    /// it may do; until then nothing more is asked of it.
    fn explorer_opens(what: &Path, folder: Option<&Path>) -> Result<(), String> {
        static ASKED: AtomicBool = AtomicBool::new(false);
        struct Answered;
        impl Drop for Answered {
            fn drop(&mut self) {
                ASKED.store(false, Ordering::SeqCst);
            }
        }
        if ASKED.swap(true, Ordering::SeqCst) {
            return Err("has not answered the last time yet".into());
        }
        let answered = Answered;
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let (what, folder) = (text(what), folder.map(text));
        let (tx, rx) = std::sync::mpsc::channel();
        let asking = std::thread::Builder::new().name("explorer".into()).spawn(move || {
            let _answered = answered;
            let _com = Com::new();
            let _ = tx.send(for_explorer(&what, folder.as_deref()).map_err(|e| e.message().to_string()));
        });
        asking.map_err(|e| e.to_string())?;
        rx.recv_timeout(EXPLORER_WITHIN).unwrap_or_else(|_| Err("did not answer".into()))
    }

    pub fn open(what: &Path, folder: Option<&Path>) -> Result<(), OpenError> {
        // Never as Keymotion's child instead: with administrator rights, or
        // inside the package.
        if asks_explorer() {
            return explorer_opens(what, folder).map_err(|e| OpenError::Failed(format!("Explorer: {e}")));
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

    /// A string the shell allocated: read, then freed once.
    fn taken(raw: PWSTR) -> Option<String> {
        // SAFETY: the caller got it from the shell just now, NUL-terminated,
        // and does not use it again.
        unsafe {
            let text = raw.to_string().ok();
            CoTaskMemFree(Some(raw.0 as *const _));
            text
        }
    }

    pub fn text(item: &IShellItem, form: SIGDN) -> Option<String> {
        // SAFETY: a live item of this thread.
        unsafe { item.GetDisplayName(form) }.ok().and_then(taken)
    }

    /// The file behind a Start menu entry.
    fn target(item: &IShellItem) -> Option<String> {
        let item: IShellItem2 = item.cast().ok()?;
        // SAFETY: a live item of this thread and a property key.
        unsafe { item.GetString(&TARGET) }.ok().and_then(taken).filter(|t| t.contains(":\\"))
    }

    pub fn open_programs() -> Vec<String> {
        unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
            // SAFETY: `found` is the list below, live for the whole call.
            let pids = unsafe { &mut *(found.0 as *mut Vec<u32>) };
            // SAFETY: plain questions about the window Windows named.
            unsafe {
                if IsWindowVisible(hwnd).as_bool() && GetWindowTextLengthW(hwnd) > 0 {
                    let mut pid = 0;
                    GetWindowThreadProcessId(hwnd, Some(&mut pid));
                    pids.push(pid);
                }
            }
            true.into()
        }
        let mut pids: Vec<u32> = Vec::new();
        // SAFETY: the callback gets the list and ends before this returns.
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut pids as isize)) };
        pids.sort_unstable();
        pids.dedup();
        pids.into_iter().filter_map(crate::foreground::image_path).collect()
    }

    pub fn apps() -> Result<Vec<App>, String> {
        let _com = Com::new();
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
                    out.push(App { id, name, target: target(&item) });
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

    pub fn dangerous(_ending: &str) -> bool {
        false
    }

    pub fn asks_explorer() -> bool {
        false
    }

    pub fn apps() -> Result<Vec<App>, String> {
        Err("only available on Windows".into())
    }

    pub fn open_programs() -> Vec<String> {
        Vec::new()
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
            "a.pyz",
            "a.pyzw",
            "a.pyc",
            "a.xll",
            "a.vsto",
            "a.diagpkg",
            "a.ppkg",
            "a.theme",
            "a.themepack",
            "a.deskthemepack",
            "a.website",
            "a.searchconnector-ms",
            "a.rdp",
            "a.sh",
            "a.ahk",
            "a.wsb",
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

    /// Not on the list above, but this computer or Windows says so.
    #[test]
    fn what_windows_runs_or_calls_dangerous_is_blocked() {
        let all = std::env::var("PATHEXT").unwrap();
        for ending in all.split(';').filter(|e| !e.is_empty() && !e.eq_ignore_ascii_case(".exe")) {
            assert!(blocked_type(Path::new(&format!(r"C:\x\a{ending}"))).is_some(), "{ending}");
        }
        assert!(sys::dangerous("exe") && sys::dangerous("vbs") && !sys::dangerous("txt"));
        // Windows' own list has it, ours does not.
        assert!(!BLOCKED.contains(&"crt"));
        assert_eq!(blocked_type(Path::new(r"C:\x\a.crt")).as_deref(), Some(".crt"));
        assert_eq!(blocked_type(Path::new(r"C:\x\a.exe")), None, "a program is what a key is for");
    }

    #[test]
    fn the_list_of_blocked_types_is_in_order() {
        assert!(BLOCKED.windows(2).all(|w| w[0] < w[1]), "sorted, nothing twice");
        assert!(BLOCKED.iter().all(|e| *e == e.to_lowercase() && !e.starts_with('.')));
    }

    #[test]
    fn open_programs_are_told_by_their_file() {
        let app =
            |id: &str, target: Option<&str>| App { id: id.into(), name: "x".into(), target: target.map(Into::into) };
        let open = [
            r"C:\Program Files\Discord\Discord.exe".to_owned(),
            r"C:\Program Files\WindowsApps\SpotifyAB.SpotifyMusic_1.2.3.0_x64__zpdnekdrzrea0\Spotify.exe".to_owned(),
            r"C:\Windows\explorer.exe".to_owned(),
        ];
        assert!(is_open(&app("Discord", Some(r"c:\program files\discord\discord.exe")), &open));
        assert!(is_open(&app("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", None), &open));
        assert!(!is_open(&app("Other.App_zpdnekdrzrea0!App", None), &open));
        assert!(!is_open(&app("Microsoft.Windows.Explorer", Some(r"C:\Windows\explorer.exe")), &open));
        assert!(!is_open(&app("Steam", Some(r"C:\Steam\steam.exe")), &open));
        assert!(!is_open(&app("odd", None), &open));
    }

    #[test]
    fn only_whole_plain_paths_are_opened() {
        for good in [r"C:\Program Files\A B\x.exe", r"D:\", r"\\nas\share\a.pdf", r"C:\ğüşİ\Привет 你好.txt"]
        {
            assert_eq!(plain_path(Path::new(good)).as_deref(), Some(Path::new(good)), "{good}");
        }
        for (written, plain) in [("C:/a/b.pdf", r"C:\a\b.pdf"), ("//server/share", r"\\server\share")] {
            assert_eq!(plain_path(Path::new(written)).unwrap().to_str(), Some(plain));
        }
        assert!(on_another_computer(&plain_path(Path::new("//server/share/x.pdf")).unwrap()));
        assert!(!on_another_computer(&std::env::temp_dir()));
        for bad in [
            "",
            "x.exe",
            r"..\x.exe",
            r"C:x.exe",
            r"\x.exe",
            r"C:\a\..\b.exe",
            r"\\?\C:\x.exe",
            r"\\.\PhysicalDrive0",
            "//?/C:/x",
            "//?/C:/x.exe",
            "//./PhysicalDrive0",
            r"\\?/C:\x.exe",
            r"\??\C:\x.exe",
            "//server",
            "C:\\a\" b.exe",
            "C:\\a\nb.exe",
            "https://x.y/",
            "shell:AppsFolder",
        ] {
            assert_eq!(plain_path(Path::new(bad)), None, "{bad:?}");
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
        let listed = [App { id: r"..\x".into(), name: "x".into(), target: None }];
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
