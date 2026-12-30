//! What a body does now and then while it stands: a player looks around, a monster has a move
//! of its own [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use rand::Rng;

use super::act::Still;
use super::{play_emotes, play_knockdowns, resolve_or_add_clip, CharacterWrapperQuery};
use crate::assets::ban::BanAsset;
use crate::assets::bsk::BskAsset;
use crate::assets::bsr::resource::{SroResource, ANIM_TYPE_STAND};
use crate::commands::AnimationLibrary;
use crate::core::animation::{Act, IDLE_MOVES};
use crate::plugins::cos::RiderOf;
use crate::plugins::map::objects::SharedClips;
use crate::scenes::in_playable_world;

/// How long a body stands before it moves, in seconds: from when it appears, from a try for
/// which it has no clip, and from the end of anything else, a move as well. The first two are
/// up to five seconds longer.
const FIRST: f32 = 2.0;
const AGAIN: f32 = 10.0;
const AFTER: f32 = 15.0;

/// The seconds until a body moves.
#[derive(Component)]
pub(super) struct IdleClock(f32);

impl Default for IdleClock {
    fn default() -> Self {
        Self::from_secs(FIRST)
    }
}

impl IdleClock {
    fn from_secs(least: f32) -> Self {
        Self(least + rand::rng().random_range(0.0..5.0))
    }

    /// Whether it is time to move.
    fn due(&mut self, stands: bool, secs: f32) -> bool {
        if !stands {
            self.0 = AFTER;
            return false;
        }
        self.0 -= secs;
        let moves = self.0 <= 0.0;
        if moves {
            *self = Self::from_secs(AGAIN);
        }
        moves
    }
}

/// Before `play_knockdowns`, so that a blow or a death of the same frame has the last word.
pub(super) fn plugin(app: &mut App) {
    let moves = play_idle_moves.after(play_emotes).before(play_knockdowns);
    app.add_systems(Update, moves.run_if(in_playable_world));
}

