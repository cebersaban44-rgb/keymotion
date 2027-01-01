//! Which Windows this is, for the diagnostics report: the release name
//! ("25H2") and the full build ("26200.7171") as Settings → System → About
//! shows them. Read from the registry (`HKLM\…\Windows NT\CurrentVersion`).
//! And which processor it runs on.

/// The Windows release as the user would describe it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsRelease {
    /// "Windows 11" from build 22000 on, else "Windows 10". The registry's
    /// own product name still says "Windows 10" on Windows 11.
    pub product: &'static str,
    /// Edition, for example "Professional" or "Core" (Home).
    pub edition: Option<String>,
    /// Release name ("25H2"); `None` before Windows 10 20H2.
    pub display_version: Option<String>,
    pub build: u32,
    /// Update build revision: the part after the dot ("26200.7171").
    pub ubr: Option<u32>,
}

impl WindowsRelease {
    /// "Windows 11 Professional 25H2 (build 26200.7171)".
    pub fn describe(&self) -> String {
        let mut s = self.product.to_string();
        for part in [&self.edition, &self.display_version].into_iter().flatten() {
            s.push(' ');
            s.push_str(part);
        }
        match self.ubr {
            Some(ubr) => s.push_str(&format!(" (build {}.{ubr})", self.build)),
            None => s.push_str(&format!(" (build {})", self.build)),
        }
        s
    }
}

/// The product name for a build number.
pub fn product_of(build: u32) -> &'static str {
    if build >= 22_000 {
        "Windows 11"
    } else {
        "Windows 10"
    }
}

/// This computer's Windows release; `None` on other systems or when the
/// registry cannot be read.
pub fn windows_release() -> Option<WindowsRelease> {
    sys::windows_release()
}

/// The processor Windows runs on, and the one this program was built for.
/// They differ on an ARM64 computer: Keymotion is an x64 program, and Windows
/// translates it. The keyboard's USB driver is Windows' own either way, so a
/// keyboard that takes nothing there needs both said (report 117).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Processor {
    /// `None`: Windows didn't say.
    pub computer: Option<&'static str>,
    pub program: &'static str,
}

impl Processor {
    /// "x64", or "ARM64 (Keymotion runs as x64, translated by Windows)".
    pub fn describe(&self) -> String {
        match self.computer {
            Some(c) if c == self.program => c.to_string(),
            Some(c) => format!("{c} (Keymotion runs as {}, translated by Windows)", self.program),
            None => format!("unknown (Keymotion runs as {})", self.program),
        }
    }
}

/// This computer's processor kind and this program's. Nothing else about the
/// processor: no name, no number.
pub fn processor() -> Processor {
    let program = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "ARM64",
        other => other,
    };
    Processor { computer: sys::computer(), program }
}

/// A program's file version (its version resource), `[major, minor, build,
/// revision]`: what Explorer shows as "File version". `None` without one.
/// keymotion-cli reads Claude Code's this way, without starting it.
pub fn file_version(path: &std::path::Path) -> Option<[u16; 4]> {
    sys::file_version(path)
}

