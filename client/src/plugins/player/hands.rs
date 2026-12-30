//! A character has nothing in its hands, neither weapon nor shield, while it makes a gesture, keeps
//! a stall or moves as a devil, and while it casts a skill that wants the hands free
//! [F OpenVSRO, e404152d5: CICharactor::ApplyActionFlagRule, CICharactor::State13_Enter,
//! CIDecoSkill]. What it holds is hidden by `plugins::cos::riding`, as in the saddle.

use bevy::ecs::change_detection::Tick;
use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;

use super::{ClipPriority, OneShotAttack};
use crate::assets::bsr::resource::{ANIM_TYPE_EMOTE, ANIM_TYPE_PICKUP, ANIM_TYPE_VENDOR};
use crate::assets::textdata::skilleffect::HidesWeapon;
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

fn empty_hands(
    mut casts: MessageReader<SkillSwingStarted>,
    // The bodies in a skill that wants the hands free, and since when they have its clip.
    mut casting: Local<EntityHashMap<Tick>>,
    tables: Res<Tables>,
    clips: Query<Ref<OneShotAttack>>,
    characters: Query<(Entity, &Children, Has<EmptyHands>), With<PreferredAnimationGroup>>,
    bodies: Query<(&AnimationLibrary, &AnimationPlayer)>,
    mut commands: Commands,
) {
    for cast in casts.read() {
        let skill = tables.skill_effects.get(&cast.codename);
        if skill.is_none_or(|skill| skill.aniset.hides_weapon != Some(HidesWeapon::AtOnce)) {
            continue;
        }
        // A power has no clip of its own.
        if let Ok(clip) = clips.get(cast.wrapper) {
            if clip.0 == ClipPriority::Cast {
                casting.insert(cast.wrapper, clip.last_changed());
            }
        }
    }
    casting.retain(|body, since| {
        let clip = clips.get(*body);
        clip.is_ok_and(|clip| clip.last_changed() == *since)
    });

    for (who, children, empty) in &characters {
        let wanted = children.iter().find_map(|body| {
            let (library, player) = bodies.get(body).ok()?;
            if casting.contains_key(&body) {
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
    use super::*;
    use crate::assets::bsr::resource::{ANIM_TYPE_RUN, ANIM_TYPE_STAND};
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::plugins::textdata::ClientSkillEffects;

    const HEALS: &str = "SKILL_CH_WATER_HEAL_A";
    const CUTS: &str = "SKILL_CH_SWORD_CHAIN_A";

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
    fn a_skill_that_wants_free_hands_has_them_until_it_is_over() {
        let sets = [(HEALS, "1"), (CUTS, "0")].map(|(name, hides)| {
            let mut row = [""; 27];
            (row[0], row[2], row[5]) = ("1", name, hides);
            row.join("\t")
        });
        let sets = sets.join("\n");
        let sheet = format!("#section\tskillaniset2\n{sets}\n#section\tskilleffectset\n");
        let effects = parse_skilleffect(&sheet).expect("two sections of a sheet");
        let mut app = App::new();
        app.add_message::<SkillSwingStarted>()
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

        for (skill, empty) in [(CUTS, false), (HEALS, true)] {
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
                hit_times: Vec::new(),
                duration_secs: 1.0,
                waits: false,
                target: None,
                flying_speed: None,
                instance: None,
                flight_secs: 0.0,
            });
            for _ in 0..2 {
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
