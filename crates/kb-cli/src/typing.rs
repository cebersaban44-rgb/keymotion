//! What `kb live-pace --typing` counts while somebody types a given sentence
//! over and over. Only numbers are kept: a letter is compared with the
//! sentence as it comes and forgotten.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A key down for longer than this is stuck: nobody types like that.
const STUCK: Duration = Duration::from_millis(1500);
/// The same key again so soon after it came up: no finger does that.
const DOUBLED: Duration = Duration::from_millis(30);
/// How often the sentence is expected at most; more than anybody types in the
/// time there is.
const TIMES: usize = 25;

struct Down {
    since: Instant,
    /// It went down while counting, and wasn't counted as stuck yet.
    open: bool,
}

pub struct Counts {
    /// The sentence again and again, a space in between.
    expected: Vec<char>,
    /// For every start of it: how many letters are wrong, missing or too many
    /// in what was typed so far (the last row of Levenshtein's table).
    off_by: Vec<u32>,
    after_space: bool,
    down: HashMap<u16, Down>,
    came_up: HashMap<u16, Instant>,
    counting: bool,
    last: Option<Instant>,
    pub letters: u32,
    stuck: u32,
    up_alone: u32,
    doubled: u32,
    repeats: u32,
    backspaces: u32,
    longest: Duration,
}

impl Counts {
    pub const HEAD: &'static str = "yöntem         | harf | takılı kalan | basmadan bırakılan | 30 ms'de çift | cümleden farklı | yinelenen | silme | en uzun ara";

    pub fn new(sentence: &str) -> Self {
        let expected: Vec<char> = std::iter::repeat_n(sentence.chars().chain([' ']), TIMES).flatten().collect();
        Self {
            off_by: (0..=expected.len() as u32).collect(),
            expected,
            after_space: true,
            down: HashMap::new(),
            came_up: HashMap::new(),
            counting: false,
            last: None,
            letters: 0,
            stuck: 0,
            up_alone: 0,
            doubled: 0,
            repeats: 0,
            backspaces: 0,
            longest: Duration::ZERO,
        }
    }

    /// From now on it counts, or no longer. Keys are followed all along, so
    /// one that is down at the start is no puzzle when it comes up.
    pub fn counting(&mut self, on: bool) {
        self.counting = on;
        self.last = None;
    }

    /// The key `key` (its scan code) with the virtual key `vk` went down or
    /// up. Windows repeats "down" for a key that is held.
    pub fn key(&mut self, key: u16, vk: u16, down: bool, at: Instant) {
        if self.counting {
            if let Some(last) = self.last.replace(at) {
                self.longest = self.longest.max(at.saturating_duration_since(last));
            }
        }
        self.look_for_stuck(at);
        if !down {
            if self.down.remove(&key).is_none() && self.counting {
                self.up_alone += 1;
            }
            self.came_up.insert(key, at);
            return;
        }
        if self.down.contains_key(&key) {
            self.repeats += u32::from(self.counting);
            return;
        }
        self.down.insert(key, Down { since: at, open: self.counting });
        if !self.counting {
            return;
        }
        if self.came_up.get(&key).is_some_and(|up| at.saturating_duration_since(*up) < DOUBLED) {
            self.doubled += 1;
        }
        match vk {
            0x41..=0x5A => {
                self.letters += 1;
                self.typed((b'a' + (vk - 0x41) as u8) as char);
            }
            // Space and Enter both end a word.
            0x20 | 0x0D => self.typed(' '),
            0x08 => self.backspaces += 1,
            // Shift, Ctrl, Alt, Caps Lock, Windows.
            0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0xA0..=0xA5 => {}
            _ => self.typed('\0'),
        }
    }

    fn look_for_stuck(&mut self, at: Instant) {
        for d in self.down.values_mut().filter(|d| d.open && at.saturating_duration_since(d.since) > STUCK) {
            d.open = false;
            self.stuck += 1;
        }
    }

