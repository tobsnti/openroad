//! What the player sees of who is hidden: a game master, a rogue in stealth or whom a wizard
//! made invisible. The server goes on telling about them, and each client decides by itself
//! whether to draw them [F OpenVSRO, e404152d5].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use packets::agent::prelude::{
    BODY_STATE_GM_INVISIBLE, BODY_STATE_INVISIBLE, BODY_STATE_STEALTH,
};

use crate::assets::textdata::skilldata::{SkillDataRow, Veil};
use crate::plugins::gm::GmState;
use crate::plugins::net::entities::{BodyState, DisplayName};
use crate::plugins::net::party::PartyRoster;
use crate::plugins::player::Player;
use crate::plugins::skills::status::ActiveBuffs;
use crate::plugins::textdata::Tables;

/// How much the player sees of a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Whole,
    /// It is translucent.
    Ghost,
    /// It is as good as not there: not drawn, without a name, and no click finds it.
    Nothing,
}

#[derive(SystemParam)]
pub struct Stealth<'w, 's> {
    gm: Res<'w, GmState>,
    party: Res<'w, PartyRoster>,
    tables: Res<'w, Tables>,
    own: Query<'w, 's, (&'static GlobalTransform, Option<&'static ActiveBuffs>), With<Player>>,
    others: Query<'w, 's, Other, Without<Player>>,
}

type Other = (
    &'static BodyState,
    &'static GlobalTransform,
    Option<&'static DisplayName>,
    Option<&'static ActiveBuffs>,
);

/// Whether a character in this state hides by a skill.
pub fn hides(body: BodyState) -> bool {
    matches!(body.0, BODY_STATE_STEALTH | BODY_STATE_INVISIBLE)
}

impl Stealth<'_, '_> {
    /// Only another game master sees one who is invisible. Who hides by a skill is seen by its
    /// party, by who can detect it from where he stands, and by all once a skill on it shows it
    /// [F OpenVSRO, e404152d5].
    pub fn look(&self, who: Entity) -> Look {
        let Ok((body, at, name, buffs)) = self.others.get(who) else {
            return Look::Whole;
        };
        let is_seen = if body.0 == BODY_STATE_GM_INVISIBLE {
            self.gm.is_gm
        } else {
            let hiding = buffs.filter(|_| hides(*body));
            let Some((_, veil)) = self.veils(hiding, "hide").next() else {
                return Look::Whole;
            };
            let mut shown = self.veils(buffs, "dttp");
            self.is_comrade(name)
                || shown.any(|(_, shows)| shows.covers(veil))
                || self.detects(veil, at.translation())
        };
        if is_seen {
            Look::Ghost
        } else {
            Look::Nothing
        }
    }

    fn is_comrade(&self, name: Option<&DisplayName>) -> bool {
        let name = name.map(|name| name.0.as_str());
        let mut members = self.party.members.iter();
        name.is_some() && members.any(|member| member.name.as_deref() == name)
    }

    /// Whether the player sees through `veil` at `at`: as far as the skill says.
    fn detects(&self, veil: Veil, at: Vec3) -> bool {
        self.own.single().is_ok_and(|(own, buffs)| {
            self.veils(buffs, "dtt").any(|(row, sees)| {
                let reach = match row.param("efr") {
                    Some(&[2, 1, reach, ..]) => reach as f32,
                    _ => f32::INFINITY,
                };
                sees.covers(veil) && own.translation().distance(at) <= reach
            })
        })
    }

