//! `keymotion-cli guide`: what an agent reads before its first use. At most
//! 60 lines (about 600 tokens), so it does not crowd an agent's context;
//! the tests count them and run every example through the parser.
//!
//! The owner's principle (plan §12.5): the agent says what it wants, the way
//! it wants; the ready signals are shortcuts, not the language. So the
//! examples show keys, colors and effects used freely, and only commands
//! this build has. What needs more words has a page of its own ([`Topic`]),
//! read only when it is used.

use crate::cli::Topic;

pub const GUIDE: &str = r#"keymotion-cli: light the keys of the user's keyboard through the Keymotion app.
Each light ends by itself (2h at most), or when you clear it; the keyboard keeps
none. A few keyboards take only some lights a day, as each may wear them: status
then has "lights_today"; there, light only "waiting for you" and "done".

You decide how to tell the user things: the ready signals are optional; keys,
colors, effects and timing are yours. Only the user turns permissions on.
First
  keymotion-cli status --json       running? access on? keyboard? your lights
  keymotion-cli keys --json         this keyboard's key ids, rows and groups
With --json, stdout is one JSON object: {"ok":true,"data":{...},"warnings":[]}
or {"ok":false,"error":{"code":"...","message":"...","hint":"..."}}.

Ready signals (the user picks the look; --color --effect --keys --for override)
  keymotion-cli signal done         also attention, error, info, busy

Your own lights (ideas, not rules)
  keymotion-cli light --keys 1-3 --color red --for 10m
      "3 problems": the keys 1, 2 and 3 in red
  keymotion-cli light --keys f1-f12 --color green --effect wave --times 1
      "tests passed": one green wave across the F row
  keymotion-cli light --keys all --color amber --effect pulse --for 30m --id ask
  keymotion-cli spell "DONE" --color green
      a word on its keys, letter after letter (--speed 1-5, --times N)
  keymotion-cli scene s.json --repeat 2 --save qw
      your own timeline; s.json: [{"keys":"q","color":"red","for":"400ms"},
      {"keys":"w","color":"blue","effect":"pulse"}]. Later: pattern play qw
  keymotion-cli progress 40 --label build
      a bar on a row of keys, 0 to 100; send it again as work goes on
  keymotion-cli clear --id ask      that light off; plain clear: all of yours

When the user allowed it (77 otherwise: tell the user, do not retry)
  keymotion-cli remind add "Check the deploy" --in 20m
      a reminder that comes when you are done and gone; calendar: when their
      meetings are. Before the first: keymotion-cli guide reminders
  keymotion-cli focus start --for 50m
      a 50-minute focus block on the user's timer; pause, skip, stop, status
  keymotion-cli profile show "Night Owl" --for 30s
      a profile's lights for a while; profile list; apply NAME --write-flash
  keymotion-cli card "Deployed\n4 min" --title CI --write-flash
      a card on the screen; --image FILE (PNG/JPEG/GIF/WebP, 40 KiB, still).
      Each card writes the screen's memory: a few an hour, for real news.

Values
  Keys: ids (esc, f1, w, 1), ranges (f1-f12, 1-3), groups (all, f-row, numbers,
    letters, wasd, arrows, numpad), comma-separated. keys lists them.
  Colors: red green blue amber yellow orange purple pink cyan white, or #RRGGBB.
  Effects: solid pulse blink flash wave (--direction left|right|up|down);
    --speed 1-5. Blinking stays at 3 flashes a second or less.
  Time: --times N runs it N times; --for 500ms|30s|5m|1h (light 60s, bar 10m).
  Ids: --id keeps up to 8 lights apart; you can clear only your own lights.

Connected coding apps light done, waiting and errors themselves; add the rest.
More: log, settings get|set, doctor. Keymotion starts unseen (--no-start: not).
Exit codes
  0 done  1 unexpected  64 bad command line  65 bad value (color, key, time)
  69 not available: no app, no keyboard, or it needs the USB cable
  75 try again later (rate limit, timeout, not_now; see retry_after_ms)
  76 Keymotion and keymotion-cli differ: update the older one
  77 not allowed: tell the user; no retry, no other way round it
"#;

/// `keymotion-cli guide reminders`.
pub const REMINDERS: &str = r#"Reminders and the user's meetings, through Keymotion. Each has a permission of
its own, off until the user turns it on in Keymotion > Tools > AI agents. Exit
code 77 means it is off: tell the user which one and go on without it. Do not
retry, and do not look for another way round it (the sandbox, other programs).

Remind the user of something later
  keymotion-cli remind add "Check the deploy" --in 20m
  keymotion-cli remind add "Check the deploy" --at 15:30
  keymotion-cli remind add "Check the deploy" --at "2027-01-31 09:00"
      It comes once, as a Windows notification and a wave on the keys, also
      after your session ended, while Keymotion runs on this computer.
      The title is one line, at most 40 characters. The user sees it with your
      name on it, so write it in their language.
      Was the computer asleep or Keymotion closed then, it does not come late:
      it stays on the user's Reminders page, marked as passed. Say so if it
      matters, and do not promise that it will reach them.
  keymotion-cli remind list
      what agents set and has not come yet, with ids. Not the user's own.
  keymotion-cli remind cancel a19f0c2d
      only one you set yourself, or one the user names: another session may have
      set the others for them.
