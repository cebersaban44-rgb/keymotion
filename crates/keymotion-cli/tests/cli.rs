//! The real `keymotion-cli` program against a fake Keymotion: kb-agent's
//! own pipe server with a handler that answers like the app, on a pipe of
//! its own (`KEYMOTION_CLI_TEST_PIPE`, which also keeps the program from
//! starting any real Keymotion). No keyboard, no app.

// Only a build that reads the test pipe may run these: any other would
// talk to the real app, and start it.
#![cfg(all(windows, any(debug_assertions, feature = "test-pipe")))]

use std::process::{Command as Process, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kb_agent::protocol::{KeymapAsk, Remind};
use kb_agent::transport::serve;
use kb_agent::{AgentError, Channel, Command, ErrorCode, ServerInfo};
use kb_winsys::pipe::{Incoming, PipeServer};
use serde_json::{json, Value};

const EXE: &str = env!("CARGO_BIN_EXE_keymotion-cli");

fn unique_pipe() -> String {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    format!(r"\\.\pipe\keymotion-cli-test-{}-{}-{nanos}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed))
}

#[derive(Debug)]
struct Run {
    code: i32,
    stdout: String,
    stderr: String,
    took: Duration,
}

impl Run {
    /// The one JSON object on stdout.
    fn json(&self) -> Value {
        let lines: Vec<&str> = self.stdout.lines().collect();
        assert_eq!(lines.len(), 1, "exactly one line of JSON: {self:?}");
        serde_json::from_str(lines[0]).unwrap_or_else(|e| panic!("not JSON ({e}): {self:?}"))
    }
}

fn run_with(pipe: &str, args: &[&str], env: &[(&str, &str)]) -> Run {
    let started = Instant::now();
    let mut cmd = Process::new(EXE);
    cmd.args(args)
        .env("KEYMOTION_CLI_TEST_PIPE", pipe)
        .env_remove("KEYMOTION_OUTPUT")
        .env_remove("KEYMOTION_SOURCE")
        .stdin(Stdio::null());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("keymotion-cli runs");
    let run = Run {
        code: out.status.code().expect("an exit code"),
        stdout: String::from_utf8(out.stdout).expect("UTF-8 stdout"),
        stderr: String::from_utf8(out.stderr).expect("UTF-8 stderr"),
        took: started.elapsed(),
    };
    assert_ne!(run.code, 2, "exit code 2 is never used: {run:?}");
    run
}

fn run(pipe: &str, args: &[&str]) -> Run {
    run_with(pipe, args, &[])
}

/// What the fake app saw and how it answers.
#[derive(Default)]
struct Fake {
    access: AtomicBool,
    /// (source, command, args) of every request after hello.
    seen: Mutex<Vec<(String, String, Value)>>,
}

impl Fake {
    fn last(&self) -> (String, String, Value) {
        self.seen.lock().unwrap().last().cloned().expect("a request")
    }
}

fn info() -> ServerInfo {
    ServerInfo { version: env!("CARGO_PKG_VERSION").into(), channel: Channel::Dev }
}

/// A fake Keymotion on `pipe`, answering like the app's agent module.
fn fake_app(pipe: &str) -> (PipeServer, Arc<Fake>) {
    let fake = Arc::new(Fake::default());
    let me = fake.clone();
    let server = serve(pipe, info(), move |call, command| {
        let args = Value::Object(command.args());
        me.seen.lock().unwrap().push((call.source.as_str().to_string(), command.name().to_string(), args.clone()));
        let source = call.source.as_str();
        let access = me.access.load(Ordering::SeqCst);
        let lit = |id: String, ms: u64| {
            json!({"id": id, "shown": true, "lit": true, "expires_in_ms": ms, "replaced": false, "evicted": [], "coalesced": false, "hidden": null})
        };
        match command {
            // As the app: until the user turns access on, only that it is off.
            Command::Status(_) if !access => Ok(json!({
                "app": {"running": true, "version": env!("CARGO_PKG_VERSION"), "channel": "dev", "protocol": call.peer.protocol},
                "agents": {"enabled": false},
            })),
            _ if !access => Err(AgentError::new(ErrorCode::AgentAccessOff, "Agent access is off in Keymotion.")
                .with_hint("The user can turn it on in Keymotion › Tools › AI agents.")),
            Command::Status(_) => Ok(json!({
                "app": {"running": true, "version": env!("CARGO_PKG_VERSION"), "channel": "dev", "protocol": call.peer.protocol},
                "agents": {"enabled": access, "screen": false, "focus": false, "profiles": false, "agents_may_edit": true, "hide_in_game": true},
                "keyboards": [{"model": "ajazz-ak980-pro", "name": "AJAZZ AK980 PRO", "connection": "usb", "battery": null, "lights": true, "screen": true}],
                "lights": "shown", "quiet": "off", "focus": null, "signals": [],
                "screen_budget": null, "flash_write": null, "conflict": null,
            })),
            Command::Keys(_) => Ok(json!({
                "model": "ajazz-ak980-pro", "name": "AJAZZ AK980 PRO",
                "keys": [{"id": "esc", "label": "Esc", "x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0, "groups": []},
                         {"id": "f1", "label": "F1", "x": 1.5, "y": 0.0, "w": 1.0, "h": 1.0, "groups": ["f-row"]}],
                "groups": [{"name": "all", "keys": []}, {"name": "f-row", "keys": ["f1"]}],
            })),
            Command::Log(a) => Ok(json!({"entries": [{"seq": 1, "at_ms": 0.0, "source": "cli", "command": "signal", "result": "ok", "limit": a.validate()?}]})),
            Command::SettingsGet(a) => {
                a.validate()?;
                Ok(json!({"settings": {"signals.done.color": "#00ff00"}, "agents_may_edit": true, "user_only": ["enabled"]}))
            }
            Command::Focus(a) if a.action == "status" => {
                a.validate()?;
                Ok(json!({"focus": null}))
            }
            Command::Profile(a) if a.action == "list" => {
                a.validate()?;
                Ok(json!({"profiles": [{"id": "default", "name": "Default", "built_in": true, "parts": ["lighting"], "lighting": "effect", "fits": true, "lighting_on_keyboard": true}], "model": "ajazz-ak980-pro"}))
            }
            Command::Remind(a) => Ok(match a.validate()? {
                Remind::Add { title, .. } => {
                    json!({"id": "a19f0", "title": title, "at": "2027-01-02T15:42+01:00", "in_ms": 1_200_000, "agent": "cli"})
                }
                Remind::List => json!({"reminders": [], "most": 5, "on": true}),
                Remind::Cancel { id } => json!({"id": id, "cancelled": true}),
            }),
            Command::Keymap(a) => Ok(match a.validate()? {
                KeymapAsk::List => json!({"model": "ajazz-ak980-pro", "keys": []}),
                KeymapAsk::Propose(changes) => json!({
                    "request": "k1", "state": "waiting_for_user", "model": "ajazz-ak980-pro", "changes": changes.len(),
                    "unchanged": [], "needs_cable": false, "expires_in_ms": 3_600_000,
                }),
                KeymapAsk::Request { id } | KeymapAsk::Withdraw { id } => json!({"request": id, "state": "declined"}),
            }),
            Command::Calendar(_) => Ok(json!({
                "now": "2027-01-02T14:05+01:00", "until": "2027-01-03T14:05+01:00",
                "meetings": [{"start": "2027-01-02T15:00+01:00", "end": "2027-01-02T15:30+01:00", "now": false}],
                "incomplete": true, "calendars": 2, "not_read": 1, "read_at": "2027-01-02T14:00+01:00",
            })),
            Command::Focus(a) => {
                let f = a.validate()?;
                Ok(json!({
                    "action": f.action.as_str(), "already_running": false, "resumed": false, "minutes": f.minutes,
                    "focus": {"phase": "focus", "status": "running", "remaining_s": 3000, "once": f.minutes},
                }))
            }
            Command::Profile(a) => {
                let p = a.validate()?;
                if p.action == kb_agent::protocol::ProfileAction::Apply {
                    if !p.write_flash {
                        return Err(AgentError::new(ErrorCode::WriteFlashFlagMissing, "This command writes the keyboard's memory."));
                    }
                    return Ok(json!({"id": "profile:p1", "profile": "Night Owl", "changed": true, "writes_in_24h": 1, "agent_writes_in_24h": 1, "writes_per_24h": 10}));
                }
                let mut v = lit(format!("{source}:profile"), 60_000);
                v["profile"] = json!("Night Owl");
                Ok(v)
            }
            Command::Card(a) => {
                let c = a.validate()?;
                if !c.write_flash {
                    return Err(AgentError::new(ErrorCode::WriteFlashFlagMissing, "This card writes the keyboard's memory."));
                }
                let state = if c.wait.is_some() { "shown" } else { "drawing" };
                Ok(json!({
                    "id": "card-1", "state": state, "shown": state == "shown", "queued": state != "shown",
                    "sent_this_hour": 4, "per_hour": 4, "screen_budget": {"live": true, "left": 0, "next_in_s": 900},
                }))
            }
            Command::Scene(a) => {
                let s = a.validate()?;
                let mut v = json!({});
                if s.play {
                    let id = s.id.as_ref().map_or_else(|| format!("{source}:scene"), |i| i.as_str().to_string());
                    v = lit(id, s.duration.as_millis() as u64);
                    v["length_ms"] = json!(s.length_ms);
                    v["repeat"] = json!(s.repeat);
                }
                if let Some(name) = s.save {
                    v["saved"] = json!(name);
                    v["replaced_pattern"] = json!(false);
                }
                Ok(v)
            }
            Command::Pattern(a) => {
                let p = a.validate()?;
                let name = p.name.clone().unwrap_or_default();
                match p.action {
                    kb_agent::protocol::PatternAction::List => Ok(json!({
                        "agent": "cli", "max": 32,
                        "patterns": [{"name": "deploy", "steps": 2, "length_ms": 500, "repeat": 1}],
                    })),
                    kb_agent::protocol::PatternAction::Play => {
                        let mut v = lit(format!("{source}:pattern-{name}"), 1_000);
                        v["pattern"] = json!(name);
                        v["length_ms"] = json!(500);
                        v["repeat"] = json!(p.repeat.unwrap_or(1));
                        Ok(v)
                    }
                    kb_agent::protocol::PatternAction::Delete => Ok(json!({"deleted": true, "pattern": name})),
                }
            }
            Command::Spell(a) => {
                let s = a.validate()?;
                let written: String = s.text.chars().filter(char::is_ascii).collect();
                let skipped: Vec<String> = s.text.chars().filter(|c| !c.is_ascii()).map(String::from).collect();
                let mut v = lit(format!("{source}:spell"), 1_500);
                v["plain"] = json!([]);
                v["length_ms"] = json!(1_500);
                v["repeat"] = json!(s.times);
                v["written"] = json!(written);
                v["skipped"] = json!(skipped);
                Ok(v)
            }
            Command::Signal(a) => {
                let s = a.validate()?;
                Ok(lit(a.id.clone().unwrap_or_else(|| format!("{source}:{}", s.name.as_str())), 120_000))
            }
            Command::Light(a) => {
                a.validate()?;
                Ok(lit(a.id.clone().unwrap_or_else(|| format!("{source}:light")), 60_000))
            }
            Command::Progress(a) => {
                let p = a.validate()?;
                let mut v = lit(a.id.clone().unwrap_or_else(|| format!("{source}:progress")), 600_000);
                v["percent"] = json!(p.percent);
                Ok(v)
            }
            Command::Clear(a) => {
                a.validate()?;
                Ok(json!({"cleared": 1}))
            }
            Command::SettingsSet(a) => {
                let pairs = a.validate()?;
                let (key, value) = pairs[0].clone();
                if key == "enabled" {
                    return Err(AgentError::new(ErrorCode::PermissionOff, "Only the user can change 'enabled', in Keymotion."));
                }
                Ok(json!({"changed": [{"key": key, "before": "#00ff00", "after": value}], "log_entry": 7}))
            }
            Command::Hook(a) => {
                a.validate()?;
                Ok(json!({"lit": true, "cleared": 0}))
            }
            Command::Hello(_) => Err(AgentError::new(ErrorCode::Internal, "hello reached the handler")),
        }
    })
    .expect("the fake app serves its pipe");
    (server, fake)
}

/// A small real PNG (16x16 header, as the screen card checks it).
fn png_file(name: &str, extra: usize) -> std::path::PathBuf {
    let mut png: Vec<u8> = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
        0x00, 0x10, 0x00, 0x00, 0x00, 0x10, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x91, 0x68, 0x36, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x44, 0x41, 0x54, 0xAE, 0x42, 0x60, 0x82,
    ];
    png.resize(png.len() + extra, 0);
    let path = std::env::temp_dir().join(format!("km-cli-{name}-{}.png", std::process::id()));
    std::fs::write(&path, png).unwrap();
    path
}

#[test]
fn focus_profiles_and_cards_reach_the_app() {
    let pipe = unique_pipe();
    let (_server, fake) = fake_app(&pipe);
    // Reading needs access too: a profile's name is the user's own word.
    assert_eq!(run(&pipe, &["focus", "status", "--json"]).code, 77);
    assert_eq!(run(&pipe, &["profile", "list", "--json"]).code, 77);
    fake.access.store(true, Ordering::SeqCst);
    assert_eq!(run(&pipe, &["focus", "status", "--json"]).code, 0);
    let r = run(&pipe, &["profile", "list", "--json"]);
    assert_eq!((r.code, r.json()["data"]["profiles"][0]["name"].clone()), (0, json!("Default")), "{r:?}");
    assert!(run(&pipe, &["profile", "list"]).stdout.contains("lighting: effect"));

    let r = run(&pipe, &["focus", "start", "--for", "50m", "--json"]);
    assert_eq!((r.code, r.json()["data"]["minutes"].clone()), (0, json!(50)), "{r:?}");
    assert_eq!(fake.last().2, json!({"action": "start", "for_ms": 3_000_000}));
    assert!(run(&pipe, &["focus", "start", "--for", "50m"]).stdout.contains("one block of 50m"));
    let r = run(&pipe, &["focus", "start", "--for", "90s", "--json"]);
    assert_eq!((r.code, r.json()["error"]["code"].clone()), (65, json!("bad_duration")), "whole minutes");
    assert_eq!(run(&pipe, &["focus", "pause", "--for", "5m"]).code, 64, "only start takes a duration");

    let r = run(&pipe, &["profile", "show", "Night Owl", "--for", "30s", "--json"]);
    assert_eq!((r.code, r.json()["data"]["profile"].clone()), (0, json!("Night Owl")));
    assert_eq!(fake.last().2, json!({"action": "show", "name": "Night Owl", "for_ms": 30_000}));
    let r = run(&pipe, &["profile", "apply", "Night Owl", "--json"]);
    assert_eq!((r.code, r.json()["error"]["code"].clone()), (77, json!("write_flash_flag_missing")));
    let r = run(&pipe, &["profile", "apply", "Night Owl", "--write-flash"]);
    assert_eq!(
        (r.code, r.stdout.trim()),
        (0, "Wrote the lighting of Night Owl to the keyboard (1 of 10 agent writes in 24 hours).")
    );

    // A card: its text (with \n for the second line), a picture as base64.
    let picture = png_file("ok", 0);
    let r =
        run(&pipe, &["card", "Build passed\\n4 min", "--image", picture.to_str().unwrap(), "--write-flash", "--json"]);
    assert_eq!((r.code, r.json()["data"]["state"].clone()), (0, json!("drawing")), "{r:?}");
    let sent = fake.last().2;
    assert_eq!(sent["text"], json!("Build passed\n4 min"));
    assert_eq!(sent["write_flash"], json!(true));
    assert!(sent["image"].as_str().is_some_and(|b| b.starts_with("iVBORw0KGgo")), "{sent}");
    let warned = r.json()["warnings"].clone();
    assert!(warned.to_string().contains("last of 4 cards"), "{warned}");
    // --wait: the answer waits; the default timeout grows with it.
    let r = run(&pipe, &["card", "Deployed", "--wait", "20s", "--write-flash", "--json"]);
    assert_eq!((r.code, r.json()["data"]["shown"].clone()), (0, json!(true)));
    assert_eq!(fake.last().2["wait_ms"], json!(20_000));
    // Pictures that are not fit never leave keymotion-cli.
    let before = fake.seen.lock().unwrap().len();
    let big = png_file("big", 41 * 1024);
    let r = run(&pipe, &["card", "--image", big.to_str().unwrap(), "--write-flash", "--json"]);
    assert_eq!((r.code, r.json()["error"]["code"].clone()), (65, json!("too_large")));
    let r = run(&pipe, &["card", "--image", r"C:\no\such\picture.png", "--write-flash", "--json"]);
    assert_eq!(r.code, 65, "{r:?}");
    let not_png = std::env::temp_dir().join(format!("km-cli-text-{}.png", std::process::id()));
    std::fs::write(&not_png, "just text").unwrap();
    assert_eq!(run(&pipe, &["card", "--image", not_png.to_str().unwrap(), "--write-flash"]).code, 65);
    assert_eq!(run(&pipe, &["card", "--write-flash"]).code, 64, "nothing to show");
    assert_eq!(fake.seen.lock().unwrap().len(), before);
    let r = run(&pipe, &["card", "Hi", "--json"]);
    assert_eq!((r.code, r.json()["error"]["code"].clone()), (77, json!("write_flash_flag_missing")));
    for f in [picture, big, not_png] {
        let _ = std::fs::remove_file(f);
    }
}

#[test]
fn reminders_and_meetings_reach_the_app() {
    let pipe = unique_pipe();
    let (_server, fake) = fake_app(&pipe);
    fake.access.store(true, Ordering::SeqCst);
    let r = run(&pipe, &["--source", "codex", "remind", "add", "Dağıtıma bak", "--in", "20m", "--json"]);
    assert_eq!((r.code, r.json()["data"]["title"].clone()), (0, json!("Dağıtıma bak")), "{r:?}");
    assert_eq!(
        fake.last(),
        ("codex".into(), "remind".into(), json!({"action": "add", "title": "Dağıtıma bak", "in_ms": 1_200_000}))
    );
    let r = run(&pipe, &["remind", "add", "Deploy", "--at", "2027-01-31 15:30"]);
    assert_eq!((r.code, r.stdout.as_str()), (0, "Reminder a19f0 set: \"Deploy\", 2027-01-02 15:42 (in 20m).\n"));
    assert_eq!(fake.last().2, json!({"action": "add", "title": "Deploy", "at": "2027-01-31 15:30"}));
    assert_eq!(run(&pipe, &["remind", "list"]).stdout, "No reminder set by an agent is waiting.\n");
    assert_eq!(run(&pipe, &["remind", "cancel", "a19f0"]).stdout, "Reminder a19f0 is gone.\n");
    let r = run(&pipe, &["calendar"]);
    assert_eq!(r.stdout, "Meetings known in the next 24 hours:\n  2027-01-02 15:00 - 15:30\n", "{r:?}");
    assert!(r.stderr.contains("1 of 2 calendars could not be read"), "{r:?}");
    let before = fake.seen.lock().unwrap().len();
    for (args, code) in [
        (&["remind", "add", "x"][..], 64),
        (&["remind", "add", "x", "--in", "1m", "--at", "15:30"], 64),
        (&["remind", "add"], 64),
        (&["remind"], 64),
        (&["remind", "add", "x", "--in", "10s"], 65),
        (&["remind", "add", "x", "--at", "3pm"], 65),
        (&["remind", "add", "a\u{202e}b", "--in", "1m"], 65),
        (&["remind", "cancel", "../x"], 65),
    ] {
        assert_eq!(run(&pipe, args).code, code, "{args:?}");
    }
    assert_eq!(fake.seen.lock().unwrap().len(), before, "refused before anything is sent");
}

#[test]
fn a_proposal_reaches_the_app_from_the_line_and_from_a_file() {
    let pipe = unique_pipe();
    let (_server, fake) = fake_app(&pipe);
    fake.access.store(true, Ordering::SeqCst);
    let r = run(&pipe, &["--source", "codex", "keymap", "propose", "--key", "kp-plus", "--does", "mute"]);
    assert_eq!(r.code, 0, "{r:?}");
    assert!(r.stdout.starts_with("Proposal k1: 1 key for the user to look at and save"), "{r:?}");
    assert_eq!(
        fake.last(),
        (
            "codex".into(),
            "keymap".into(),
            json!({"action": "propose", "changes": [{"key": "kp-plus", "does": "mute"}]})
        )
    );
    assert_eq!(run(&pipe, &["keymap", "request", "k1"]).stdout, "Proposal k1: declined.\n");
    assert_eq!(run(&pipe, &["keymap", "list"]).stdout, "Every key does what is printed on it.\n");
    let file = std::env::temp_dir().join(format!("km-cli-keys-{}.json", std::process::id()));
    let json = r#"{"changes": [{"key": "f9", "layer": "fn", "macro": "ctrl+k, ctrl+c", "name": "Açıklama 注释"}]}"#;
    let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain(json.encode_utf16().flat_map(u16::to_le_bytes)).collect();
    for bytes in [json.as_bytes().to_vec(), wide] {
        std::fs::write(&file, bytes).unwrap();
        let r = run(&pipe, &["keymap", "propose", file.to_str().unwrap(), "--json"]);
        assert_eq!(r.code, 0, "{r:?}");
        assert_eq!(fake.last().2["changes"][0]["name"], json!("Açıklama 注释"));
    }
    let before = fake.seen.lock().unwrap().len();
    for (bytes, says) in [
        // "ışık" in Windows' Turkish code page.
        (&b"[{\"key\":\"f9\",\"does\":\"\xFD\xFE\xFDk\"}]"[..], "Set-Content -Encoding utf8"),
        (b"[{\"key\":\"f9\",\"do\":\"mute\"}]", "unknown field"),
        (b"f9 = mute", "not JSON"),
    ] {
        std::fs::write(&file, bytes).unwrap();
        let r = run(&pipe, &["keymap", "propose", file.to_str().unwrap()]);
        assert!(r.code == 65 && r.stderr.contains(says), "{says}: {r:?}");
    }
    let _ = std::fs::remove_file(&file);
    for (args, code) in [
        (&["keymap"][..], 64),
        (&["keymap", "propose"], 64),
        (&["keymap", "propose", "x.json", "--key", "f9"], 64),
        (&["keymap", "propose", "--does", "mute"], 64),
        (&["keymap", "propose", "--key", "f9", "--does", "mute", "--name", "x"], 64),
        (&["keymap", "propose", "--key", "f9"], 65),
        (&["keymap", "request", "../x"], 65),
    ] {
        assert_eq!(run(&pipe, args).code, code, "{args:?}");
    }
    assert_eq!(fake.seen.lock().unwrap().len(), before, "refused before anything is sent");
}

/// What Windows PowerShell writes with `>` and `Out-File`, as Codex would.
#[test]
fn a_file_windows_powershell_wrote_is_read() {
    let pipe = unique_pipe();
    let (_server, fake) = fake_app(&pipe);
    fake.access.store(true, Ordering::SeqCst);
    let file = std::env::temp_dir().join(format!("km-cli-ps-{}.json", std::process::id()));
    for write in ["> '{f}'", "| Out-File '{f}'", "| Set-Content -Encoding utf8 '{f}'"] {
        let json = r#"'[{"key":"f9","macro":"ctrl+k, ctrl+c","name":"Dağıtım 部署"}]'"#;
        let line = format!("{json} {}", write.replace("{f}", file.to_str().unwrap()));
        let Ok(out) = Process::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &line]).output()
        else {
            return;
        };
        assert!(out.status.success(), "{line}: {}", String::from_utf8_lossy(&out.stderr));
        let r = run(&pipe, &["keymap", "propose", file.to_str().unwrap()]);
        assert_eq!(r.code, 0, "{line}: {r:?}");
        assert_eq!(fake.last().2["changes"][0]["name"], json!("Dağıtım 部署"), "{line}");
    }
    let _ = std::fs::remove_file(&file);
}

