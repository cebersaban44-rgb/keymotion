//! Shinetek's packets against lists taken from the makers' own programs by
//! somebody who never saw this code (`tests/golden/shinetek-*.json`): every
//! byte of every packet, the order and number of a sequence's packets, and
//! its silences.
//!
//! Where this code sends something else on purpose, the difference is
//! spelled out here and nowhere else:
//!
//! * **The steady light of the AK820 MAX** (effect 7): AJAZZ's page sends
//!   the speed byte 02, its Windows program 03. Both pass the guard; 03 is
//!   written, the one seen on a real keyboard.
//! * **Painting the AK820 MAX:** the Windows program's sequence is sent, not
//!   the page's, which leaves out the first packet and was never seen at
//!   work.
//! * **Colours** stop at 254, and LEDs a board doesn't have stay black.
//! * **Screen brighter and darker** (`FA`, `FC`) are not among the keys a key
//!   can become.
//! * **Silences** may be longer than the maker's, never shorter.
//! * **Macros** wait as AJAZZ's pages have them wait; the Windows program
//!   cuts where they round. One with more than 60 steps is refused, not cut.
//! * **The AK820's key table** becomes neither `66` (Power; the page takes it
//!   for a key of letters) nor a media key, and carries no macros.
//! * **Light off, the Fn layer, a macro without steps, with the mouse or with a
//!   key left down** and
//!   the Windows program's own way into live light are refused.

use kb_core::shinetek::{Board, Light};
use kb_protocol::shinetek::guard::{check, Blocked, Packet, Talk};
use kb_protocol::shinetek::macros::{self, MacroKey};
use kb_protocol::shinetek::{cmd, keys, light, live, paint, status, table, CodecError, Dialect, Step, LEDS, MAX_LEVEL};
use kb_protocol::sonix::Rgb;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};

fn load(text: &str) -> Value {
    serde_json::from_str(text).expect("a golden file")
}

fn effects() -> Value {
    load(include_str!("golden/shinetek-ff02-effects.json"))
}

fn rows<'a>(file: &'a Value, name: &str) -> &'a Vec<Value> {
    let rows = file[name].as_array().unwrap_or_else(|| panic!("no list {name}"));
    assert!(!rows.is_empty(), "{name} is empty");
    rows
}

fn text<'a>(row: &'a Value, name: &str) -> &'a str {
    row[name].as_str().unwrap_or_else(|| panic!("no text {name} in {row}"))
}

fn byte(row: &Value, name: &str) -> u8 {
    let n = row[name].as_u64().unwrap_or_else(|| panic!("no number {name} in {row}"));
    u8::try_from(n).expect("a byte")
}

