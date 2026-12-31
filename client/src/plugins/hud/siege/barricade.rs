//! The button in the window of the target with which the guild of a fortress takes a barricade
//! down.
//!
//! Idea: the window of the target is one for all, and the button hangs on it only while the
//! target is a barricade that the player may take down: in the war, with a post for the battle in
//! the guild that holds the fortress [F OpenVSRO, e404152d5]. The server checks that for itself.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use packets::agent::siege_request::{SiegeAsk, SiegeRequest};

use crate::assets::textdata::characterdata::StructureKind;
use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
use crate::plugins::hud::message_box::MessageBoxes;
use crate::plugins::hud::modal_dialog::plate_node;
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::hud::target_window::TargetWindowRoot;
use crate::plugins::net::entities::{DisplayName, NetworkId};
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::siege::{FortressHolders, FortressWar};
use crate::plugins::player::structure::SiegeStructure;
use crate::plugins::textdata::Tables;

use super::{on_press, Ask, UiText};

/// `GDR_TWFS_D_BUTTON` in `iftw_fortressstructure.txt`: beside the plate.
const BUTTON: (f32, f32, f32, f32) = (216.0, 29.0, 16.0, 16.0);
const ART: &str = "ifcommon/com_d_windowclose";

const QUESTION: UiText = (
    "UIIT_MSG_FORT_STRUCTURE_DELETE_WINDOW",
    "Do you want to remove [%s]?",
);

/// On the button.
#[derive(Component)]
pub(super) struct TakeDown;

/// What the player is in the war.
#[derive(SystemParam)]
pub(super) struct Battle<'w> {
    war: Res<'w, FortressWar>,
    holders: Res<'w, FortressHolders>,
    roster: Res<'w, GuildRoster>,
    vitals: Res<'w, PlayerVitals>,
}

impl Battle<'_> {
    /// The request that takes the barricade on this place down, if the player may send it.
    fn take_down(&self, target: u32, place: u32, tables: &Tables) -> Option<SiegeRequest> {
        let mut places = tables.fortress_places.of_kind(StructureKind::Barricade);
        let fortress_id = places.find(|known| known.id == place)?.fortress_id;
        let name = &self.vitals.name;
        let post = self.holders.battle_post(fortress_id, &self.roster, name);
        let ask = SiegeAsk::RemoveBarricade { fortress_id };
        (self.war.on && post == Some(true)).then_some(SiegeRequest { target, ask })
    }
}

pub(super) fn show_button(
    selected: Res<SelectedEntity>,
    structures: Query<(&NetworkId, &SiegeStructure, &DisplayName)>,
    battle: Battle,
    windows: Query<Entity, With<TargetWindowRoot>>,
    buttons: Query<(Entity, &Ask), With<TakeDown>>,
    mut boxes: MessageBoxes,
) {
    let target = selected.0.and_then(|target| structures.get(target).ok());
    let wanted = target.and_then(|(uid, structure, name)| {
        let request = battle.take_down(uid.0, structure.place(), &boxes.tables)?;
        let lines = vec![format_template(&boxes.word(QUESTION), &[&name.0])];
        Some(Ask { request, lines })
    });
    let shown = buttons.iter().next();
    if shown.map(|(_, ask)| ask) == wanted.as_ref() {
        return;
    }
    if let Some((button, _)) = shown {
        boxes.commands.entity(button).despawn();
    }
    let (Some(ask), Ok(window)) = (wanted, windows.single()) else {
        return;
    };
    let image = ImageNode {
        image_mode: NodeImageMode::Stretch,
        ..default()
    };
    let button = (TakeDown, ask, plate_node(BUTTON), image, ChildOf(window));
    let button = boxes.commands.spawn(button).id();
    boxes.button(button, ART).observe(on_press);
}

#[cfg(test)]
mod tests {
    use bevy::ui_widgets::Activate;

    use super::*;
    use crate::assets::textdata::siegeplaces::{BuildPlace, FortressPlaces};
    use crate::plugins::hud::community::guild::test::{member, record};
    use crate::plugins::hud::petition::{PendingPetition, Question};
    use crate::plugins::hud::window_smoke::hud_app;

    /// The war is on, the player is the master of the guild that holds the fortress 1, and the
    /// barricade on the place 42 there is the target.
    fn hud() -> App {
        let mut app = hud_app();
        let mut own = member("Master", true);
        own.fortress_position = 1;
        let mut guild = record();
        guild.members = vec![own];
        app.insert_resource(FortressHolders::with(1, &guild.name, "Master"));
        let place = BuildPlace {
            id: 42,
            fortress_id: 1,
            kind: StructureKind::Barricade,
            shows: "STRUCTURE_BARRICADE_05".to_owned(),
            region: 0x4548,
            at: [0.0; 3],
        };
        let world = app.world_mut();
        world.resource_mut::<GuildRoster>().data = Some(guild);
        world.resource_mut::<PlayerVitals>().name = "Master".to_owned();
        world.resource_mut::<FortressWar>().on = true;
        world.resource_mut::<Tables>().fortress_places = FortressPlaces::default().with(place);
        let barricade = SiegeStructure::new(42, 0, StructureKind::Barricade);
        let name = DisplayName("Barricade".to_owned());
        let target = world.spawn((NetworkId(7), barricade, name)).id();
        app.insert_resource(SelectedEntity(Some(target)));
        // The window of the target is built from a file that a test does not have.
        app.world_mut().spawn((TargetWindowRoot, Node::default()));
        app
    }

    fn button(app: &mut App) -> Option<Entity> {
        for _ in 0..3 {
            app.update();
        }
        let world = app.world_mut();
        let mut buttons = world.query_filtered::<Entity, With<TakeDown>>();
        buttons.iter(world).next()
    }

    #[test]
    fn a_press_asks_before_the_barricade_is_taken_down() {
        let mut app = hud();
        let entity = button(&mut app).expect("a button");
        app.world_mut().trigger(Activate { entity });
        app.update();
        let pending = app.world_mut().resource_mut::<PendingPetition>().0.take();
        let Some(Question::Fortress { request, lines }) = pending else {
            panic!("a press asks");
        };
        let ask = SiegeAsk::RemoveBarricade { fortress_id: 1 };
        assert_eq!(request, SiegeRequest { target: 7, ask });
        assert_eq!(lines, ["Do you want to remove [Barricade]?"]);
    }

    #[test]
    fn the_button_goes_with_the_war_the_post_the_fortress_and_the_target() {
        let changes: [(&str, fn(&mut World)); 4] = [
            ("the war", |world| {
                world.resource_mut::<FortressWar>().on = false;
            }),
            ("the post", |world| {
                let mut roster = world.resource_mut::<GuildRoster>();
                roster.data.as_mut().unwrap().members[0].fortress_position = 32;
            }),
            ("the fortress", |world| {
                world.insert_resource(FortressHolders::with(1, "Blues", "Blue"));
            }),
            ("the target", |world| {
                world.insert_resource(SelectedEntity(None));
            }),
        ];
        for (what, change) in changes {
            let mut app = hud();
            assert!(button(&mut app).is_some());
            change(app.world_mut());
            assert_eq!(button(&mut app), None, "{what}");
        }
    }
}
