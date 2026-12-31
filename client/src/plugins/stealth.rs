//! What the player sees of who is hidden: a game master, a rogue in stealth or whom a wizard
//! made invisible, and of the trap of a wizard. The server goes on telling about them, and each
//! client decides by itself whether to draw them [F OpenVSRO, e404152d5].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use packets::agent::prelude::{BODY_STATE_GM_INVISIBLE, BODY_STATE_INVISIBLE, BODY_STATE_STEALTH};

use crate::assets::textdata::skilldata::{SkillDataRow, Veil};
use crate::plugins::gm::GmState;
use crate::plugins::net::entities::{BodyState, DisplayName, NetworkId};
use crate::plugins::net::party::PartyRoster;
use crate::plugins::player::Player;
use crate::plugins::skills::ground::SkillObject;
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
    on_the_ground: Query<'w, 's, (&'static SkillObject, &'static NetworkId)>,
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
        if let Ok((object, uid)) = self.on_the_ground.get(who) {
            return match self.finds(object, uid) {
                true => Look::Whole,
                false => Look::Nothing,
            };
        }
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

    /// Whether the player sees what lies on the ground. If its skill hides it, only who laid it
    /// and has the other end of its link does, and who can detect it, however far it is.
    fn finds(&self, object: &SkillObject, uid: &NetworkId) -> bool {
        let row = self.tables.skill_data.get(&(object.0 as i32));
        let Some(veil) = row.and_then(|row| row.veil("hide")) else {
            return true;
        };
        self.own.single().is_ok_and(|(_, buffs)| {
            let running = buffs.into_iter().flat_map(|buffs| &buffs.0);
            let mut held = running.filter_map(|buff| buff.partner.as_ref());
            held.any(|held| held.uid == uid.0)
                || self.veils(buffs, "dtt").any(|(_, sees)| sees.covers(veil))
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
    use crate::plugins::skills::status::{BuffInstance, Partner};
    use crate::plugins::textdata::ClientSkillData;
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::prelude::{PartyMemberCore, BODY_STATE_NONE};

    /// A rogue hides by the first two, a wizard by the third. The first skill of a rogue against
    /// that lets him see them, that of a warrior everybody. The last is the trap of a wizard
    /// [V user's skilldata].
    const SKILLS: [(i32, &str); 6] = [
        (9374, "dura 60000 hide 1 3 50 skc 12 10 0"),
        (9379, "dura 120000 hide 1 8 50 skc 12 10 0"),
        (10193, "dura 60000 hide 2 3 50 skc 12 10 0"),
        (9384, "dura 60000 dtt 5 3 efr 2 1 100 0 0 10"),
        (8469, "dura 120000 dttp 5 3 efr 1 1 100 0 0 26"),
        (10283, "dura 120000 lnks 14 300 1 1 hide 4 1 50"),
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

    /// That another trap of the same skill is its own tells it nothing.
    #[test]
    fn who_laid_a_trap_sees_it_and_who_can_detect_it() {
        let mut world = world();
        let far = GlobalTransform::from_xyz(500.0, 0.0, 0.0);
        let trap = (SkillObject(10283), NetworkId(9), far);
        let trap = world.spawn(trap).id();
        let holds = |uid| {
            let mut own = buffs(&[10283]);
            let name = String::new();
            own.0[0].partner = Some(Partner { uid, name });
            own
        };
        let on_it = [holds(9), holds(8), buffs(&[9384]), buffs(&[10193])];
        let looks = on_it.map(|own| {
            let player = world.spawn((Player, GlobalTransform::default(), own)).id();
            let look = move |stealth: Stealth| stealth.look(trap);
            let look = world.run_system_once(look).unwrap();
            world.despawn(player);
            look
        });
        let [whole, nothing] = [Look::Whole, Look::Nothing];
        assert_eq!(looks, [whole, nothing, whole, nothing]);
    }
}
