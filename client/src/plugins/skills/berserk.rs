//! The glow of a character in berserk: a burst when it begins, loops that last until its body
//! state is another one, and a burst when it ends [F OpenVSRO, e404152d5].
//!
//! Idea: `skilleffect.txt` has a berserk three times, as if it were three skills: the plain one,
//! that of a character with a level, and that of one that is united with a member of its party.
//! When it becomes another one of them, the last one ends and the new one begins. What the
//! character strikes goes by the same three.
//!
//! A level that comes during a berserk changes it at once, in the original only the next one.

use bevy::ecs::query::QueryData;
use bevy::prelude::*;
use packets::agent::prelude::BODY_STATE_BERSERK;

use super::show::CastEffects;
use super::status::spawn_buff_phase;
use crate::assets::textdata::skilleffect::EffectPhase;
use crate::commands::SkeletonBinding;
use crate::plugins::net::berserk::{BerserkLevel, United};
use crate::plugins::net::entities::{BodyState, DisplayName};
use crate::plugins::net::party::PartyRoster;
use crate::plugins::textdata::Tables;

/// The berserk of a character without a level.
pub const CODENAME: &str = "SYSTEM_CH_HWANMODE";
const LEVELED: &str = "SYSTEM_CH_HWAN2MODE";
const UNITED: &str = "SYSTEM_CH_HWAN2LINKMODE";
/// What flies to a character that is united now.
const LIGHT: &str = "SYSTEM_CH_HWAN2LINK_START";

/// What the berserk of a character goes by.
#[derive(QueryData)]
pub(crate) struct Berserk {
    state: Option<&'static BodyState>,
    level: Option<&'static BerserkLevel>,
    united: Option<&'static United>,
}

impl BerserkItem<'_, '_> {
    /// Its codename in `skilleffect.txt`, `None` for who is not in berserk.
    pub fn skill(&self) -> Option<&'static str> {
        self.state.filter(|state| state.0 == BODY_STATE_BERSERK)?;
        let united = self.united.is_some_and(|united| united.0);
        let leveled = self.level.is_some_and(|level| level.0 > 0);
        Some(match (united, leveled) {
            (true, _) => UNITED,
            (false, true) => LEVELED,
            (false, false) => CODENAME,
        })
    }
}

/// The glow that a character shows.
#[derive(Component)]
pub(super) struct BerserkGlow {
    skill: &'static str,
    loops: Vec<Entity>,
}

pub(super) fn show_berserk(
    characters: Query<(
        Entity,
        Berserk,
        Ref<BodyState>,
        &Children,
        Option<&BerserkGlow>,
    )>,
    skeletons: Query<&SkeletonBinding>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (who, berserk, state, children, glow) in &characters {
        let skill = berserk.skill();
        if skill == glow.map(|glow| glow.skill) {
            continue;
        }
        // Until its body is there, nothing can hang on its bones.
        let Some(body) = children.iter().find(|child| skeletons.contains(*child)) else {
            continue;
        };
        let mut show = |skill: &str, phase| {
            let rows = tables.skill_effects.get(skill);
            let effects = rows.map(|rows| {
                spawn_buff_phase(rows, phase, body, &skeletons, &asset_server, &mut commands)
            });
            effects.unwrap_or_default()
        };
        if let Some(glow) = glow {
            show(glow.skill, EffectPhase::Deact);
        }
        // Who comes into view in berserk has long begun it.
        let begins = state.added() != state.last_changed();
        if let Some(skill) = skill.filter(|_| begins) {
            show(skill, EffectPhase::ActS);
        }
        let new = skill.map(|skill| BerserkGlow {
            skill,
            loops: show(skill, EffectPhase::ActL),
        });

        for &effect in glow.iter().flat_map(|glow| &glow.loops) {
            commands.entity(effect).try_despawn();
        }
        let mut who = commands.entity(who);
        match new {
            Some(glow) => who.try_insert(glow),
            None => who.try_remove::<BerserkGlow>(),
        };
    }
}

