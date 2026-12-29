//! Who fought a moment ago stands ready for more, in the stance of the weapon, and not at ease
//! as in a town [F OpenVSRO, e404152d5].

use bevy::prelude::*;

use super::{
    drain_due_reactions, landing_delay, resolve_or_add_clip, update_character_animation,
    MovementAnims, Player,
};
use crate::assets::ban::BanAsset;
use crate::assets::bsk::BskAsset;
use crate::assets::bsr::resource::{SroResource, ANIM_TYPE_READY};
use crate::commands::{AnimationLibrary, SpawnedFromResource};
use crate::plugins::combat::{AttackSwingStarted, DamagePopup};
use crate::plugins::cos::CosEntity;
use crate::plugins::map::objects::SharedClips;
use crate::plugins::net::entities::RemoteEntity;
use crate::plugins::skills::cast::SkillSwingStarted;
use crate::scenes::in_playable_world;

/// How long after the last blow, in seconds.
const LASTS: f32 = 5.0;

/// The seconds for which a figure is still ready.
#[derive(Component)]
struct Ready(f32);

/// Before the movement path, which plays the stance wherever it would play the stand.
pub(super) fn plugin(app: &mut App) {
    let ready = (get_ready, stand_ready)
        .chain()
        .before(update_character_animation);
    app.add_systems(Update, ready.run_if(in_playable_world));
}

/// Who strikes or uses a skill is ready at once, who is hit when the blow lands. That goes for
/// players, and for a companion that strikes.
///
/// A skill with a loop to wait in before it goes off makes no one ready.
fn get_ready(
    time: Res<Time>,
    mut blows: MessageReader<AttackSwingStarted>,
    mut skills: MessageReader<SkillSwingStarted>,
    mut popups: MessageReader<DamagePopup>,
    mut hits: Local<Vec<(Entity, f32)>>,
    figures: Query<(Has<Player>, Option<&RemoteEntity>)>,
    companions: Query<(), With<CosEntity>>,
    mut commands: Commands,
) {
    let is_player = |who: Entity| {
        let figure = figures.get(who);
        figure.is_ok_and(|(own, kind)| own || kind == Some(&RemoteEntity::Player))
    };
    let blows = blows.read().map(|blow| blow.owner);
    let skills = skills.read().filter(|skill| !skill.waits);
    let strikers = blows
        .chain(skills.map(|skill| skill.owner))
        .filter(|&who| is_player(who) || companions.contains(who));

    let popups = popups.read().filter(|popup| is_player(popup.anchor));
    hits.extend(popups.filter_map(|popup| Some((popup.anchor, landing_delay(popup)?))));
    let struck = drain_due_reactions(&mut hits, time.delta_secs());

    for who in strikers.chain(struck) {
        commands.entity(who).try_insert(Ready(LASTS));
    }
}

