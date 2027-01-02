//! Human output: a few short English lines per command, from the same data
//! `--json` prints. Agents use `--json`; this is for a person at a
//! terminal, so it says what happened and leaves out the rest.
//!
//! Every piece of the app's answer goes through `printable` here, so no
//! text from the pipe can start a new line or reach the terminal as an
//! escape sequence; `output::terminal` checks the whole text once more.

use kb_agent::values::printable;
use serde_json::Value;

/// `850ms`, `45s`, `1.5s`, `2m`, `1m 58s`, `1h 5m`.
pub fn duration(ms: u64) -> String {
    if ms < 1000 {
        return format!("{ms}ms");
    }
    if ms < 10_000 {
        let tenths = (ms + 50) / 100;
        return if tenths % 10 == 0 {
            format!("{}s", tenths / 10)
        } else {
            format!("{}.{}s", tenths / 10, tenths % 10)
        };
    }
    let s = (ms + 500) / 1000;
    if s < 60 {
        return format!("{s}s");
    }
    if s < 3600 {
        return if s % 60 == 0 { format!("{}m", s / 60) } else { format!("{}m {}s", s / 60, s % 60) };
    }
    let m = (s + 30) / 60;
    if m % 60 == 0 {
        format!("{}h", m / 60)
    } else {
        format!("{}h {}m", m / 60, m % 60)
    }
}

/// A text field of the app's answer, written out for a terminal.
fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).map(printable).unwrap_or_default()
}

/// The text items of a list field, written out.
fn texts(v: &Value, key: &str) -> Vec<String> {
    v[key].as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(Value::as_str).map(printable).collect()
}

fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn yes_no(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The app's `"lights"` word in a few words.
fn lights_word(word: &str) -> &str {
    match word {
        "shown" => "agents' lights show",
        "no_keyboard" => "no keyboard is connected",
        "needs_usb" => "they need the USB cable",
        "unsupported" => "this keyboard's keys can't show them",
        "game" => "hidden while a game wants the keyboard left alone",
        "night_dim" => "dimmed for the night",
        "night_off" => "off for the night",
        other => other,
    }
}

/// The app's version line: `Keymotion 1.2.0 (store), protocol 1`.
fn app_line(app: &Value) -> String {
    let mut line = format!("Keymotion {}", text(app, "version"));
    if let Some(channel) = app.get("channel").and_then(Value::as_str) {
        line.push_str(&format!(" ({})", printable(channel)));
    }
    if let Some(p) = app.get("protocol").and_then(Value::as_u64) {
        line.push_str(&format!(", protocol {p}"));
    }
    line
}

pub fn status(data: &Value) -> String {
    let app = &data["app"];
    if !flag(app, "running") {
        return "Keymotion is not running.".to_string();
    }
    if app.get("answering") == Some(&Value::Bool(false)) {
        return "Keymotion is running but does not answer agents yet.".to_string();
    }
    let mut out = vec![app_line(app)];
    let agents = &data["agents"];
    out.push(format!("Agent access: {}", yes_no(flag(agents, "enabled"))));
    // The app tells no more until the user turns it on.
    if !flag(agents, "enabled") && data.get("keyboards").is_none() {
        return out.join("\n");
    }
    let keyboards = data["keyboards"].as_array().map(Vec::as_slice).unwrap_or_default();
    if keyboards.is_empty() {
        out.push("Keyboard: none connected".to_string());
    }
    for k in keyboards {
        let mut line = format!("Keyboard: {}, {}", text(k, "name"), text(k, "connection"));
        if let Some(p) = k["battery"].get("percent").and_then(Value::as_u64) {
            line.push_str(&format!(", battery {p}%"));
        }
        if !flag(k, "lights") {
            line.push_str(" (no lights over this connection)");
        }
        out.push(line);
    }
    out.push(format!("Lights: {}", lights_word(&text(data, "lights"))));
    if let (Some(left), Some(of)) = (data["lights_today"]["left"].as_u64(), data["lights_today"]["of"].as_u64()) {
        out.push(match of {
            0 => "Lights that come by themselves are not on for this keyboard now, so agents' lights don't show."
                .to_string(),
            _ => format!("This keyboard takes {of} agent lights a day: {left} left today."),
        });
    }
    let signals = data["signals"].as_array().map(Vec::as_slice).unwrap_or_default();
    if signals.is_empty() {
        out.push("No agent lights on.".to_string());
    } else {
        out.push(format!("{} on:", plural(signals.len() as u64, "agent light", "agent lights")));
        for s in signals {
            let left = s["expires_in_ms"].as_u64().map(duration).unwrap_or_default();
            let mut line = format!("  {}  {}  {}  {left} left", text(s, "id"), text(s, "kind"), text(s, "keys"));
            if let Some(p) = s["percent"].as_f64() {
                line.push_str(&format!("  {p}%"));
            }
            if !flag(s, "shown") {
                line.push_str("  (covered)");
            }
            out.push(line);
        }
    }
    let sessions = data["sessions"].as_array().map(Vec::as_slice).unwrap_or_default();
    if !sessions.is_empty() {
        out.push("Coding agent sessions:".to_string());
        for s in sessions {
            let number = s["number"].as_u64().map_or_else(|| "-".to_string(), |n| n.to_string());
            let label = s["label"].as_str().unwrap_or("(no folder)");
            let waiting = if flag(s, "waiting") { "  waiting for the user" } else { "" };
            out.push(format!("  {number}  {label}  {}{waiting}", text(s, "agent")));
        }
    }
    if let Some(conflict) = data["conflict"].as_str() {
        out.push(format!("Also talking to the keyboard: {conflict}"));
    }
    out.join("\n")
}

pub fn keys(data: &Value) -> String {
    let keys = data["keys"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut out =
        vec![format!("{} ({}): {}", text(data, "name"), text(data, "model"), plural(keys.len() as u64, "key", "keys"))];
    // Rows by position, top to bottom, left to right.
    let mut sorted: Vec<(f64, f64, String)> =
        keys.iter().map(|k| (k["y"].as_f64().unwrap_or(0.0), k["x"].as_f64().unwrap_or(0.0), text(k, "id"))).collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut row: Vec<String> = Vec::new();
    let mut row_y = None;
    for (y, _, id) in sorted {
        if row_y.is_some_and(|ry: f64| (y - ry).abs() >= 0.5) {
            out.push(format!("  {}", row.join(" ")));
            row.clear();
        }
        if row.is_empty() {
            row_y = Some(y);
        }
        row.push(id);
    }
    if !row.is_empty() {
        out.push(format!("  {}", row.join(" ")));
    }
    let groups: Vec<String> =
        data["groups"].as_array().map(Vec::as_slice).unwrap_or_default().iter().map(|g| text(g, "name")).collect();
    out.push(format!("Groups: {}", groups.join(", ")));
    out.push("Use ids, ranges (f1-f12) and groups, comma-separated, with --keys.".to_string());
    out.join("\n")
}

/// What `signal`, `light` and `progress` answered: one line.
pub fn lit(command: &str, data: &Value) -> String {
    let id = text(data, "id");
    if data.get("lit") == Some(&Value::Bool(false)) {
        let cleared = data["cleared"].as_u64().unwrap_or(0);
        return format!(
            "Signal {id}: no light (its look is off in Keymotion); {} cleared.",
            plural(cleared, "earlier light", "earlier lights")
        );
    }
    let what = match command {
        "progress" => match data["percent"].as_f64() {
            Some(p) => format!("Progress {id} at {p}%"),
            None => format!("Progress {id}"),
        },
        "signal" => format!("Signal {id}"),
        _ => format!("Light {id}"),
    };
    let mut line = match data["expires_in_ms"].as_u64() {
        Some(ms) => format!("{what} on for {}.", duration(ms)),
        None => format!("{what} on."),
    };
    // A bar is meant to be sent again; a light that replaced one is worth
    // saying.
    if flag(data, "replaced") && command != "progress" {
        line.push_str(" It replaced the earlier one.");
    }
    if let Some(n) = data["cleared"].as_u64().filter(|n| *n > 0) {
        line.push_str(&format!(" {} cleared.", plural(n, "earlier light", "earlier lights")));
    }
    line
}

/// Warnings about a light just set: hidden, covered, or pushing out an
/// older one.
pub fn lit_warnings(data: &Value) -> Vec<String> {
    let mut out = Vec::new();
    match data["hidden"].as_str() {
        Some("game") => out.push(
            "Not visible now: a game wants the keyboard left alone. It shows when the game ends, if still on."
                .to_string(),
        ),
        Some("night") => out.push("Not visible now: the user turned agents' lights off for the night.".to_string()),
        Some("day_limit") => out.push(
            "Not visible: today's agent lights are used up on this keyboard. Keymotion may send a notification instead."
                .to_string(),
        ),
        Some("not_on") => {
            out.push("Not visible: lights that come by themselves are not on for this keyboard now.".to_string())
        }
        Some(other) => out.push(format!("Not visible now ({}).", printable(other))),
        None if data.get("lit") != Some(&Value::Bool(false)) && data.get("shown") == Some(&Value::Bool(false)) => {
            out.push("Not visible now: another light covers these keys; it shows when that one ends.".to_string())
        }
        None => {}
    }
    out.extend(lights_today_warnings(data));
    let evicted = texts(data, "evicted");
    if !evicted.is_empty() {
        out.push(format!("A source keeps at most 8 lights: {} went to make room.", evicted.join(", ")));
    }
    out
}

/// On a keyboard that takes only some lights a day: how many are left.
pub fn lights_today_warnings(data: &Value) -> Vec<String> {
    let today = &data["lights_today"];
    match (today["left"].as_u64(), today["of"].as_u64()) {
        (Some(left), Some(of)) if left > 0 => vec![format!(
            "This keyboard takes only {of} agent lights a day, {left} left: keep them for \"waiting for you\" and \"done\"."
        )],
        _ => Vec::new(),
    }
}

/// `scene` and `spell`.
pub fn scene(command: &str, data: &Value) -> String {
    let id = text(data, "id");
    let what = match command {
        "spell" => format!("Spelling \"{}\" ({id})", printable(data["written"].as_str().unwrap_or_default())),
        _ => format!("Scene {id}"),
    };
    let mut line = match (data["length_ms"].as_u64(), data["expires_in_ms"].as_u64()) {
        (Some(run), Some(all)) => match data["repeat"].as_u64() {
            Some(0) => format!("{what}: {} a run, again and again for {}.", duration(run), duration(all)),
            Some(1) | None => format!("{what}: {}.", duration(run)),
            Some(n) => format!("{what}: {} a run, {n} runs, {} in all.", duration(run), duration(all)),
        },
        _ => String::new(),
    };
    if let Some(name) = data["saved"].as_str() {
        let kept = if flag(data, "replaced_pattern") { "replaced" } else { "kept" };
        let saved = format!("Pattern {} {kept}: pattern play {} plays it.", printable(name), printable(name));
        line = if line.is_empty() { saved } else { format!("{line} {saved}") };
    }
    line
}

/// What `spell` could not write.
pub fn spell_warnings(data: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let skipped = texts(data, "skipped");
    if !skipped.is_empty() {
        out.push(format!("Skipped (no key for them on this keyboard): {}", skipped.join(" ")));
    }
    let plain: Vec<String> = data["plain"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| format!("{} as {}", text(p, "from"), text(p, "to")))
        .collect();
    if !plain.is_empty() {
        out.push(format!("Written plain: {}", plain.join(", ")));
    }
    out
}

/// `pattern list|play|delete`.
pub fn pattern(data: &Value) -> String {
    if let Some(list) = data["patterns"].as_array() {
        if list.is_empty() {
            return "No patterns yet: scene FILE --save NAME keeps one.".to_string();
        }
        return list
            .iter()
            .map(|p| {
                let runs = match p["repeat"].as_u64() {
                    Some(0) => ", loops".to_string(),
                    Some(1) | None => String::new(),
                    Some(n) => format!(", {n} runs"),
                };
                format!(
                    "{}  {} steps, {}{runs}",
                    text(p, "name"),
                    p["steps"].as_u64().unwrap_or(0),
                    duration(p["length_ms"].as_u64().unwrap_or(0))
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    if let Some(deleted) = data["deleted"].as_bool() {
        let name = text(data, "pattern");
        return if deleted { format!("Pattern {name} deleted.") } else { format!("There was no pattern {name}.") };
    }
    let name = text(data, "pattern");
    match (data["length_ms"].as_u64(), data["expires_in_ms"].as_u64()) {
        (Some(run), Some(all)) if run != all => {
            format!("Pattern {name} ({}): {} a run, {} in all.", text(data, "id"), duration(run), duration(all))
        }
        (Some(run), _) => format!("Pattern {name} ({}): {}.", text(data, "id"), duration(run)),
        _ => format!("Pattern {name}."),
    }
}

pub fn clear(data: &Value) -> String {
    match data["cleared"].as_u64().unwrap_or(0) {
        0 => "Nothing to clear.".to_string(),
        n => format!("Cleared {}.", plural(n, "light", "lights")),
    }
}

/// `2027-01-02T15:42+01:00` as people read it: `2027-01-02 15:42`.
fn moment(v: &Value, key: &str) -> String {
    text(v, key).chars().take(16).map(|c| if c == 'T' { ' ' } else { c }).collect()
}

/// `remind add`, `remind list` and `remind cancel`.
pub fn remind(data: &Value) -> String {
    if data["cancelled"].as_bool() == Some(true) {
        return format!("Reminder {} is gone.", text(data, "id"));
    }
    if let Some(list) = data["reminders"].as_array() {
        if list.is_empty() {
            return "No reminder set by an agent is waiting.".to_string();
        }
        return list
            .iter()
            .map(|r| format!("{}  {}  {}", text(r, "id"), moment(r, "at"), text(r, "title")))
            .collect::<Vec<_>>()
            .join("\n");
    }
    let left = data["in_ms"].as_u64().map(duration).unwrap_or_default();
    format!("Reminder {} set: \"{}\", {} (in {left}).", text(data, "id"), text(data, "title"), moment(data, "at"))
}

/// `calendar`: the times, one meeting a line. "None" only where that is known.
pub fn calendar(data: &Value) -> String {
    let meetings = data["meetings"].as_array().map(Vec::as_slice).unwrap_or_default();
    if meetings.is_empty() {
        return match data["calendars"].as_u64() {
            Some(0) | None => "No calendar is on in Keymotion: nothing is known about the user's meetings.".to_string(),
            Some(all) if data["not_read"].as_u64().unwrap_or(0) > 0 => format!(
                "No meetings known in the next 24 hours: {} of {} could not be read.",
                data["not_read"],
                plural(all, "calendar", "calendars")
            ),
            _ if flag(data, "incomplete") => {
                "No meetings known in the next 24 hours: an entry could not be read.".to_string()
            }
            _ => "No meetings in the next 24 hours.".to_string(),
        };
    }
    let mut out = vec![if flag(data, "incomplete") {
        "Meetings known in the next 24 hours:"
    } else {
        "Meetings in the next 24 hours:"
    }
    .to_string()];
    for m in meetings {
        let (start, end) = (moment(m, "start"), moment(m, "end"));
        // The day once, unless it ends on another.
        let end = match (start.split_once(' '), end.split_once(' ')) {
            (Some((a, _)), Some((b, clock))) if a == b => clock.to_string(),
            _ => end,
        };
        out.push(format!("  {start} - {end}{}", if flag(m, "now") { "  (now)" } else { "" }));
    }
    out.join("\n")
}

pub fn calendar_warnings(data: &Value) -> Vec<String> {
    match (data["calendars"].as_u64().unwrap_or(0), data["not_read"].as_u64().unwrap_or(0)) {
        (0, _) => vec!["This does not mean that the user is free. Say so, or ask them.".to_string()],
        (_, 0) if flag(data, "incomplete") => vec![
            "An entry of a calendar could not be read: a meeting may be missing. Do not say that the user is free."
                .to_string(),
        ],
        (_, 0) => Vec::new(),
        (all, n) => vec![format!(
            "{n} of {} could not be read last time: a meeting may be missing. Do not say that the user is free.",
            plural(all, "calendar", "calendars")
        )],
    }
}

/// `keymap list`, `propose`, `request` and `withdraw`.
pub fn keymap(data: &Value) -> String {
    if let Some(keys) = data["keys"].as_array() {
        if keys.is_empty() {
            return "Every key does what is printed on it.".to_string();
        }
        let line = |k: &Value| {
            let with_fn = if k["layer"] == "fn" { " (with Fn)" } else { "" };
            let mut line = format!("{}{with_fn}  {}", text(k, "key"), text(k, "does"));
            if k.get("name").is_some() {
                line.push_str(&format!("  \"{}\"", text(k, "name")));
            }
            if let Some(n) = k["presses"].as_u64() {
                line.push_str(&format!("  ({})", plural(n, "press", "presses")));
            }
            line
        };
        return keys.iter().map(line).collect::<Vec<_>>().join("\n");
    }
    let id = text(data, "request");
    match (data["state"].as_str(), data["changes"].as_u64()) {
        (Some("nothing_to_change"), _) => "Nothing to propose: the keys do that already.".to_string(),
        (Some("waiting_for_user"), Some(n)) => format!(
            "Proposal {id}: {} for the user to look at and save, in Keymotion on Key mapping. Nothing has changed yet.",
            plural(n, "key", "keys")
        ),
        _ => format!("Proposal {id}: {}.", text(data, "state")),
    }
}

pub fn keymap_warnings(data: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let same = texts(data, "unchanged");
    if !same.is_empty() && data["changes"].as_u64().is_some() {
        out.push(format!("Left out, as they do that already: {}.", same.join(", ")));
    }
    if flag(data, "needs_cable") {
        out.push("The user can only save it with the keyboard on its USB cable: tell them.".to_string());
    }
    out
}

/// The focus timer, after `focus …`.
pub fn focus(data: &Value) -> String {
    let f = &data["focus"];
    let now = match (f["status"].as_str(), f["phase"].as_str(), f["remaining_s"].as_u64()) {
        (Some(status), Some(phase), Some(left)) => {
            format!("{} {}, {} left", printable(phase), printable(status), duration(left * 1000))
        }
        _ => "idle".to_string(),
    };
    let once = f["once"].as_u64().map(|m| format!(" (one block of {m}m)")).unwrap_or_default();
    let line = match data["action"].as_str() {
        None => format!("Focus timer: {now}{once}."),
        Some(_) if flag(data, "already_running") => format!("The focus timer runs already: {now}{once}."),
        Some(_) if flag(data, "resumed") => format!("The focus timer goes on: {now}{once}."),
        Some(action) => format!("Focus timer {}: {now}{once}.", printable(action)),
    };
    match data["minutes_not_applied"].as_str() {
        Some(why) => format!("{line} --for was not applied: {}.", printable(why)),
        None => line,
    }
}

/// `profile list|show|apply`.
pub fn profile(data: &Value) -> String {
    if let Some(list) = data["profiles"].as_array() {
        let lines: Vec<String> = list
            .iter()
            .map(|p| {
                let mut line = format!("{}  {}", text(p, "id"), text(p, "name"));
                // The app calls it that; a command takes its name or its id.
                if flag(p, "built_in") {
                    line.push_str(" (the factory settings)");
                }
                if let Some(l) = p["lighting"].as_str() {
                    line.push_str(&format!("  lighting: {}", if l == "per_key" { "per key" } else { "effect" }));
                }
                if flag(p, "lighting_on_keyboard") {
                    line.push_str("  (on the keyboard)");
                }
                if p["fits"] == Value::Bool(false) {
                    line.push_str("  (another model)");
                }
                line
            })
            .collect();
        return lines.join("\n");
    }
    let name = text(data, "profile");
    match data.get("changed") {
        Some(Value::Bool(true)) => match (data["writes_in_24h"].as_u64(), data["writes_per_24h"].as_u64()) {
            (Some(n), Some(max)) => {
                format!("Wrote the lighting of {name} to the keyboard ({n} of {max} agent writes in 24 hours).")
            }
            _ => format!("Wrote the lighting of {name} to the keyboard."),
        },
        Some(Value::Bool(false)) => format!("The keyboard has the lighting of {name} already; nothing written."),
        _ => match data["expires_in_ms"].as_u64() {
            Some(ms) => format!("Showing the lighting of {name} for {}.", duration(ms)),
            None => format!("Showing the lighting of {name}."),
        },
    }
}

/// `card`.
pub fn card(data: &Value) -> String {
    let id = text(data, "id");
    if data["skipped"].as_str() == Some("same_content") {
        return format!("Card {id} is this card already; nothing sent again.");
    }
    match data["state"].as_str() {
        Some("shown") => format!("Card {id} is on the screen."),
        Some("waiting") => format!("Card {id} waits for the screen (its budget, or a game)."),
        _ => format!("Card {id} is on its way to the screen."),
    }
}

/// What to know about a card just sent.
pub fn card_warnings(data: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let (Some(sent), Some(per_hour)) = (data["sent_this_hour"].as_u64(), data["per_hour"].as_u64()) {
        if sent >= per_hour {
            out.push(format!("That was the last of {per_hour} cards this hour."));
        }
    }
    if data["screen_budget"]["left"].as_u64() == Some(0) && data["shown"] != Value::Bool(true) {
        out.push("The screen's budget is used up for now: the card goes up when it refills.".to_string());
    }
    out
}

/// The log, newest first; `now_ms` is the wall clock in Unix milliseconds.
pub fn log(data: &Value, now_ms: f64) -> String {
    let entries = data["entries"].as_array().map(Vec::as_slice).unwrap_or_default();
    if entries.is_empty() {
        return "No agent requests yet.".to_string();
    }
    entries
        .iter()
        .map(|e| {
            let ago = e["at_ms"].as_f64().map(|at| (now_ms - at).max(0.0) as u64).map(duration).unwrap_or_default();
            let mut line = format!("{ago} ago  {}  {}  {}", text(e, "source"), text(e, "command"), text(e, "result"));
            if let Some(id) = e["id"].as_str() {
                line.push_str(&format!("  {}", printable(id)));
            }
            for c in e["changes"].as_array().map(Vec::as_slice).unwrap_or_default() {
                line.push_str(&format!("  {}: {} -> {}", text(c, "key"), value(&c["before"]), value(&c["after"])));
            }
            if flag(e, "undone") {
                line.push_str("  (undone)");
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A setting's value without JSON quotes.
fn value(v: &Value) -> String {
    match v {
        Value::String(s) => printable(s),
        other => printable(&other.to_string()),
    }
}

pub fn settings_get(data: &Value) -> String {
    let user_only: Vec<&str> =
        data["user_only"].as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(Value::as_str).collect();
    // Keys come from the app too.
    let mut out: Vec<String> = data["settings"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(k, v)| {
                    let only = if user_only.contains(&k.as_str()) { "  (only the user changes it)" } else { "" };
                    format!("{} = {}{only}", printable(k), value(v))
                })
                .collect()
        })
        .unwrap_or_default();
    if !flag(data, "agents_may_edit") {
        out.push("Agents may not change these settings now (the user's choice).".to_string());
    }
    out.join("\n")
}

pub fn settings_set(data: &Value) -> String {
    let changes = data["changed"].as_array().map(Vec::as_slice).unwrap_or_default();
    if changes.is_empty() {
        return "Nothing changed: the setting already had that value.".to_string();
    }
    let mut out: Vec<String> = changes
        .iter()
        .map(|c| format!("{}: {} -> {}", text(c, "key"), value(&c["before"]), value(&c["after"])))
        .collect();
    out.push("The user sees this in Keymotion's AI agents page and can undo it there.".to_string());
    out.join("\n")
}

pub fn version(data: &Value) -> String {
    let cli = &data["cli"];
    let mut out = vec![format!(
        "keymotion-cli {} (protocol {})",
        text(cli, "version"),
        cli["protocol"].as_u64().unwrap_or_default()
    )];
    let app = &data["app"];
    out.push(if !flag(app, "running") {
        "Keymotion is not running.".to_string()
    } else if app.get("compatible") == Some(&Value::Bool(false)) {
        format!("Keymotion runs but speaks another protocol: {}", text(&app["error"], "message"))
    } else if app.get("answering") == Some(&Value::Bool(false)) {
        "Keymotion is running but does not answer agents yet.".to_string()
    } else {
        app_line(app)
    });
    out.join("\n")
}

pub fn start(data: &Value) -> String {
    let app = app_line(&data["app"]);
    if flag(data, "already_running") {
        return format!("{app} is running.");
    }
    match data["waited_ms"].as_u64() {
        Some(ms) => format!("Started {app} in the background ({}).", duration(ms)),
        None => format!("Started {app} in the background."),
    }
}

pub fn doctor(data: &Value) -> String {
    let checks = data["checks"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut out: Vec<String> =
        checks.iter().map(|c| format!("{:<5} {:<9} {}", text(c, "status"), text(c, "id"), text(c, "detail"))).collect();
    out.push(match data["problems"].as_u64().unwrap_or(0) {
        0 => "No problems found.".to_string(),
        n => format!("{} to look at.", plural(n, "problem", "problems")),
    });
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn durations_read_short() {
        for (ms, text) in [
            (0, "0ms"),
            (850, "850ms"),
            (1_000, "1s"),
            (1_500, "1.5s"),
            (45_000, "45s"),
            (59_600, "1m"),
            (120_000, "2m"),
            (118_000, "1m 58s"),
            (3_600_000, "1h"),
            (3_900_000, "1h 5m"),
            (7_200_000, "2h"),
        ] {
            assert_eq!(duration(ms), text, "{ms}");
        }
    }

    fn running_status() -> Value {
        json!({
            "app": {"running": true, "version": "1.2.0", "channel": "store", "protocol": 1},
            "agents": {"enabled": true, "screen": false, "focus": false, "profiles": false, "agents_may_edit": true, "hide_in_game": true},
            "keyboards": [{"model": "ajazz-ak980-pro", "name": "AJAZZ AK980 PRO", "connection": "usb", "battery": null, "lights": true, "screen": true}],
            "lights": "shown",
            "quiet": "off",
            "focus": null,
            "signals": [
                {"id": "cli:done", "source": "cli", "kind": "done", "keys": "all", "shown": true, "expires_in_ms": 118000, "percent": null},
                {"id": "cli:progress", "source": "cli", "kind": "progress", "keys": "f-row", "shown": false, "expires_in_ms": 600000, "percent": 40.0}
            ],
            "screen_budget": null,
            "flash_write": null,
            "conflict": null
        })
    }

    #[test]
    fn status_says_what_matters() {
        assert_eq!(
            status(&running_status()),
            "Keymotion 1.2.0 (store), protocol 1\nAgent access: on\nKeyboard: AJAZZ AK980 PRO, usb\nLights: agents' lights show\n2 agent lights on:\n  cli:done  done  all  1m 58s left\n  cli:progress  progress  f-row  10m left  40%  (covered)"
        );
        assert_eq!(status(&json!({"app": {"running": false}})), "Keymotion is not running.");
        assert!(status(&json!({"app": {"running": true, "answering": false}})).contains("does not answer"));
        let mut off = running_status();
        off["agents"]["enabled"] = json!(false);
        off["signals"] = json!([]);
        off["keyboards"] = json!([]);
        let text = status(&off);
        assert!(
            text.contains("Agent access: off") && text.contains("none connected") && text.contains("No agent lights")
        );
    }

    #[test]
    fn the_apps_text_cannot_drive_a_terminal() {
        use kb_agent::values::is_unsafe_char;
        let mut s = running_status();
        s["app"]["version"] = json!("1.2.0\u{1b}[2J");
        s["keyboards"][0]["name"] = json!("Board\nFake line");
        s["signals"][0]["id"] = json!("x\u{9b}31m");
        let out = status(&s);
        assert!(!out.chars().any(|c| is_unsafe_char(c) && c != '\n'), "{out:?}");
        assert!(out.contains("1.2.0\\u{1B}[2J") && out.contains("Board\\nFake line"), "{out}");
        let set = json!({"changed": [{"key": "k\u{7}", "before": "\u{1b}", "after": 3}]});
        assert!(!settings_set(&set).chars().any(|c| is_unsafe_char(c) && c != '\n'));
        let d = json!({"checks": [{"id": "app", "status": "ok", "detail": "\u{1b}]0;x\u{7}"}], "problems": 0});
        assert!(!doctor(&d).chars().any(|c| is_unsafe_char(c) && c != '\n'));
    }

    #[test]
    fn keys_come_in_rows() {
        let data = json!({
            "model": "m", "name": "Board",
            "keys": [
                {"id": "f1", "x": 2.0, "y": 0.0}, {"id": "esc", "x": 0.0, "y": 0.0},
                {"id": "1", "x": 1.0, "y": 1.25}, {"id": "2", "x": 2.0, "y": 1.3}
            ],
            "groups": [{"name": "all", "keys": []}, {"name": "f-row", "keys": ["f1"]}]
        });
        assert_eq!(keys(&data), "Board (m): 4 keys\n  esc f1\n  1 2\nGroups: all, f-row\nUse ids, ranges (f1-f12) and groups, comma-separated, with --keys.");
    }

    #[test]
    fn lights_say_how_long_and_why_not_visible() {
        let data = json!({"id": "cli:light", "shown": true, "lit": true, "expires_in_ms": 60000, "replaced": false, "evicted": [], "coalesced": false, "hidden": null});
        assert_eq!(lit("light", &data), "Light cli:light on for 1m.");
        assert!(lit_warnings(&data).is_empty());
        let data = json!({"id": "cli:done", "shown": false, "lit": true, "expires_in_ms": 120000, "replaced": true, "evicted": ["a"], "hidden": "game"});
        assert_eq!(lit("signal", &data), "Signal cli:done on for 2m. It replaced the earlier one.");
        let w = lit_warnings(&data);
        assert_eq!(w.len(), 2);
        assert!(w[0].contains("game") && w[1].contains("a went"), "{w:?}");
        let covered = json!({"id": "x", "shown": false, "lit": true, "expires_in_ms": 1000, "hidden": null});
        assert!(lit_warnings(&covered)[0].contains("covers"));
        let busy = json!({"id": "cli:busy", "shown": false, "lit": false, "cleared": 2});
        assert_eq!(
            lit("signal", &busy),
            "Signal cli:busy: no light (its look is off in Keymotion); 2 earlier lights cleared."
        );
        assert!(lit_warnings(&busy).is_empty());
        let bar = json!({"id": "cli:progress", "shown": true, "lit": true, "expires_in_ms": 600000, "percent": 42.5, "replaced": true});
        assert_eq!(lit("progress", &bar), "Progress cli:progress at 42.5% on for 10m.");
    }

    #[test]
    fn a_keyboard_with_a_daily_number_says_what_is_left() {
        let lit = |hidden: Value, left: u32, of: u32| json!({"id": "cli:light", "shown": hidden.is_null(), "lit": true, "expires_in_ms": 60000, "hidden": hidden, "lights_today": {"left": left, "of": of}});
        let w = lit_warnings(&lit(Value::Null, 3, 10));
        assert!(w.len() == 1 && w[0].contains("10 agent lights a day, 3 left"), "{w:?}");
        let w = lit_warnings(&lit(json!("day_limit"), 0, 10));
        assert!(w.len() == 1 && w[0].contains("used up"), "{w:?}");
        let w = lit_warnings(&lit(json!("not_on"), 0, 0));
        assert!(w.len() == 1 && w[0].contains("are not on for this keyboard now"), "{w:?}");
        let mut s = running_status();
        assert!(!status(&s).contains("a day"));
        s["lights_today"] = json!({"left": 3, "of": 10});
        assert!(status(&s).contains("This keyboard takes 10 agent lights a day: 3 left today."));
    }

    #[test]
    fn a_proposal_never_reads_as_done() {
        let waits = json!({"request": "k1", "state": "waiting_for_user", "changes": 2, "unchanged": ["f9"], "needs_cable": true});
        assert_eq!(
            keymap(&waits),
            "Proposal k1: 2 keys for the user to look at and save, in Keymotion on Key mapping. Nothing has changed yet."
        );
        let warned = keymap_warnings(&waits);
        assert!(warned[0].contains("f9") && warned[1].contains("USB cable"), "{warned:?}");
        assert_eq!(keymap(&json!({"request": "k1", "state": "declined"})), "Proposal k1: declined.");
        let none = json!({"state": "nothing_to_change", "unchanged": ["f9"]});
        assert!(keymap(&none).contains("already") && keymap_warnings(&none).is_empty());
        let keys = json!({"model": "m", "keys": [
            {"key": "f9", "layer": "main", "does": "ctrl+c"},
            {"key": "f10", "layer": "fn", "does": "macro", "name": "Giriş", "presses": 12},
        ]});
        assert_eq!(keymap(&keys), "f9  ctrl+c\nf10 (with Fn)  macro  \"Giriş\"  (12 presses)");
        assert_eq!(keymap(&json!({"keys": []})), "Every key does what is printed on it.");
    }

    #[test]
    fn reminders_and_meetings_read_in_lines() {
        let set = json!({"id": "a1", "title": "Dağıtıma bak", "at": "2027-01-02T15:42+01:00", "in_ms": 1_200_000});
        assert_eq!(remind(&set), "Reminder a1 set: \"Dağıtıma bak\", 2027-01-02 15:42 (in 20m).");
        assert_eq!(remind(&json!({"reminders": [set]})), "a1  2027-01-02 15:42  Dağıtıma bak");
        assert_eq!(remind(&json!({"reminders": []})), "No reminder set by an agent is waiting.");
        assert_eq!(remind(&json!({"id": "a1", "cancelled": true})), "Reminder a1 is gone.");
        let m = |start: &str, end: &str, now: bool| json!({"start": start, "end": end, "now": now});
        let busy = json!({"incomplete": true, "calendars": 2, "not_read": 1, "meetings": [
            m("2027-01-02T15:00+01:00", "2027-01-02T15:30+01:00", true),
            m("2027-01-02T23:30+01:00", "2027-01-03T00:30+01:00", false),
        ]});
        assert_eq!(
            calendar(&busy),
            "Meetings known in the next 24 hours:\n  2027-01-02 15:00 - 15:30  (now)\n  2027-01-02 23:30 - 2027-01-03 00:30"
        );
        assert!(calendar_warnings(&busy)[0].contains("1 of 2 calendars"));
        let none = json!({"incomplete": true, "calendars": 0, "not_read": 0, "meetings": []});
        assert_eq!(calendar(&none), "No calendar is on in Keymotion: nothing is known about the user's meetings.");
        assert!(calendar_warnings(&none)[0].contains("does not mean that the user is free"));
        // Never a plain "no meetings" where something could not be read.
        let unread = json!({"incomplete": true, "calendars": 3, "not_read": 2, "meetings": []});
        assert_eq!(calendar(&unread), "No meetings known in the next 24 hours: 2 of 3 calendars could not be read.");
        let odd = json!({"incomplete": true, "calendars": 1, "not_read": 0, "meetings": []});
        assert_eq!(calendar(&odd), "No meetings known in the next 24 hours: an entry could not be read.");
        assert!(calendar_warnings(&odd)[0].contains("Do not say that the user is free"));
        let free = json!({"incomplete": false, "calendars": 1, "not_read": 0, "meetings": []});
        assert_eq!(
            (calendar(&free).as_str(), calendar_warnings(&free).len()),
            ("No meetings in the next 24 hours.", 0)
        );
    }

    #[test]
    fn the_rest_read_in_one_line_or_a_few() {
        assert_eq!(clear(&json!({"cleared": 0})), "Nothing to clear.");
        assert_eq!(clear(&json!({"cleared": 1})), "Cleared 1 light.");
        let entries = json!({"entries": [
            {"seq": 2, "at_ms": 9000.0, "source": "cli", "command": "settings_set", "result": "ok", "changes": [{"key": "night.on", "before": false, "after": true}], "undone": true},
            {"seq": 1, "at_ms": 5000.0, "source": "cli", "command": "signal", "result": "agent_access_off", "id": "cli:done"}
        ]});
        assert_eq!(
            log(&entries, 10_000.0),
            "1s ago  cli  settings_set  ok  night.on: false -> true  (undone)\n5s ago  cli  signal  agent_access_off  cli:done"
        );
        assert_eq!(log(&json!({"entries": []}), 0.0), "No agent requests yet.");
        let settings = json!({"settings": {"enabled": true, "signals.done.color": "#00ff00"}, "agents_may_edit": false, "user_only": ["enabled"]});
        assert_eq!(
            settings_get(&settings),
            "enabled = true  (only the user changes it)\nsignals.done.color = #00ff00\nAgents may not change these settings now (the user's choice)."
        );
        let set = json!({"changed": [{"key": "signals.done.color", "before": "#00ff00", "after": "#0000ff"}], "log_entry": 3});
        assert!(settings_set(&set).starts_with("signals.done.color: #00ff00 -> #0000ff\n"));
        assert!(settings_set(&json!({"changed": []})).starts_with("Nothing changed"));
        let v = json!({"cli": {"version": "1.2.0", "protocol": 1}, "app": {"running": false}});
        assert_eq!(version(&v), "keymotion-cli 1.2.0 (protocol 1)\nKeymotion is not running.");
        let v = json!({"cli": {"version": "1.2.0", "protocol": 1}, "app": {"running": true, "version": "1.2.0", "channel": "dev", "protocol": 1}});
        assert_eq!(version(&v), "keymotion-cli 1.2.0 (protocol 1)\nKeymotion 1.2.0 (dev), protocol 1");
        let s = json!({"already_running": false, "waited_ms": 2100, "app": {"version": "1.2.0", "channel": "github", "protocol": 1}});
        assert_eq!(start(&s), "Started Keymotion 1.2.0 (github), protocol 1 in the background (2.1s).");
        let d = json!({"checks": [{"id": "app", "status": "ok", "detail": "answers"}], "problems": 0});
        assert_eq!(doctor(&d), "ok    app       answers\nNo problems found.");
    }
}
