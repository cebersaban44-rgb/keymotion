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

/// A simulated `model`, read in full.
fn board(model: &'static kb_devices::Model) -> (Sim, AaKeyboard<SimPort>) {
    let usb = UsbIdentity { vid: model.modes[0].vid, pid: model.modes[0].pid, release: 0x0119 };
    let sim = Sim::listed(&model.id, usb);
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
        let (sim, mut k) = board(model);
        let info = k.device_info().unwrap();
        assert_eq!((info.tft_direction, info.tft_color_byte_order), (0, 0));
        send(&sim, &mut k, &picture(panel)).unwrap();
        let s = sim.state();
        assert_eq!((s.screen.len(), fingerprint(&s.screen)), (packets, print), "{w}×{h} ({})", model.id);
    }
}
