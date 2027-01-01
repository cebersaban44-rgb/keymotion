//! Where the keys are, as the keyboard itself told, for the model's drawing
//! (`kb_devices::drawn`).

use super::{check_drawing, SparkSnapshot, System};
use kb_devices::drawn::{Told, ToldKey};
use kb_devices::{Knob, Rect};
use kb_protocol::sonix::keymap::FN_USAGE;
use kb_protocol::spark::keymap::Code;
use kb_protocol::spark::layout::{Place, Shape};
use kb_protocol::spark::CELLS;

/// The name a factory code gives a key: its HID usage, the vendor's for Fn,
/// or 0. The codes as they are now say nothing about what is printed on a
/// key.
fn usage(code: Code) -> u8 {
    match code.0 {
        0x0004..=0x00E7 => code.0 as u8,
        0xF101..=0xF103 => FN_USAGE,
        _ => 0,
    }
}

fn rect(p: Place) -> Rect {
    let units = |quarters: u8| f32::from(quarters) / 4.0;
    // The ISO Enter is drawn by its lower half, which is as high as the
    // whole and a quarter key narrower.
    let inset = u8::from(p.shape == Shape::IsoEnter);
    Rect { x: units(p.x + inset), y: units(p.y), w: units(p.shape.width() - inset), h: units(p.shape.height()) }
}

/// What the keyboard told of its looks; `None` when it makes no sense, or on
/// an old protocol that can't tell what its keys were made for.
pub fn told(s: &SparkSnapshot) -> Option<Told> {
    if !check_drawing(s).is_empty() {
        return None;
    }
    let mut out = Told::default();
    for cell in 0..CELLS as u8 {
        let Some(p) = s.place(cell) else { continue };
        let place = rect(p);
        match p.shape {
            Shape::Knob => out.knob = Some(Knob { x: place.x, y: place.y, d: place.w }),
            Shape::Screen(_) => out.screen = Some(place),
            _ => {
                let hid = usage(s.factory_code(System::Windows, 0, cell)?);
                out.keys.push(ToldKey { led: cell, hid, place });
            }
        }
    }
    Some(out)
}
