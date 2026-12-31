//! Which keys a feature's bar or lone light takes on the keyboard in use
//! (key ids of the model file). About a quarter of the known keyboards have
//! no F row: what shows there on the others moves to a row they have, and
//! two bars that show together never share one.
//!
//! The page's texts and its browser stand-ins ask the same questions
//! (`app/src/lib/keyRows.ts`): keep the two in step.

/// Left to right. Every known keyboard has all of them.
pub const NUMBERS: [&str; 10] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
pub const Q_TO_P: [&str; 10] = ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"];
/// Every known keyboard has all twelve or none.
pub const F_ROW: [&str; 12] = ["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12"];

pub fn has_f_row(has: impl Fn(&str) -> bool) -> bool {
    F_ROW.iter().any(|id| has(id))
}

/// The row of a bar that comes for a moment (the volume, an agent's
/// progress or wave): the F row, else 1–0.
pub fn top(has: impl Fn(&str) -> bool) -> &'static [&'static str] {
    if has_f_row(has) {
        &F_ROW
    } else {
        &NUMBERS
    }
}

/// The row of a bar that shows beside one on 1–0 (mana beside health): the
/// F row, else Q–P.
pub fn beside_numbers(has: impl Fn(&str) -> bool) -> &'static [&'static str] {
    if has_f_row(has) {
        &F_ROW
    } else {
        &Q_TO_P
    }
}

/// The key of a light that has one to itself: `chosen`, or on a keyboard
/// without that key one in its place, outside the rows of the bars: the top
/// left corner for Esc, else Backspace.
pub fn single(has: impl Fn(&str) -> bool, chosen: &str) -> Option<&str> {
    if has(chosen) {
        return Some(chosen);
    }
    let other = if chosen == "esc" { "grave" } else { "backspace" };
    has(other).then_some(other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_known_keyboard_has_the_rows_it_is_given() {
        let (mut with, mut without) = (0, 0);
        for m in kb_devices::catalogue().unwrap() {
            let Some(g) = &m.geometry else { continue };
            let ids: HashSet<&str> = g.keys.iter().map(|k| k.id.as_str()).collect();
            let has = |id: &str| ids.contains(id);
            if has_f_row(has) {
                with += 1;
                assert_eq!((top(has), beside_numbers(has)), (&F_ROW[..], &F_ROW[..]), "{}", m.id);
            } else {
                without += 1;
                assert_eq!((top(has), beside_numbers(has)), (&NUMBERS[..], &Q_TO_P[..]), "{}", m.id);
            }
            // The lone lights: the microphone's key and the meeting's. The
            // chosen key where there is one.
            for key in ["delete", "esc", "kp-minus"] {
                let one = single(has, key).unwrap_or_else(|| panic!("{}: nothing for {key}", m.id));
                assert!(has(one) && (one == key || !has(key)), "{}: {one} for {key}", m.id);
                assert!(!NUMBERS.contains(&one) && !Q_TO_P.contains(&one) && !F_ROW.contains(&one), "{}: {one}", m.id);
            }
            // The pages call the key in Esc's place the top left one.
            if !has("esc") {
                let corner = g.keys.iter().min_by(|a, b| (a.x + a.y).total_cmp(&(b.x + b.y))).unwrap();
                assert_eq!(single(has, "esc"), Some(corner.id.as_str()), "{}", m.id);
            }
            // Whole rows: a bar never loses its end.
            assert!(top(has).iter().chain(beside_numbers(has)).chain(&NUMBERS).all(|id| has(id)), "{}", m.id);
            assert_ne!(beside_numbers(has), &NUMBERS[..], "{}", m.id);
        }
        assert!(with > 700 && without > 200, "{with} {without}");
    }

    #[test]
    fn a_key_the_user_chose_is_kept() {
        let small = |id: &str| ["1", "backspace", "grave", "a"].contains(&id);
        assert_eq!(single(small, "a"), Some("a"));
        assert_eq!(single(small, "delete"), Some("backspace"));
        assert_eq!(single(small, "esc"), Some("grave"));
        // An F row changes nothing here.
        assert_eq!(single(|id| id == "f1" || small(id), "delete"), Some("backspace"));
        assert_eq!(single(|id| id == "f1", "delete"), None);
    }
}