When: 1 minute to 7 days from now, by the user's clock. All agents together:
5 waiting, 10 a day. If five wait already, tell the user which and let them
choose. Tell the user the time from the answer ("at"). Only when they asked for
it, or agreed.

When are they busy
  keymotion-cli calendar --json
      "meetings": [{"start","end","now"}] in the next 24 hours. Times only: what
      a meeting is called stays with the user; all-day entries and free time are
      left out. "incomplete": true means that a calendar or an entry could not be
      read, or there is none: you do not know everything, so do not say that they
      are free.
  A meeting soon? Start long work after it, or remind them before it.

Quotes: in PowerShell put the title in single quotes ('It''s done'); in Bash in
double ones. Any language is fine.
"#;

/// The page for `topic`, or the guide itself.
pub fn text(topic: Option<Topic>) -> &'static str {
    match topic {
        None => GUIDE,
        Some(Topic::Reminders) => REMINDERS,
    }
}

pub fn data(topic: Option<Topic>) -> serde_json::Value {
    let text = text(topic);
    serde_json::json!({ "text": text, "lines": text.lines().count() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{parse, Env, Parsed};

    #[test]
    fn the_guide_stays_short() {
        for text in [GUIDE, REMINDERS] {
            let lines = text.lines().count();
            assert!(lines <= 60, "the guide has {lines} lines; keep it at 60 or fewer");
            for line in text.lines() {
                assert!(line.chars().count() <= 80, "too wide: {line}");
                assert!(line.is_ascii(), "plain ASCII, any console shows it: {line}");
            }
        }
        // It names every page there is.
        for topic in <Topic as clap::ValueEnum>::value_variants() {
            let name = clap::ValueEnum::to_possible_value(topic).unwrap();
            assert!(GUIDE.contains(&format!("keymotion-cli guide {}", name.get_name())));
        }
    }

    /// The numbers it gives are the ones that hold.
    #[test]
    fn the_reminders_page_says_the_real_limits() {
        use kb_agent::protocol::{MAX_REMINDER_MS, MAX_REMINDER_TITLE_CHARS, MIN_REMINDER_MS};
        assert!(REMINDERS.contains(&format!("at most {MAX_REMINDER_TITLE_CHARS} characters")));
        assert!(REMINDERS.contains("1 minute to 7 days"));
        assert_eq!((MIN_REMINDER_MS, MAX_REMINDER_MS), (60_000, 7 * 24 * 60 * 60_000));
        assert!(REMINDERS.contains("77") && REMINDERS.contains("Do not"));
    }

    #[test]
    fn every_example_is_a_command_this_build_takes() {
        let lines = GUIDE.lines().chain(REMINDERS.lines());
        let examples: Vec<&str> = lines.filter_map(|l| l.trim_start().strip_prefix("keymotion-cli ")).collect();
        assert!(examples.len() >= 15, "{examples:?}");
        for example in examples {
            // The command, up to the explanation after two spaces.
            let command = example.split("  ").next().unwrap_or(example);
            let words = shell_words(command);
            let args = std::iter::once("keymotion-cli".to_string()).chain(words);
            match parse(args, &Env::default()) {
                // A scene's file is the agent's: the JSON is checked below.
                Parsed::Run(inv) if command.starts_with("scene ") => assert_eq!(inv.command.name(), "scene"),
                Parsed::Run(inv) => {
                    if let Err(e) = inv.command.plan() {
                        panic!("{command}: {e:?}");
                    }
                }
                other => panic!("{command}: {other:?}"),
            }
        }
        // The scene the guide shows, its two lines joined.
        let at = GUIDE.find("[{").unwrap();
        let json: String = GUIDE[at..GUIDE.find("}]").unwrap() + 2].split_whitespace().collect();
        let scene = crate::cli::scene_from_json(&serde_json::from_str(&json).unwrap()).unwrap();
        assert_eq!(scene.validate().unwrap().steps.len(), 2, "{json}");
    }

    #[test]
    fn it_says_what_the_owner_asked_for() {
        // The agent chooses; ready signals are optional; examples are
        // creative, not only `signal done`.
        assert!(GUIDE.contains("You decide how to tell the user things"));
        assert!(GUIDE.contains("optional"));
        for idea in [
            "--keys 1-3 --color red",
            "--effect wave --times 1",
            "progress 40",
            "--effect pulse --for 30m",
            "focus start --for 50m",
            "profile show",
            "card \"Deployed",
            "spell \"DONE\"",
            "scene s.json",
            "pattern play",
        ] {
            assert!(GUIDE.contains(idea), "{idea}");
        }
        for code in ["0 done", "64", "65", "69", "75", "76", "77"] {
            assert!(GUIDE.contains(code), "{code}");
        }
        assert!(GUIDE.contains("--json"));
    }

    /// Words split at spaces, double quotes kept together.
    fn shell_words(line: &str) -> Vec<String> {
        let mut words = Vec::new();
        let mut word = String::new();
        let mut quoted = false;
        for c in line.chars() {
            match c {
                '"' => quoted = !quoted,
                ' ' if !quoted => {
                    if !word.is_empty() {
                        words.push(std::mem::take(&mut word));
                    }
                }
                c => word.push(c),
            }
        }
        if !word.is_empty() {
            words.push(word);
        }
        words
    }
}
