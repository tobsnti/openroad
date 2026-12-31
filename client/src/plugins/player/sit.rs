//! A character sits down, sits and gets up, or keeps a stall.
//!
//! The server says when: 0x30BF kind 1 sits it down with a 4 and gets it up with a 0, and one that
//! sits when it comes into view has the 4 in its spawn record [F OpenVSRO, e404152d5]. The body
//! goes through three clips, which every playable one has: [`Act::SitDown`], [`Act::Sit`] for as
//! long as it sits, [`Act::StandUp`].
//!
//! Who sits takes no step and starts no attack. A click that would send it off gets it up, and does
//! no more than that [F OpenVSRO, e404152d5].
//!
//! Who keeps a stall is at a clip of its own ([`Act::KeepStall`]) until the stall closes
//! [F OpenVSRO, e404152d5].
//! That is no [`Posture`]: the [`StallOwner`] on it says so, whatever the server tells of it besides.
//! A pet whose owner keeps one is at the same clip, if its body has it: its [`Posture::AtStall`]
//! says so (`plugins::cos::stall`).
//!
//! **Ours** are two things. The original plays [`Act::SitDown`] over an [`Act::Sit`] that runs
//! already; a body here plays one clip at a time, so they follow each other. And here the character
//! stays where it is until it is up. In the original it asks for a step while it still gets up,
//! which the server refuses.

use std::collections::HashMap;

use bevy::prelude::*;
use packets::agent::prelude::{CharacterActionRequest, EntityStateUpdate};

use super::{
    BodyAnim, DeadWrapper, KnockedDown, MovementAnims, OneShotAttack, Player, PlayerMoveOrder,
};
use crate::commands::AnimationLibrary;
use crate::core::animation::Act;
use crate::core::chat::{Case, ChatCommand, ChatCommandUsed};
use crate::net::out::NetOut;
use crate::plugins::combat::{AttackOrder, PickupOrder};
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::net::stall::StallOwner;

/// The clips it takes to sit and to keep a stall.
pub(super) const CLIPS: [Act; 4] = [Act::SitDown, Act::Sit, Act::StandUp, Act::KeepStall];

/// How long it takes to sit down and to get up, in seconds. The server takes no step of the
/// character for as long, while the clips last from 0.9 to 1.8 s.
const CHANGE: f32 = 1.5;

/// What a character is at that does not stand.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub enum Posture {
    /// For the seconds that are `left`.
    SitsDown {
        left: f32,
    },
    Sits,
    /// For the seconds that are `left`.
    GetsUp {
        left: f32,
    },
    /// A pet at the stall of its owner, until it closes.
    AtStall,
}

impl Posture {
    /// What one that is at `now` is at once the server says whether it sits. `None` stands.
    fn told(now: Option<Self>, sits: bool) -> Option<Self> {
        match (now, sits) {
            (None | Some(Self::GetsUp { .. }), true) => Some(Self::SitsDown { left: CHANGE }),
            (Some(Self::SitsDown { .. } | Self::Sits), false) => {
                Some(Self::GetsUp { left: CHANGE })
            }
            _ => now,
        }
    }

    /// What it is at `secs` later. `None` stands.
    fn after(self, secs: f32) -> Option<Self> {
        match self {
            Self::SitsDown { left } if left > secs => Some(Self::SitsDown { left: left - secs }),
            Self::SitsDown { .. } | Self::Sits => Some(Self::Sits),
            Self::GetsUp { left } if left > secs => Some(Self::GetsUp { left: left - secs }),
            Self::GetsUp { .. } => None,
            Self::AtStall => Some(Self::AtStall),
        }
    }

    fn act(self) -> Act {
        match self {
            Self::SitsDown { .. } => Act::SitDown,
            Self::Sits => Act::Sit,
            Self::GetsUp { .. } => Act::StandUp,
            Self::AtStall => Act::KeepStall,
        }
    }
}

/// Whether the body of `library` has the clip of a stall. A pet has it or not by its model, and
/// the original has it sit only if it does [F OpenVSRO, e404152d5: `CICCos::OnTimer`].
pub fn has_stall_clip(library: &AnimationLibrary) -> bool {
    let mut clips = library.entries.iter();
    clips.any(|clip| {
        clip.group == "default"
            && Act::KeepStall
                .anim_types()
                .any(|kind| kind == clip.anim_type)
    })
}

/// Whether the player sits, sits down or gets up.
pub fn player_sits(players: Query<(), (With<Player>, With<Posture>)>) -> bool {
    !players.is_empty()
}

/// 0x30BF kind 1. Of several about one character the last counts.
pub(super) fn on_motion_update(
    mut updates: MessageReader<EntityStateUpdate>,
    entities: Res<NetworkEntities>,
    postures: Query<&Posture>,
    mut commands: Commands,
) {
    let updates = updates.read();
    let told: HashMap<u32, bool> = updates
        .filter_map(|update| Some((update.unique_id, update.motion_sits()?)))
        .collect();
    for (unique_id, sits) in told {
        let Some(character) = entities.get(unique_id) else {
            continue;
        };
        let now = postures.get(character).ok().copied();
        if let Some(posture) = Posture::told(now, sits) {
            commands.entity(character).try_insert(posture);
        }
    }
}