/// Codex runs commands through PowerShell, Claude Code through Git Bash: a
/// title comes out of each as the guide says it is written there.
#[test]
fn a_title_comes_through_the_shells_agents_use() {
    let pipe = unique_pipe();
    let (_server, fake) = fake_app(&pipe);
    fake.access.store(true, Ordering::SeqCst);
    let through = |shell: &str, flags: &[&str], line: &str| {
        let mut cmd = Process::new(shell);
        cmd.args(flags).arg(line).env("KEYMOTION_CLI_TEST_PIPE", &pipe).stdin(Stdio::null());
        // Not on this computer: nothing to try.
        let out = cmd.output().ok()?;
        assert!(out.status.success(), "{shell}: {line}: {}", String::from_utf8_lossy(&out.stderr));
        Some(fake.last().2["title"].as_str().unwrap().to_string())
    };
    let titles =
        ["Dağıtıma bak", "Saban'ın işi", "Проверить сборку", "检查部署", "Tests & build; 50% (x)", "$5 at `3`"];
    let mut tried = 0;
    for shell in ["powershell", "pwsh"] {
        for title in titles {
            let line = format!("& '{EXE}' remind add '{}' --in 20m", title.replace('\'', "''"));
            let Some(got) = through(shell, &["-NoProfile", "-Command"], &line) else { continue };
            assert_eq!(got, title, "{shell}");
            tried += 1;
        }
        // Double quotes as the examples of the guide have them.
        let line = format!("& '{EXE}' remind add \"Dağıtıma bak\" --in 20m");
        if let Some(got) = through(shell, &["-NoProfile", "-Command"], &line) {
            assert_eq!(got, "Dağıtıma bak", "{shell}");
        }
    }
    assert!(tried >= titles.len(), "Windows has PowerShell");
    let bash = r"C:\Program Files\Git\bin\bash.exe";
    for title in titles {
        let plain = title.replace('$', r"\$").replace('`', r"\`");
        let line = format!("'{EXE}' remind add \"{plain}\" --in 20m");
        if let Some(got) = through(bash, &["-c"], &line) {
            assert_eq!(got, title, "Git Bash");
        }
    }
}

