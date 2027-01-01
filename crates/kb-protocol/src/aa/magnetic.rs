//! What a keyboard with magnetic switches keeps about them, key by key
//! (`17`): only read, as raw bytes, into the backup of the keyboard, and
//! compared around a save of keys or macros. Keymotion never writes it: the
//! command that would (`27`) is not on the guard's list.
//!
//! [`SLOTS`] entries of [`ENTRY`] bytes, in the keymap's slot order. What is
//! in them comes from the maker's public SDK notes (K1) and from the owner of
//! an Epomaker HE80, who changed one setting at a time and read it back
//! (GitHub discussion 437, firmware 1.16):
//!
//! | byte | meaning |
//! |---|---|
//! | 0 | the kind of switch; another one asks for a new calibration |
//! | 1 | bit 0: Fast Trigger over the whole travel |
//! | 2–3 | how far the key goes down before it counts |
//! | 4–5 | Fast Trigger: how far down again before it counts again |
//! | 6–7 | Fast Trigger: how far up before it is released |
//!
//! Distances are in 1/100 mm where byte 29 of the device information is 0.
//! The calibration is not in it. Nothing here reads a meaning into the bytes.

/// Bytes of the table.
pub const LEN: usize = SLOTS * ENTRY;
/// The keymap's slots; those that are no key have an entry too.
pub const SLOTS: usize = 128;
/// Bytes of one key's entry.
pub const ENTRY: usize = 8;

fn entry(table: &[u8], slot: usize) -> Option<&[u8]> {
    table.get(slot * ENTRY..(slot + 1) * ENTRY)
}

/// The slots whose entries are not the same in the two tables.
pub fn changed(before: &[u8], after: &[u8]) -> Vec<u8> {
    (0..SLOTS).filter(|&s| entry(before, s) != entry(after, s)).map(|s| s as u8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_entry_is_named_by_its_slot() {
        let before = vec![0u8; LEN];
        assert!(changed(&before, &before).is_empty());
        let mut after = before.clone();
        after[103 * ENTRY + 2] = 0x78;
        after[7] = 1;
        assert_eq!(changed(&before, &after), [0, 103]);
        assert_eq!(changed(&before, &before[..LEN - 1]), [127], "a table cut short is not the same");
    }
}
