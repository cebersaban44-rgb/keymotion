//! Which keyboard the user said theirs is (kb_devices `choices`): for a
//! keyboard whose name says nothing, or that shares name and ids with one
//! that has other keys. Kept in `choices.json` by what the keyboard says
//! about itself, so the same keyboard is known again the next time; it can
//! be taken back on the Connection page. Another keyboard that says the
//! same about itself would be taken for this one too, which is why the
//! choice is shown there.

use kb_devices::choices::{self, Pick};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "choices.json";
const VERSION: u32 = 1;

/// Model ids by the ids and name of the keyboard they stand for.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Choices {
    #[serde(default)]
    keyboards: BTreeMap<String, String>,
}

/// "05AC:024F/gaming keyboard".
fn key(vid: u16, pid: u16, product: Option<&str>) -> String {
    format!("{vid:04X}:{pid:04X}/{}", choices::product_key(product))
}

impl Choices {
    pub fn load(dir: &Path) -> Self {
        crate::settings::load(dir, FILE, VERSION).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        crate::settings::save(dir, FILE, VERSION, self)
    }

    /// The keyboard with these ids and this name is a `model`. Refused for
    /// a model that is not one of its choices.
    pub fn choose(&mut self, vid: u16, pid: u16, product: Option<&str>, model: &str) -> Result<(), String> {
        let m = choices::model(model).filter(|m| choices::matches(m, vid, pid, product));
        let m = m.ok_or_else(|| format!("{model} is not one of this keyboard's choices"))?;
        self.keyboards.insert(key(vid, pid, product), m.id.clone());
        Ok(())
    }

    /// Take back every choice of `model`. Whether there was one.
    pub fn forget(&mut self, model: &str) -> bool {
        let before = self.keyboards.len();
        self.keyboards.retain(|_, m| m != model);
        self.keyboards.len() != before
    }

    /// What was chosen, for which ids. A model the list no longer has, or
    /// that is not a choice for that keyboard any more, is left out: it is
    /// asked again.
    pub fn picks(&self) -> Vec<Pick> {
        self.keyboards
            .iter()
            .filter_map(|(k, id)| {
                let m = choices::model(id)?;
                let mut names = m.modes.iter().flat_map(|q| q.product_is.iter().map(move |p| (q.vid, q.pid, p)));
                let (vid, pid, _) = names.find(|&(vid, pid, p)| key(vid, pid, Some(p)) == *k)?;
                Some(Pick { model: m, vid, pid })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: Option<&str> = Some("Gaming Keyboard");

    fn womier(name: &str) -> &'static str {
        let all = choices::of(0x05AC, 0x024F, NAME, |_| true);
        &all.iter().find(|m| m.name == name).unwrap().id
    }

    #[test]
    fn one_choice_per_keyboard_and_only_of_its_own() {
        let mut c = Choices::default();
        c.choose(0x05AC, 0x024F, NAME, womier("Womier M90")).unwrap();
        c.choose(0x05AC, 0x024F, Some(" gaming keyboard"), womier("Womier WK60")).unwrap();
        assert_eq!(
            c.picks().iter().map(|p| p.model.name.as_str()).collect::<Vec<_>>(),
            ["Womier WK60"],
            "the last one"
        );
        // Another keyboard's, one that is known by its name, and none.
        assert!(c.choose(0x0C45, 0x8009, NAME, womier("Womier WK60")).is_err());
        assert!(c.choose(0x0C45, 0x8009, Some("SONiX AK980 PRO"), "ajazz-ak980-pro").is_err());
        assert!(c.choose(0x05AC, 0x024F, NAME, "choice-nobody").is_err());
        assert_eq!(c.picks().len(), 1);
        assert!(!c.forget("choice-nobody"));
        assert!(c.forget(womier("Womier WK60")) && c.picks().is_empty());
    }

    #[test]
    fn a_choice_that_makes_no_sense_any_more_is_left_out() {
        let read = |json: &str| serde_json::from_str::<Choices>(json).unwrap().picks().len();
        assert_eq!(read(r#"{"keyboards":{"05AC:024F/gaming keyboard":"choice-gone"}}"#), 0);
        assert_eq!(read(r#"{"keyboards":{"05AC:024F/gaming keyboard":"ajazz-ak980-pro"}}"#), 0);
        let other = format!(r#"{{"keyboards":{{"0C45:8009/usb keyboard":"{}"}}}}"#, womier("Womier M90"));
        assert_eq!(read(&other), 0, "of another keyboard");
        assert_eq!(read("{}"), 0);
    }
}