    fn typed(&mut self, c: char) {
        if c == ' ' && self.after_space {
            return;
        }
        self.after_space = c == ' ';
        let mut before = self.off_by[0];
        self.off_by[0] += 1;
        for (i, expected) in self.expected.iter().enumerate() {
            let here = self.off_by[i + 1];
            self.off_by[i + 1] = (before + u32::from(*expected != c)).min(here + 1).min(self.off_by[i] + 1);
            before = here;
        }
    }

    /// Letters wrong, missing or too many: against as much of the sentences
    /// as fits what was typed best.
    fn off(&self) -> u32 {
        self.off_by.iter().copied().min().unwrap_or(0)
    }

    /// Nothing comes any more: what is still down is stuck.
    pub fn finish(&mut self) {
        self.stuck += self.down.values().filter(|d| d.open).count() as u32;
        self.down.clear();
    }

    pub fn row(&self, name: &str) -> String {
        format!(
            "{name:<14} | {:>4} | {:>12} | {:>18} | {:>13} | {:>15} | {:>9} | {:>5} | {:>8} ms",
            self.letters,
            self.stuck,
            self.up_alone,
            self.doubled,
            self.off(),
            self.repeats,
            self.backspaces,
            self.longest.as_millis(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Typist {
        counts: Counts,
        at: Instant,
    }

    impl Typist {
        fn new() -> Self {
            let mut counts = Counts::new("uzun yolda");
            counts.counting(true);
            Self { counts, at: Instant::now() }
        }
        fn key(&mut self, c: char, down: bool, after_ms: u64) {
            self.at += Duration::from_millis(after_ms);
            let vk = match c {
                ' ' => 0x20,
                '\n' => 0x0D,
                '<' => 0x08,
                c => u16::from(c.to_ascii_uppercase() as u8),
            };
            self.counts.key(vk, vk, down, self.at);
        }
        fn types(&mut self, text: &str) {
            for c in text.chars() {
                self.key(c, true, 90);
                self.key(c, false, 60);
            }
        }
        fn found(&self) -> [u32; 6] {
            let c = &self.counts;
            [c.stuck, c.up_alone, c.doubled, c.off(), c.repeats, c.backspaces]
        }
    }

    #[test]
    fn a_sentence_typed_well_is_nothing_to_report() {
        let mut t = Typist::new();
        t.types("uzun yolda\nuzun yolda uzun yolda \nuzun yo");
        t.counts.finish();
        assert_eq!(t.found(), [0; 6]);
        assert_eq!((t.counts.letters, t.counts.longest), (33, Duration::from_millis(90)));
    }

    #[test]
    fn what_goes_wrong_is_counted() {
        // One wrong, one missing, one too many.
        let mut t = Typist::new();
        t.types("uzan yolda\nuzn yolda\nuzun yollda\n<");
        assert_eq!(t.found(), [0, 0, 0, 3, 0, 1]);
        // Twice within 30 ms; a natural double letter takes longer.
        let mut t = Typist::new();
        t.types("u");
        t.key('u', true, 10);
        t.key('u', false, 60);
        t.types("u");
        assert_eq!(t.found()[2], 1);
        // Up without down.
        t.key('k', false, 50);
        assert_eq!(t.found()[1], 1);
        // Its up was lost: Windows repeats it, and it is stuck once.
        let mut t = Typist::new();
        t.key('u', true, 10);
        for _ in 0..60 {
            t.key('u', true, 33);
        }
        t.types("z");
        t.counts.finish();
        assert_eq!(t.found(), [1, 0, 0, 0, 60, 0]);
        // Down at the very end and never up.
        let mut t = Typist::new();
        t.types("uzu");
        t.key('n', true, 90);
        t.counts.counting(false);
        t.counts.finish();
        assert_eq!(t.found(), [1, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn keys_from_before_the_start_are_not_counted() {
        let mut t = Typist::new();
        t.counts.counting(false);
        t.key('\n', true, 10);
        t.counts.counting(true);
        t.key('\n', false, 2000);
        t.types("uzun");
        assert_eq!(t.found(), [0; 6]);
    }
}
