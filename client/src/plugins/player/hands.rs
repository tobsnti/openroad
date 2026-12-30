//! A character has nothing in its hands, neither weapon nor shield, while it makes a gesture, keeps
//! a stall or moves as a devil, and while it casts a skill that wants the hands free
//! [F OpenVSRO, e404152d5: CICharactor::ApplyActionFlagRule, CICharactor::State13_Enter,
//! CIDecoSkill]. What it holds is hidden by `plugins::cos::riding`, as in the saddle.

use bevy::ecs::change_detection::Tick;
use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;

use super::{ClipPriority, OneShotAttack};
use crate::assets::bsr::resource::{ANIM_TYPE_EMOTE, ANIM_TYPE_PICKUP, ANIM_TYPE_VENDOR};
use crate::assets::textdata::skilleffect::{HidesWeapon, SkillEmission, SkillEntry};
use crate::commands::{AnimationLibrary, AnimationLibraryEntry};
use crate::plugins::dynamic_resource_loader::PreferredAnimationGroup;
use crate::plugins::skills::cast::SkillSwingStarted;
use crate::plugins::textdata::Tables;
use crate::scenes::in_playable_world;

/// On a character whose weapon and shield are out of sight.
#[derive(Component)]
pub struct EmptyHands;

pub(super) fn plugin(app: &mut App) {
    // Once the body has the clip of this frame.
    app.add_systems(PostUpdate, empty_hands.run_if(in_playable_world));
}

/// The types of the gestures.
const GESTURES: std::ops::RangeInclusive<u32> = ANIM_TYPE_EMOTE..=ANIM_TYPE_EMOTE + 9;
/// The one gesture with the weapon in the hand.
const RUSH: u32 = ANIM_TYPE_EMOTE + 2;
/// Two flinches.
const FLINCHES: [u32; 2] = [3, 9];
/// How the clip sets of the devils begin.
const DEVIL: &str = "avatar_nasrun";

/// Whether the hands are empty at this clip. `None` leaves them as they are.
fn empty_at(clip: &AnimationLibraryEntry) -> Option<bool> {
    match clip.anim_type {
        ANIM_TYPE_PICKUP => None,
        flinch if FLINCHES.contains(&flinch) => None,
        ANIM_TYPE_VENDOR => Some(true),
        gesture if GESTURES.contains(&gesture) => Some(gesture != RUSH),
        _ => Some(clip.group.starts_with(DEVIL)),
    }
}

/// How long into this cast of `skill` the hands have something in them, in seconds. `None` for all
/// of it.
fn empty_after(skill: &SkillEntry, cast: &SkillSwingStarted) -> Option<f32> {
    match skill.aniset.hides_weapon? {
        HidesWeapon::AtOnce => Some(0.0),
        HidesWeapon::AsItFlies => {
            let flies = skill.emissions.iter().any(SkillEmission::is_weapon);
            let strikes = cast.hit_times.first().copied().unwrap_or_default();
            flies.then_some(cast.charge_secs + strikes)
        }
    }
}

/// A body in a skill that wants its hands free.
struct Casting {
    /// When the clip of the skill began: the next one is another.
    clip: Tick,
    wait: Timer,
}

