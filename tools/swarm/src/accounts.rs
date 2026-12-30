//! The accounts of the bots, read from the world file the server gets.
//!
//! Idea: one list. The server takes its accounts from `BENCH_FIXTURE`
//! (`konto<suffix>` with its `charakter<suffix>`; an entry names only what
//! differs from `konto`, `server/src/main.rs`); the swarm reads the same file
//! and logs in as every account whose user name starts with a prefix
//! (`schwarm` unless told otherwise). Besides the name and the password it
//! takes from the file where the character stands (`steht`), its weapon and an
//! optional `probe`, the frames the bot sends once it is in the world.

use serde_json::Value;

/// Where a character stands, as the world file says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub region: u16,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Clone, Debug)]
pub struct Account {
    pub user: String,
    pub password: String,
    pub place: Option<Place>,
    /// The frames sent once after `GameReady`, in the notation of `NETCHECK_PROBE`.
    pub probe: String,
    /// The code name of what the character holds (`ITEM_CH_SWORD_07_A`), empty for nothing.
    pub weapon: String,
}

pub fn place(character: &Value) -> Option<Place> {
    let at = character.get("steht")?;
    let number = |key: &str| at.get(key).and_then(Value::as_f64);
    Some(Place {
        region: u16::try_from(at.get("region")?.as_u64()?).ok()?,
        x: number("x")?,
        y: number("y")?,
        z: number("z")?,
    })
}

fn weapon(character: &Value) -> Option<&str> {
    let worn = character.get("ausruestung")?.as_array()?;
    let held = worn.iter().find(|item| item["platz"] == 6)?;
    held["codename"].as_str()
}

/// The accounts of `fixture` whose user name starts with `prefix` or, if it names several
/// (`rot,blau`), with one of them, in the order of their names.
pub fn from_fixture(fixture: &Value, prefix: &str) -> Result<Vec<Account>, String> {
    let entries = fixture
        .as_object()
        .ok_or("the world file is not a JSON object")?;
    let base = entries.get("konto");
    let text = |entry: &Value, key: &str| {
        entry
            .get(key)
            .or_else(|| base.and_then(|b| b.get(key)))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let mut accounts = Vec::new();
    for (key, entry) in entries.iter().filter(|(key, _)| key.starts_with("konto")) {
        let (Some(user), Some(password)) = (text(entry, "name"), text(entry, "passwort")) else {
            return Err(format!("{key} has no name or no passwort"));
        };
        if !prefix.split(',').any(|prefix| user.starts_with(prefix)) {
            continue;
        }
        let character = entries.get(&format!("charakter{}", &key["konto".len()..]));
        accounts.push(Account {
            user,
            password,
            place: character.and_then(place),
            weapon: character.and_then(weapon).unwrap_or("").to_owned(),
            probe: entry
                .get("probe")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
        });
    }
    accounts.sort_by(|a, b| a.user.cmp(&b.user));
    Ok(accounts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_accounts_with_the_prefix_come_in_name_order_and_inherit_from_konto() {
        let fixture = json!({
            "konto": {"name": "test", "passwort": "test"},
            "konto_b": {"name": "test2"},
            "konto_s2": {"name": "schwarm002"},
            "konto_s1": {"name": "schwarm001", "passwort": "geheim", "probe": "7021:00"},
            "charakter_s1": {
                "steht": {"region": 25256, "x": 801.3, "y": 20, "z": 487.5},
                "ausruestung": [{"platz": 6, "codename": "ITEM_CH_BOW_07_A"}]
            },
            "charakter": {"name": "x"}
        });
        let accounts = from_fixture(&fixture, "schwarm").unwrap();
        let named: Vec<_> = accounts
            .iter()
            .map(|a| (a.user.as_str(), a.password.as_str()))
            .collect();
        assert_eq!(named, [("schwarm001", "geheim"), ("schwarm002", "test")]);
        assert_eq!(accounts[0].probe, "7021:00");
        assert_eq!(accounts[0].place.unwrap().region, 25256);
        assert_eq!(accounts[0].weapon, "ITEM_CH_BOW_07_A");
        assert_eq!(accounts[1].place, None);
        assert_eq!(from_fixture(&fixture, "x,schwarm").unwrap().len(), 2);
    }

    #[test]
    fn an_entry_without_a_name_is_an_error() {
        let fixture = json!({"konto_x": {"passwort": "p"}});
        assert!(from_fixture(&fixture, "s").is_err());
    }
}
