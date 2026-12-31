//! The bytes a screen gets, on every screen size of the makers' list.

use super::sim::{Sim, SimPort};
use super::*;
use kb_protocol::sonix::screen::{Frame, Panel};

/// Two frames told apart from each other, and each pixel from the next.
fn picture(panel: Panel) -> ScreenAnimation {
    let frame = |f: usize| {
        let (w, h) = panel.size();
        let px = (0..w * h).map(|i| (((i % w) * 7 + (i / w) * 131 + f * 977 + 0x1234) & 0xFFFF) as u16);
        Frame::on(panel, px.collect()).unwrap()
    };
    ScreenAnimation::new(vec![(frame(0), 25), (frame(1), 50)]).unwrap()
}

/// FNV-1a over every packet the screen got.
fn fingerprint(packets: &[Vec<u8>]) -> u64 {
    packets.iter().flatten().fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01B3))
}

/// The first keyboard of the list for every size of an "AA" screen.
fn one_of_each_size() -> Vec<(Panel, &'static kb_devices::Model)> {
    let mut out: Vec<(Panel, &'static kb_devices::Model)> = Vec::new();
    for m in kb_devices::catalogue().unwrap() {
        let Some(s) = m.screen.as_ref().filter(|_| m.protocol == kb_devices::Protocol::AjazzAa && m.listed()) else {
            continue;
        };
        let panel = Panel::new(s.width, s.height).unwrap();
        if out.iter().all(|(p, _)| *p != panel) {
            out.push((panel, m));
        }
    }
    out
}

/// A simulated `model` that reports `direction` and `order` for its screen
/// (bytes 28 and 35 of its device information), read in full.
fn board(model: &'static kb_devices::Model, direction: u8, order: u8) -> (Sim, AaKeyboard<SimPort>) {
    let usb = UsbIdentity { vid: model.modes[0].vid, pid: model.modes[0].pid, release: 0x0119 };
    let sim = Sim::listed(&model.id, usb);
    {
        let mut s = sim.state();
        s.info[28] = direction;
        s.info[35] = order;
    }
    let mut k = AaKeyboard::new(sim.command(), AaLayout::from_model(model).unwrap(), usb);
    k.set_settle(Duration::ZERO);
    k.read_all().unwrap();
    assert!(k.is_sane(), "{}: {:?}", model.id, k.sanity_reasons());
    (sim, k)
}

fn send(sim: &Sim, k: &mut AaKeyboard<SimPort>, anim: &ScreenAnimation) -> Result<AaScreenReport> {
    k.upload_screen(&mut sim.display(), anim, |_, _| {}, &AtomicBool::new(false))
}

/// What 1.4.2 sent for [`picture`] on every size, worked out from the format
/// by a separate program: width, height, packets, [`fingerprint`].
const AS_IN_1_4_2: [(u32, u32, usize, u64); 16] = [
    (80, 160, 13, 0x0941_C3F6_26E4_CD64),
    (96, 160, 16, 0x4A5B_7277_41EC_15E6),
    (128, 128, 17, 0xD937_CAC3_CE5F_0422),
    (135, 240, 32, 0x04A7_8600_959C_5055),
    (142, 428, 60, 0xD3D9_7904_86F8_6861),
    (150, 128, 19, 0x26BD_F737_81FD_F5F8),
    (160, 80, 13, 0xD7A7_A117_2986_8474),
    (160, 96, 16, 0x26DD_B9E5_CBA3_BF07),
    (172, 320, 54, 0xDFEC_C6C1_B138_6227),
    (220, 128, 28, 0x4F2E_73B8_5847_C0D1),
    (240, 135, 32, 0x408D_AB92_11DD_D918),
    (240, 240, 57, 0x4115_62CF_B91E_892B),
    (320, 170, 54, 0x92BA_E93C_418F_FB07),
    (320, 172, 54, 0x3771_300B_3FC2_34E1),
    (428, 142, 60, 0xAC14_BA9C_510F_58D8),
    (432, 172, 73, 0x303C_6973_E5A9_6E41),
];

#[test]
fn a_screen_that_reports_nothing_special_gets_the_bytes_it_always_got() {
    let sizes = one_of_each_size();
    for (w, h, packets, print) in AS_IN_1_4_2 {
        let panel = Panel::new(w, h).unwrap();
        let (_, model) = sizes.iter().find(|(p, _)| *p == panel).unwrap_or_else(|| panic!("no {w}×{h} on the list"));
        let (sim, mut k) = board(model, 0, 0);
        let info = k.device_info().unwrap();
        assert_eq!((info.tft_direction, info.tft_color_byte_order), (0, 0));
        send(&sim, &mut k, &picture(panel)).unwrap();
        let s = sim.state();
        assert_eq!((s.screen.len(), fingerprint(&s.screen)), (packets, print), "{w}×{h} ({})", model.id);
    }
}

/// The packets `anim` is, its pixels' high byte first or last: written out
/// here a second time, apart from the encoder.
fn packets_of(anim: &ScreenAnimation, high_first: bool) -> Vec<Vec<u8>> {
    let mut blob = vec![0xFF; 256];
    blob[..3].copy_from_slice(&[2, 25, 0]);
    for (frame, _) in anim.frames() {
        for p in frame.pixels() {
            let (high, low) = ((p >> 8) as u8, (p & 0xFF) as u8);
            blob.extend(if high_first { [high, low] } else { [low, high] });
        }
    }
    let total = blob.len().div_ceil(4096);
    let packet = |(i, part): (usize, &[u8])| {
        let mut p = vec![0xAA, 0x50, i as u8, 0, total as u8, 0, 0x50, 0x06];
        p.extend_from_slice(part);
        p.resize(4104, 0);
        p
    };
    blob.chunks(4096).enumerate().map(packet).collect()
}

/// Both colour orders, a screen as listed and one that stands the other way
/// round, on every size: the picture is of the size the screen has for its
/// user, and goes out row by row in it.
#[test]
fn every_known_format_on_every_size() {
    for (listed, model) in one_of_each_size() {
        for (direction, panel) in [(0, listed), (1, listed.turned())] {
            for order in [0, 1] {
                let (sim, mut k) = board(model, direction, order);
                let anim = picture(panel);
                send(&sim, &mut k, &anim).unwrap();
                let s = sim.state();
                assert!(s.screen == packets_of(&anim, order == 1), "{}: {direction}, {order}", model.id);
            }
        }
    }
}

/// Bytes nobody can tell the meaning of: nothing leaves the computer, on the
/// screen's channel or the other one, and the keyboard is as usable as before.
#[test]
fn an_unknown_format_gets_no_picture() {
    let (panel, model) = one_of_each_size().into_iter().find(|(p, _)| *p == Panel::AK980).unwrap();
    for (direction, order) in [(2, 0), (0, 2), (1, 0xFF), (254, 1), (90, 0), (3, 3)] {
        let (sim, mut k) = board(model, direction, order);
        let before = sim.state().packets.len();
        for anim in [picture(panel), picture(panel.turned())] {
            let e = send(&sim, &mut k, &anim).unwrap_err();
            assert!(matches!(e, AaError::UnknownFormat(f) if (f.direction, f.order) == (direction, order)), "{e}");
            assert!(!e.needs_reopen());
        }
        let s = sim.state();
        assert!(s.screen.is_empty());
        assert_eq!(s.packets.len(), before);
        drop(s);
        k.read_effect().unwrap();
    }
}

/// A picture made for the listed size would come out as stripes on a screen
/// that stands the other way round, and the other way about.
#[test]
fn a_picture_of_another_size_is_refused() {
    for (listed, model) in one_of_each_size() {
        for (direction, wrong) in [(0, listed.turned()), (1, listed)] {
            if listed == listed.turned() {
                continue;
            }
            let (sim, mut k) = board(model, direction, 0);
            let e = send(&sim, &mut k, &picture(wrong)).unwrap_err();
            assert!(matches!(e, AaError::OtherScreen { .. }), "{}: {e}", model.id);
            assert!(e.to_string().starts_with("the picture is for a screen of another size"), "{e}");
            assert!(sim.state().screen.is_empty());
        }
    }
}
