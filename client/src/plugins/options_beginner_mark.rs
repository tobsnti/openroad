//! Options -> Setting pane: the row "Beginner's Mark".
//!
//! Idea: the mark is no option. The own character wears it ([`NameFlags`]) and the server keeps
//! it, so the box shows what the character wears. What the player picks waits in the row for
//! Confirm or Apply, which ask the server for it, and Cancel drops it with the window
//! [F OpenVSRO, e404152d5].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use packets::agent::prelude::{NameFlagsRequest, BEGINNER_MAX_LEVEL, NAME_FLAG_BEGINNER};

use crate::net::out::NetOut;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::name_flags::NameFlags;
use crate::plugins::options_game::{
    state_text, CHECKBOX_DISABLED, CHECKBOX_OFF, CHECKBOX_ON, LABEL_COLOR, LABEL_INERT,
    STATE_INERT_MARK,
};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// The row, with what the player picked since the window is open.
#[derive(Component, Default)]
pub(crate) struct MarkRow(Option<bool>);

/// The own character, as far as the row goes.
#[derive(SystemParam)]
pub(crate) struct OwnMark<'w, 's> {
    player: Query<'w, 's, (&'static NameFlags, &'static CharacterInfo), With<Player>>,
    vitals: Res<'w, PlayerVitals>,
}

impl OwnMark<'_, '_> {
    /// The marks of a beginner, nothing for who is none and may not have this one.
    fn worn(&self) -> Option<NameFlags> {
        let (flags, info) = self.player.single().ok()?;
        (info.highest_level(self.vitals.level) <= BEGINNER_MAX_LEVEL).then_some(*flags)
    }

    /// Whether the box is checked, nothing while it is locked.
    fn checked(&self, row: &MarkRow) -> Option<bool> {
        let worn = self.worn()?;
        Some(row.0.unwrap_or(worn.beginner()))
    }
}

pub(crate) fn on_click(click: On<Activate>, own: OwnMark, mut rows: Query<&mut MarkRow>) {
    let Ok(mut row) = rows.get_mut(click.entity) else {
        return;
    };
    if let Some(checked) = own.checked(&row) {
        row.0 = Some(!checked);
    }
}

/// The button Default: a beginner has it.
pub(crate) fn default_beginner_mark(mut rows: Query<&mut MarkRow>) {
    for mut row in &mut rows {
        row.0 = Some(true);
    }
}

/// Confirm and Apply.
pub(crate) fn save_beginner_mark(own: OwnMark, rows: Query<&MarkRow>, out: NetOut) {
    let picked = rows.iter().find_map(|row| row.0);
    let Some((worn, picked)) = own.worn().zip(picked) else {
        return;
    };
    if worn.beginner() != picked {
        let name_flags = worn.0 ^ NAME_FLAG_BEGINNER;
        out.send(NameFlagsRequest { name_flags });
    }
}

/// Paints the columns of the row, in the order in which `spawn_toggle_row` makes them. The second
/// one says in a word what the others show.
pub(crate) fn refresh_beginner_mark(
    own: OwnMark,
    rows: Query<(&MarkRow, &Children)>,
    asset_server: Res<AssetServer>,
    tables: Res<Tables>,
    mut texts: Query<(&mut Text, &mut TextColor)>,
    mut boxes: Query<&mut ImageNode>,
) {
    for (row, columns) in &rows {
        let [label, state, square] = columns[..] else {
            continue;
        };
        let word = |on| state_text(&tables.ui_strings, on);
        let (word, color, art) = match own.checked(row) {
            Some(true) => (word(true), LABEL_COLOR, CHECKBOX_ON),
            Some(false) => (word(false), LABEL_COLOR, CHECKBOX_OFF),
            None => (STATE_INERT_MARK.to_string(), LABEL_INERT, CHECKBOX_DISABLED),
        };
        if texts.get(state).is_ok_and(|(text, _)| text.0 == word) {
            continue;
        }
        for column in [label, state] {
            if let Ok((_, mut text_color)) = texts.get_mut(column) {
                text_color.0 = color;
            }
        }
        if let Ok((mut text, _)) = texts.get_mut(state) {
            text.0 = word;
        }
        if let Ok(mut image) = boxes.get_mut(square) {
            image.image = asset_server.load(art);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use crate::plugins::options_game::spawn_game_pane;
    use crate::plugins::settings::options::GameOptions;

    /// The pane of a character of this `level` without the mark, and the row in it.
    fn pane(level: u8) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_resource::<Tables>()
            .insert_resource(PlayerVitals { level, ..default() })
            .add_systems(Update, refresh_beginner_mark);
        let world = app.world_mut();
        world.spawn((SilkroadConnection::loopback().0, AgentConnection));
        world.spawn((Player, NameFlags(0), CharacterInfo::default()));
        let spawn = |mut commands: Commands, assets: Res<AssetServer>, tables: Res<Tables>| {
            commands.spawn(Node::default()).with_children(|pane| {
                let options = GameOptions::default();
                spawn_game_pane(pane, &assets, &default(), &tables.ui_strings, &options);
            });
        };
        world.run_system_once(spawn).unwrap();
        let mut rows = world.query_filtered::<Entity, With<MarkRow>>();
        let row = rows.single(world).unwrap();
        (app, row)
    }

    /// The word in the row, and what went to the server since the last look.
    fn look(app: &mut App, row: Entity) -> (String, Vec<(u16, Vec<u8>)>) {
        app.update();
        let world = app.world_mut();
        let state = world.get::<Children>(row).unwrap()[1];
        let word = world.get::<Text>(state).unwrap().0.clone();
        (word, queued::<AgentConnection>(world))
    }

    #[test]
    fn a_beginner_asks_for_its_mark_when_the_options_are_saved() {
        let (mut app, row) = pane(BEGINNER_MAX_LEVEL);
        assert_eq!(look(&mut app, row), ("Off".into(), vec![]));
        app.world_mut().trigger(Activate { entity: row });
        assert_eq!(look(&mut app, row), ("On".into(), vec![]));
        app.world_mut().run_system_once(save_beginner_mark).unwrap();
        assert_eq!(look(&mut app, row), ("On".into(), vec![(0x7402, vec![1])]));
    }

    #[test]
    fn who_is_no_beginner_cannot_ask_for_the_mark() {
        let (mut app, row) = pane(BEGINNER_MAX_LEVEL + 1);
        let world = app.world_mut();
        world.trigger(Activate { entity: row });
        world.run_system_once(default_beginner_mark).unwrap();
        world.run_system_once(save_beginner_mark).unwrap();
        assert_eq!(look(&mut app, row), (STATE_INERT_MARK.into(), vec![]));
    }
}