fn empty_hands(
    time: Res<Time>,
    mut casts: MessageReader<SkillSwingStarted>,
    mut casting: Local<EntityHashMap<Casting>>,
    tables: Res<Tables>,
    clips: Query<Ref<OneShotAttack>>,
    characters: Query<(Entity, &Children, Has<EmptyHands>), With<PreferredAnimationGroup>>,
    bodies: Query<(&AnimationLibrary, &AnimationPlayer)>,
    mut commands: Commands,
) {
    for cast in casts.read() {
        let skill = tables.skill_effects.get(&cast.codename);
        let wait = skill.and_then(|skill| empty_after(skill, cast));
        // A power has no clip of its own.
        let clip = clips.get(cast.wrapper).ok();
        let clip = clip.filter(|clip| clip.0 == ClipPriority::Cast);
        if let (Some(wait), Some(clip)) = (wait, clip) {
            let clip = clip.last_changed();
            let wait = Timer::from_seconds(wait, TimerMode::Once);
            casting.insert(cast.wrapper, Casting { clip, wait });
        }
    }
    casting.retain(|body, casting| {
        casting.wait.tick(time.delta());
        let clip = clips.get(*body);
        clip.is_ok_and(|clip| clip.last_changed() == casting.clip)
    });

    for (who, children, empty) in &characters {
        let wanted = children.iter().find_map(|body| {
            let (library, player) = bodies.get(body).ok()?;
            if casting.get(&body).is_some_and(|it| it.wait.is_finished()) {
                return Some(true);
            }
            empty_at(library.showing(player)?)
        });
        match wanted {
            Some(true) if !empty => {
                commands.entity(who).try_insert(EmptyHands);
            }
            Some(false) if empty => {
                commands.entity(who).try_remove::<EmptyHands>();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::assets::bsr::resource::{ANIM_TYPE_RUN, ANIM_TYPE_STAND};
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::plugins::textdata::ClientSkillEffects;

    const CUTS: &str = "SKILL_CH_SWORD_CHAIN_A";
    const HEALS: &str = "SKILL_CH_WATER_HEAL_A";
    const THROWS: &str = "SKILL_CH_SPEAR_SHOOT_A";

    fn clip(group: &str, anim_type: u32) -> AnimationLibraryEntry {
        AnimationLibraryEntry {
            group: group.into(),
            anim_type,
            label: String::new(),
            node: AnimationNodeIndex::new(1),
            events: Vec::new(),
        }
    }

    #[test]
    fn the_hands_are_empty_at_a_gesture_at_a_stall_and_as_a_devil() {
        for (group, anim_type, empty) in [
            ("sword", ANIM_TYPE_STAND, Some(false)),
            ("sword", ANIM_TYPE_RUN, Some(false)),
            ("default", ANIM_TYPE_EMOTE, Some(true)),
            ("default", RUSH, Some(false)),
            ("default", ANIM_TYPE_VENDOR, Some(true)),
            ("avatar_nasrun2", ANIM_TYPE_RUN, Some(true)),
            ("avatar_wing", ANIM_TYPE_RUN, Some(false)),
            ("default", FLINCHES[0], None),
        ] {
            let told = empty_at(&clip(group, anim_type));
            assert_eq!(told, empty, "{group} {anim_type}");
        }
    }

    #[test]
    fn a_skill_empties_the_hands_at_once_or_as_it_throws_the_weapon_until_it_is_over() {
        let sets = [(CUTS, "0"), (HEALS, "1"), (THROWS, "2")].map(|(name, hides)| {
            let mut row = [""; 27];
            (row[0], row[2], row[5]) = ("1", name, hides);
            row.join("\t")
        });
        let mut thrown = [""; 28];
        (thrown[1], thrown[2], thrown[3]) = (THROWS, "SHOT", "1");
        (thrown[13], thrown[18]) = ("AT_MOV_1TAR", "WEAPON");
        let sheet = [
            "#section\tskillaniset2",
            &sets.join("\n"),
            "#section\tskilleffectset",
            &thrown.join("\t"),
        ];
        let sheet = sheet.join("\n");
        let effects = parse_skilleffect(&sheet).expect("two sections of a sheet");
        let mut app = App::new();
        app.init_resource::<Time>()
            .add_message::<SkillSwingStarted>()
            .insert_resource(Tables {
                skill_effects: ClientSkillEffects::from_table(effects),
                ..default()
            })
            .add_systems(Update, empty_hands);

        let world = app.world_mut();
        let who = world.spawn(PreferredAnimationGroup("sword".into())).id();
        let stand = clip("sword", ANIM_TYPE_STAND);
        let mut player = AnimationPlayer::default();
        player.play(stand.node);
        let library = AnimationLibrary {
            entries: vec![stand],
        };
        let body = world.spawn((library, player, ChildOf(who))).id();

        for (skill, empty) in [
            (CUTS, [false, false]),
            (HEALS, [true, true]),
            (THROWS, [false, true]),
        ] {
            let world = app.world_mut();
            world
                .entity_mut(body)
                .insert(OneShotAttack(ClipPriority::Cast));
            world.write_message(SkillSwingStarted {
                owner: who,
                wrapper: body,
                skill_id: None,
                codename: skill.into(),
                anim_type: None,
                charge_secs: 0.0,
                hit_times: vec![0.5],
                duration_secs: 1.0,
                waits: false,
                target: None,
                flying_speed: None,
                instance: None,
                flight_secs: 0.0,
            });
            for empty in empty {
                let mut time = app.world_mut().resource_mut::<Time>();
                time.advance_by(Duration::from_millis(300));
                app.update();
                let hands = app.world().entity(who).contains::<EmptyHands>();
                assert_eq!(hands, empty, "{skill}");
            }
            app.world_mut().entity_mut(body).remove::<OneShotAttack>();
            app.update();
            assert!(!app.world().entity(who).contains::<EmptyHands>());
        }
    }
}
