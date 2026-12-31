//! Drawing the icon beside the clock (tray.rs): the app's icon, with one
//! dot at a time. Green at the bottom right: Keymotion has something to
//! tell. Amber at the top right: the keyboard's battery is low, which comes
//! first, as it needs doing today. What it is, the tooltip and the menu say.
//!
//! Two dots at once hid the K at 16 pixels, and an icon drawn at 32 pixels
//! blurred when Windows made it smaller. So it is drawn at the very size
//! Windows shows it at (16 pixels at 100 %, 20 at 125 %, 24 at 150 %, 32 at
//! 200 %), with the dot on whole pixels and a gap around it that shows the
//! taskbar, light or dark.

use tauri::image::Image;

/// The app's icon, larger than any size it is shown at.
const SOURCE: Image<'static> = tauri::include_image!("icons/128x128.png");

/// The app's green (`--ok`).
const NEWS: [u8; 3] = [0x5f, 0xd3, 0x9a];
/// The app's warning amber (`--warn`).
const BATTERY: [u8; 3] = [0xfc, 0xb3, 0x4d];

/// What the icon's dot says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Dot {
    #[default]
    None,
    /// Something to tell: a new version, or an unread message.
    News,
    /// The keyboard's battery is low.
    Battery,
}

/// The icon at `size` × `size` pixels with `dot`.
pub fn draw(size: u32, dot: Dot) -> Image<'static> {
    let size = size.clamp(8, SOURCE.width());
    let mut rgba = scaled(SOURCE.rgba(), SOURCE.width(), size);
    match dot {
        Dot::None => {}
        Dot::News => add_dot(&mut rgba, size, false, NEWS),
        Dot::Battery => add_dot(&mut rgba, size, true, BATTERY),
    }
    Image::new_owned(rgba, size, size)
}

/// A square picture (`from` pixels a side) at `size` a side, smaller: each
/// pixel is the average of the area it covers.
fn scaled(rgba: &[u8], from: u32, size: u32) -> Vec<u8> {
    let step = f64::from(from) / f64::from(size);
    // The source's pixels that target pixel `n` covers, and how much of each.
    let covers = |n: u32| {
        let (start, end) = (f64::from(n) * step, f64::from(n + 1) * step);
        (start as u32..(end.ceil() as u32).min(from))
            .map(move |p| (p, end.min(f64::from(p + 1)) - start.max(f64::from(p))))
    };
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            // Colours count by their opacity: a clear pixel has none.
            let (mut color, mut alpha) = ([0.0; 3], 0.0);
            for (row, tall) in covers(y) {
                for (column, wide) in covers(x) {
                    let at = ((row * from + column) * 4) as usize;
                    let Some(p) = rgba.get(at..at + 4) else { continue };
                    let opaque = f64::from(p[3]) * tall * wide;
                    alpha += opaque;
                    for (sum, value) in color.iter_mut().zip(p) {
                        *sum += f64::from(*value) * opaque;
                    }
                }
            }
            let shade = |sum: f64| if alpha > 0.0 { (sum / alpha).round() as u8 } else { 0 };
            out.extend(color.map(shade));
            out.push((alpha / (step * step)).round() as u8);
        }
    }
    out
}