/// Pick one of the moves, or the first where the body lacks that one. It goes on until it is
/// over or the body does something else, see `drive_character_animation`.
///
/// **Stated deviation (ADR 0009):** it blends in over 200 ms as every clip does here, in the
/// original over 400, and a rider sits still.
#[allow(clippy::too_many_arguments)]
fn play_idle_moves(
    time: Res<Time>,
    mut clocks: Query<(Entity, &ChildOf, &mut IdleClock)>,
    calm: Query<(), Or<(With<RiderOf>, With<Still>)>>,
    mut bodies: CharacterWrapperQuery,
    mut libraries: Query<&mut AnimationLibrary>,
    sro_resources: Res<Assets<SroResource>>,
    bsk_assets: Res<Assets<BskAsset>>,
    ban_assets: Res<Assets<BanAsset>>,
    mut animation_clips: SharedClips,
    mut animation_graphs: ResMut<Assets<AnimationGraph>>,
) {
    for (entity, owner, mut clock) in &mut clocks {
        let Ok((_, spawned, mut player, graph, Some(mut anims), acts, dead, charging)) =
            bodies.get_mut(entity)
        else {
            continue;
        };
        let busy = acts.is_some() || dead || charging || calm.contains(owner.parent());
        let stands = !busy && anims.current == ANIM_TYPE_STAND;
        if !clock.due(stands, time.delta_secs()) {
            continue;
        }
        let (weapon, costume) = (anims.group.clone(), anims.costume.clone());
        let resource = sro_resources.get(&spawned.0);
        let find = |typ| {
            let (group, set) = (weapon.as_deref(), costume.as_ref());
            let set = set.map(|clips| clips.0.as_str());
            let group = resource.map_or(group, |resource| resource.group_for(set, group, typ));
            let found = resolve_or_add_clip(
                typ,
                group,
                false,
                entity,
                &spawned.0,
                &graph,
                &mut libraries,
                &sro_resources,
                &bsk_assets,
                &ban_assets,
                &mut animation_clips,
                &mut animation_graphs,
            );
            found.map(|(node, _)| (typ, node))
        };
        let picked = Act::Idle(rand::rng().random_range(0..IDLE_MOVES));
        if let Some((typ, node)) = picked.anim_types().find_map(find) {
            player.switch_to(node);
            anims.current = typ;
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::time::Duration;

    use packets::agent::prelude::EmoteUpdate;

    use super::super::{update_character_animation, MovementAnims, Player, PlayerCommands};
    use super::*;
    use crate::assets::bsr::resource::{ANIM_TYPE_EMOTE, ANIM_TYPE_IDLE, ANIM_TYPE_RUN};
    use crate::commands::{AnimationLibraryEntry, SpawnedFromResource};
    use crate::plugins::dynamic_resource_loader::PreferredAnimationGroup;
    use crate::plugins::map::objects::SroAnimationClips;
    use crate::plugins::net::entities::{NetworkEntities, NetworkId};

    #[test]
    fn a_body_moves_once_it_has_stood_for_a_while() {
        let mut clock = IdleClock::default();
        assert!(!clock.due(true, 1.9));
        assert!(clock.due(true, 5.2));
        assert!(!clock.due(true, 9.9));
        assert!(clock.due(true, 5.2));
        // What it does in between makes it wait anew.
        assert!(!clock.due(false, 60.0));
        assert!(!clock.due(true, 14.9));
        assert!(clock.due(true, 0.2));
    }

    /// Our own character and its body, which has clips of these types.
    pub(in crate::plugins::player) fn character(types: &[u32]) -> (App, [Entity; 2]) {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<PlayerCommands>()
            .init_resource::<NetworkEntities>()
            .init_resource::<SroAnimationClips>()
            .init_resource::<Assets<AnimationClip>>()
            .init_resource::<Assets<AnimationGraph>>()
            .init_resource::<Assets<SroResource>>()
            .init_resource::<Assets<BskAsset>>()
            .init_resource::<Assets<BanAsset>>();
        let entry = |(nth, anim_type): (usize, &u32)| AnimationLibraryEntry {
            group: "default".to_owned(),
            anim_type: *anim_type,
            label: String::new(),
            node: AnimationNodeIndex::new(nth + 2),
            events: Vec::new(),
        };
        let body = (
            MovementAnims::standing(AnimationNodeIndex::new(0), AnimationNodeIndex::new(1)),
            AnimationPlayer::default(),
            AnimationGraphHandle::default(),
            SpawnedFromResource(Handle::default()),
            AnimationLibrary {
                entries: types.iter().enumerate().map(entry).collect(),
            },
        );
        let world = app.world_mut();
        let body = world.spawn(body).id();
        let group = PreferredAnimationGroup("default".to_owned());
        let mut character = world.spawn((Player, NetworkId(7), group));
        let character = character.add_child(body).id();
        (app, [character, body])
    }

    /// What the body plays after `secs` more.
    pub(in crate::plugins::player) fn after(app: &mut App, body: Entity, secs: f32) -> u32 {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_secs_f32(secs));
        app.update();
        app.world().get::<MovementAnims>(body).unwrap().current
    }

    /// A body that has the first of the moves and no other, so that it is the one it makes.
    #[test]
    fn a_move_ends_by_itself_with_a_step_and_with_an_emote() {
        const MOVE: u32 = ANIM_TYPE_IDLE[0];
        const EMOTE: u32 = u32::MAX;
        let (mut app, [_, body]) = character(&[MOVE, ANIM_TYPE_EMOTE]);
        let systems = (update_character_animation, play_emotes, play_idle_moves);
        app.add_message::<EmoteUpdate>()
            .add_systems(Update, systems.chain());
        assert_eq!(after(&mut app, body, 1.9), ANIM_TYPE_STAND);
        assert_eq!(after(&mut app, body, 5.2), MOVE);
        assert_eq!(after(&mut app, body, 1.0), MOVE);
        let mut player = app.world_mut().get_mut::<AnimationPlayer>(body).unwrap();
        player.stop_all();
        assert_eq!(after(&mut app, body, 0.0), ANIM_TYPE_STAND);

        assert_eq!(after(&mut app, body, 15.1), MOVE);
        let goal = Vec3::X;
        app.world_mut()
            .resource_mut::<PlayerCommands>()
            .move_to(goal);
        assert_eq!(after(&mut app, body, 0.0), ANIM_TYPE_RUN);
        app.world_mut().resource_mut::<PlayerCommands>().stop();
        assert_eq!(after(&mut app, body, 0.0), ANIM_TYPE_STAND);

        assert_eq!(after(&mut app, body, 15.1), MOVE);
        let (unique_id, emote) = (7, 0);
        app.world_mut()
            .write_message(EmoteUpdate { unique_id, emote });
        assert_eq!(after(&mut app, body, 0.0), EMOTE);
    }
}