#[test]
fn scenes_patterns_and_spelling_reach_the_app() {
    let pipe = unique_pipe();
    let (_server, fake) = fake_app(&pipe);
    fake.access.store(true, Ordering::SeqCst);
    let file = |name: &str, text: &str| {
        let path = std::env::temp_dir().join(format!("km-cli-scene-{name}-{}.json", std::process::id()));
        std::fs::write(&path, text).unwrap();
        path
    };

    // A list of steps; durations as text or milliseconds; kept as a pattern.
    let steps =
        file("steps", r#"[{"keys":"f1","color":"red","for":"300ms"},{"keys":"f2","color":"off","at":300,"for":200}]"#);
    let r = run(&pipe, &["scene", steps.to_str().unwrap(), "--repeat", "2", "--save", "Deploy", "--json"]);
    assert_eq!((r.code, r.json()["data"]["saved"].clone()), (0, json!("deploy")), "{r:?}");
    let sent = fake.last().2;
    assert_eq!(sent["steps"][0], json!({"keys": "f1", "color": "red", "for_ms": 300}));
    assert_eq!(sent["steps"][1], json!({"keys": "f2", "color": "off", "at_ms": 300, "for_ms": 200}));
    assert_eq!((sent["repeat"].clone(), sent["save"].clone()), (json!(2), json!("Deploy")));
    let r = run(&pipe, &["scene", steps.to_str().unwrap()]);
    assert!(r.stdout.starts_with("Scene cli:scene: 500ms."), "{r:?}");
    // An object with its own repeat and length; --for wins.
    let looped = file("looped", r#"{"steps":[{"color":"blue","effect":"pulse"}],"repeat":0,"for":"1m"}"#);
    let r = run(&pipe, &["scene", looped.to_str().unwrap(), "--for", "30s", "--id", "glow", "--json"]);
    assert_eq!(r.code, 0, "{r:?}");
    assert_eq!(
        fake.last().2,
        json!({"steps": [{"color": "blue", "effect": "pulse"}], "repeat": 0, "for_ms": 30_000, "id": "glow"})
    );
    // A step may start at 0, as the help's example does.
    let at_zero = file("zero", r#"[{"keys":"f1-f4","color":"red","effect":"pulse","at":"0ms","for":"500ms"}]"#);
    let r = run(&pipe, &["scene", at_zero.to_str().unwrap(), "--json"]);
    assert_eq!(r.code, 0, "{r:?}");
    assert_eq!(fake.last().2["steps"][0]["at_ms"], json!(0));
    // Only kept.
    let r = run(&pipe, &["scene", steps.to_str().unwrap(), "--save", "quiet", "--no-play"]);
    assert_eq!((r.code, r.stdout.trim()), (0, "Pattern quiet kept: pattern play quiet plays it."), "{r:?}");
    // What is not a scene never reaches the app.
    let before = fake.seen.lock().unwrap().len();
    let not_json = file("text", "f1 red");
    let unknown = file("unknown", r#"[{"keys":"f1","color":"red","colour":"red"}]"#);
    let not_step = file("number", "[1]");
    let no_steps = file("nosteps", r#"{"repeat":2}"#);
    let bad_key = file("badkey", r#"[{"keys":"f1,!","color":"red"}]"#);
    let large = file("large", &format!("[{}]", " ".repeat(33 * 1024)));
    for (f, code) in [(&not_json, 65), (&unknown, 65), (&not_step, 65), (&no_steps, 65), (&bad_key, 65), (&large, 65)] {
        let r = run(&pipe, &["scene", f.to_str().unwrap(), "--json"]);
        assert_eq!(r.code, code, "{f:?}: {r:?}");
    }
    let r = run(&pipe, &["scene", unknown.to_str().unwrap(), "--json"]);
    assert!(r.json()["error"]["message"].as_str().unwrap().contains("Step 1: a step has no \"colour\""), "{r:?}");
    assert_eq!(run(&pipe, &["scene", r"C:\no\such\scene.json"]).code, 65);
    // Files on this computer only: no network path (no connection is made),
    // no device that would hang the read.
    for path in [
        r"\\example.invalid\share\scene.json",
        "//example.invalid/share/scene.json",
        r"\\?\C:\x.json",
        r"\\.\pipe\x",
        r"\??\UNC\example.invalid\s\x.json",
        r"\??\C:\x.json",
        "/??/UNC/example.invalid/s/x.json",
        "CON",
        "CON:",
        "nul.json",
        "COM1",
        r"C:\x\LPT2.txt",
    ] {
        let started = std::time::Instant::now();
        let r = run(&pipe, &["scene", path, "--json"]);
        assert_eq!(r.code, 65, "{path}: {r:?}");
        assert!(r.json()["error"]["message"].as_str().unwrap().contains("this computer"), "{path}: {r:?}");
        assert!(started.elapsed() < Duration::from_secs(5), "{path}: answered at once");
    }
    for image in [r"\\example.invalid\share\x.png", r"\??\UNC\example.invalid\share\x.png"] {
        let r = run(&pipe, &["card", "--image", image, "--write-flash", "--json"]);
        assert_eq!(r.code, 65, "{image}: {r:?}");
    }
    assert_eq!(run(&pipe, &["scene", "-"]).code, 65, "nothing on standard input");
    assert_eq!(run(&pipe, &["scene", steps.to_str().unwrap(), "--no-play"]).code, 64, "--no-play needs --save");
    assert_eq!(fake.seen.lock().unwrap().len(), before);

    // Patterns.
    let r = run(&pipe, &["pattern", "list"]);
    assert_eq!((r.code, r.stdout.trim()), (0, "deploy  2 steps, 500ms"));
    let r = run(&pipe, &["pattern", "play", "Deploy", "--repeat", "3", "--json"]);
    assert_eq!((r.code, r.json()["data"]["pattern"].clone()), (0, json!("deploy")), "{r:?}");
    assert_eq!(fake.last().2, json!({"action": "play", "name": "Deploy", "repeat": 3}));
    assert_eq!(run(&pipe, &["pattern", "delete", "deploy"]).stdout.trim(), "Pattern deploy deleted.");
    assert_eq!(run(&pipe, &["pattern", "play"]).code, 64);
    assert_eq!(run(&pipe, &["pattern", "play", "no spaces"]).code, 65);

    // Spelling.
    let r = run(&pipe, &["spell", "Gül", "--color", "green", "--speed", "4", "--times", "2", "--json"]);
    assert_eq!(r.code, 0, "{r:?}");
    assert_eq!(fake.last().2, json!({"text": "Gül", "color": "green", "speed": 4, "times": 2}));
    assert!(r.json()["warnings"].to_string().contains("Skipped (no key for them on this keyboard): ü"), "{r:?}");
    let r = run(&pipe, &["spell", "DONE"]);
    assert_eq!(r.stdout.trim(), "Spelling \"DONE\" (cli:spell): 1.5s.", "{r:?}");
    assert_eq!(run(&pipe, &["spell", "OK", "--speed", "9"]).code, 65);
    assert_eq!(run(&pipe, &["spell", ""]).code, 64);

    for f in [steps, looped, at_zero, not_json, unknown, not_step, no_steps, bad_key, large] {
        let _ = std::fs::remove_file(f);
    }
}

#[test]
fn every_command_reaches_the_app_and_prints_one_json_object() {
    let pipe = unique_pipe();
    let (_server, fake) = fake_app(&pipe);
    fake.access.store(true, Ordering::SeqCst);

    let r = run(&pipe, &["status", "--json"]);
    assert_eq!(r.code, 0, "{r:?}");
    let v = r.json();
    assert_eq!((v["ok"].clone(), v["schema"].clone(), v["command"].clone()), (json!(true), json!(1), json!("status")));
    assert_eq!(v["data"]["app"]["running"], json!(true));
    assert_eq!(v["warnings"], json!([]));
    assert!(r.stdout.starts_with(r#"{"ok":true,"schema":1,"command":"status","data":"#), "{}", r.stdout);

    let r = run(&pipe, &["keys", "--json"]);
    assert_eq!((r.code, r.json()["data"]["model"].clone()), (0, json!("ajazz-ak980-pro")));

    let r =
        run(&pipe, &["--source", "claude-code:3f9a", "signal", "done", "--color", "amber", "--for", "5m", "--json"]);
    assert_eq!(r.code, 0, "{r:?}");
    assert_eq!(r.json()["data"]["id"], json!("claude-code:3f9a:done"));
    assert_eq!(
        fake.last(),
        ("claude-code:3f9a".into(), "signal".into(), json!({"name": "done", "color": "amber", "for_ms": 300_000}))
    );

    let r = run_with(
        &pipe,
        &["light", "--keys", "f1-f12", "--color", "green", "--effect", "wave", "--times", "1"],
        &[("KEYMOTION_SOURCE", "codex"), ("KEYMOTION_OUTPUT", "json")],
    );
    assert_eq!((r.code, r.json()["data"]["id"].clone()), (0, json!("codex:light")), "{r:?}");
    assert_eq!(fake.last().2, json!({"keys": "f1-f12", "color": "green", "effect": "wave", "times": 1}));

    let r = run(&pipe, &["progress", "40%", "--label", "build", "--json"]);
    assert_eq!((r.code, r.json()["data"]["percent"].clone()), (0, json!(40.0)), "{r:?}");
    assert_eq!(fake.last().2, json!({"percent": 40.0, "label": "build"}));

    let r = run(&pipe, &["clear", "--id", "wait", "--json"]);
    assert_eq!((r.code, r.json()["data"]["cleared"].clone()), (0, json!(1)));
    assert_eq!(fake.last().2, json!({"id": "wait"}));
    let r = run(&pipe, &["clear", "--json"]);
    assert_eq!((r.code, fake.last().2), (0, json!({})));

    let r = run(&pipe, &["log", "--limit", "5", "--json"]);
    assert_eq!((r.code, r.json()["data"]["entries"][0]["limit"].clone()), (0, json!(5)));

    let r = run(&pipe, &["settings", "get", "signals.done", "--json"]);
    assert_eq!((r.code, r.json()["command"].clone()), (0, json!("settings get")));
    assert_eq!(fake.last(), ("cli".into(), "settings_get".into(), json!({"key": "signals.done"})));

    let r = run(&pipe, &["settings", "set", "signals.done.color", "blue", "--json"]);
    assert_eq!((r.code, r.json()["data"]["changed"][0]["after"].clone()), (0, json!("blue")), "{r:?}");
    assert_eq!(fake.last().2, json!({"values": {"signals.done.color": "blue"}}));

    // The protected keys are the app's to refuse: 77.
    let r = run(&pipe, &["settings", "set", "enabled", "true", "--json"]);
    assert_eq!((r.code, r.json()["error"]["code"].clone()), (77, json!("permission_off")), "{r:?}");
    assert_eq!(fake.last().2, json!({"values": {"enabled": true}}));

    let r = run(&pipe, &["version", "--json"]);
    let v = r.json();
    assert_eq!(r.code, 0);
    assert_eq!(v["data"]["cli"]["version"], json!(env!("CARGO_PKG_VERSION")));
    assert_eq!(
        (v["data"]["app"]["running"].clone(), v["data"]["app"]["compatible"].clone()),
        (json!(true), json!(true))
    );

    let r = run(&pipe, &["start", "--json"]);
    assert_eq!((r.code, r.json()["data"]["already_running"].clone()), (0, json!(true)), "{r:?}");
}

#[test]
fn human_output_is_short_and_errors_go_to_stderr() {
    let pipe = unique_pipe();
    let (_server, fake) = fake_app(&pipe);
    fake.access.store(true, Ordering::SeqCst);
    let r = run(&pipe, &["signal", "done"]);
    assert_eq!((r.code, r.stdout.as_str(), r.stderr.as_str()), (0, "Signal cli:done on for 2m.\n", ""));
    let r = run(&pipe, &["signal", "done", "-q"]);
    assert_eq!((r.code, r.stdout.as_str(), r.stderr.as_str()), (0, "", ""));
    let r = run(&pipe, &["status"]);
    assert!(r.stdout.contains("Agent access: on") && r.stdout.contains("AJAZZ AK980 PRO"), "{r:?}");
    fake.access.store(false, Ordering::SeqCst);
    let r = run(&pipe, &["light", "--color", "red"]);
    assert_eq!(r.code, 77);
    assert_eq!(r.stdout, "");
    assert!(r.stderr.starts_with("error: Agent access is off in Keymotion.\nhint: "), "{r:?}");
}

#[test]
fn access_off_answers_77_to_all_but_status() {
    let pipe = unique_pipe();
    let (_server, _fake) = fake_app(&pipe);
    for args in [
        &["signal", "attention", "--json"][..],
        &["light", "--color", "red", "--json"],
        &["progress", "10", "--json"],
        &["clear", "--json"],
        &["remind", "list", "--json"],
        &["calendar", "--json"],
        &["keymap", "list", "--json"],
        &["keys", "--json"],
        &["log", "--json"],
        &["settings", "get", "--json"],
    ] {
        let r = run(&pipe, args);
        assert_eq!(r.code, 77, "{args:?}: {r:?}");
        let v = r.json();
        assert_eq!((v["ok"].clone(), v["error"]["code"].clone()), (json!(false), json!("agent_access_off")));
        assert!(v["error"]["hint"].as_str().is_some_and(|h| h.contains("AI agents")), "{v}");
        assert_eq!(v["error"]["retry_after_ms"], Value::Null);
    }
    let r = run(&pipe, &["status", "--json"]);
    assert_eq!(r.code, 0);
    let v = r.json();
    assert_eq!(v["data"]["agents"]["enabled"], json!(false));
    assert!(v["warnings"][0].as_str().is_some_and(|w| w.contains("Agent access is off")), "{v}");
    let r = run(&pipe, &["status"]);
    assert!(r.stdout.ends_with("Agent access: off\n") && !r.stdout.contains("Keyboard"), "{r:?}");
}

#[test]
fn without_the_app_status_says_so_and_no_start_gives_69_at_once() {
    let pipe = unique_pipe();
    let r = run(&pipe, &["status", "--json"]);
    assert_eq!((r.code, r.json()["data"].clone()), (0, json!({"app": {"running": false}})), "{r:?}");
    let r = run(&pipe, &["status"]);
    assert_eq!((r.code, r.stdout.as_str()), (0, "Keymotion is not running.\n"));
    let r = run(&pipe, &["version", "--json"]);
    assert_eq!((r.code, r.json()["data"]["app"].clone()), (0, json!({"running": false})));
    for args in [
        &["signal", "done", "--no-start", "--json"][..],
        &["--no-start", "light", "--color", "red", "--json"],
        &["keys", "--no-start", "--json"],
        &["settings", "get", "--no-start", "--json"],
    ] {
        let r = run(&pipe, args);
        assert_eq!(r.code, 69, "{args:?}: {r:?}");
        assert_eq!(r.json()["error"]["code"], json!("app_not_running"));
        assert!(r.took < Duration::from_secs(3), "{args:?} took {:?}", r.took);
    }
    // A value is checked before anything is sent: 65 with or without the app.
    let r = run(&pipe, &["light", "--color", "teal", "--json"]);
    assert_eq!((r.code, r.json()["error"]["code"].clone()), (65, json!("bad_color")));
    let r = run(&pipe, &["status", "--source", "Not Valid!", "--json"]);
    assert_eq!((r.code, r.json()["error"]["code"].clone()), (65, json!("bad_source")));
    let r = run(&pipe, &["status", "--timeout", "soon", "--json"]);
    assert_eq!((r.code, r.json()["error"]["code"].clone()), (65, json!("bad_duration")));
}

#[test]
fn a_command_waits_for_an_app_that_is_starting() {
    // The test pipe starts nothing; the fake app comes up a moment later,
    // as a real one would after the start.
    let pipe = unique_pipe();
    let later = pipe.clone();
    let server = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(800));
        let (server, fake) = fake_app(&later);
        fake.access.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_secs(6));
        drop(server);
    });
    let r = run(&pipe, &["signal", "done", "--json", "--log", "info"]);
    assert_eq!(r.code, 0, "{r:?}");
    let v = r.json();
    assert!(v["warnings"][0].as_str().is_some_and(|w| w.contains("started it in the background")), "{v}");
    assert!(r.stderr.contains("starting Keymotion: nothing (a test)"), "{r:?}");
    assert!(r.took >= Duration::from_millis(700) && r.took < Duration::from_secs(6), "{:?}", r.took);
    server.join().unwrap();
}

#[test]
fn start_starts_and_reports_how() {
    let pipe = unique_pipe();
    let later = pipe.clone();
    let server = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        let (server, _) = fake_app(&later);
        std::thread::sleep(Duration::from_secs(5));
        drop(server);
    });
    let r = run(&pipe, &["start", "--json"]);
    assert_eq!(r.code, 0, "{r:?}");
    let data = r.json()["data"].clone();
    assert_eq!((data["already_running"].clone(), data["method"].clone()), (json!(false), json!("test")));
    assert!(data["waited_ms"].as_u64().is_some_and(|ms| ms >= 400), "{data}");
    let r = run(&pipe, &["start", "--no-start", "--json"]);
    assert_eq!(r.code, 64, "{r:?}");
    server.join().unwrap();
}

#[test]
fn a_hung_app_times_out_with_75_within_the_timeout() {
    let pipe = unique_pipe();
    let _server = serve(&pipe, info(), |_, _| {
        std::thread::sleep(Duration::from_secs(4));
        Ok(json!({}))
    })
    .unwrap();
    let r = run(&pipe, &["status", "--timeout", "600ms", "--json"]);
    assert_eq!((r.code, r.json()["error"]["code"].clone()), (75, json!("timeout")), "{r:?}");
    assert!(r.took < Duration::from_millis(2500), "{:?}", r.took);

    // One deadline for connecting and the call: an app that never answers
    // hello is a timeout too, within the same time.
    let pipe = unique_pipe();
    let _silent = kb_winsys::pipe::serve(&pipe, || {
        |_: Incoming<'_>| {
            std::thread::sleep(Duration::from_secs(4));
            String::new()
        }
    })
    .unwrap();
    let r = run(&pipe, &["signal", "done", "--timeout", "600ms", "--json"]);
    assert_eq!((r.code, r.json()["error"]["code"].clone()), (75, json!("timeout")), "{r:?}");
    assert!(r.took < Duration::from_millis(2500), "{:?}", r.took);
}

#[test]
fn another_protocol_is_76() {
    // A newer app that refuses this protocol, as kb-agent's hello does.
    let pipe = unique_pipe();
    let _refuses = kb_winsys::pipe::serve(&pipe, || {
        |_: Incoming<'_>| {
            r#"{"v":1,"id":"1","ok":false,"error":{"code":"protocol_mismatch","message":"keymotion-cli speaks protocol 1–1, Keymotion speaks 2–2.","hint":"This keymotion-cli is older than Keymotion. Use the one installed with Keymotion."}}"#.to_string()
        }
    })
    .unwrap();
    let r = run(&pipe, &["signal", "done", "--json"]);
    assert_eq!((r.code, r.json()["error"]["code"].clone()), (76, json!("protocol_mismatch")), "{r:?}");
    let r = run(&pipe, &["status", "--json"]);
    assert_eq!(r.code, 76, "{r:?}");
    // `version` still reports both sides.
    let r = run(&pipe, &["version", "--json"]);
    assert_eq!(r.code, 0, "{r:?}");
    assert_eq!(r.json()["data"]["app"]["compatible"], json!(false));

    // One that picks a version this CLI does not speak.
    let pipe = unique_pipe();
    let _picks = kb_winsys::pipe::serve(&pipe, || {
        |_: Incoming<'_>| {
            r#"{"v":1,"id":"1","ok":true,"data":{"app":"keymotion","version":"9.0.0","channel":"store","protocol":2}}"#
                .to_string()
        }
    })
    .unwrap();
    let r = run(&pipe, &["light", "--color", "red", "--json"]);
    assert_eq!((r.code, r.json()["error"]["code"].clone()), (76, json!("protocol_mismatch")), "{r:?}");
}

