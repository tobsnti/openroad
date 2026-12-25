//! Where this server knowingly does not do what the original does. Each such
//! place has an entry in `server/data/original_fehler.toml`, and can be set to
//! the original's way when the server starts.

use std::collections::BTreeMap;

use toml::{Table, Value};

const SWITCHES: &str = include_str!("../data/original_fehler.toml");

/// By id, whether the original's way is taken.
#[derive(Clone, Debug)]
pub struct Switches(BTreeMap<String, bool>);

impl Default for Switches {
    /// As the file has them. A mistake in it panics here, so the first test that
    /// builds a world finds it.
    fn default() -> Switches {
        let file: Table = SWITCHES.parse().expect("original_fehler.toml is TOML");
        let entries = file["schalter"].as_array().expect("a list of switches");
        let text = |entry: &Value, key: &str| entry[key].as_str().expect(key).to_owned();
        let original = |entry: &Value| match &*text(entry, "standard") {
            "original" => true,
            "korrigiert" => false,
            other => panic!("standard `{other}`"),
        };
        let entries = entries.iter();
        Switches(entries.map(|e| (text(e, "id"), original(e))).collect())
    }
}

impl Switches {
    /// Whether to do at `id` what the original does.
    pub fn original(&self, id: &str) -> bool {
        self.0[id]
    }

    /// Takes the original's way at each of `ids`, which commas separate.
    pub fn choose_original(&mut self, ids: &str) -> Result<(), String> {
        for id in ids.split(',').map(str::trim) {
            let switch = self.0.get_mut(id);
            *switch.ok_or(format!("original_fehler.toml has no `{id}`"))? = true;
        }
        Ok(())
    }
}