/// `UIIT_STT_CHAT_COMMAND_SITDOWN`, textuisystem L670. It does what the action
/// "Sit/Stand" does, so it gets one that sits up again.
pub(crate) const SIT_COMMAND: ChatCommand = ChatCommand {
    words: &["/SitDown"],
    case: Case::Exact,
};

/// `/SitDown` typed in the chat.
pub(crate) fn sit_by_chat(mut used: MessageReader<ChatCommandUsed>, out: NetOut) {
    for _ in used.read().filter(|used| SIT_COMMAND.owns(used)) {
        out.send(CharacterActionRequest::sit_stand());
    }
}

/// Gets the player up if it sits and is to go somewhere, to attack or to pick up.
pub(super) fn get_up_to_go(
    mut walks: MessageReader<PlayerMoveOrder>,
    mut attacks: MessageReader<AttackOrder>,
    mut pickups: MessageReader<PickupOrder>,
    players: Query<&Posture, With<Player>>,
    out: NetOut,
) {
    let orders = walks.read().count() + attacks.read().count() + pickups.read().count();
    let sits = players.single().is_ok_and(|at| *at == Posture::Sits);
    if orders > 0 && sits {
        out.send(CharacterActionRequest::sit_stand());
    }
}

/// Plays the clip of what each character is at, and ends a change once its time is up. A flinch
/// or a fall has the body first.
pub(super) fn play_postures(
    mut commands: Commands,
    time: Res<Time>,
    mut characters: Query<
        (Entity, &Children, Option<&mut Posture>, Has<StallOwner>),
        Or<(With<Posture>, With<StallOwner>)>,
    >,
    mut bodies: Query<
        (BodyAnim, &mut MovementAnims),
        (
            Without<OneShotAttack>,
            Without<DeadWrapper>,
            Without<KnockedDown>,
        ),
    >,
) {
    for (character, children, posture, keeps_stall) in &mut characters {
        let posture = posture.and_then(|mut posture| {
            let after = posture.after(time.delta_secs());
            match after {
                Some(after) => *posture = after,
                None => {
                    commands.entity(character).try_remove::<Posture>();
                }
            }
            after
        });
        let act = match posture {
            _ if keeps_stall => Act::KeepStall,
            Some(posture) => posture.act(),
            None => continue,
        };
        for child in children.iter() {
            let Ok((mut player, mut anims)) = bodies.get_mut(child) else {
                continue;
            };
            let clip_of = |typ: u32| anims.sit.iter().copied().find(|&(of, _)| of == typ);
            let Some((clip, node)) = act.anim_types().find_map(clip_of) else {
                continue;
            };
            if anims.current == clip {
                continue;
            }
            let playing = player.switch_to(node);
            if matches!(act, Act::Sit | Act::KeepStall) {
                playing.repeat();
            }
            anims.current = clip;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::animation::RepeatAnimation;
    use packets::agent::prelude::{
        CHARACTER_ACTION_SIT_STAND, MOTION_STATE_SIT, MOTION_STATE_STAND, STATE_KIND_MOTION,
    };

    use super::*;
    use crate::assets::ban::BanAsset;
    use crate::assets::bsk::BskAsset;
    use crate::assets::bsr::resource::{
        SroResource, ANIM_TYPE_SIT as SIT, ANIM_TYPE_SIT_DOWN as SIT_DOWN,
        ANIM_TYPE_STAND_UP as STAND_UP, ANIM_TYPE_VENDOR as KEEP_STALL,
    };
    use crate::commands::SpawnedFromResource;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use crate::plugins::dynamic_resource_loader::PreferredAnimationGroup;
    use crate::plugins::map::objects::SroAnimationClips;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::player::{
        apply_local_move_order, update_character_animation, PlayerCommands,
    };

    /// A body that stands, with the type of each clip for its node.
    fn body() -> impl Bundle {
        let node = |clip: u32| AnimationNodeIndex::new(clip as usize);
        let anims = MovementAnims {
            sit: CLIPS
                .iter()
                .flat_map(|act| act.anim_types())
                .map(|clip| (clip, node(clip)))
                .collect(),
            ..MovementAnims::standing(node(0), node(0))
        };
        (anims, AnimationPlayer::default())
    }

    #[test]
    fn a_character_sits_down_sits_and_gets_up() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<NetworkEntities>()
            .add_message::<EntityStateUpdate>()
            .add_systems(Update, (on_motion_update, play_postures).chain());
        let body = app.world_mut().spawn(body()).id();
        let character = app.world_mut().spawn(NetworkId(7)).add_child(body).id();

        // What the body plays after `secs` more, and whether over and over.
        let mut later = |told: Option<u8>, secs: f32| {
            let world = app.world_mut();
            let mut time = world.resource_mut::<Time>();
            time.advance_by(Duration::from_secs_f32(secs));
            if let Some(value) = told {
                world.write_message(EntityStateUpdate {
                    unique_id: 7,
                    kind: STATE_KIND_MOTION,
                    value,
                    unk_u8_00: None,
                });
            }
            app.update();
            let body = app.world().entity(body);
            let clip = body.get::<MovementAnims>().unwrap().current;
            let player = body.get::<AnimationPlayer>().unwrap();
            let playing = player.animation(AnimationNodeIndex::new(clip as usize));
            let forever = playing.map(|clip| clip.repeat_mode() == RepeatAnimation::Forever);
            (clip, forever)
        };
        assert_eq!(later(Some(MOTION_STATE_SIT), 0.0), (SIT_DOWN, Some(false)));
        assert_eq!(later(None, CHANGE / 2.0), (SIT_DOWN, Some(false)));
        assert_eq!(later(None, CHANGE), (SIT, Some(true)));
        assert_eq!(later(Some(MOTION_STATE_SIT), 60.0), (SIT, Some(true)));
        assert_eq!(
            later(Some(MOTION_STATE_STAND), 0.0),
            (STAND_UP, Some(false))
        );
        later(None, CHANGE);
        assert!(!app.world().entity(character).contains::<Posture>());
    }

    #[test]
    fn who_keeps_a_stall_is_at_it_until_it_closes() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<PlayerCommands>()
            .init_resource::<SroAnimationClips>()
            .init_resource::<Assets<AnimationClip>>()
            .init_resource::<Assets<AnimationGraph>>()
            .init_resource::<Assets<SroResource>>()
            .init_resource::<Assets<BskAsset>>()
            .init_resource::<Assets<BanAsset>>()
            .add_systems(Update, (update_character_animation, play_postures).chain());
        let world = app.world_mut();
        let model = SpawnedFromResource(Handle::default());
        let body = (body(), model, AnimationGraphHandle::default());
        let body = world.spawn(body).id();
        let group = PreferredAnimationGroup("default".to_owned());
        let stall = StallOwner {
            title: "Cheap elixirs".to_owned(),
            decoration_id: 0,
        };
        // The server gets one that sits up before it opens the stall.
        let gets_up = Posture::GetsUp { left: 0.0 };
        let character = (Player, group, gets_up, stall);
        let character = world.spawn(character).add_child(body).id();
        app.update();
        app.update();
        let kept = app.world().entity(body);
        assert_eq!(kept.get::<MovementAnims>().unwrap().current, KEEP_STALL);
        let player = kept.get::<AnimationPlayer>().unwrap();
        let playing = player.animation(AnimationNodeIndex::new(KEEP_STALL as usize));
        let repeats = playing.map(|clip| clip.repeat_mode());
        assert_eq!(repeats, Some(RepeatAnimation::Forever));
        assert!(!app.world().entity(character).contains::<Posture>());

        app.world_mut().entity_mut(character).remove::<StallOwner>();
        app.update();
        let closed = app.world().entity(body);
        assert_eq!(closed.get::<MovementAnims>().unwrap().current, 0);
    }

    #[test]
    fn a_pet_at_the_stall_of_its_owner_is_at_the_clip_of_a_stall() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .add_systems(Update, play_postures);
        let body = app.world_mut().spawn(body()).id();
        app.world_mut().spawn(Posture::AtStall).add_child(body);
        app.update();
        let kept = app.world().entity(body);
        assert_eq!(kept.get::<MovementAnims>().unwrap().current, KEEP_STALL);
        let player = kept.get::<AnimationPlayer>().unwrap();
        let playing = player.animation(AnimationNodeIndex::new(KEEP_STALL as usize));
        let repeats = playing.map(|clip| clip.repeat_mode());
        assert_eq!(repeats, Some(RepeatAnimation::Forever));
    }

    #[test]
    fn a_click_gets_up_who_sits_and_the_next_one_sends_it_off() {
        let mut app = App::new();
        app.init_resource::<PlayerCommands>()
            .add_message::<PlayerMoveOrder>()
            .add_message::<AttackOrder>()
            .add_message::<PickupOrder>()
            .add_systems(
                Update,
                (
                    get_up_to_go,
                    apply_local_move_order.run_if(not(player_sits)),
                ),
            );
        let (connection, _peer) = SilkroadConnection::loopback();
        let world = app.world_mut();
        world.spawn((connection, AgentConnection));
        let player = world.spawn((Player, Posture::Sits)).id();
        world.write_message(PlayerMoveOrder(Vec3::X));
        app.update();
        let world = app.world_mut();
        let sent = queued::<AgentConnection>(world);
        assert_eq!(sent, [(0x704F, vec![CHARACTER_ACTION_SIT_STAND])]);
        assert!(!world.resource::<PlayerCommands>().is_moving());

        world.entity_mut(player).remove::<Posture>();
        world.write_message(PlayerMoveOrder(Vec3::Z));
        app.update();
        let world = app.world_mut();
        let goes = world.resource::<PlayerCommands>().move_destination();
        assert_eq!(goes, Some(Vec3::Z));
        assert!(queued::<AgentConnection>(world).is_empty());
    }
}
