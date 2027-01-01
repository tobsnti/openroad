//! The button in the window of the target with which the guild of a fortress takes a barricade
//! down or sends a guard away.
//!
//! Idea: the window of the target is one for all, and the button hangs on it only while the
//! target is one that the player may remove: a barricade in the war, with a post for the battle
//! in the guild that holds the fortress, or a guard of his guild outside the war, as the master
//! or the administrator of the battle [F OpenVSRO, e404152d5]. The server checks that for itself.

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
use crate::plugins::net::guild::{GuildNumber, GuildRoster};
use crate::plugins::net::siege::{FortressHolders, FortressWar};
use crate::plugins::player::structure::{PostedGuard, SiegeStructure};
use crate::plugins::player_place::PlayerPlace;
use crate::plugins::textdata::Tables;

use super::plan::POSTS;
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

/// What the target is, if the button can hang on its window.
type Removable = (
    Option<&'static SiegeStructure>,
    Option<(&'static PostedGuard, &'static GuildNumber)>,
);

/// What the player is in the war.
#[derive(SystemParam)]
pub(super) struct Battle<'w, 's> {
    pub(super) war: Res<'w, FortressWar>,
    pub(super) place: PlayerPlace<'w, 's>,
    pub(super) holders: Res<'w, FortressHolders>,
    pub(super) roster: Res<'w, GuildRoster>,
    pub(super) vitals: Res<'w, PlayerVitals>,
}

impl Battle<'_, '_> {
    /// The request that takes the barricade on this place down, if the player may send it.
    fn take_down(&self, target: u32, place: u32, tables: &Tables) -> Option<SiegeRequest> {
        let mut places = tables.fortress_places.of_kind(StructureKind::Barricade);
        let fortress_id = places.find(|known| known.id == place)?.fortress_id;
        let name = &self.vitals.name;
        let post = self.holders.battle_post(fortress_id, &self.roster, name);
        let ask = SiegeAsk::RemoveBarricade { fortress_id };
        (self.war.on && post == Some(true)).then_some(SiegeRequest { target, ask })
    }

    /// The request that sends the guard of the guild with this number away, if the player may
    /// send it.
    fn send_away(&self, target: u32, guild: u32) -> Option<SiegeRequest> {
        let fortress_id = self.place.fortress()?;
        let is_own = self.roster.data.as_ref()?.guild_id == guild;
        let name = &self.vitals.name;
        let post = self.holders.post(fortress_id, &self.roster, name)?;
        let ask = SiegeAsk::RemoveGuard { fortress_id };
        (!self.war.on && is_own && post & POSTS != 0).then_some(SiegeRequest { target, ask })
    }
}

pub(super) fn show_button(
    selected: Res<SelectedEntity>,
    removable: Query<(&NetworkId, &DisplayName, Removable)>,
    battle: Battle,
    windows: Query<Entity, With<TargetWindowRoot>>,
    buttons: Query<(Entity, &Ask), With<TakeDown>>,
    mut boxes: MessageBoxes,
) {
    let target = selected.0.and_then(|target| removable.get(target).ok());
    let wanted = target.and_then(|(uid, name, (structure, guard))| {
        let request = match (structure, guard) {
            (Some(structure), _) => battle.take_down(uid.0, structure.place(), &boxes.tables)?,
            (_, Some((_, guild))) => battle.send_away(uid.0, guild.0)?,
            _ => return None,
        };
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
    use crate::plugins::player::Player;
    use crate::plugins::world_origin::WorldOrigin;
    use crate::scenes::game_scene::to_server_position;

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
            yaw: 0.0,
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

    /// The player has this post in the guild that holds the fortress, there is a war or not, and
    /// a guard of this guild is the target.
    fn at_a_guard(post: u8, is_war: bool, guild: u32) -> App {
        let mut app = hud();
        let (region, ..) = to_server_position(Vec3::ZERO, &WorldOrigin::default(), None);
        let world = app.world_mut();
        world.resource_mut::<FortressWar>().on = is_war;
        world.resource_mut::<Tables>().fortress_places =
            FortressPlaces::default().with_region(region, 1);
        let mut roster = world.resource_mut::<GuildRoster>();
        roster.data.as_mut().unwrap().members[0].fortress_position = post;
        world.spawn((Player, Transform::default()));
        let name = DisplayName("Spear Guard".to_owned());
        let guard = world.spawn((NetworkId(8), PostedGuard, GuildNumber(guild), name));
        let guard = guard.id();
        app.insert_resource(SelectedEntity(Some(guard)));
        app
    }

    #[test]
    fn a_guard_is_sent_away_by_its_guild_outside_the_war() {
        let own = record().guild_id;
        let is_sent = |post, is_war, guild| button(&mut at_a_guard(post, is_war, guild)).is_some();
        assert!(is_sent(1, false, own) && is_sent(4, false, own));
        assert!(!is_sent(2, false, own));
        assert!(!is_sent(4, true, own));
        assert!(!is_sent(4, false, own + 1));
    }

    fn button(app: &mut App) -> Option<Entity> {
        for _ in 0..3 {
            app.update();
        }
        let world = app.world_mut();
        let mut buttons = world.query_filtered::<Entity, With<TakeDown>>();
        buttons.iter(world).next()
    }

    /// Neither has the menu of an NPC, so the question stays without one.
    #[test]
    fn a_press_asks_before_a_barricade_or_a_guard_goes() {
        let barricade = SiegeAsk::RemoveBarricade { fortress_id: 1 };
        let guard = SiegeAsk::RemoveGuard { fortress_id: 1 };
        let own = record().guild_id;
        for (mut app, target, ask, name) in [
            (hud(), 7, barricade, "Barricade"),
            (at_a_guard(1, false, own), 8, guard, "Spear Guard"),
        ] {
            let entity = button(&mut app).expect("a button");
            app.world_mut().trigger(Activate { entity });
            app.update();
            let pending = app.world_mut().resource_mut::<PendingPetition>().0.take();
            let Some(Question::Fortress { request, lines }) = pending else {
                panic!("{name}: a press asks");
            };
            assert_eq!(request, SiegeRequest { target, ask });
            assert_eq!(lines, [format!("Do you want to remove [{name}]?")]);
        }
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