#[test]
fn usage_errors_are_64_never_2() {
    let pipe = unique_pipe();
    for line in [
        "",
        "sparkle",
        "--sparkle",
        "light --colour red",
        "signal",
        "progress",
        "settings",
        "settings set enabled",
        "light --color red --times 2 --for 5s",
        "log --limit many",
        "--log loud status",
        "status extra",
        // `hook` is hook mode now (tests/hooks.rs); connect knows two agents.
        "connect",
        "connect cursor",
        "disconnect codex --sure",
    ] {
        let args: Vec<&str> = line.split_whitespace().collect();
        let r = run(&pipe, &args);
        assert_eq!(r.code, 64, "{line:?}: {r:?}");
        assert_eq!(r.stdout, "", "{line:?}: human mode prints usage errors on stderr");
        assert!(!r.stderr.is_empty(), "{line:?}");

        let mut with_json = args.clone();
        with_json.push("--json");
        let r = run(&pipe, &with_json);
        assert_eq!(r.code, 64, "{line:?} --json: {r:?}");
        let v = r.json();
        assert_eq!((v["ok"].clone(), v["error"]["code"].clone()), (json!(false), json!("bad_argument")), "{line:?}");
        assert!(v["error"]["hint"].as_str().is_some_and(|h| !h.is_empty()));
    }
    for line in ["--help", "--version", "signal --help", "help"] {
        let args: Vec<&str> = line.split_whitespace().collect();
        let r = run(&pipe, &args);
        assert_eq!(r.code, 0, "{line}: {r:?}");
        assert!(!r.stdout.is_empty(), "{line}");
    }
    assert_eq!(
        run(&pipe, &["--version"]).stdout,
        format!("keymotion-cli {} (protocol 1)\n", env!("CARGO_PKG_VERSION"))
    );
    // With --json, help and the version are one JSON object too.
    for (line, command) in [
        ("--json --help", "help"),
        ("signal --help --json", "help"),
        ("--json help light", "help"),
        ("--version --json", "version"),
    ] {
        let args: Vec<&str> = line.split_whitespace().collect();
        let r = run(&pipe, &args);
        assert_eq!(r.code, 0, "{line}: {r:?}");
        let v = r.json();
        assert_eq!((v["ok"].clone(), v["command"].clone()), (json!(true), json!(command)), "{line}");
        assert!(v["data"]["text"].as_str().is_some_and(|t| t.contains("keymotion-cli")), "{line}: {v}");
    }
    let v = run_with(&pipe, &["--version"], &[("KEYMOTION_OUTPUT", "json")]).json();
    assert_eq!(
        (v["data"]["version"].clone(), v["data"]["protocol"].clone()),
        (json!(env!("CARGO_PKG_VERSION")), json!(1))
    );
}