#[cfg(windows)]
mod sys {
    use super::{product_of, WindowsRelease};
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};

    const KEY: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");

    pub fn computer() -> Option<&'static str> {
        use windows::Win32::System::SystemInformation::{
            IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_I386, IMAGE_FILE_MACHINE_UNKNOWN,
        };
        use windows::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
        let (mut process, mut native) = (IMAGE_FILE_MACHINE_UNKNOWN, IMAGE_FILE_MACHINE_UNKNOWN);
        // SAFETY: two valid out pointers; the current process's pseudo
        // handle needs no closing.
        unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut native)) }.ok()?;
        match native {
            IMAGE_FILE_MACHINE_AMD64 => Some("x64"),
            IMAGE_FILE_MACHINE_ARM64 => Some("ARM64"),
            IMAGE_FILE_MACHINE_I386 => Some("x86"),
            _ => None,
        }
    }

    fn text(name: &str) -> Option<String> {
        let name = HSTRING::from(name);
        let mut buf = [0u16; 128];
        let mut len = std::mem::size_of_val(&buf) as u32;
        // SAFETY: a valid output buffer and its size in bytes; the API
        // writes at most `len` bytes and NUL-terminates REG_SZ data.
        let err = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                KEY,
                &name,
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        if err.is_err() {
            return None;
        }
        let chars = (len as usize / 2).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..chars]);
        let s = s.trim_end_matches('\0').trim();
        (!s.is_empty()).then(|| s.to_string())
    }

    fn number(name: &str) -> Option<u32> {
        let name = HSTRING::from(name);
        let mut value = 0u32;
        let mut len = size_of::<u32>() as u32;
        // SAFETY: a valid u32 out pointer and its size, as the API asks.
        let err = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                KEY,
                &name,
                RRF_RT_REG_DWORD,
                None,
                Some((&mut value as *mut u32).cast()),
                Some(&mut len),
            )
        };
        err.is_ok().then_some(value)
    }

    pub fn file_version(path: &std::path::Path) -> Option<[u16; 4]> {
        use windows::Win32::Storage::FileSystem::{
            GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO,
        };
        let path = HSTRING::from(path.as_os_str());
        // SAFETY: a NUL-terminated path; no handle is asked for.
        let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        // SAFETY: a buffer of the size the API asked for.
        unsafe { GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()) }.ok()?;
        let mut info: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        // SAFETY: `data` holds the version resource just read; the API
        // points `info` into it, alive while `data` is.
        let found = unsafe { VerQueryValueW(data.as_ptr().cast(), w!("\\"), &mut info, &mut len) };
        if !found.as_bool() || info.is_null() || (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        // SAFETY: checked above: `info` points at a VS_FIXEDFILEINFO inside
        // `data`, which may not be aligned for it.
        let fixed = unsafe { std::ptr::read_unaligned(info.cast::<VS_FIXEDFILEINFO>()) };
        if fixed.dwSignature != 0xFEEF_04BD {
            return None;
        }
        let hi = |v: u32| (v >> 16) as u16;
        let lo = |v: u32| (v & 0xFFFF) as u16;
        Some([
            hi(fixed.dwFileVersionMS),
            lo(fixed.dwFileVersionMS),
            hi(fixed.dwFileVersionLS),
            lo(fixed.dwFileVersionLS),
        ])
    }

    pub fn windows_release() -> Option<WindowsRelease> {
        let build: u32 = text("CurrentBuildNumber")?.parse().ok()?;
        Some(WindowsRelease {
            product: product_of(build),
            edition: text("EditionID"),
            display_version: text("DisplayVersion"),
            build,
            ubr: number("UBR"),
        })
    }
}

#[cfg(not(windows))]
mod sys {
    use super::WindowsRelease;

    pub fn windows_release() -> Option<WindowsRelease> {
        None
    }

    pub fn computer() -> Option<&'static str> {
        None
    }

    pub fn file_version(_path: &std::path::Path) -> Option<[u16; 4]> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_programs_file_version_is_read() {
        let root = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()));
        let v = file_version(&root.join(r"System32\cmd.exe")).expect("cmd.exe has a version");
        assert!(v[0] >= 6 && v[2] > 0, "{v:?}");
        assert_eq!(file_version(&root.join("no-such-program.exe")), None);
    }

    #[test]
    fn describes_the_release_like_windows_does() {
        let r = WindowsRelease {
            product: product_of(26_200),
            edition: Some("Core".into()),
            display_version: Some("25H2".into()),
            build: 26_200,
            ubr: Some(7171),
        };
        assert_eq!(r.describe(), "Windows 11 Core 25H2 (build 26200.7171)");
        let old = WindowsRelease {
            product: product_of(19_045),
            edition: None,
            display_version: None,
            build: 19_045,
            ubr: None,
        };
        assert_eq!(old.describe(), "Windows 10 (build 19045)");
    }

    #[test]
    fn the_processor_is_said_with_what_the_program_runs_as() {
        let of = |computer, program| Processor { computer, program }.describe();
        assert_eq!(of(Some("x64"), "x64"), "x64");
        assert_eq!(of(Some("ARM64"), "x64"), "ARM64 (Keymotion runs as x64, translated by Windows)");
        assert_eq!(of(None, "x64"), "unknown (Keymotion runs as x64)");
        #[cfg(windows)]
        assert!(processor().computer.is_some(), "{:?}", processor());
    }

    #[test]
    #[cfg(windows)]
    fn this_computer_has_a_release() {
        let r = windows_release().expect("the registry names the build");
        assert!(r.build >= 10_240, "{r:?}");
    }
}