    /// The veils that `buffs` have under `key`, see [`SkillDataRow::veil`].
    fn veils<'a>(
        &'a self,
        buffs: Option<&'a ActiveBuffs>,
        key: &'a str,
    ) -> impl Iterator<Item = (&'a SkillDataRow, Veil)> {
        let buffs = buffs.into_iter().flat_map(|buffs| &buffs.0);
        buffs.filter_map(move |buff| {
            let row = self.tables.skill_data.get(&(buff.skill_id? as i32))?;
            Some((row, row.veil(key)?))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::textdata::test_skill;
    use crate::plugins::skills::status::BuffInstance;
    use crate::plugins::textdata::ClientSkillData;
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::prelude::{PartyMemberCore, BODY_STATE_NONE};

    /// A rogue hides by the first two, a wizard by the third. The first skill of a rogue against
    /// that lets him see them, that of a warrior everybody [V user's skilldata].
    const SKILLS: [(i32, &str); 5] = [
        (9374, "dura 60000 hide 1 3 50 skc 12 10 0"),
        (9379, "dura 120000 hide 1 8 50 skc 12 10 0"),
        (10193, "dura 60000 hide 2 3 50 skc 12 10 0"),
        (9384, "dura 60000 dtt 5 3 efr 2 1 100 0 0 10"),
        (8469, "dura 120000 dttp 5 3 efr 1 1 100 0 0 26"),
    ];

    fn world() -> World {
        let mut world = World::new();
        world.init_resource::<GmState>();
        world.init_resource::<PartyRoster>();
        let skills = SKILLS.map(|(id, params)| (id, test_skill(id, params)));
        world.insert_resource(Tables {
            skill_data: ClientSkillData::from_rows(skills),
            ..default()
        });
        world
    }

    fn buffs(skills: &[u32]) -> ActiveBuffs {
        let buff = |skill: &u32| BuffInstance {
            codename: String::new(),
            timer: Timer::default(),
            loop_effects: Vec::new(),
            icon: None,
            instance_id: None,
            skill_id: Some(*skill),
            partner: None,
        };
        ActiveBuffs(skills.iter().map(buff).collect())
    }

    /// How the player sees another who is this far from it, by the skills that run on both.
    fn look(world: &mut World, state: u8, on_him: &[u32], on_it: &[u32], distance: f32) -> Look {
        let player = (Player, GlobalTransform::default(), buffs(on_it));
        let other = (
            BodyState(state),
            GlobalTransform::from_xyz(distance, 0.0, 0.0),
            DisplayName("Rogue".to_string()),
            buffs(on_him),
        );
        let [player, other] = [world.spawn(player).id(), world.spawn(other).id()];
        let look = move |stealth: Stealth| stealth.look(other);
        let look = world.run_system_once(look).unwrap();
        world.despawn(player);
        world.despawn(other);
        look
    }

    #[test]
    fn who_hides_is_seen_by_a_skill_of_the_same_kind_and_level() {
        let mut world = world();
        let (stealth, invisible) = (BODY_STATE_STEALTH, BODY_STATE_INVISIBLE);
        for (state, on_him, on_it, distance, expected) in [
            (stealth, [9374, 0], 0, 10.0, Look::Nothing),
            (stealth, [9374, 0], 9384, 100.0, Look::Ghost),
            (stealth, [9374, 0], 9384, 101.0, Look::Nothing),
            (stealth, [9379, 0], 9384, 10.0, Look::Nothing),
            (invisible, [10193, 0], 9384, 10.0, Look::Nothing),
            (stealth, [9374, 8469], 0, 500.0, Look::Ghost),
            (stealth, [0, 0], 0, 10.0, Look::Whole),
            (BODY_STATE_NONE, [9374, 0], 0, 10.0, Look::Whole),
        ] {
            let look = look(&mut world, state, &on_him, &[on_it], distance);
            assert_eq!(look, expected, "{state} {on_him:?} {on_it} {distance}");
        }
    }

    #[test]
    fn the_party_of_who_hides_sees_him_and_a_game_master_another() {
        let mut world = world();
        let looks = |world: &mut World| {
            let hidden = [(BODY_STATE_STEALTH, 9374), (BODY_STATE_GM_INVISIBLE, 0)];
            hidden.map(|(state, skill)| look(world, state, &[skill], &[], 10.0))
        };
        assert_eq!(looks(&mut world), [Look::Nothing; 2]);
        world.resource_mut::<PartyRoster>().members = vec![PartyMemberCore {
            name: Some("Rogue".to_string()),
            ..default()
        }];
        assert_eq!(looks(&mut world), [Look::Ghost, Look::Nothing]);
        world.resource_mut::<GmState>().is_gm = true;
        assert_eq!(looks(&mut world), [Look::Ghost; 2]);
    }
}
