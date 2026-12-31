//! Keymotion promises that it does not see what is typed (PRIVACY.md). A
//! program can read other programs' keys on Windows in three ways: a
//! keyboard hook, the raw reports of the keyboard collection, and asking
//! for each key's state. This test reads the source of everything that goes
//! into the app and fails when one of them appears.
//!
//! The examples are left out: `input_probe` is a measuring tool, built on
//! its own and in no release.

use std::fs;
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// Every Rust file of the app and its crates (their `src` folders).
fn sources() -> Vec<(String, String)> {
    let root = repo();
    let mut folders = vec![root.join("app/src-tauri/src")];
    for entry in fs::read_dir(root.join("crates")).unwrap() {
        folders.push(entry.unwrap().path().join("src"));
    }
    let mut out = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let name = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
                out.push((name, fs::read_to_string(&path).unwrap()));
            }
        }
    }
    assert!(out.len() > 60, "the sources were not found ({} files)", out.len());
    out
}

/// The files whose code (comments left out) names `word`.
fn files_with(sources: &[(String, String)], word: &str) -> Vec<String> {
    let code = |text: &str| text.lines().any(|l| !l.trim_start().starts_with("//") && l.contains(word));
    sources.iter().filter(|(_, text)| code(text)).map(|(name, _)| name.clone()).collect()
}

const LISTENER: &str = "crates/kb-winsys/src/action_keys.rs";

#[test]
fn no_keyboard_hook() {
    let all = sources();
    for word in ["SetWindowsHookEx", "WH_KEYBOARD", "KBDLLHOOKSTRUCT", "WH_JOURNALRECORD"] {
        assert_eq!(files_with(&all, word), Vec::<String>::new(), "{word}");
    }
}

/// `GetAsyncKeyState` is asked for the eight modifier keys only (held.rs).
#[test]
fn no_look_at_the_keys_that_type() {
    let all = sources();
    assert_eq!(files_with(&all, "GetKeyboardState"), Vec::<String>::new());
    assert_eq!(files_with(&all, "GetAsyncKeyState"), ["crates/kb-winsys/src/held.rs"]);
    assert_eq!(kb_winsys::held::Modifier::ALL.len(), 8);
}

/// Raw reports: one registration in our own code, in one file, of one
/// collection, the media keys'. The window library's own one, of mice and
/// keyboards while the window is in front, is switched off when the app
/// starts (the end-to-end run asks Windows what the app is given).
#[test]
fn only_the_media_keys_reports_are_asked_for() {
    let all = sources();
    for word in ["RegisterRawInputDevices", "RAWINPUTDEVICE {", "GetRawInputData", "GetRawInputBuffer"] {
        let files = files_with(&all, word);
        assert!(files.iter().all(|f| f == LISTENER), "{word}: {files:?}");
    }
    assert_eq!(kb_winsys::action_keys::MEDIA_KEYS, (0x000C, 0x0001), "consumer control, not the keyboard (0x01, 0x06)");
    let (_, text) = all.iter().find(|(name, _)| name == LISTENER).unwrap();
    assert_eq!(text.matches("RAWINPUTDEVICE {").count(), 1, "one collection is described");
    assert_eq!(text.matches("RegisterRawInputDevices(").count(), 1, "and asked for in one place");
    assert!(text.contains("let (page, usage) = MEDIA_KEYS;"), "from the constant this test looks at");
    assert!(!text.contains("RIM_TYPEKEYBOARD"), "a keyboard's report is never opened");
    let (_, app) = all.iter().find(|(name, _)| name == "app/src-tauri/src/lib.rs").unwrap();
    assert_eq!(app.matches(".device_event_filter(tauri::DeviceEventFilter::Always)").count(), 1);
    assert_eq!(files_with(&all, "device_event_filter("), ["app/src-tauri/src/lib.rs"]);
}

/// `RegisterHotKey` gives a program one combination, the one it asked for.
/// The app asks in one place, always with Ctrl, Alt and Shift held: no key
/// anyone types a letter with.
#[test]
fn shortcuts_are_asked_for_one_by_one() {
    let all = sources();
    assert_eq!(files_with(&all, "RegisterHotKey("), [LISTENER]);
    let (_, text) = all.iter().find(|(name, _)| name == LISTENER).unwrap();
    assert_eq!(text.matches(" RegisterHotKey(").count(), 1);
    assert!(text.contains("HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0 | MOD_NOREPEAT.0)"));
    assert_eq!(kb_winsys::action_keys::SHORTCUTS, 0x3A..=0x44, "F1 to F11");
}

/// The app types in one place, and characters only: never a key, so no
/// Enter, no shortcut and nothing a password manager or a game would take
/// for one.
#[test]
fn only_characters_are_typed() {
    const TYPING: &str = "crates/kb-winsys/src/type_text.rs";
    let all = sources();
    for word in ["SendInput(", "keybd_event", "INPUT_KEYBOARD"] {
        assert!(files_with(&all, word).iter().all(|f| f == TYPING), "{word}: {:?}", files_with(&all, word));
    }
    let (_, text) = all.iter().find(|(name, _)| name == TYPING).unwrap();
    assert_eq!(text.matches("KEYBDINPUT {").count(), 1);
    assert!(text.contains("wVk: VIRTUAL_KEY(0), wScan: unit, dwFlags: KEYEVENTF_UNICODE | up"));
}

/// What a key opens never runs as administrator, and never through a
/// command line (launch.rs).
#[test]
fn nothing_asks_for_more_rights() {
    let all = sources();
    assert_eq!(files_with(&all, "\"runas\""), Vec::<String>::new());
    assert_eq!(files_with(&all, "runasuser"), Vec::<String>::new());
}