/// A packet of a golden file as it is written: its report ID in front.
fn wire(board: Board, hex: &str) -> Vec<u8> {
    let mut w = vec![if board.dialect() == Dialect::Ff01 { 7 } else { 0 }];
    w.extend((0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex")));
    assert_eq!(w.len(), board.dialect().wire_len(), "{hex}");
    w
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The board a set or a sequence is named after.
fn board_of(id: &str) -> Board {
    match &id[..4] {
        "a036" => Board::Ak820Max,
        "a143" => Board::Ak108V2,
        "6e81" => Board::Ak820,
        other => panic!("whose packet is {other}?"),
    }
}

/// The one packet that sets `light`, after checking that it goes out as
/// often as the board's tool sends it.
fn effect_packet(board: Board, light: Light) -> Vec<u8> {
    let steps = light::set(board, light).unwrap_or_else(|e| panic!("{board:?} {light:?}: {e}"));
    assert_eq!(steps.len(), if board == Board::Ak108V2 { 2 } else { 1 });
    assert!(steps.iter().all(|s| s.wire == steps[0].wire));
    steps[0].wire.clone()
}

/// Where an `FF02` effect packet has its effect and its speed.
const EFFECT_AT: usize = 6;
const SPEED_AT: usize = 8;

/// Every light of a file's `modes`, as this code writes it, next to what the
/// maker's tool sends.
fn compare_sets(file: &Value, only_set: Option<&str>) -> (usize, HashSet<Vec<u8>>) {
    let (mut other_speed, mut all) = (0, HashSet::new());
    for set in rows(file, "sets") {
        let name = text(set, "set");
        let board = board_of(name);
        let (mut whole, mut count) = (Sha256::new(), 0u64);
        for row in rows(file, "modes").iter().filter(|r| only_set.is_some() || text(r, "set") == name) {
            let mode = byte(row, "mode");
            let (mut part, mut in_row) = (Sha256::new(), 0u64);
            let span = |field: &str| -> Vec<u8> {
                match row[field].as_array().map(|a| a.iter().map(|v| v.as_u64().unwrap() as u8).collect::<Vec<_>>()) {
                    // The AK820 has neither colour nor direction.
                    None => vec![0],
                    Some(each) if field == "direction" => each,
                    Some(ends) => (ends[0]..=ends[1]).collect(),
                }
            };
            for brightness in span("brightness") {
                for &speed in &span("speed") {
                    for &direction in &span("direction") {
                        for &color in &span("colour") {
                            let light = Light { effect: mode, brightness, speed, reversed: direction == 1, color };
                            let mut w = effect_packet(board, light);
                            if board.dialect() == Dialect::Ff02 && w[SPEED_AT] != speed - 1 {
                                assert_eq!((name, mode, speed, w[SPEED_AT]), ("a036-web", 7, 3, 3));
                                w[SPEED_AT] = speed - 1;
                                other_speed += 1;
                            }
                            assert!(matches!(check(board, &w), Ok(Packet::Effect(l)) if l.effect == mode));
                            part.update(&w[1..]);
                            whole.update(&w[1..]);
                            in_row += 1;
                            all.insert(w);
                        }
                    }
                }
            }
            assert_eq!(Some(in_row), row["count"].as_u64(), "{name} effect {mode}");
            assert_eq!(hex(&part.finalize()), text(row, "sha256"), "{name} effect {mode}");
            count += in_row;
        }
        assert_eq!(Some(count), set["count"].as_u64(), "{name}");
        assert_eq!(hex(&whole.finalize()), text(set, "sha256"), "{name}");
    }
    (other_speed, all)
}

/// Every packet the guard takes for an effect of `board`, found by trying
/// each value its menu can hold, and one more on every side.
fn all_that_pass(board: Board) -> HashSet<Vec<u8>> {
    let mut passing = HashSet::new();
    let mut w = effect_packet(board, Light::FACTORY);
    let first = if board.dialect() == Dialect::Ff02 { EFFECT_AT } else { 3 };
    let knobs: &[(u8, u8)] = if board.dialect() == Dialect::Ff02 { &[(0, 2), (0, 8)] } else { &[(0, 0), (0, 0)] };
    for effect in 0..=32 {
        for brightness in 0..=5 {
            for speed in 0..=5 {
                for direction in knobs[0].0..=knobs[0].1 {
                    for color in knobs[1].0..=knobs[1].1 {
                        w[first..first + 5].copy_from_slice(&[effect, brightness, speed, direction, color]);
                        if matches!(check(board, &w), Ok(Packet::Effect(_))) {
                            passing.insert(w.clone());
                        }
                    }
                }
            }
        }
    }
    passing
}

#[test]
fn every_light_of_the_makers_tools_comes_out_byte_for_byte() {
    let file = effects();
    let (other_speed, golden) = compare_sets(&file, None);
    assert_eq!(other_speed, 40, "the steady light: 5 brightnesses, 8 colours");

    // The guard takes the AK820 MAX's two sets and nothing else, and the
    // AK108 V2's one.
    let max = all_that_pass(Board::Ak820Max);
    assert_eq!(Some(max.len() as u64), file["both_a036"]["in either"].as_u64());
    assert!(max.is_subset(&golden));
    let v2 = all_that_pass(Board::Ak108V2);
    assert_eq!(v2.len(), 3490);
    assert!(v2.is_subset(&golden));
}

#[test]
fn every_light_of_the_ak820_comes_out_byte_for_byte() {
    let file = load(include_str!("golden/shinetek-6e81-effects.json"));
    let (other_speed, golden) = compare_sets(&file, Some("6e81-web"));
    assert_eq!((other_speed, golden.len()), (0, 455));
    assert_eq!(all_that_pass(Board::Ak820), golden);
    for row in rows(&file, "edges") {
        let light = Light {
            effect: byte(row, "mode"),
            brightness: byte(row, "brightness"),
            speed: byte(row, "speed"),
            reversed: false,
            color: 0,
        };
        assert_eq!(effect_packet(Board::Ak820, light), wire(Board::Ak820, text(row, "hex")), "{row}");
    }
    for row in rows(&file, "must_not_pass") {
        assert!(check(Board::Ak820, &wire(Board::Ak820, text(row, "hex"))).is_err(), "{row}");
    }
}

#[test]
fn the_first_and_last_light_of_every_effect_are_as_written_down() {
    for row in rows(&effects(), "edges") {
        let board = board_of(text(row, "set"));
        let light = Light {
            effect: byte(row, "mode"),
            brightness: byte(row, "brightness"),
            speed: byte(row, "speed"),
            reversed: byte(row, "direction") == 1,
            color: byte(row, "colour"),
        };
        let golden = wire(board, text(row, "hex"));
        assert!(matches!(check(board, &golden), Ok(Packet::Effect(l)) if l.effect == light.effect), "{row}");
        let mut ours = effect_packet(board, light);
        if text(row, "set") == "a036-web" && light.effect == 7 {
            assert_eq!((ours[SPEED_AT], golden[SPEED_AT]), (3, 2));
            ours[SPEED_AT] = 2;
        }
        assert_eq!(ours, golden, "{row}");
    }
}

#[test]
fn what_must_not_pass_does_not() {
    let file = effects();
    for row in rows(&file, "must_not_pass") {
        for name in text(row, "for").split(", ") {
            let board = board_of(name);
            assert!(check(board, &wire(board, text(row, "hex"))).is_err(), "{name}: {row}");
        }
    }
}

/// `ours` against a golden sequence: the same packets in the same number and
/// order, and no silence shorter than the maker's.
fn same_steps(id: &str, ours: &[Step], golden: &[(Vec<u8>, u64)]) {
    assert_eq!(ours.len(), golden.len(), "{id}");
    for (i, (step, (packet, wait))) in ours.iter().zip(golden).enumerate() {
        assert_eq!(step.wire, *packet, "{id}, packet {i}");
        assert!(u64::from(step.pause_ms) >= *wait, "{id}, packet {i}: {} ms, the maker {wait}", step.pause_ms);
    }
}

/// A golden sequence, its colours as this code sends them: 254 at most, and
/// black where the board has no LED.
fn steps_of(row: &Value, board: Board) -> Vec<(Vec<u8>, u64)> {
    let packets = rows(row, "steps").iter().map(|step| {
        let mut w = wire(board, text(step, "hex"));
        let part = [cmd::LIVE_PARTS, cmd::PAINT_PARTS].iter().find_map(|all| all.iter().position(|&c| c == w[5]));
        if let Some(part) = part {
            for (i, rgb) in w[6..60].chunks_exact_mut(3).enumerate() {
                let there = board.hid((part * 18 + i) as u8).is_some();
                rgb.iter_mut().for_each(|c| *c = if there { (*c).min(MAX_LEVEL) } else { 0 });
            }
        }
        (w, step["wait_ms"].as_u64().expect("a wait"))
    });
    packets.collect()
}

/// A picture by its name, on the LEDs `board` has.
fn picture(file: &Value, name: &str, board: Board) -> Vec<(u8, Rgb)> {
    let all: Vec<(u8, Rgb)> = if name == "every-led" {
        (0..LEDS as u8).map(|i| (i, [i, 255 - i, (37 * usize::from(i) + 11) as u8])).collect()
    } else {
        let row = rows(file, "pictures").iter().find(|p| text(p, "picture") == name).expect("the picture");
        let leds = row["leds"].as_array().expect("its LEDs");
        let number = |led: &Value, i: usize| led[i].as_u64().expect("a number") as u8;
        leds.iter().map(|l| (number(l, 0), [number(l, 1), number(l, 2), number(l, 3)])).collect()
    };
    all.into_iter().filter(|&(led, _)| board.hid(led).is_some()).collect()
}

#[test]
fn painting_and_live_light_go_out_as_the_makers_tools_send_them() {
    let file = load(include_str!("golden/shinetek-ff02-paint-live.json"));
    let mut seen = 0;
    for row in rows(&file, "sequences") {
        let id = text(row, "id");
        let board = board_of(id);
        let golden = steps_of(row, board);
        let input = &row["in"];
        let mut talk = Talk::new(board);
        let passes = golden.iter().try_for_each(|(w, _)| talk.pass(w).map(|_| ()));
        if let Some(name) = input["picture"].as_str() {
            let ours = paint::store(board, &picture(&file, name, board)).unwrap();
            if id.starts_with("a036-web-") {
                // The page's: ours without the switch before it. The guard
                // wants that first.
                same_steps(id, &ours[1..], &golden);
                assert!(matches!(passes, Err(Blocked::Order(..))), "{id}");
            } else if id.starts_with("a036-windows-paint-and-save-") {
                same_steps(id, &ours, &golden);
                assert_eq!(passes, Ok(()), "{id}");
            } else if id.starts_with("a036-windows-paint-") {
                // Shown, not yet saved.
                same_steps(id, &ours[..8], &golden);
                assert_eq!(passes, Ok(()), "{id}");
            } else {
                assert_eq!(passes, Ok(()), "{id}");
                let group = byte(input, "group");
                assert_eq!(golden[0].0[6], group);
                if group == 1 {
                    same_steps(id, &ours, &golden);
                }
            }
        } else {
            let before = &input["effect_before"];
            let back = Light {
                effect: byte(before, "mode"),
                brightness: byte(before, "brightness"),
                speed: byte(before, "speed"),
                reversed: byte(before, "direction") == 1,
                color: byte(before, "colour"),
            };
            let mut ours = live::start(board).unwrap();
            for name in rows(input, "pictures") {
                ours.extend(live::frame(board, &picture(&file, name.as_str().unwrap(), board)).unwrap());
            }
            ours.extend(light::set(board, back).unwrap());
            match id {
                "a036-web-live" => {
                    // The steady light again, by its other speed.
                    let last = ours.last_mut().unwrap();
                    assert_eq!((last.wire[EFFECT_AT], last.wire[SPEED_AT]), (6, 3));
                    last.wire[SPEED_AT] = 2;
                }
                "a143-web-live" => {}
                // Another way in, never sent: `07 15`, then `09`.
                "a036-windows-live" => {
                    assert_eq!(passes, Err(Blocked::Values(cmd::EFFECT)));
                    assert_eq!(check(board, &golden[1].0), Err(Blocked::Command(0x09)));
                    // Its frames and its way back are the same.
                    same_steps(id, &ours[1..], &golden[2..]);
                    seen += 1;
                    continue;
                }
                other => panic!("{other} is not looked at"),
            }
            same_steps(id, &ours, &golden);
            assert_eq!(passes, Ok(()), "{id}");
        }
        seen += 1;
    }
    assert_eq!(seen, 16);
}

#[test]
fn the_other_07_packets_are_known_one_by_one() {
    for row in rows(&effects(), "special") {
        let id = text(row, "id");
        let board = board_of(id);
        let golden = steps_of(row, board);
        match id {
            "a036-web-live-start" | "a143-web-live-start" => same_steps(id, &live::start(board).unwrap(), &golden),
            "a036-windows-own-colours-start" => same_steps(id, &paint::store(board, &[]).unwrap()[..2], &golden),
            // Light off, which no keyboard was seen to obey, and the Windows
            // program's live light: refused, every packet.
            "a036-web-off" | "a143-web-off" | "a036-windows-live-start" => {
                assert!(golden.iter().all(|(w, _)| check(board, w).is_err()), "{id}");
            }
            other => panic!("{other} is not looked at"),
        }
    }
}

#[test]
fn every_board_has_its_lamps_where_the_lists_have_them() {
    let file = load(include_str!("golden/shinetek-ff02-paint-live.json"));
    let pairs = rows(&rows(&file, "led_of_key")[0], "led_hid");
    assert_eq!(pairs.len(), LEDS);
    for pair in pairs {
        let (led, hid) = (pair[0].as_u64().unwrap() as u8, pair[1].as_u64().unwrap() as u8);
        assert_eq!(Board::Ak108V2.hid(led), Some(hid), "LED {led}");
        for board in [Board::Ak820Max, Board::Ak820] {
            assert!(board.hid(led).is_none_or(|ours| ours == hid), "{board:?} LED {led}");
        }
    }
}

#[test]
fn keys_go_out_as_written_down_and_the_fn_layer_stays_shut() {
    let file = load(include_str!("golden/shinetek-ff02-keys-macros.json"));
    for row in rows(&file, "keys") {
        let (key, code) = (byte(&row["in"], "key"), byte(&row["in"], "becomes"));
        for board in [Board::Ak820Max, Board::Ak108V2] {
            let golden = wire(board, text(row, "hex"));
            if byte(&row["in"], "layer") == 1 {
                assert_eq!(check(board, &golden), Err(Blocked::Values(cmd::KEY)));
                continue;
            }
            assert_eq!(check(board, &golden), Ok(Packet::Key { key, code }));
            let wait = row["wait_ms"].as_u64().unwrap();
            same_steps(text(row, "what"), &keys::assign(board, key, code).unwrap(), &[(golden.clone(), wait)]);
            if key == code {
                assert_eq!(keys::reset(board, key).unwrap()[0].wire, golden);
            }
        }
    }
}

/// The packets of a macro as one of the makers' tools sends them, if it is
/// written down.
fn macro_packets(row: &Value, tool: &str, board: Board) -> Option<Vec<Vec<u8>>> {
    Some(row[tool].as_array()?.iter().map(|p| wire(board, p.as_str().expect("a packet"))).collect())
}

/// Whether a conversation takes all of them, one after the other.
fn goes_through(board: Board, packets: &[Vec<u8>]) -> bool {
    let mut talk = Talk::new(board);
    packets.iter().all(|w| talk.pass(w).is_ok())
}

#[test]
fn macros_go_out_as_the_pages_send_them() {
    let file = load(include_str!("golden/shinetek-ff02-keys-macros.json"));
    let key = |key, down, wait_ms| MacroKey { key, down, wait_ms };
    // The long ones are written down as a rule.
    let letters = |n: u8| (0..n).flat_map(|i| [true, false].map(|down| key(4 + i % 26, down, 50))).collect::<Vec<_>>();
    let mut compared = 0;
    for row in rows(&file, "macros") {
        let id = text(row, "id");
        let (on, times) = (byte(&row["in"], "key"), byte(&row["in"], "times"));
        for board in [Board::Ak820Max, Board::Ak108V2] {
            let page = macro_packets(row, "web", board).expect("the page's packets");
            // The mouse, the Fn layer, a macro that does nothing, and one
            // whose last key stays down.
            if ["mouse", "fn-layer", "no-events", "first-packet-full"].contains(&id) {
                assert_eq!(check(board, &page[0]), Err(Blocked::Values(cmd::MACRO)), "{id}");
                continue;
            }
            assert!(goes_through(board, &page), "{id}");
            assert!(macro_packets(row, "windows", board).is_none_or(|w| goes_through(board, &w)), "{id}");
            let steps = match id {
                "into-second-packet" => letters(13),
                "sixty-events" => letters(30),
                "sixty-two-events" => letters(31),
                _ => {
                    let event = |e: &Value| {
                        let code = u8::try_from(e[0].as_u64().expect("a code")).expect("a byte");
                        key(code, e[2] == "press", u32::try_from(e[3].as_u64().expect("a wait")).expect("a wait"))
                    };
                    rows(&row["in"], "events").iter().map(event).collect()
                }
            };
            let ours = macros::assign(board, on, times, &steps);
            if id == "sixty-two-events" {
                assert_eq!(ours, Err(CodecError::MacroSteps(62)));
                continue;
            }
            let golden: Vec<_> = page.into_iter().map(|w| (w, 20)).collect();
            same_steps(id, &ours.unwrap(), &golden);
            compared += 1;
        }
    }
    assert_eq!(compared, 2 * 6);
}

/// The pages send a shortcut as a macro that presses its keys one by one and
/// lets go of them the other way round. The app has no shortcuts on these
/// keyboards yet; the guard takes them for the macros they are.
#[test]
fn a_shortcut_is_a_macro() {
    let file = load(include_str!("golden/shinetek-ff02-keys-macros.json"));
    for row in rows(&file, "shortcuts") {
        let (on, modifiers, code) = (byte(&row["in"], "key"), byte(&row["in"], "modifiers"), byte(&row["in"], "code"));
        let wait_ms = u32::from(byte(&row["in"], "wait_ms_inside"));
        let mut held: Vec<u8> = (0..4).filter(|bit| modifiers & (1 << bit) != 0).map(|bit| 0xE0 + bit).collect();
        held.push(code);
        let down = held.iter().map(|&key| MacroKey { key, down: true, wait_ms });
        let up = held.iter().rev().map(|&key| MacroKey { key, down: false, wait_ms });
        let steps: Vec<_> = down.chain(up).collect();
        let board = if text(row, "id").starts_with("a036") { Board::Ak820Max } else { Board::Ak108V2 };
        let golden: Vec<_> = macro_packets(row, "web", board).unwrap().into_iter().map(|w| (w, 20)).collect();
        same_steps(text(row, "id"), &macros::assign(board, on, 1, &steps).unwrap(), &golden);
    }
}

/// Every key of a board with every code there is: what passes is the list of
/// what the maker's tools offer, and a key's own code.
#[test]
fn a_key_becomes_what_the_makers_lists_have_and_nothing_else() {
    /// Screen brighter and darker: on AJAZZ's pages only, and not sure there.
    const LEFT_OUT: [u8; 2] = [0xFA, 0xFC];
    let file = load(include_str!("golden/shinetek-ff02-key-targets.json"));
    let listed: HashSet<u8> = rows(&file, "targets").iter().map(|r| byte(r, "code")).collect();
    assert_eq!(listed.len(), 126);
    for (board, id) in [(Board::Ak820Max, "a036"), (Board::Ak108V2, "a143")] {
        for (_, key) in board.leds().filter(|&(_, hid)| hid != kb_protocol::shinetek::FN_KEY) {
            for code in 0..=u8::MAX {
                let offered = listed.contains(&code) && !LEFT_OUT.contains(&code);
                let ours = keys::assign(board, key, code);
                assert_eq!(ours.is_ok(), offered || code == key, "{board:?} {key:02X} to {code:02X}");
                if let Ok(steps) = ours {
                    assert_eq!(check(board, &steps[0].wire), Ok(Packet::Key { key, code }));
                }
            }
        }
        for row in rows(&file, "targets") {
            let (code, golden) = (byte(row, "code"), wire(board, text(row, "hex")));
            if LEFT_OUT.contains(&code) {
                assert_eq!(check(board, &golden), Err(Blocked::Values(cmd::KEY)), "{row}");
            } else {
                assert_eq!(keys::assign(board, 0x04, code).unwrap()[0].wire, golden, "{row}");
            }
        }
        for row in rows(&file, "must_not_pass") {
            assert!(check(board, &wire(board, text(row, "hex"))).is_err(), "{board:?}: {row}");
        }
        // The board's own keys, which no other key may become.
        for row in rows(&file, "own_code_only") {
            let (code, golden) = (byte(row, "code"), wire(board, text(row, "hex")));
            let its_own = text(row, "board") == id;
            assert_eq!(check(board, &golden).is_ok(), its_own, "{board:?}: {row}");
            assert_eq!(board.hid(byte(row, "led")) == Some(code), its_own, "{board:?}: {row}");
        }
        // The lamps without a key.
        let row = rows(&file, "leds").iter().find(|r| text(r, "board") == id).expect("the board's lamps");
        let bare = row["without_a_key"].as_array().expect("a list");
        let bare: HashSet<u8> = bare.iter().map(|n| n.as_u64().unwrap() as u8).collect();
        let ours: HashSet<u8> = (0..LEDS as u8).filter(|&led| board.hid(led).is_none()).collect();
        assert_eq!(ours, bare, "{board:?}");
        assert_eq!(board.hid(byte(row, "fn_led")), Some(kb_protocol::shinetek::FN_KEY));
    }
}

#[test]
fn reads_go_out_as_written_down() {
    let file = load(include_str!("golden/shinetek-reads.json"));
    for row in rows(&file, "reads") {
        let id = text(row, "id");
        if id == "6e81-version" {
            // Not a packet: a feature report that is only read.
            assert_eq!(byte(row, "feature_report"), kb_protocol::shinetek::FF01_REPORT_ID);
            continue;
        }
        for board in [Board::Ak820Max, Board::Ak108V2] {
            let ours = match id.strip_prefix("live-colours-") {
                Some(part) => live::read_request(board, part.parse().unwrap()),
                None => status::request(board),
            };
            let golden = wire(board, text(row, "hex"));
            assert_eq!(ours.unwrap(), golden, "{id}");
            assert!(check(board, &golden).unwrap().is_read());
        }
    }
}

/// What a real AK820 MAX (and a sister board, the Attack Shark X98, from the
/// maker's own program) was seen to take.
#[test]
fn packets_seen_on_real_keyboards_pass() {
    let board = Board::Ak820Max;
    let file = load(include_str!("golden/shinetek-seen-on-keyboards.json"));
    let (mut lights, mut painted) = (0, 0);
    for row in rows(&file, "a036").iter().chain(rows(&file, "x98_effects")) {
        let golden = wire(board, text(row, "hex"));
        match check(board, &golden) {
            Ok(Packet::Effect(light)) => {
                lights += 1;
                // Written again it is the same packet, but for the steady
                // light as the page sends it.
                if row["in_windows_set"] == true || light.effect != 7 {
                    assert_eq!(effect_packet(board, light), golden, "{row}");
                }
            }
            Ok(Packet::PaintMode) => painted += 1,
            other => panic!("{other:?}: {row}"),
        }
    }
    assert_eq!((lights, painted), (31 + 12, 1));
    for row in rows(&file, "a036_other") {
        let Some(hex) = row["hex"].as_str() else { continue };
        let known = check(board, &wire(board, hex));
        // `10` swaps the F row and the media keys: not sent here.
        assert_eq!(known.is_ok(), text(row, "what") == "status" || text(row, "what").contains("picture"), "{row}");
    }
}

/// A key's code as the file of the AK820's key table writes it.
fn code(row: &Value, name: &str) -> u8 {
    u8::from_str_radix(text(row, name), 16).expect("a code")
}

fn changed(row: &Value) -> BTreeMap<u8, u8> {
    rows(row, "in").iter().map(|k| (code(k, "key"), code(k, "becomes"))).collect()
}

/// Keys, each with what it becomes.
type Changes = Vec<(u8, u8)>;

/// That file was made before this code, from AJAZZ's page, in two ways (by
/// hand, and with every number lifted from the page's text), but by the same
/// hand that wrote this code.
#[test]
fn the_ak820s_key_table_goes_out_as_its_page_sends_it() {
    let board = Board::Ak820;
    let file = load(include_str!("golden/shinetek-6e81-keys.json"));
    let codes = |list: &str| rows(&file, list).iter().map(|k| code(k, "code")).collect::<Vec<_>>();
    let (sources, targets) = (codes("keys"), codes("targets"));
    assert_eq!(table::SOURCES.to_vec(), sources);
    assert_eq!((0..=255).filter(|&c| table::is_target(c)).collect::<HashSet<u8>>(), targets.iter().copied().collect());
    assert!(codes("on_the_page_but_not_for_us").into_iter().all(|c| !table::is_target(c)));
    assert_eq!(file["most"].as_u64(), Some(table::MOST as u64));

    // The empty table, packet by packet, with its silences.
    let empty = table::write(board, &BTreeMap::new()).unwrap();
    let golden: Vec<(Vec<u8>, u64)> = rows(&file["empty"], "packets")
        .iter()
        .map(|p| (wire(board, text(p, "hex")), p["wait_ms"].as_u64().unwrap()))
        .collect();
    same_steps("the empty table", &empty, &golden);

    let sha = |steps: &[Step]| {
        let mut all = Sha256::new();
        steps.iter().for_each(|s| all.update(&s.wire[1..]));
        hex(&all.finalize())
    };
    for row in rows(&file, "cases") {
        let steps = table::write(board, &changed(row)).unwrap();
        assert_eq!(hex(&steps[19].wire[1..]), text(row, "packet_20"), "{}", row["case"]);
        assert_eq!(sha(&steps), text(row, "all_21_sha256"), "{}", row["case"]);
    }
    for row in rows(&file, "refuse") {
        assert!(table::write(board, &changed(row)).is_err(), "{row}");
    }

    // Every key with everything it can become, and eighty full tables.
    let one = sources.iter().flat_map(|&k| targets.iter().filter(move |&&t| t != k).map(move |&t| vec![(k, t)]));
    let twelve = (0..80).map(|k| (0..12).map(|i| (sources[(k + i) % 80], targets[(12 * k + 7 * i) % 104])).collect());
    let sets: [(&str, Vec<Changes>); 2] = [("one key", one.collect()), ("twelve keys", twelve.collect())];
    for ((name, tables), set) in sets.into_iter().zip(rows(&file, "sets")) {
        assert_eq!((name, Some(tables.len() as u64)), (text(set, "set"), set["count"].as_u64()));
        let keys: Vec<Step> = tables
            .into_iter()
            .map(|t| {
                let steps = table::write(board, &t.into_iter().collect()).unwrap();
                assert!(steps.iter().enumerate().all(|(n, s)| n == 19 || *s == empty[n]), "only packet 20 differs");
                assert!(matches!(check(board, &steps[19].wire), Ok(Packet::Table(table::Part::Keys(1..=12)))));
                steps[19].clone()
            })
            .collect();
        assert_eq!(sha(&keys), text(set, "sha256"), "{name}");
    }

    for row in rows(&file, "must_not_pass") {
        assert!(check(board, &wire(board, text(row, "hex"))).is_err(), "{row}");
    }
    let close = table::close(board).unwrap();
    assert_eq!(close.wire, wire(board, text(&file["when_it_stalls"], "first")));
    // The packets are the AK820's alone.
    for other in [Board::Ak820Max, Board::Ak108V2] {
        assert!(empty.iter().all(|s| check(other, &s.wire).is_err()));
    }
}
