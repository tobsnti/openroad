//! What characters did to others that were no foes of theirs: the mark everybody sees of who
//! struck one lately or is a murderer, and the player's own counts, which an icon in its panel
//! shows ([`icon`]).
//!
//! A mark comes with the record of who comes into view (`scenes/game_scene.rs`), and 0x30BF and
//! for a pet 0x30CA change it. Who may be attacked for it says [`Foes`](super::foes::Foes).
//!
//! No frame of these packets is captured. What happens here is as the original client does it
//! [F OpenVSRO, e404152d5].

mod icon;

use bevy::prelude::*;

use packets::agent::ingame::STATE_KIND_MURDER;
use packets::agent::murder::{Mark, MurdersTodayUpdate, MurdersUpdate, PenaltyPointsUpdate};
use packets::agent::pet::PetStateUpdate;
use packets::agent::prelude::EntityStateUpdate;

use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::player::Player;
use crate::scenes::SceneState;

/// The mark a character bears, or the owner of a pet. Who did nothing has no such component.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marked(pub Mark);

/// Gives a character the mark of a wire byte, or takes its mark off.
pub fn mark(commands: &mut Commands, who: Entity, byte: u8) {
    let mut who = commands.entity(who);
    match Mark::from_wire(byte) {
        Mark::None => who.try_remove::<Marked>(),
        mark => who.try_insert(Marked(mark)),
    };
}

/// 0x30BF and 0x30CA: a character has another mark, or the owner of a pet.
fn on_mark(
    mut characters: MessageReader<EntityStateUpdate>,
    mut pets: MessageReader<PetStateUpdate>,
    index: Res<NetworkEntities>,
    mut commands: Commands,
) {
    let characters = characters
        .read()
        .filter(|state| state.kind == STATE_KIND_MURDER)
        .map(|state| (state.unique_id, state.value));
    let pets = pets
        .read()
        .filter_map(|state| Some((state.unique_id, state.state_bit1?)));
    for (uid, byte) in characters.chain(pets) {
        if let Some(who) = index.get(uid) {
            mark(&mut commands, who, byte);
        }
    }
}

/// What the player did itself.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Crimes {
    /// With any penalty points it is a murderer.
    points: u32,
    /// Its murders of the day.
    today: u8,
    /// Its murders that are not forgiven yet.
    murders: u16,
}

/// Its record says what it did until it joined, and 0x30CD, 0x30CE and 0x30D3 what is new.
fn on_counts(
    joined: Query<&CharacterInfo, (With<Player>, Added<CharacterInfo>)>,
    mut points: MessageReader<PenaltyPointsUpdate>,
    mut today: MessageReader<MurdersTodayUpdate>,
    mut murders: MessageReader<MurdersUpdate>,
    mut crimes: ResMut<Crimes>,
) {
    let mut now = *crimes;
    if let Some(stats) = joined.iter().find_map(|info| info.stats) {
        now = Crimes {
            points: stats.pk_penalty,
            today: stats.daily_pk,
            murders: stats.total_pk,
        };
    }
    if let Some(update) = points.read().last() {
        now.points = update.points;
    }
    if let Some(update) = today.read().last() {
        now.today = update.murders;
    }
    if let Some(update) = murders.read().last() {
        now.murders = update.murders;
    }
    crimes.set_if_neq(now);
}

pub struct MurderPlugin;

impl Plugin for MurderPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Crimes>().add_systems(
            Update,
            (on_mark, (on_counts, icon::hang, icon::show).chain())
                .run_if(in_state(SceneState::GameWorld)),
        );
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::character_data::CharacterStats;

    use super::*;
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId};

    /// A character strikes one who did nothing, and so has its pet a mark, until it is over.
    #[test]
    fn a_mark_comes_and_goes() {
        let mut app = App::new();
        app.add_plugins(NetworkEntitiesPlugin)
            .add_message::<EntityStateUpdate>()
            .add_message::<PetStateUpdate>()
            .add_systems(Update, on_mark);
        let world = app.world_mut();
        let both = [1, 2].map(|uid| world.spawn(NetworkId(uid)).id());
        for (value, expected) in [(1, Some(Marked(Mark::Assaulter))), (0, None)] {
            app.world_mut().write_message(EntityStateUpdate {
                unique_id: 1,
                kind: STATE_KIND_MURDER,
                value,
                unk_u8_00: None,
            });
            app.world_mut().write_message(PetStateUpdate {
                unique_id: 2,
                mask: 2,
                state_bit0: None,
                state_bit1: Some(value),
            });
            app.update();
            let marks = both.map(|who| app.world().get::<Marked>(who).copied());
            assert_eq!(marks, [expected, expected]);
        }
    }

    /// The record holds what it did before, and a murder changes all three counts.
    #[test]
    fn the_counts_follow_the_record_and_the_packets() {
        let mut app = App::new();
        app.init_resource::<Crimes>()
            .add_message::<PenaltyPointsUpdate>()
            .add_message::<MurdersTodayUpdate>()
            .add_message::<MurdersUpdate>()
            .add_systems(Update, on_counts);
        let empty = bytes::Bytes::from_static(&[0; 60]);
        let mut stats = CharacterStats::try_from(empty).unwrap();
        (stats.pk_penalty, stats.total_pk) = (40, 1);
        let info = CharacterInfo {
            stats: Some(stats),
            ..default()
        };
        app.world_mut().spawn((Player, info));
        app.update();
        let crimes = |points, today, murders| Crimes {
            points,
            today,
            murders,
        };
        assert_eq!(*app.world().resource::<Crimes>(), crimes(40, 0, 1));

        let world = app.world_mut();
        world.write_message(MurdersUpdate { murders: 2 });
        world.write_message(PenaltyPointsUpdate { points: 1240 });
        world.write_message(MurdersTodayUpdate { murders: 1 });
        app.update();
        assert_eq!(*app.world().resource::<Crimes>(), crimes(1240, 1, 2));
    }
}