#[test]
fn with_a_timeout_a_start_never_outlasts_it() {
    // The fake app comes up only after 4 s; --timeout 1s ends the run by
    // then, start included: a hook with a time limit is never cut off.
    let pipe = unique_pipe();
    let later = pipe.clone();
    let server = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        let (server, _) = fake_app(&later);
        std::thread::sleep(Duration::from_millis(500));
        drop(server);
    });
    let r = run(&pipe, &["signal", "done", "--timeout", "1s", "--json"]);
    assert_eq!((r.code, r.json()["error"]["code"].clone()), (75, json!("timeout")), "{r:?}");
    assert!(r.took < Duration::from_millis(2500), "{:?}", r.took);
    assert!(r.json()["error"]["retry_after_ms"].as_u64().is_some());
    server.join().unwrap();
}

#[test]
fn escape_sequences_never_reach_the_terminal() {
    let pipe = unique_pipe();
    // A color with an escape sequence: refused, and echoed written out.
    let r = run(&pipe, &["light", "--color", "\u{1b}[2J\u{1b}]0;pwned\u{7}red"]);
    assert_eq!(r.code, 65, "{r:?}");
    assert!(!r.stderr.contains('\u{1b}') && !r.stderr.contains('\u{7}'), "{:?}", r.stderr);
    assert!(r.stderr.contains("\\u{1B}[2J"), "{:?}", r.stderr);
    let r = run(&pipe, &["light", "--color", "\u{9b}31mred", "--json"]);
    assert_eq!(r.code, 65);
    assert!(!r.stdout.contains('\u{9b}'), "{:?}", r.stdout);
    assert_eq!(r.json()["error"]["code"], json!("bad_color"));
    // A usage error echoes the argument: written out too.
    let r = run(&pipe, &["light", "--\u{1b}[31mcolour", "red"]);
    assert_eq!(r.code, 64, "{r:?}");
    assert!(!r.stderr.contains('\u{1b}'), "{:?}", r.stderr);
}

