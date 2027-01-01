//! Programs that talk to the keyboard's vendor HID channel.
//!
//! The keyboard runs one protocol session at a time: when two programs send
//! commands at once, packets of one land in the other's session and the
//! keyboard swallows or misreads them. Live (RAM-only) frames recover on
//! the next frame, but a broken write to the keyboard's memory does not, so
//! writes are refused while one of these runs.

use kb_devices::Protocol;

/// A known program that may talk to the same HID channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conflict {
    /// One of AJAZZ's own programs: `DeviceDriver.exe`, installed under a
    /// folder named after the keyboard; "AJAZZ Driver (X)" for its SparkLink
    /// keyboards.
    AjazzDriver,
    /// `AuroraEngine.exe`, the helper AJAZZ's web page for its Shinetek
    /// keyboards (the AK820 MAX) starts for music lights. It stays when the
    /// page is closed, and talks to no other kind ([`Self::concerns`]).
    AjazzMusic,
    SignalRgb,
    OpenRgb,
    /// This project's developer tool, `kb.exe`.
    KbCli,
}

impl Conflict {
    /// Stable id, used in the backend's error text (lib/errors.ts maps it).
    pub fn id(self) -> &'static str {
        match self {
            Self::AjazzDriver => "ajazz-driver",
            Self::AjazzMusic => "ajazz-music",
            Self::SignalRgb => "signalrgb",
            Self::OpenRgb => "openrgb",
            Self::KbCli => "kb-cli",
        }
    }

    /// Whether it may talk to a keyboard of `family`; `None` for one whose
    /// family isn't known.
    pub fn concerns(self, family: Option<Protocol>) -> bool {
        match self {
            Self::AjazzMusic => match family {
                Some(Protocol::ShinetekFf02 | Protocol::ShinetekFf01) => true,
                Some(Protocol::SonixFf13 | Protocol::AjazzAa | Protocol::SparkLink) | None => false,
            },
            Self::AjazzDriver | Self::SignalRgb | Self::OpenRgb | Self::KbCli => true,
        }
    }
}

/// Executable names, compared without case.
const BY_NAME: &[(&str, Conflict)] = &[
    ("devicedriver.exe", Conflict::AjazzDriver),
    ("auroraengine.exe", Conflict::AjazzMusic),
    ("signalrgb.exe", Conflict::SignalRgb),
    ("openrgb.exe", Conflict::OpenRgb),
    ("kb.exe", Conflict::KbCli),
];

/// Any program whose path names the keyboard is taken to be its driver (the
/// official one installs as `…\AK980 PRO\…`). "AJAZZ Driver (X)" goes by its
/// folder too: its program is called `app.exe`, as many are.
const PATH_MARKS: [&str; 2] = ["ak980", "\\ajazz driver (x)\\"];

/// Keymotion's command-line tool never opens the keyboard (it talks to the
/// app over a pipe): never a conflict, wherever it is installed. Its exact
/// name only, never a prefix: `keymotion.exe` is not it.
const OWN_TOOL: &str = "keymotion-cli.exe";

/// Which known program a running executable is, if any. `name` is the file
/// name (`SignalRgb.exe`); `path` the full path when the OS gave it.
pub fn conflict_of(name: &str, path: Option<&str>) -> Option<Conflict> {
    let name = name.to_ascii_lowercase();
    if name == OWN_TOOL {
        return None;
    }
    if let Some((_, c)) = BY_NAME.iter().find(|(n, _)| *n == name) {
        return Some(*c);
    }
    let marked = |s: &str| {
        let s = s.to_ascii_lowercase();
        PATH_MARKS.iter().any(|m| s.contains(m))
    };
    (marked(&name) || path.is_some_and(marked)).then_some(Conflict::AjazzDriver)
}

