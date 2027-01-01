//! What a few creatures bring with them: a storm is over whoever sees Cerberus, and the music
//! of his fight plays as long as the Roc is in sight. Their rows of `skilleffect.txt` say so
//! [F OpenVSRO, e404152d5].
//!
//! The sky, the rain and the music go by [`Presence`], so none of them looks for creatures.

use bevy::prelude::*;

use super::net::entities::CharacterRef;
use super::textdata::Tables;

/// What the creatures in sight bring with them, their corpses as well.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct Presence {
    pub storm: bool,
    /// The track of a fight, an asset path.
    pub music: Option<String>,
}

/// Goes through all of them as one comes or goes.
fn look(
    came: Query<(), Added<CharacterRef>>,
    mut gone: RemovedComponents<CharacterRef>,
    characters: Query<&CharacterRef>,
    tables: Res<Tables>,
    mut presence: ResMut<Presence>,
) {
    if came.is_empty() && gone.is_empty() {
        return;
    }
    gone.clear();
    let mut now = Presence::default();
    for character in &characters {
        let row = tables.character_data.get(&(character.0 as i32));
        if let Some(effects) = tables.skill_effects.character(row) {
            now.storm |= effects.storm;
            now.music = now.music.or_else(|| effects.music.clone());
        }
    }
    presence.set_if_neq(now);
}

pub fn plugin(app: &mut App) {
    // In every state: who leaves the world leaves the creatures behind.
    app.init_resource::<Presence>()
        .add_systems(Update, look.run_if(resource_exists::<Tables>));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::{ClientCharacterData, ClientSkillEffects};

    const CERBERUS: u32 = 4;
    const ROC: u32 = 5;
    const WOLF: u32 = 6;

    fn app() -> App {
        let kinds = [(CERBERUS, "CERBERUS"), (ROC, "ROC"), (WOLF, "WOLF")];
        let kinds = kinds.map(|(id, name)| {
            let mut row = vec![String::from("0"); 105];
            row[2] = name.to_string();
            (id as i32, test_row(row))
        });
        let mut sheet = vec!["#section\tcharacterInfo".to_string()];
        for (name, brings) in [
            ("CERBERUS", "1"),
            ("ROC", "2,Roc_Battle.ogg"),
            ("WOLF", "0"),
        ] {
            let mut row = [""; 16];
            (row[0], row[11]) = (name, brings);
            sheet.push(row.join("\t"));
        }
        let effects = parse_skilleffect(&sheet.join("\n")).unwrap();
        let mut app = App::new();
        app.insert_resource(Tables {
            character_data: ClientCharacterData::from_table(CharacterData(kinds.into())),
            skill_effects: ClientSkillEffects::from_table(effects),
            ..default()
        });
        app.add_plugins(plugin);
        app
    }

    #[test]
    fn a_storm_and_a_track_last_as_long_as_who_brings_them() {
        let mut app = app();
        let now = |app: &mut App| {
            app.update();
            app.world().resource::<Presence>().clone()
        };
        app.world_mut().spawn(CharacterRef(WOLF));
        assert_eq!(now(&mut app), Presence::default());

        let cerberus = app.world_mut().spawn(CharacterRef(CERBERUS)).id();
        let roc = app.world_mut().spawn(CharacterRef(ROC)).id();
        let both = Presence {
            storm: true,
            music: Some("music://roc_battle.ogg".to_string()),
        };
        assert_eq!(now(&mut app), both);

        app.world_mut().despawn(cerberus);
        let calm = Presence {
            storm: false,
            ..both
        };
        assert_eq!(now(&mut app), calm);
        assert_eq!(now(&mut app), calm, "nothing came or went");

        app.world_mut().despawn(roc);
        assert_eq!(now(&mut app), Presence::default());
    }
}