/// A light flies to who is united now, from each other member of the own party that is in
/// berserk and has a level.
pub(super) fn send_lights(
    glows: Query<(Entity, &DisplayName, &BerserkGlow), Changed<BerserkGlow>>,
    others: Query<(Entity, &DisplayName, Berserk)>,
    party: Res<PartyRoster>,
    mut effects: CastEffects,
) {
    let is_member = |name: &DisplayName| {
        let mut members = party.members.iter();
        members.any(|member| member.name.as_ref() == Some(&name.0))
    };
    for (who, name, glow) in &glows {
        if glow.skill != UNITED || !is_member(name) {
            continue;
        }
        for (other, name, berserk) in &others {
            let shines = [Some(LEVELED), Some(UNITED)].contains(&berserk.skill());
            if other != who && shines && is_member(name) {
                effects.show(LIGHT, other, who);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;
    use packets::agent::prelude::{PartyMemberCore, BODY_STATE_NONE};

    use super::*;
    use crate::assets::efp::JMXVEFF;
    use crate::plugins::textdata::ClientSkillEffects;

    /// Where the bursts show, and the loops of each berserk.
    const BONES: [&str; 4] = ["Bip01", CODENAME, LEVELED, UNITED];

    fn app() -> App {
        let tables = Tables {
            skill_effects: ClientSkillEffects::from_emissions(&[
                [CODENAME, "ACT_S", "burst.efp", "Bip01"],
                [CODENAME, "ACT_L", "keep.efp", CODENAME],
                [CODENAME, "DEACT", "over.efp", "Bip01"],
                [LEVELED, "ACT_L", "keep.efp", LEVELED],
                [UNITED, "ACT_L", "keep.efp", UNITED],
                [LIGHT, "SHOT", "light.efp", "Bip01"],
            ]),
            ..default()
        };
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .init_resource::<PartyRoster>()
            .insert_resource(tables)
            .add_systems(Update, (show_berserk, send_lights).chain());
        app
    }

    /// A body for `who`, and its bones.
    fn give_body(app: &mut App, who: Entity) -> (Entity, [Entity; 4]) {
        let world = app.world_mut();
        let bones = BONES.map(|_| world.spawn_empty().id());
        let names = BONES.map(String::from).into_iter();
        let binding = SkeletonBinding {
            bones: names.zip(bones).collect(),
            bind_poses: HashMap::new(),
        };
        (world.spawn((binding, ChildOf(who))).id(), bones)
    }

    /// How many effects are at `place`.
    fn effects(app: &App, place: Entity) -> usize {
        let children = app.world().get::<Children>(place);
        children.map_or(0, |effects| effects.len())
    }

    #[test]
    fn a_glow_goes_by_the_level_and_the_party() {
        let mut app = app();
        let who = app.world_mut().spawn(BodyState(BODY_STATE_NONE)).id();
        let (_, bones) = give_body(&mut app, who);
        app.update();
        for (state, level, united, shown) in [
            (BODY_STATE_BERSERK, 0, false, [1, 1, 0, 0]),
            (BODY_STATE_BERSERK, 1, false, [2, 0, 1, 0]),
            (BODY_STATE_BERSERK, 1, true, [2, 0, 0, 1]),
            (BODY_STATE_BERSERK, 0, false, [3, 1, 0, 0]),
            (BODY_STATE_NONE, 0, false, [4, 0, 0, 0]),
        ] {
            let now = (BodyState(state), BerserkLevel(level), United(united));
            app.world_mut().entity_mut(who).insert(now);
            for _ in 0..2 {
                app.update();
                assert_eq!(bones.map(|bone| effects(&app, bone)), shown);
            }
        }
    }

    /// Its body comes later than the state it spawned with.
    #[test]
    fn who_comes_into_view_in_berserk_shows_no_beginning() {
        let mut app = app();
        let who = app.world_mut().spawn(BodyState(BODY_STATE_BERSERK)).id();
        app.update();
        let (_, bones) = give_body(&mut app, who);
        app.update();
        assert_eq!(bones.map(|bone| effects(&app, bone)), [0, 1, 0, 0]);
    }

    #[test]
    fn a_light_comes_from_each_member_in_berserk_that_has_a_level() {
        let mut app = app();
        let characters = [
            ("Hero", BODY_STATE_BERSERK, 1),
            ("Friend", BODY_STATE_BERSERK, 1),
            ("Novice", BODY_STATE_BERSERK, 0),
            ("Idler", BODY_STATE_NONE, 1),
            ("Stranger", BODY_STATE_BERSERK, 1),
        ];
        let members = characters[..4].iter().map(|(name, ..)| PartyMemberCore {
            name: Some(name.to_string()),
            ..default()
        });
        let members = members.collect();
        app.world_mut().resource_mut::<PartyRoster>().members = members;
        let characters = characters.map(|(name, state, level)| {
            let who = (DisplayName(name.into()), BodyState(state));
            let who = app.world_mut().spawn((who, BerserkLevel(level))).id();
            (who, give_body(&mut app, who).0)
        });
        app.update();

        let (hero, _) = characters[0];
        app.world_mut().entity_mut(hero).insert(United(true));
        app.update();
        let lights = characters.map(|(_, body)| effects(&app, body));
        assert_eq!(lights, [0, 1, 0, 0, 0]);
    }
}