/// A dot in the bottom-right corner (`top`: the top-right one), two fifths
/// of the icon across, and a gap around it.
fn add_dot(rgba: &mut [u8], size: u32, top: bool, color: [u8; 3]) {
    let across = (f64::from(size) * 0.41).round();
    let radius = across / 2.0;
    let gap = f64::from((size / 16).max(1));
    let (cx, cy) = (f64::from(size) - radius, if top { radius } else { f64::from(size) - radius });
    for y in 0..size {
        for x in 0..size {
            let away = (f64::from(x) + 0.5 - cx).hypot(f64::from(y) + 0.5 - cy);
            // How much of the pixel a circle of radius `r` covers.
            let within = |r: f64| (r + 0.5 - away).clamp(0.0, 1.0);
            // Past the gap the icon stays as it is.
            if within(radius + gap) == 0.0 {
                continue;
            }
            let at = ((y * size + x) * 4) as usize;
            let Some(p) = rgba.get_mut(at..at + 4) else { continue };
            let icon = f64::from(p[3]) / 255.0 * (1.0 - within(radius + gap));
            let dot = within(radius);
            let alpha = icon + dot;
            for (value, own) in p.iter_mut().zip(color) {
                let mixed = f64::from(*value) * icon + f64::from(own) * dot;
                *value = if alpha > 0.0 { (mixed / alpha).round() as u8 } else { 0 };
            }
            p[3] = (alpha.min(1.0) * 255.0).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 100, 125, 150 and 200 %, and the sizes between and above.
    const SIZES: [u32; 9] = [16, 20, 24, 28, 32, 36, 40, 48, 64];

    fn px(i: &Image<'_>, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * i.width() + x) * 4) as usize;
        i.rgba()[at..at + 4].try_into().unwrap()
    }

    /// The pixels of exactly `color`, as (left, top, right, bottom).
    fn spans(i: &Image<'_>, color: [u8; 3]) -> Option<(u32, u32, u32, u32)> {
        let s = i.width();
        let own = |(x, y): &(u32, u32)| px(i, *x, *y) == [color[0], color[1], color[2], 255];
        let all: Vec<(u32, u32)> = (0..s).flat_map(|y| (0..s).map(move |x| (x, y))).filter(own).collect();
        let (xs, ys) = (all.iter().map(|p| p.0), all.iter().map(|p| p.1));
        Some((xs.clone().min()?, ys.clone().min()?, xs.max()?, ys.max()?))
    }

    #[test]
    fn it_is_drawn_at_the_size_asked_with_one_dot_on_whole_pixels() {
        // The dot's edge pixels are soft; what is solid is at most one pixel
        // less on each side, the same on all four.
        for (size, across) in [(16, 7), (20, 8), (24, 10), (32, 13)] {
            for (dot, color, other) in [(Dot::News, NEWS, BATTERY), (Dot::Battery, BATTERY, NEWS)] {
                let i = draw(size, dot);
                assert_eq!((i.width(), i.height(), i.rgba().len()), (size, size, (size * size * 4) as usize));
                let (left, top, right, bottom) = spans(&i, color).unwrap();
                assert_eq!(right - left, bottom - top, "{size} {dot:?}: round");
                assert!((across - 2..=across).contains(&(right - left + 1)), "{size} {dot:?}");
                assert!(right >= size - 2, "{size} {dot:?}: at the right edge");
                match dot {
                    Dot::Battery => assert!(top <= 1 && bottom < size / 2, "{size}: in the top half"),
                    _ => assert!(bottom >= size - 2 && top > size / 2, "{size}: in the bottom half"),
                }
                assert_eq!(spans(&i, other), None, "{size} {dot:?}: one dot at a time");
            }
        }
    }

    #[test]
    fn the_gap_shows_the_taskbar_and_the_k_stays() {
        for size in SIZES {
            let plain = draw(size, Dot::None);
            for dot in [Dot::News, Dot::Battery] {
                let i = draw(size, dot);
                // Left of the dot's middle, just outside it: clear.
                let across = (f64::from(size) * 0.41).round();
                let x = (f64::from(size) - across - 0.5).floor() as u32;
                let middle = (across / 2.0) as u32;
                let y = if dot == Dot::Battery { middle } else { size - 1 - middle };
                assert!(px(&i, x, y)[3] < 40, "{size} {dot:?}: {:?}", px(&i, x, y));
                // The left half, with the K's stem, is the icon's own.
                for y in 0..size {
                    for x in 0..size / 2 - size / 16 - 1 {
                        assert_eq!(px(&i, x, y), px(&plain, x, y), "{size} {dot:?} at {x}, {y}");
                    }
                }
            }
            // The stem is there: a light pixel on the dark ground.
            let light = |x: u32| px(&plain, x, size / 2).iter().take(3).all(|c| *c > 180);
            assert!((0..size / 2).any(light), "{size}");
            assert!(px(&plain, 0, 0)[3] < 200, "{size}: rounded corners");
        }
    }

    #[test]
    fn made_smaller_every_part_counts() {
        // Four pixels to one: half red, half clear. The colour stays red.
        let two: Vec<u8> = [[255u8, 0, 0, 255], [0, 255, 0, 0], [255, 0, 0, 255], [0, 0, 255, 0]].concat();
        assert_eq!(scaled(&two, 2, 1), [255, 0, 0, 128]);
        // Three to two: the middle column goes half to each side.
        let row: Vec<u8> = [[0u8, 0, 0, 255], [100, 100, 100, 255], [200, 200, 200, 255]].concat();
        let three = [row.clone(), row.clone(), row].concat();
        assert_eq!(scaled(&three, 3, 2)[..8], [33, 33, 33, 255, 167, 167, 167, 255]);
        // An odd request is brought into reach.
        assert_eq!((draw(0, Dot::News).width(), draw(4_000, Dot::None).width()), (8, 128));
    }
}
