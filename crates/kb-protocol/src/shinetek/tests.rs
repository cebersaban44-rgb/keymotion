//! The family's bytes against what the makers' tools and a real keyboard
//! sent, and the guard over every packet that can be counted.

use super::guard::{check, Blocked, Packet, Talk, FOREIGN, NEVER};
use super::light::{Colors, Light, RAINBOW};
use super::macros::MacroKey;
use super::status::{Event, Link, Shown, Status};
use super::*;

const FF02: [Board; 2] = [Board::Ak820Max, Board::Ak108V2];

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

/// An `FF02` packet from its bytes after the frame.
fn packet(s: &str) -> Vec<u8> {
    let b = hex(s);
    wire(b[0], &b[1..])
}

/// A status report from its bytes after the command.
fn report(s: &str) -> Vec<u8> {
    let mut r = vec![0u8; REPORT_LEN];
    r[..4].copy_from_slice(&MAGIC);
    r[4] = cmd::STATUS;
    for (b, v) in r[5..].iter_mut().zip(hex(s)) {
        *b = v;
    }
    r
}

/// Every light a board's effects allow, each once.
fn lights(board: Board) -> Vec<Light> {
    let mut all = Vec::new();
    for e in board.effects() {
        for brightness in 1..=5 {
            for speed in if e.speed { 1..=5 } else { 3..=3 } {
                for &reversed in if e.direction { &[false, true][..] } else { &[false] } {
                    for color in if e.colors == Colors::None { 7..=7 } else { 0..=7 } {
                        let light = Light { effect: e.effect, brightness, speed, reversed, color };
                        all.push(light.fitted(board).unwrap());
                    }
                }
            }
        }
    }
    all
}

#[test]
fn boards_are_told_apart_by_their_exact_ids() {
    for board in Board::ALL {
        assert_eq!(Board::from_usb(VID, board.pid()), Some(board));
    }
    // A sister with the same collection and frame (AK820 V2), the receiver,
    // another vendor's keyboard under the same product id.
    for (vid, pid) in [(VID, 0xA128), (VID, 0x8FFF), (VID, 0x9605), (0x0C45, 0xA036), (0x258A, 0x010C)] {
        assert_eq!(Board::from_usb(vid, pid), None, "{vid:04X}:{pid:04X}");
    }
}

#[test]
fn every_board_has_the_keys_its_page_draws() {
    let count = |b: Board| b.leds().count();
    assert_eq!((count(Board::Ak820Max), count(Board::Ak108V2), count(Board::Ak820)), (82, 108, 81));
    // Esc, F1, the space bar and the right arrow, on all three.
    for board in Board::ALL {
        for (led, hid) in [(15, 0x29), (14, 0x3A), (94, 0x2C), (101, 0x4F), (97, FN_KEY)] {
            assert_eq!(board.hid(led), Some(hid));
        }
        // No key twice.
        let mut keys: Vec<u8> = board.leds().map(|(_, hid)| hid).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), count(board));
        assert_eq!(board.hid(108), None);
        assert_eq!(board.hid(255), None);
    }
    // Delete: LED 43, not on the AK820. The number pad: only on the AK108 V2.
    assert_eq!(Board::ALL.map(|b| b.hid(43)), [Some(0x4C), Some(0x4C), None]);
    assert_eq!(Board::ALL.map(|b| b.hid(38)), [None, Some(0x61), None]);
}

#[test]
fn an_effect_is_sent_as_the_page_sends_it() {
    let light = Light { effect: 4, brightness: 5, speed: 2, reversed: false, color: 6 };
    let steps = light::set(Board::Ak820Max, light).unwrap();
    assert_eq!(steps, [Step { wire: packet("07 03 04 01 00 06"), pause_ms: 50 }]);
    // The AK108 V2's page sends it twice.
    let steps = light::set(Board::Ak108V2, light).unwrap();
    let wire = packet("07 03 04 01 00 06");
    assert_eq!(steps, [Step { wire: wire.clone(), pause_ms: 50 }, Step { wire, pause_ms: 10 }]);
    // The AK820 has neither colour nor direction, and its own frame.
    let mut wire = hex("07 FF FF 03 04 01");
    wire.resize(64, 0);
    assert_eq!(light::set(Board::Ak820, light).unwrap(), [Step { wire, pause_ms: 100 }]);
    // Fixed values where the tool shows no knob: rainbow, forwards, and for
    // the steady light the speed each board's tool sends.
    let plain = Light { effect: 2, brightness: 1, speed: 1, reversed: true, color: 3 };
    assert_eq!(light::set(Board::Ak820Max, plain).unwrap()[0].wire, packet("07 01 00 00 00 07"));
    let still = Light { effect: 7, brightness: 5, speed: 5, reversed: true, color: 2 };
    assert_eq!(light::set(Board::Ak820Max, still).unwrap()[0].wire, packet("07 06 04 03 00 02"));
    assert_eq!(light::set(Board::Ak108V2, still).unwrap()[0].wire, packet("07 06 04 02 00 02"));
    // The Windows program's direction, on the effects it offers it for.
    let back = Light { effect: 1, brightness: 5, speed: 3, reversed: true, color: 1 };
    assert_eq!(light::set(Board::Ak820Max, back).unwrap()[0].wire, packet("07 00 04 02 01 01"));
    assert_eq!(light::set(Board::Ak108V2, back).unwrap()[0].wire, packet("07 00 04 02 00 01"));
}

#[test]
fn a_light_off_the_boards_menu_is_refused() {
    let ok = Light::FACTORY;
    for (board, light) in [
        // Not on the AK820 MAX: 10, 13, 14, 20; on no board: 0, 21, 128.
        (Board::Ak820Max, Light { effect: 10, ..ok }),
        (Board::Ak820Max, Light { effect: 20, ..ok }),
        (Board::Ak108V2, Light { effect: 21, ..ok }),
        (Board::Ak108V2, Light { effect: 128, ..ok }),
        (Board::Ak820, Light { effect: 2, ..ok }),
        (Board::Ak820, Light { effect: 0, ..ok }),
        (Board::Ak820Max, Light { brightness: 0, ..ok }),
        (Board::Ak820Max, Light { brightness: 6, ..ok }),
        (Board::Ak820Max, Light { speed: 0, ..ok }),
        (Board::Ak108V2, Light { speed: 6, ..ok }),
        (Board::Ak108V2, Light { color: 8, ..ok }),
    ] {
        assert!(light::set(board, light).is_err(), "{board:?} {light:?}");
    }
}