/// A known program among `running` (pid, file name, full path), leaving out
/// this process itself: the first that may talk to any keyboard, else one
/// that talks to some ([`Conflict::concerns`] has to be asked about it).
pub fn find_conflict<'a>(
    running: impl IntoIterator<Item = (u32, &'a str, Option<&'a str>)>,
    own_pid: u32,
) -> Option<Conflict> {
    let others = running.into_iter().filter(|(pid, ..)| *pid != own_pid);
    let mut of_some = None;
    for conflict in others.filter_map(|(_, name, path)| conflict_of(name, path)) {
        if conflict.concerns(None) {
            return Some(conflict);
        }
        of_some = Some(conflict);
    }
    of_some
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_programs_match_by_name_without_case() {
        assert_eq!(conflict_of("DeviceDriver.exe", None), Some(Conflict::AjazzDriver));
        assert_eq!(
            conflict_of("SignalRgb.exe", Some(r"C:\Users\u\AppData\Local\VortxEngine\app-2.3\SignalRgb.exe")),
            Some(Conflict::SignalRgb)
        );
        assert_eq!(conflict_of("OpenRGB.exe", None), Some(Conflict::OpenRgb));
        assert_eq!(conflict_of("KB.EXE", None), Some(Conflict::KbCli));
    }

    #[test]
    fn a_path_naming_the_keyboard_is_its_driver() {
        let path = r"C:\Program Files (x86)\AJAZZ\AK980 PRO\Driver.exe";
        assert_eq!(conflict_of("Driver.exe", Some(path)), Some(Conflict::AjazzDriver));
        assert_eq!(conflict_of("ak980pro-tool.exe", None), Some(Conflict::AjazzDriver));
        // The program for its SparkLink keyboards (its installer's folder and
        // file name), and another program of that name.
        let path = r"C:\Program Files\AJAZZ Driver (X)\app.exe";
        assert_eq!(conflict_of("app.exe", Some(path)), Some(Conflict::AjazzDriver));
        assert_eq!(conflict_of("app.exe", Some(r"C:\Program Files\Notes\app.exe")), None);
        assert_eq!(conflict_of("app.exe", None), None);
    }

    /// It keeps running when its page is closed: it must not stop writes to
    /// the keyboards it never talks to.
    #[test]
    fn the_music_helper_is_in_the_way_of_shinetek_keyboards_alone() {
        assert_eq!(conflict_of("AuroraEngine.exe", None), Some(Conflict::AjazzMusic));
        for family in Protocol::ALL {
            let shinetek = matches!(family, Protocol::ShinetekFf02 | Protocol::ShinetekFf01);
            assert_eq!(Conflict::AjazzMusic.concerns(Some(family)), shinetek, "{family:?}");
            assert!(Conflict::AjazzDriver.concerns(Some(family)) && Conflict::SignalRgb.concerns(Some(family)));
        }
        assert!(!Conflict::AjazzMusic.concerns(None) && Conflict::AjazzDriver.concerns(None));
        // Another program is found behind it.
        let running = [(4, "AuroraEngine.exe", None), (5, "OpenRGB.exe", None)];
        assert_eq!(find_conflict(running, 1), Some(Conflict::OpenRgb));
        assert_eq!(find_conflict([running[0]], 1), Some(Conflict::AjazzMusic));
    }

    #[test]
    fn other_programs_do_not_match() {
        assert_eq!(conflict_of("explorer.exe", Some(r"C:\Windows\explorer.exe")), None);
        // Names only close to a known one.
        assert_eq!(conflict_of("kbd.exe", None), None);
        assert_eq!(conflict_of("OpenRGB-helper.exe", None), None);
        assert_eq!(conflict_of("DeviceDriver.dll", None), None);
        assert_eq!(conflict_of("Code.exe", None), None);
    }

    #[test]
    fn keymotion_cli_is_never_a_conflict_but_only_by_its_exact_name() {
        // Installed under a folder that names the keyboard.
        let at = r"D:\Tools\AK980\bin\keymotion-cli.exe";
        assert_eq!(conflict_of("keymotion-cli.exe", Some(at)), None);
        assert_eq!(conflict_of("KEYMOTION-CLI.EXE", Some(at)), None);
        // keymotion.exe from another process there is still looked at; so is
        // a name that only starts the same.
        assert_eq!(conflict_of("keymotion.exe", Some(r"D:\Tools\AK980\keymotion.exe")), Some(Conflict::AjazzDriver));
        assert_eq!(
            conflict_of("keymotion-cli-old.exe", Some(r"D:\Tools\AK980\bin\keymotion-cli-old.exe")),
            Some(Conflict::AjazzDriver)
        );
        let running = [(100, "keymotion.exe", None), (101, "keymotion-cli.exe", Some(at))];
        assert_eq!(find_conflict(running, 100), None);
    }

    #[test]
    fn the_app_itself_is_left_out() {
        let running = [
            (4, "System", None),
            (100, "keymotion.exe", Some(r"D:\Tools\AK980\keymotion.exe")),
            (200, "notepad.exe", Some(r"C:\Windows\notepad.exe")),
        ];
        assert_eq!(find_conflict(running, 100), None, "own process, even under a folder named after the keyboard");
        assert_eq!(find_conflict(running, 1), Some(Conflict::AjazzDriver));
        let with_signal = [(200, "notepad.exe", None), (300, "SignalRgb.exe", None)];
        assert_eq!(find_conflict(with_signal, 100).map(Conflict::id), Some("signalrgb"));
    }
}