#[test]
fn guide_and_doctor_work_without_the_app() {
    let pipe = unique_pipe();
    let r = run(&pipe, &["guide"]);
    assert_eq!(r.code, 0);
    assert!(r.stdout.lines().count() <= 60 && r.stdout.contains("You decide how to tell the user things"));
    let r = run(&pipe, &["guide", "reminders"]);
    assert!(r.code == 0 && r.stdout.contains("remind add"), "{r:?}");
    assert_eq!(run(&pipe, &["guide", "nothing"]).code, 64);
    let r = run(&pipe, &["guide", "--json"]);
    assert!(r.json()["data"]["text"].as_str().is_some_and(|t| t.contains("keymotion-cli signal done")));

    let r = run(&pipe, &["doctor", "--json"]);
    assert_eq!(r.code, 0, "{r:?}");
    let v = r.json();
    let checks = v["data"]["checks"].as_array().unwrap();
    let check = |id: &str| checks.iter().find(|c| c["id"] == json!(id)).cloned().unwrap_or_else(|| panic!("{id}: {v}"));
    assert_eq!(check("cli")["status"], json!("ok"));
    assert_eq!(
        (check("app")["status"].clone(), check("app")["detail"].clone()),
        (json!("warn"), json!("Keymotion is not running"))
    );
    assert_eq!(
        check("start")["detail"],
        json!("when Keymotion is not running, commands start it through nothing (a test)")
    );
    assert!(checks.iter().any(|c| c["id"] == json!("box")), "{v}");

    // With the app: its pipe is served by this test process, not keymotion.exe.
    let (_server, fake) = fake_app(&pipe);
    fake.access.store(true, Ordering::SeqCst);
    let v = run(&pipe, &["doctor", "--json"]).json();
    let checks = v["data"]["checks"].as_array().unwrap().clone();
    let check = |id: &str| checks.iter().find(|c| c["id"] == json!(id)).cloned().unwrap_or_else(|| panic!("{id}: {v}"));
    assert_eq!(check("app")["status"], json!("ok"));
    assert_eq!(check("pipe")["status"], json!("warn"), "{v}");
    assert!(check("pipe")["detail"].as_str().unwrap().contains(&format!("process {}", std::process::id())));
    assert_eq!(check("owner")["status"], json!("ok"));
    assert_eq!(check("versions")["status"], json!("ok"));
    assert_eq!(check("access")["status"], json!("ok"));
    assert_eq!(check("keyboard")["status"], json!("ok"));
}