/// What the makers' tools can send, counted from their menus: AJAZZ's pages
/// 2690 (AK820 MAX), 3490 (AK108 V2) and 455 (AK820) packets, the AK820
/// MAX's Windows program 3690, of which 2650 are the page's too.
#[test]
fn the_menus_hold_as_many_lights_as_the_makers_tools() {
    let max = lights(Board::Ak820Max);
    assert_eq!(max.iter().filter(|l| !l.reversed).count(), 2690);
    assert_eq!(max.len(), 3690);
    assert_eq!(lights(Board::Ak108V2).len(), 3490);
    assert_eq!(lights(Board::Ak820).len(), 455);
    for board in Board::ALL {
        for light in lights(board) {
            let steps = light::set(board, light).unwrap();
            assert_eq!(steps.len(), usize::from(board.repeats()));
            for step in &steps {
                assert_eq!(check(board, &step.wire), Ok(Packet::Effect(light)));
            }
        }
    }
}

/// The guard over `07`: every effect byte with every combination of values
/// in and around the menu lets through exactly the makers' packets.
#[test]
fn no_other_effect_packet_passes() {
    let values = [0, 1, 2, 3, 4, 5, 6, 7, 8, 0x7F, 0x80, 0xAA, 0xFF];
    // AK820 MAX: the page's 2690 and the Windows program's 1040 others, and
    // two that open something: the painted colours and the live mode.
    for (board, lights, opens) in [
        (Board::Ak820Max, 3730, vec!["07 17 04 03 00 07", "07 AA 00 00 00 00"]),
        (Board::Ak108V2, 3490, vec!["07 7F 04 02 00 07"]),
    ] {
        let (mut effects, mut others) = (0, Vec::new());
        let mut w = wire(cmd::EFFECT, &[]);
        for effect in 0..=255 {
            for b in values {
                for s in values {
                    for d in values {
                        for c in values {
                            w[6..11].copy_from_slice(&[effect, b, s, d, c]);
                            match check(board, &w) {
                                Ok(Packet::Effect(_)) => effects += 1,
                                Ok(Packet::LiveStart | Packet::PaintMode) => others.push(w.clone()),
                                Ok(other) => panic!("{other:?}"),
                                Err(e) => assert_eq!(e, Blocked::Values(cmd::EFFECT)),
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(effects, lights, "{board:?}");
        assert_eq!(others, opens.into_iter().map(packet).collect::<Vec<_>>(), "{board:?}");
    }
    // The other dialect has three bytes: the whole space.
    let mut passed = 0;
    let mut w = vec![0u8; FF01_WIRE_LEN];
    w[..3].copy_from_slice(&[7, 0xFF, 0xFF]);
    for effect in 0..=255 {
        for brightness in 0..=255 {
            for speed in 0..=255 {
                w[3..6].copy_from_slice(&[effect, brightness, speed]);
                passed += u32::from(check(Board::Ak820, &w).is_ok());
            }
        }
    }
    assert_eq!(passed, 455);
}

/// Any two of the five bytes over their whole range, the others as the
/// page sends them: nothing passes but the lights and the two packets that
/// open something.
#[test]
fn no_pair_of_effect_bytes_opens_a_way_around() {
    for board in FF02 {
        let known: std::collections::HashSet<Vec<u8>> = lights(board)
            .into_iter()
            .map(|l| light::set(board, l).unwrap().remove(0).wire)
            .chain(live::start(board).unwrap().into_iter().map(|s| s.wire))
            // The switch to the painted colours, where the board has one.
            .chain(paint::mode_data(board).map(|data| wire(cmd::EFFECT, &data)))
            // The steady light at its page's fixed speed.
            .chain((0..5).flat_map(|b| (0..=7).map(move |c| wire(cmd::EFFECT, &[6, b, 2, 0, c]))))
            .collect();
        for (one, two) in (0..5).flat_map(|a| (a + 1..5).map(move |b| (a, b))) {
            let mut w = packet("07 00 04 02 00 07");
            for a in 0..=255 {
                for b in 0..=255 {
                    w[6 + one] = a;
                    w[6 + two] = b;
                    if check(board, &w).is_ok() {
                        assert!(known.contains(&w), "{board:?} {:02X?}", &w[5..11]);
                    }
                }
            }
        }
    }
}

/// All 256 commands, with no data and with data every allowed command
/// would take: only the allow-list passes.
#[test]
fn every_other_command_is_refused() {
    for board in FF02 {
        let mut allowed = Vec::new();
        for command in 0..=255u8 {
            let mut any = false;
            for data in ["", "F0", "00 04 02 00 07", "01", "01 4E 48", "01 4E 01 02 04 05 04 85"] {
                any |= check(board, &wire(command, &hex(data))).is_ok();
            }
            if any {
                allowed.push(command);
            } else {
                assert_eq!(check(board, &wire(command, &[])), Err(Blocked::Command(command)));
            }
        }
        let mut list = cmd::MACRO_PARTS.to_vec();
        list.extend([cmd::KEY, cmd::EFFECT, cmd::SAVE_PAINT, cmd::PAINT, cmd::STATUS, cmd::READ_COLORS]);
        list.extend(cmd::LIVE_PARTS);
        list.extend(cmd::PAINT_PARTS);
        assert_eq!(allowed, list);
        for (command, why) in NEVER {
            assert!(!allowed.contains(&command), "0x{command:02X} {why}");
        }
    }
}

/// `04`: every layer, key and new key there is.
#[test]
fn only_the_base_layers_own_keys_can_be_changed() {
    for (board, keys) in [(Board::Ak820Max, 81), (Board::Ak108V2, 107)] {
        let mut passed = 0u32;
        let mut w = wire(cmd::KEY, &[]);
        for layer in 0..=255 {
            for key in 0..=255 {
                for code in 0..=255 {
                    w[6..9].copy_from_slice(&[layer, key, code]);
                    if let Ok(p) = check(board, &w) {
                        assert_eq!((layer, p), (1, Packet::Key { key, code }));
                        assert!(key != FN_KEY && code != 0);
                        passed += 1;
                    }
                }
            }
        }
        // 106 keys of the keyboard picture and 18 media keys for each, and
        // the AK108 V2's four extra keys back to themselves.
        let own = if board == Board::Ak108V2 { 4 } else { 0 };
        assert_eq!(passed, keys * 124 + own, "{board:?}");
    }
}

#[test]
fn a_key_is_changed_and_given_back_as_the_page_does_it() {
    for board in FF02 {
        // Page Down becomes Pause, and Page Down again.
        let changed = keys::assign(board, 0x4E, 0x48).unwrap();
        assert_eq!(changed, [Step { wire: packet("04 01 4E 48"), pause_ms: 200 }]);
        assert_eq!(keys::reset(board, 0x4E).unwrap()[0].wire, packet("04 01 4E 4E"));
        // Volume up, by the maker's number.
        assert_eq!(keys::assign(board, 0x4E, 0xEA).unwrap()[0].wire, packet("04 01 4E EA"));
        assert_eq!(keys::assign(board, FN_KEY, 0x04), Err(CodecError::Key(FN_KEY)));
        assert_eq!(keys::assign(board, 0x4E, 0x00), Err(CodecError::Target(0x00)));
        assert_eq!(keys::assign(board, 0x4E, FN_KEY), Err(CodecError::Target(FN_KEY)));
    }
    // F13 is on neither keyboard; the number pad's 1 is on one.
    assert_eq!(keys::assign(Board::Ak820Max, 0x68, 0x04), Err(CodecError::Key(0x68)));
    assert_eq!(keys::assign(Board::Ak820Max, 0x59, 0x04), Err(CodecError::Key(0x59)));
    assert!(keys::assign(Board::Ak108V2, 0x59, 0x04).is_ok());
    // The AK820 only takes all its keys at once.
    assert!(matches!(keys::assign(Board::Ak820, 0x4E, 0x48), Err(CodecError::Unsupported(_))));
}

/// The commands with one data byte or none: that byte's whole range.
#[test]
fn reads_and_brackets_take_only_their_own_values() {
    for (board, tables) in [(Board::Ak820Max, vec![0u8]), (Board::Ak108V2, vec![1, 2, 3])] {
        let passing =
            |command: u8| -> Vec<u8> { (0..=255).filter(|&v| check(board, &wire(command, &[v])).is_ok()).collect() };
        assert_eq!(passing(cmd::STATUS), [0]);
        assert_eq!(passing(cmd::SAVE_PAINT), [0]);
        assert_eq!(passing(cmd::READ_COLORS), cmd::LIVE_PARTS);
        assert_eq!(passing(cmd::PAINT), tables);
    }
}

/// One packet of every kind.
fn samples(board: Board) -> Vec<Vec<u8>> {
    let all: Vec<(u8, Rgb)> = board.leds().map(|(led, _)| (led, [led, 254, 1])).collect();
    let mut wires: Vec<Vec<u8>> = light::set(board, Light::FACTORY).unwrap().into_iter().map(|s| s.wire).collect();
    if board.dialect() == Dialect::Ff02 {
        wires.push(status::request(board).unwrap());
        wires.extend((0..6).map(|part| live::read_request(board, part).unwrap()));
        let steps = [
            live::start(board).unwrap(),
            live::frame(board, &all).unwrap(),
            paint::store(board, &all).unwrap(),
            keys::reset(board, 0x4E).unwrap(),
            macros::assign(board, 0x4E, 1, &typed(0x04, 30)).unwrap(),
        ];
        wires.extend(steps.into_iter().flatten().map(|s| s.wire));
    }
    wires
}

#[test]
fn nothing_may_follow_a_packets_own_bytes() {
    for board in Board::ALL {
        for good in samples(board) {
            check(board, &good).unwrap();
            // Live or stored colours, or a macro: 54 bytes of data.
            let full = good.len() == WIRE_LEN && (good[5] >= 0xF0 || cmd::MACRO_PARTS.contains(&good[5]));
            // The first byte that is always zero.
            let from = match (board.dialect(), good[good.len().min(5)]) {
                (Dialect::Ff01, _) => 6,
                _ if full => 60,
                (_, cmd::STATUS | cmd::SAVE_PAINT) => 6,
                (_, cmd::READ_COLORS | cmd::PAINT) => 7,
                (_, cmd::KEY) => 9,
                _ => 11,
            };
            for at in from..good.len() {
                for v in 1..=255 {
                    let mut bad = good.clone();
                    bad[at] = v;
                    assert!(matches!(check(board, &bad), Err(Blocked::Trailing(_))), "{board:?} byte {at} = {v:02X}");
                }
            }
            // Neither shorter nor longer, and no other start.
            for len in [0, 1, 32, good.len() - 1, good.len() + 1, 128] {
                let mut bad = good.clone();
                bad.resize(len, 0);
                assert!(matches!(check(board, &bad), Err(Blocked::Length { .. })), "{len} bytes");
            }
            for at in 0..if board.dialect() == Dialect::Ff02 { 5 } else { 3 } {
                for v in 0..=255 {
                    let mut bad = good.clone();
                    bad[at] = v;
                    assert_eq!(check(board, &bad).is_ok(), v == good[at], "{board:?} byte {at} = {v:02X}");
                }
            }
        }
    }
}

#[test]
fn a_forgotten_command_byte_is_not_an_empty_packet() {
    for board in FF02 {
        // Command 00 writes a macro, and passes only as the start of one.
        // Here the other commands' data behind it, and behind nothing else.
        assert_eq!(check(board, &wire(0, &[])), Err(Blocked::Values(0)));
        for good in samples(board).iter().filter(|w| !cmd::MACRO_PARTS.contains(&w[5])) {
            assert_eq!(check(board, &wire(0, &good[6..60])), Err(Blocked::Values(0)), "{good:02X?}");
        }
        // The report ID forgotten: every byte one to the left.
        let mut shifted = status::request(board).unwrap();
        shifted.rotate_left(1);
        assert_eq!(check(board, &shifted), Err(Blocked::Frame));
        assert_eq!(check(board, &[0u8; WIRE_LEN]), Err(Blocked::Frame));
    }
    assert_eq!(check(Board::Ak820, &[0u8; FF01_WIRE_LEN]), Err(Blocked::Frame));
}

#[test]
fn no_board_takes_another_dialects_packets() {
    for board in Board::ALL {
        for start in FOREIGN {
            for len in [FF01_WIRE_LEN, WIRE_LEN] {
                let mut w = start.to_vec();
                w.resize(len, 0);
                assert!(check(board, &w).is_err());
                w[start.len()..].fill(0xAA);
                assert!(check(board, &w).is_err());
            }
        }
        // The "AA" and "04 xx" families' reads and writes.
        for start in ["00 AA 10 30", "00 AA 22 38", "00 AA 23 10", "00 04 18", "00 04 F5", "00 04 02"] {
            let mut w = hex(start);
            w.resize(board.dialect().wire_len(), 0);
            assert_eq!(check(board, &w), Err(Blocked::Frame));
        }
    }
    for good in samples(Board::Ak820) {
        assert!(FF02.iter().all(|&b| check(b, &good).is_err()));
    }
    for good in samples(Board::Ak820Max) {
        assert!(check(Board::Ak820, &good).is_err());
    }
}

/// Packets a real AK820 MAX (firmware 0x0030) took in another project's
/// hands on 2026-10-18, its owner confirming each light: all 16 effects,
/// all 5 brightnesses, all 8 colours, and the one that switches to the
/// painted ones.
#[test]
fn lights_seen_on_a_real_ak820_max_pass() {
    let seen = [
        "00 04 02 00 07",
        "00 04 02 01 07",
        "01 04 02 00 07",
        "02 04 02 00 07",
        "03 04 02 00 07",
        "04 04 02 00 07",
        "05 04 02 00 07",
        "06 00 03 00 06",
        "06 01 03 00 06",
        "06 02 03 00 06",
        "06 03 03 00 06",
        "06 04 02 00 07",
        "06 04 03 00 00",
        "06 04 03 00 01",
        "06 04 03 00 02",
        "06 04 03 00 03",
        "06 04 03 00 04",
        "06 04 03 00 05",
        "06 04 03 00 06",
        "06 04 03 00 07",
        "07 04 00 00 02",
        "07 04 02 00 07",
        "07 04 04 00 02",
        "08 04 02 00 07",
        "0A 04 02 00 07",
        "0B 04 02 00 07",
        "0E 04 02 00 07",
        "0F 04 02 00 07",
        "10 04 02 00 07",
        "11 04 02 00 07",
        "12 04 02 00 07",
    ];
    for s in seen {
        let w = wire(cmd::EFFECT, &hex(s));
        assert!(matches!(check(Board::Ak820Max, &w), Ok(Packet::Effect(_))), "{s}");
    }
    let painted = packet("07 17 04 03 00 07");
    assert_eq!(check(Board::Ak820Max, &painted), Ok(Packet::PaintMode));
    assert!(check(Board::Ak108V2, &painted).is_err());
    // Followed by these: `0B`, a part of colours.
    assert!(check(Board::Ak820Max, &packet("0B")).is_ok());
    let part = packet("F6 00 00 00 00 00 00 00 00 00 B4 4B");
    assert_eq!(check(Board::Ak820Max, &part), Ok(Packet::PaintPart(0)));
}

#[test]
fn a_status_report_is_read() {
    let full = report("55 03 01 1A 2C A0 36 00 37");
    let s = Status::parse(Board::Ak820Max, &full).unwrap();
    assert_eq!((s.battery, s.link, s.charge), (Some(85), Link::Cable, 1));
    assert_eq!((s.ids, s.firmware), (Some((VID, 0xA036)), Some(0x0037)));
    assert_eq!((s.event, s.shown), (Event::None, None));
    assert!(s.is_from(Board::Ak820Max) && !s.is_from(Board::Ak108V2));
    // Firmware that stops after the battery.
    let short = report("42 01");
    let s = Status::parse(Board::Ak820Max, &short).unwrap();
    assert_eq!((s.battery, s.link, s.ids, s.firmware), (Some(66), Link::Receiver, None, None));
    assert!(s.is_from(Board::Ak820Max));
    // Over 100 percent means nothing; a receiver without its keyboard.
    let s = Status::parse(Board::Ak820Max, &report("FF 00")).unwrap();
    assert_eq!((s.battery, s.link), (None, Link::Away));
    // Not a status: another command, another frame, too short.
    let mut other = full.clone();
    other[4] = cmd::READ_COLORS;
    assert_eq!(Status::parse(Board::Ak820Max, &other), None);
    assert_eq!(Status::parse(Board::Ak820Max, &full[..63]), None);
    assert_eq!(Status::parse(Board::Ak820, &full), None);
    assert!(status::request(Board::Ak820).is_err());
    assert_eq!(status::request(Board::Ak820Max).unwrap(), packet("0E"));
}

#[test]
fn the_ak820s_version_is_read() {
    assert_eq!(status::ff01_version(&hex("07 00 08 00 00")), Some(0x0008));
    assert_eq!(status::ff01_version(&hex("07 01 0A")), Some(0x010A));
    for none in ["", "07", "07 00", "07 00 00 05", "00 07 00 08"] {
        assert_eq!(status::ff01_version(&hex(none)), None, "{none}");
    }
}

/// The reported light and the packet that sets it have their bytes in a
/// different order: a report copied over as it is sets something else.
#[test]
fn a_reported_light_goes_back_in_the_packets_own_order() {
    let head = "64 03 00 1A 2C A0 36 00 37";
    // Effect 4, colour 2 (blue), brightness 5, speed 1, forwards.
    let r = report(&format!("{head} 03 02 04 00 00 01"));
    let s = Status::parse(Board::Ak820Max, &r).unwrap();
    let light = Light { effect: 4, brightness: 5, speed: 1, reversed: false, color: 2 };
    assert_eq!((s.event, s.shown), (Event::LightChanged, Some(Shown::Effect(light))));
    let back = &light::set(Board::Ak820Max, light).unwrap()[0].wire;
    assert_eq!(*back, packet("07 03 04 00 00 02"));
    assert_ne!(back[6..11], r[14..19]);
    // Every light there is comes back as itself.
    for light in lights(Board::Ak820Max) {
        let mut r = report(head);
        r[14..20].copy_from_slice(&[
            light.effect - 1,
            light.color,
            light.brightness - 1,
            light.speed - 1,
            u8::from(light.reversed),
            1,
        ]);
        let s = Status::parse(Board::Ak820Max, &r).unwrap();
        assert_eq!(s.shown, Some(Shown::Effect(light)));
    }
}

#[test]
fn a_light_is_taken_only_from_a_report_that_says_it_changed() {
    let with = |tail: &str| report(&format!("64 03 00 1A 2C A0 36 00 37 {tail}"));
    let max = |tail: &str| Status::parse(Board::Ak820Max, &with(tail)).unwrap();
    assert_eq!(max("03 02 04 00 00 00").shown, None);
    assert_eq!((max("03 02 04 00 00 AA").event, max("03 02 04 00 00 AA").shown), (Event::FactoryReset, None));
    assert_eq!(max("03 02 04 00 00 02").event, Event::Other(2));
    // The painted colours, and bytes no menu has.
    for own in ["13", "14", "17"] {
        assert_eq!(max(&format!("{own} 04 03 00 07 01")).shown, Some(Shown::Painted), "{own}");
    }
    assert_eq!(max("09 02 04 00 00 01").shown, Some(Shown::Unknown([9, 2, 4, 0, 0])), "effect 10");
    assert_eq!(max("03 02 05 00 00 01").shown, Some(Shown::Unknown([3, 2, 5, 0, 0])), "brightness 6");
    assert_eq!(max("03 08 04 00 00 01").shown, Some(Shown::Unknown([3, 8, 4, 0, 0])), "colour 8");
    assert_eq!(max("FF FF FF FF FF 01").shown, Some(Shown::Unknown([0xFF; 5])));
    // A knob the effect lacks may hold anything.
    let light = Light { effect: 2, brightness: 5, speed: 1, reversed: false, color: RAINBOW };
    assert_eq!(max("01 00 04 00 01 01").shown, Some(Shown::Effect(light)));
    // The live mode says so too; the page doesn't take it for a light.
    assert_eq!(max("AA 00 00 00 00 01").shown, Some(Shown::Live));
    // The AK108 V2's tool never reads these bytes, 19 included: nor do we.
    for event in ["00", "01", "02", "AA"] {
        let r = report(&format!("64 03 00 1A 2C A1 43 00 29 03 02 04 00 00 {event}"));
        let s = Status::parse(Board::Ak108V2, &r).unwrap();
        assert_eq!((s.battery, s.event, s.shown), (Some(100), Event::None, None), "{event}");
    }
}

#[test]
fn a_frame_is_six_parts_and_never_reaches_the_stored_colours() {
    for board in FF02 {
        // Esc red, the right arrow green, everything else dark.
        let steps = live::frame(board, &[(15, [255, 0, 0]), (101, [0, 128, 0])]).unwrap();
        assert_eq!(steps.iter().map(|s| s.wire[5]).collect::<Vec<_>>(), cmd::LIVE_PARTS);
        assert!(steps.iter().all(|s| s.pause_ms >= 3 && s.wire.len() == WIRE_LEN));
        // LED 15 is the 16th colour of part 0; 101 the 12th of part 5.
        assert_eq!(steps[0].wire[6 + 45..6 + 48], [254, 0, 0]);
        assert_eq!(steps[5].wire[6 + 33..6 + 36], [0, 128, 0]);
        let lit: usize = steps.iter().map(|s| s.wire[6..].iter().filter(|&&b| b != 0).count()).sum();
        assert_eq!(lit, 2);
        // The full table fits exactly: no seventh part exists.
        assert_eq!(live::PARTS, 6);
        assert!(live::read_request(board, 6).is_err());
        assert_eq!(live::frame(board, &[(108, [1, 1, 1])]), Err(CodecError::Led(108)));
    }
    assert!(live::frame(Board::Ak820, &[]).is_err());
    assert!(live::start(Board::Ak820).is_err());
    // No command is both.
    assert!(cmd::LIVE_PARTS.iter().all(|c| !cmd::PAINT_PARTS.contains(c)));
}

#[test]
fn colours_stay_on_the_boards_own_leds() {
    // LED 0 is the AK108 V2's Pause key; the AK820 MAX has none there.
    let mut w = wire(cmd::LIVE_PARTS[0], &[9]);
    assert_eq!(check(Board::Ak820Max, &w), Err(Blocked::Values(0xF0)));
    assert_eq!(check(Board::Ak108V2, &w), Ok(Packet::LivePart(0)));
    // The highest value sent is 254.
    w[6] = 255;
    assert_eq!(check(Board::Ak108V2, &w), Err(Blocked::Values(0xF0)));
}

#[test]
fn the_live_mode_opens_as_each_page_opens_it() {
    let max = live::start(Board::Ak820Max).unwrap();
    assert_eq!(max, [Step { wire: packet("07 AA 00 00 00 00"), pause_ms: 50 }]);
    let v2: Vec<_> = live::start(Board::Ak108V2).unwrap();
    let wire = packet("07 7F 04 02 00 07");
    assert_eq!(v2, [Step { wire: wire.clone(), pause_ms: 50 }, Step { wire, pause_ms: 10 }]);
    // Neither board takes the other's.
    assert!(check(Board::Ak108V2, &max[0].wire).is_err());
    assert!(check(Board::Ak820Max, &v2[0].wire).is_err());
}

#[test]
fn painted_colours_are_sent_as_each_board_s_tool_sends_them() {
    let commands = |board| -> Vec<(u8, u32)> {
        paint::store(board, &[(15, [9, 8, 7])]).unwrap().iter().map(|s| (s.wire[5], s.pause_ms)).collect()
    };
    let pass = [(0x0B, 10), (0xF6, 3), (0xF7, 3), (0xF8, 3), (0xF9, 3), (0xFA, 3), (0xFB, 3)];
    // The Windows program's "own colours" first.
    let mut max = vec![(0x07, 50)];
    max.extend(pass);
    max.push((0x0A, 10));
    assert_eq!(commands(Board::Ak820Max), max);
    // Everything but the last twice, 0.1 s apart.
    let mut v2 = pass.to_vec();
    v2[6].1 = 103;
    v2.extend(pass);
    v2.push((0x0A, 10));
    assert_eq!(commands(Board::Ak108V2), v2);
    let sent = |board: Board, at: usize| paint::store(board, &[]).unwrap().remove(at).wire;
    assert_eq!(sent(Board::Ak820Max, 0), packet("07 17 04 03 00 07"));
    // The AK108 V2's first table of three; the AK820 MAX has one, number 0.
    assert_eq!(sent(Board::Ak820Max, 1), packet("0B 00"));
    assert_eq!(sent(Board::Ak108V2, 0), packet("0B 01"));
    assert!(paint::store(Board::Ak820, &[]).is_err());
}

#[test]
fn colours_shown_are_read_part_by_part() {
    assert_eq!(live::read_request(Board::Ak820Max, 2).unwrap(), packet("12 F2"));
    let mut r = vec![0u8; REPORT_LEN];
    r[..5].copy_from_slice(&hex("AA 55 CC 33 12"));
    assert_eq!(live::parse_part(&r), Some([[0; 3]; 18]), "a dark keyboard is an answer too");
    r[5..8].copy_from_slice(&[1, 2, 3]);
    r[56..59].copy_from_slice(&[7, 8, 9]);
    let colors = live::parse_part(&r).unwrap();
    assert_eq!((colors[0], colors[1], colors[17]), ([1, 2, 3], [0; 3], [7, 8, 9]));
    // What the page takes for "no data".
    assert_eq!(live::parse_part(&[0u8; REPORT_LEN]), None);
    assert_eq!(live::parse_part(&report("64 03")), None);
}

/// Send a sequence through one conversation.
fn say(talk: &mut Talk, steps: &[Step]) -> Result<(), Blocked> {
    steps.iter().try_for_each(|s| talk.pass(&s.wire).map(|_| ()))
}

#[test]
fn whole_sequences_pass_in_their_own_order() {
    for board in FF02 {
        let mut talk = Talk::new(board);
        let status = status::request(board).unwrap();
        talk.pass(&status).unwrap();
        for part in 0..6 {
            talk.pass(&live::read_request(board, part).unwrap()).unwrap();
        }
        say(&mut talk, &keys::assign(board, 0x4E, 0x48).unwrap()).unwrap();
        say(&mut talk, &paint::store(board, &[(15, [1, 2, 3])]).unwrap()).unwrap();
        say(&mut talk, &live::start(board).unwrap()).unwrap();
        assert!(talk.is_live());
        for _ in 0..3 {
            say(&mut talk, &live::frame(board, &[(15, [1, 2, 3])]).unwrap()).unwrap();
            talk.pass(&status).unwrap();
        }
        say(&mut talk, &light::set(board, Light::FACTORY).unwrap()).unwrap();
        assert!(!talk.is_live());
    }
}

#[test]
fn packets_out_of_their_order_are_refused() {
    let order = |r: Result<Packet, Blocked>| assert!(matches!(r, Err(Blocked::Order(..))), "{r:?}");
    for board in FF02 {
        let frame: Vec<_> = live::frame(board, &[]).unwrap().into_iter().map(|s| s.wire).collect();
        let mut paint: Vec<_> = paint::store(board, &[]).unwrap().into_iter().map(|s| s.wire).collect();
        // What goes before the colours, on the board that has it.
        let mode = (board == Board::Ak820Max).then(|| paint.remove(0));
        let save = paint.last().unwrap().clone();
        let key = keys::reset(board, 0x4E).unwrap().remove(0).wire;
        let read = live::read_request(board, 0).unwrap();
        let status = status::request(board).unwrap();
        let start = live::start(board).unwrap();

        // No frame before the live mode is open, in full.
        let mut talk = Talk::new(board);
        order(talk.pass(&frame[0]));
        for step in &start[..start.len() - 1] {
            talk.pass(&step.wire).unwrap();
            order(talk.pass(&frame[0]));
        }
        talk.pass(&start[start.len() - 1].wire).unwrap();
        // Opened once more than the maker does; a part left out.
        order(talk.pass(&start[0].wire));
        order(talk.pass(&frame[1]));
        talk.pass(&frame[0]).unwrap();
        order(talk.pass(&frame[2]));
        talk.pass(&frame[1]).unwrap();
        // A frame given up starts over.
        talk.pass(&frame[0]).unwrap();
        // Nothing is stored, changed or read while it runs.
        for w in [&paint[0], &paint[1], &save, &key, &read, &start[0].wire] {
            order(talk.pass(w));
        }
        // An effect closes it.
        say(&mut talk, &light::set(board, Light::FACTORY).unwrap()).unwrap();
        order(talk.pass(&frame[2]));
        order(talk.pass(&frame[0]));

        // Stored colours: opened, in order, closed when complete.
        order(talk.pass(&paint[1]));
        order(talk.pass(&save));
        if let Some(mode) = &mode {
            order(talk.pass(&paint[0]));
            talk.pass(mode).unwrap();
            for w in [mode, &paint[1], &save, &status, &key, &read, &frame[0], &start[0].wire] {
                order(talk.pass(w));
            }
        }
        talk.pass(&paint[0]).unwrap();
        order(talk.pass(&paint[0]));
        order(talk.pass(&paint[2]));
        order(talk.pass(&save));
        for w in &paint[1..7] {
            for other in [&status, &key, &read, &frame[0], &start[0].wire] {
                order(talk.pass(other));
            }
            talk.pass(w).unwrap();
        }
        order(talk.pass(&paint[6]));
        if board.repeats() == 2 {
            order(talk.pass(&save));
            // The second pass goes into the same table.
            order(talk.pass(&packet("0B 02")));
            for w in &paint[7..14] {
                talk.pass(w).unwrap();
            }
        }
        order(talk.pass(&paint[0]));
        talk.pass(&save).unwrap();
        order(talk.pass(&save));
        // A sequence given up ends with an effect.
        if let Some(mode) = &mode {
            talk.pass(mode).unwrap();
        }
        talk.pass(&paint[0]).unwrap();
        say(&mut talk, &light::set(board, Light::FACTORY).unwrap()).unwrap();
        order(talk.pass(&paint[1]));
        talk.pass(&key).unwrap();
    }
}

/// What a connection before this one left open is closed by an effect, and
/// by nothing else.
#[test]
fn after_something_was_left_open_only_questions_and_an_effect_pass() {
    for board in FF02 {
        for good in samples(board) {
            let mut talk = Talk::after_unfinished(board);
            let packet = check(board, &good).unwrap();
            let free = packet.is_read() || matches!(packet, Packet::Effect(_));
            assert_eq!(talk.pass(&good).is_ok(), free, "{packet:?}");
        }
        let mut talk = Talk::after_unfinished(board);
        talk.pass(&status::request(board).unwrap()).unwrap();
        let key = keys::reset(board, 0x4E).unwrap();
        assert!(matches!(say(&mut talk, &key), Err(Blocked::Order(..))), "a question closes nothing");
        say(&mut talk, &light::set(board, Light::FACTORY).unwrap()).unwrap();
        say(&mut talk, &key).unwrap();
        // The keyboard can leave the live mode by itself.
        say(&mut talk, &live::start(board).unwrap()).unwrap();
        talk.live_ended();
        let frame = live::frame(board, &[]).unwrap();
        assert!(!talk.is_live() && matches!(say(&mut talk, &frame), Err(Blocked::Order(..))));
        // That says nothing about colours on their way.
        let paint = paint::store(board, &[]).unwrap();
        say(&mut talk, &paint[..3]).unwrap();
        talk.live_ended();
        say(&mut talk, &paint[3..]).unwrap();
    }
}

#[test]
fn the_ak820s_key_table_passes_whole_and_alone() {
    let board = Board::Ak820;
    let of = |keys: &[(u8, u8)]| table::write(board, &keys.iter().copied().collect()).unwrap();
    let (one, empty) = (of(&[(0x4E, 0x48)]), of(&[]));
    assert_eq!((one.len(), empty.len()), (21, 21));
    let light = light::set(board, lights(board)[0]).unwrap();
    let mut talk = Talk::new(board);
    for steps in [&one, &empty, &light, &one] {
        say(&mut talk, steps).unwrap();
    }
    // Stopped after any of its packets, nothing but the next one passes.
    for cut in 1..one.len() {
        let mut talk = Talk::new(board);
        say(&mut talk, &one[..cut]).unwrap();
        for (n, other) in one.iter().chain(&light).enumerate() {
            let next = other.wire == one[cut].wire;
            assert_eq!(talk.clone().pass(&other.wire).is_ok(), next, "packet {n} after {cut}");
        }
        // The next connection closes it first, once.
        let close = [table::close(board).unwrap()];
        let mut talk = Talk::after_cut_table(board);
        assert!(say(&mut talk.clone(), &one).is_err() && say(&mut talk.clone(), &light).is_err());
        say(&mut talk, &close).unwrap();
        assert!(say(&mut talk.clone(), &close).is_err());
        say(&mut talk, &one).unwrap();
    }
    // None of its packets means anything by itself but the first.
    for step in &one[1..] {
        assert!(Talk::new(board).pass(&step.wire).is_err());
    }
}

#[test]
fn the_key_table_takes_the_boards_own_keys() {
    let mut own: Vec<u8> = Board::Ak820.leds().map(|(_, key)| key).filter(|&k| k != FN_KEY).collect();
    let mut sources = table::SOURCES.to_vec();
    own.sort_unstable();
    sources.sort_unstable();
    assert_eq!(sources, own);
    assert!(table::SOURCES.iter().all(|&k| table::is_target(k)), "each can get its own back");
    // Power, the media keys, the mouse, the lights, Fn, nothing.
    for code in [0x66, 0xE8, 0xEA, 0xD0, 0xFA, FN_KEY, 0x00] {
        assert!(!table::is_target(code), "{code:02X}");
    }
    for board in FF02 {
        assert!(table::write(board, &Default::default()).is_err() && table::close(board).is_err());
    }
}

#[test]
fn no_byte_of_a_key_table_can_change_unnoticed() {
    let board = Board::Ak820;
    let steps = table::write(board, &[(0x4E, 0x48), (0x04, 0x05)].into_iter().collect()).unwrap();
    for (n, step) in steps.iter().enumerate() {
        for at in 0..step.wire.len() {
            for value in 0..=255u8 {
                let mut w = step.wire.clone();
                w[at] = value;
                let Ok(packet) = check(board, &w) else { continue };
                // Another key, or another thing it becomes, is another
                // table the page could send.
                let Packet::Table(part) = packet else { panic!("{packet:?}") };
                assert!(w == step.wire || (matches!(part, table::Part::Keys(2)) && n == 19), "{n} {at} {value:02X}");
            }
        }
    }
}

#[test]
fn the_ak820_only_hears_of_effects() {
    let mut talk = Talk::new(Board::Ak820);
    for light in lights(Board::Ak820) {
        say(&mut talk, &light::set(Board::Ak820, light).unwrap()).unwrap();
    }
    assert!(!talk.is_live());
    assert!(live::read_request(Board::Ak820, 0).is_err());
}

/// `n` keys from `first` on, each pressed and let go again after 50 ms.
fn typed(first: u8, n: u8) -> Vec<MacroKey> {
    let one = |i: u8| [true, false].map(|down| MacroKey { key: first + i % 26, down, wait_ms: 50 });
    (0..n).flat_map(one).collect()
}

/// The bytes of AJAZZ's pages for the same macro (read from both pages,
/// 2026-12-31; its Windows program sends the same but for uneven waits).
#[test]
fn a_macro_is_sent_as_the_pages_send_it() {
    let step = |key, down, wait_ms| MacroKey { key, down, wait_ms };
    let uneven = [step(0xE1, true, 34), step(0x04, true, 36), step(0x04, false, 437), step(0xE1, false, 2500)].to_vec();
    let letters = "04 05 04 85 05 05 05 85 06 05 06 85 07 05 07 85 08 05 08 85 09 05 09 85 0A 05 0A 85 0B 05 0B 85 \
                   0C 05 0C 85 0D 05 0D 85 0E 05 0E 85 0F 05 0F 85 10 05";
    let more = "10 85 11 05 11 85 12 05 12 85 13 05 13 85 14 05 14 85 15 05 15 85 16 05 16 85 17 05 17 85 \
                18 05 18 85 19 05 19 85 1A 05 1A 85 1B 05 1B 85 1C 05 1C 85 1D 05 1D 85";
    let cases = [
        (1, typed(0x04, 1), ["00 01 3E 01 02 04 05 04 85".to_string(), "01".into(), "02".into()]),
        (255, typed(0x04, 1), ["00 01 3E FF 02 04 05 04 85".into(), "01".into(), "02".into()]),
        (2, uneven, ["00 01 3E 02 04 E1 03 04 04 04 A9 E1 D9".into(), "01".into(), "02".into()]),
        (1, typed(0x04, 13), [format!("00 01 3E 01 1A {letters}"), "01 10 85".into(), "02".into()]),
        (
            1,
            typed(0x04, 30),
            [
                format!("00 01 3E 01 3C {letters}"),
                format!("01 {more}"),
                "02 04 05 04 85 05 05 05 85 06 05 06 85 07 05 07 85".into(),
            ],
        ),
    ];
    for board in FF02 {
        for (times, steps, sent) in &cases {
            let packets = macros::assign(board, 0x3E, *times, steps).unwrap();
            let wires: Vec<_> = packets.iter().map(|s| s.wire.clone()).collect();
            assert_eq!(wires, sent.each_ref().map(|s| packet(s)));
            assert_eq!(packets.iter().map(|s| s.pause_ms).collect::<Vec<_>>(), [20, 20, 200]);
            let mut talk = Talk::new(board);
            say(&mut talk, &packets).unwrap();
            // And the key is itself again.
            say(&mut talk, &keys::reset(board, 0x3E).unwrap()).unwrap();
            let block: Vec<u8> = wires.iter().flat_map(|w| w[6..60].to_vec()).collect();
            let (again, read) = macros::parse(&block).unwrap();
            let rounded = |s: &MacroKey| MacroKey { wait_ms: macros::rounded_ms(s.wait_ms).unwrap(), ..*s };
            assert_eq!((again, read), (*times, steps.iter().map(rounded).collect()));
        }
    }
}

#[test]
fn a_wait_is_counted_as_the_pages_count_it() {
    let byte = |ms| {
        let steps = [MacroKey { key: 4, down: true, wait_ms: ms }, MacroKey { key: 4, down: false, wait_ms: ms }];
        macros::assign(Board::Ak820Max, 0x4E, 1, &steps).map(|p| (p[0].wire[11], p[0].wire[13]))
    };
    for (ms, sent) in [
        (0, 0x01),
        (14, 0x01),
        (15, 0x02),
        (24, 0x02),
        (25, 0x03),
        (304, 0x1E),
        (305, 0x1F),
        (310, 0x1F),
        (311, 0x26),
        (324, 0x26),
        (325, 0x27),
        (1000, 0x34),
        (1524, 0x3E),
        (1525, 0x3F),
        (1550, 0x3F),
        (1551, 0x50),
        (1649, 0x50),
        (1650, 0x51),
        (3050, 0x5F),
        (3100, 0x5F),
        (3101, 0x63),
        (3499, 0x63),
        (3500, 0x64),
        (30499, 0x7E),
        (30500, 0x7F),
        (31000, 0x7F),
    ] {
        assert_eq!(byte(ms), Ok((sent, sent | 0x80)), "{ms} ms");
    }
    // The pages make 31 seconds of it and say nothing.
    assert_eq!(byte(31_001), Err(CodecError::MacroWait(31_001)));
}

/// A key left down would stay down on the computer.
#[test]
fn a_macro_lets_go_of_every_key() {
    let step = |key, down| MacroKey { key, down, wait_ms: 10 };
    let put = |board, steps: &[MacroKey]| macros::assign(board, 0x4E, 1, steps);
    for board in FF02 {
        for (steps, why) in [
            (vec![], CodecError::MacroSteps(0)),
            (typed(4, 31), CodecError::MacroSteps(62)),
            (vec![step(0xE0, true), step(4, true), step(4, false)], CodecError::MacroHolds(0xE0)),
            (vec![step(4, false)], CodecError::MacroLetsGo(4)),
            (vec![step(4, true), step(4, false), step(4, false)], CodecError::MacroLetsGo(4)),
            (vec![step(0xE9, true), step(0xE9, false)], CodecError::Target(0xE9)),
            (vec![step(FN_KEY, true), step(FN_KEY, false)], CodecError::Target(FN_KEY)),
            (vec![step(0, true), step(0, false)], CodecError::Target(0)),
        ] {
            assert_eq!(put(board, &steps), Err(why));
        }
        assert_eq!(macros::assign(board, FN_KEY, 1, &typed(4, 1)), Err(CodecError::Key(FN_KEY)));
        assert!(matches!(macros::assign(board, 0x4E, 0, &typed(4, 1)), Err(CodecError::Range { .. })));
    }
    assert!(matches!(put(Board::Ak820, &typed(4, 1)), Err(CodecError::Unsupported(_))));
}

/// The guard reads the macro itself: what the codec refuses doesn't pass
/// there either, in whichever part it shows.
#[test]
fn a_macro_that_is_none_does_not_pass() {
    for board in FF02 {
        for bad in [
            // No such layer, key, times or number of steps.
            "00 02 4E 01 02 04 05 04 85",
            "00 00 4E 01 02 04 05 04 85",
            "00 01 DF 01 02 04 05 04 85",
            "00 01 4E 00 02 04 05 04 85",
            "00 01 4E 01 00",
            "00 01 4E 01 3D 04 05 04 85",
            // Fewer steps than it says, or more.
            "00 01 4E 01 03 04 05 04 85",
            "00 01 4E 01 02 04 05 04 85 05 05",
            // No key, no wait; a key left down, or let go before.
            "00 01 4E 01 02 00 05 00 85",
            "00 01 4E 01 02 E9 05 E9 85",
            "00 01 4E 01 02 04 00 04 85",
            "00 01 4E 01 02 04 05 04 05",
            "00 01 4E 01 02 04 85 04 05",
        ] {
            assert_eq!(check(board, &packet(bad)), Err(Blocked::Values(0)), "{bad}");
        }
        for bad in ["01 00 05", "01 04 05 00 00 04 85", "02 E9 05", "02 04 00"] {
            assert!(matches!(check(board, &packet(bad)), Err(Blocked::Values(1 | 2))), "{bad}");
        }

        // What only shows once the parts are read together.
        let good: Vec<_> = macros::assign(board, 0x4E, 1, &typed(4, 30)).unwrap().into_iter().map(|s| s.wire).collect();
        let order = |r: Result<Packet, Blocked>| assert!(matches!(r, Err(Blocked::Order(..))), "{r:?}");
        let started = |parts: usize| {
            let mut talk = Talk::new(board);
            for w in &good[..parts] {
                talk.pass(w).unwrap();
            }
            talk
        };
        order(started(0).pass(&good[1]));
        order(started(1).pass(&good[0]));
        order(started(1).pass(&good[2]));
        order(started(2).pass(&good[1]));
        order(started(3).pass(&good[2]));
        // Nothing goes in between, the way out of everything else included.
        let rest = samples(board).into_iter().filter(|w| !cmd::MACRO_PARTS.contains(&w[5]));
        for other in rest {
            order(started(1).pass(&other));
            order(started(2).pass(&other));
        }
        // The last key is never let go; a step is missing; one too many.
        for last in
            ["02 04 05 04 85 05 05 05 85 06 05 06 85 07 05 07 05", "02 04 05 04 85 05 05 05 85 06 05 06 85 07 05"]
        {
            assert_eq!(started(2).pass(&packet(last)), Err(Blocked::Values(2)), "{last}");
        }
        let one_more = packet("02 04 05 04 85 05 05 05 85 06 05 06 85 07 05 07 85 08 05 08 85");
        assert_eq!(started(2).pass(&one_more), Err(Blocked::Values(2)));
    }
    for w in samples(Board::Ak820Max) {
        assert!(check(Board::Ak820, &w).is_err());
    }
}