/// Give the body of who is ready its stance, and take it away when the time is up. A body that
/// has none stands as ever.
#[allow(clippy::too_many_arguments)]
fn stand_ready(
    time: Res<Time>,
    mut figures: Query<(Entity, &mut Ready, Option<&Children>)>,
    mut bodies: Query<(
        &SpawnedFromResource,
        &AnimationGraphHandle,
        &mut MovementAnims,
    )>,
    mut libraries: Query<&mut AnimationLibrary>,
    sro_resources: Res<Assets<SroResource>>,
    bsk_assets: Res<Assets<BskAsset>>,
    ban_assets: Res<Assets<BanAsset>>,
    mut animation_clips: SharedClips,
    mut animation_graphs: ResMut<Assets<AnimationGraph>>,
    mut commands: Commands,
) {
    for (figure, mut ready, children) in &mut figures {
        ready.0 -= time.delta_secs();
        let over = ready.0 <= 0.0;
        if over {
            commands.entity(figure).try_remove::<Ready>();
        }
        let Some(children) = children else {
            continue;
        };
        for body in children.iter() {
            let Ok((spawned, graph, mut anims)) = bodies.get_mut(body) else {
                continue;
            };
            if over {
                anims.ready = None;
            } else if anims.ready.is_none() {
                let stance = resolve_or_add_clip(
                    ANIM_TYPE_READY,
                    anims.group.as_deref(),
                    false,
                    body,
                    &spawned.0,
                    graph,
                    &mut libraries,
                    &sro_resources,
                    &bsk_assets,
                    &ban_assets,
                    &mut animation_clips,
                    &mut animation_graphs,
                );
                if let Some((stance, _)) = stance {
                    anims.ready = Some(stance);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use packets::agent::pet::CosKind;
    use packets::agent::prelude::EmoteUpdate;

    use super::super::test::test_popup;
    use super::super::{play_emotes, PlayerCommands};
    use super::*;
    use crate::assets::bsr::resource::{ANIM_TYPE_EMOTE, ANIM_TYPE_RUN, ANIM_TYPE_STAND};
    use crate::commands::AnimationLibraryEntry;
    use crate::plugins::combat::HitcountSet;
    use crate::plugins::dynamic_resource_loader::PreferredAnimationGroup;
    use crate::plugins::map::objects::SroAnimationClips;
    use crate::plugins::net::entities::{NetworkEntities, NetworkId};

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<PlayerCommands>()
            .init_resource::<NetworkEntities>()
            .init_resource::<SroAnimationClips>()
            .init_resource::<Assets<AnimationClip>>()
            .init_resource::<Assets<AnimationGraph>>()
            .init_resource::<Assets<SroResource>>()
            .init_resource::<Assets<BskAsset>>()
            .init_resource::<Assets<BanAsset>>()
            .add_message::<AttackSwingStarted>()
            .add_message::<SkillSwingStarted>()
            .add_message::<DamagePopup>()
            .add_message::<EmoteUpdate>()
            .add_systems(
                Update,
                (
                    get_ready,
                    stand_ready,
                    update_character_animation,
                    play_emotes,
                )
                    .chain(),
            );
        app
    }

    fn after(app: &mut App, secs: f32) {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_secs_f32(secs));
        app.update();
    }

    fn strikes(app: &mut App, owner: Entity) {
        app.world_mut().write_message(AttackSwingStarted {
            owner,
            wrapper: owner,
            skill: None,
        });
    }

    fn is_ready(app: &mut App, who: Entity) -> bool {
        after(app, 0.0);
        app.world().get::<Ready>(who).is_some()
    }

    #[test]
    fn who_strikes_stands_ready_until_the_time_is_up() {
        let mut app = app();
        let node = AnimationNodeIndex::new;
        let clip = |anim_type, node| AnimationLibraryEntry {
            group: "default".to_owned(),
            anim_type,
            label: String::new(),
            node,
            events: Vec::new(),
        };
        let clips = vec![
            clip(ANIM_TYPE_READY, node(2)),
            clip(ANIM_TYPE_EMOTE, node(3)),
        ];
        let world = app.world_mut();
        let body = world.spawn((
            MovementAnims::standing(node(0), node(1)),
            AnimationPlayer::default(),
            AnimationTransitions::new(),
            AnimationGraphHandle::default(),
            SpawnedFromResource(Handle::default()),
            AnimationLibrary { entries: clips },
        ));
        let body = body.id();
        let group = PreferredAnimationGroup("default".to_owned());
        let mut hero = world.spawn((Player, NetworkId(7), group));
        let hero = hero.add_child(body).id();
        let plays = |app: &mut App, secs| {
            after(app, secs);
            app.world().get::<MovementAnims>(body).unwrap().current
        };

        assert_eq!(plays(&mut app, 1.0), ANIM_TYPE_STAND);
        strikes(&mut app, hero);
        assert_eq!(plays(&mut app, 0.1), ANIM_TYPE_READY);
        let mut way = app.world_mut().resource_mut::<PlayerCommands>();
        way.move_to(Vec3::X);
        assert_eq!(plays(&mut app, 1.0), ANIM_TYPE_RUN);
        app.world_mut().resource_mut::<PlayerCommands>().stop();
        assert_eq!(plays(&mut app, 1.0), ANIM_TYPE_READY);
        // Not by way of the stand, which would show for a moment.
        let player = app.world().get::<AnimationPlayer>(body).unwrap();
        assert!(!player.is_playing_animation(node(0)));

        // The next blow counts anew.
        strikes(&mut app, hero);
        assert_eq!(plays(&mut app, 4.9), ANIM_TYPE_READY);
        assert_eq!(plays(&mut app, 0.2), ANIM_TYPE_STAND);

        strikes(&mut app, hero);
        assert_eq!(plays(&mut app, 0.1), ANIM_TYPE_READY);
        let (unique_id, emote) = (7, 0);
        app.world_mut()
            .write_message(EmoteUpdate { unique_id, emote });
        assert_eq!(plays(&mut app, 0.1), u32::MAX);
    }

    #[test]
    fn players_are_ready_and_a_companion_that_strikes_but_no_monster() {
        let mut app = app();
        let world = app.world_mut();
        let companion = CosEntity {
            kind: CosKind::GrowthPet,
            owner_uid: None,
        };
        let figures = [
            world.spawn(Player).id(),
            world.spawn(RemoteEntity::Player).id(),
            world.spawn((RemoteEntity::Npc, companion)).id(),
            world.spawn(RemoteEntity::Monster).id(),
        ];
        for who in figures {
            strikes(&mut app, who);
        }
        let strike = figures.map(|who| is_ready(&mut app, who));
        assert_eq!(strike, [true, true, true, false]);
        after(&mut app, LASTS);
        for anchor in figures {
            let hit = test_popup(0.0, false, false);
            app.world_mut().write_message(DamagePopup { anchor, ..hit });
        }
        let struck = figures.map(|who| is_ready(&mut app, who));
        assert_eq!(struck, [true, true, false, false]);
    }

    #[test]
    fn a_blow_counts_from_when_it_lands_if_it_does() {
        let mut app = app();
        let anchor = app.world_mut().spawn(Player).id();
        let mut ready = |popup: DamagePopup| {
            app.world_mut()
                .write_message(DamagePopup { anchor, ..popup });
            [0.1, 0.3, LASTS].map(|secs| {
                after(&mut app, secs);
                app.world().get::<Ready>(anchor).is_some()
            })
        };
        let hit = test_popup(0.3, false, false);
        let thrown_down = test_popup(0.3, false, true);
        assert_eq!(ready(hit.clone()), [false, true, false]);
        assert_eq!(ready(thrown_down), [false, true, false]);

        let killed = test_popup(0.3, true, false);
        let blocked = DamagePopup {
            blocked: true,
            ..hit.clone()
        };
        let poisoned = DamagePopup {
            set: HitcountSet::Ailment { on_monster: false },
            ..hit
        };
        for popup in [killed, blocked, poisoned] {
            assert_eq!(ready(popup), [false; 3]);
        }
    }

    #[test]
    fn a_skill_with_a_loop_to_wait_in_makes_no_one_ready() {
        let mut app = app();
        let owner = app.world_mut().spawn(Player).id();
        for waits in [true, false] {
            app.world_mut().write_message(SkillSwingStarted {
                owner,
                wrapper: owner,
                skill_id: None,
                codename: String::new(),
                charge_secs: 0.0,
                hit_times: Vec::new(),
                duration_secs: 0.0,
                waits,
                target: None,
                flying_speed: None,
                instance: None,
                flight_secs: 0.0,
            });
            assert_eq!(is_ready(&mut app, owner), !waits);
        }
    }
}
