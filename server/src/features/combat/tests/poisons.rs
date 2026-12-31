//! The poisons of the rogues: what passive skills add to them, and the trap on the ground.

use packets::agent::ingame::SkillEvent;
use packets::Packet;

use super::super::ailment::bring;
use super::ailment::bars;
use super::curse::{outside, versed};
use crate::features::testing::fight::{self, arena, over, refused, MANGNYANG};
use crate::features::testing::{send, steps};
use crate::skill_object::SkillObject;
use crate::store::Position;
use crate::world::World;

/// SKILL_EU_ROG_POISONA_ROUND_A_01 with its poison at every cast instead of 80 in 100, and
/// SKILL_EU_ROG_POIS_DAGP_POISON_A_01.
const FIELD: &str = "9423 598 1 2 1000 1166 7000 0 0 efr 1 1 60 5 0 24 ps 92 100 86 \
    getv RPDU getv RPTU
9705 621 1 0 0 0 0 0 0 setv RPDU 19 0 setv RPTU 30";

/// SKILL_EU_ROG_POISONA_FIELD_A_01, the same way.
const TRAP: &str = "9432 600 1 2 2000 1166 60000 0 0 dura 30000 puls 3000 \
    efr 3 1 100 5 0 24 ps 108 100 120 getv RPDU getv RPTU";

/// SKILL_EU_ROG_POISONA_BLADE_A_01 and SKILL_EU_ROG_POIS_DAGP_MAINTAIN_A_01.
const WEAPON: &str = "9402 594 1 1 0 0 6000 1 26 dura 6000 att 8 0 0 0 0 ps 48 20 27 \
    getv RPDU getv RPTU getv RPBU
9716 622 1 0 0 0 0 0 0 setv RPBU 1000";

/// When the trap strikes, in `told`, and how many.
fn turns(told: &[(u64, Packet)]) -> Vec<(u64, usize)> {
    let turn = |(step, packet): &(u64, Packet)| match packet {
        Packet::SkillEvent(SkillEvent::Pulse { damage, .. }) => {
            Some((*step, damage.entities.len()))
        }
        _ => None,
    };
    told.iter().filter_map(turn).collect()
}

/// It takes 19 HP more each time and lasts 30 s longer, for its row names both
/// [F OpenVSRO, e404152d5].
#[test]
fn passive_skills_add_to_a_poison() {
    let (mut world, a, uid, mob) = versed(FIELD, arena(MANGNYANG));
    bring(&mut world, uid, mob, 9423, 1);
    steps(&mut world, 64);
    assert_eq!(world.monster(mob).unwrap().hp, 9000 - 2 * (86 + 19));
    let left = (92 + 30) * 30 - 64;
    let told = bars(&over(&mut world, a, left + 1));
    let cured = told.iter().find(|(_, bars)| bars.bad_status == Some(0));
    assert_eq!(cured.map(|(step, _)| *step), Some(left));
}

/// The poison on a weapon stays on it longer, and its 0xB0BD says how many ms [F OpenVSRO,
/// e404152d5].
#[test]
fn a_passive_skill_lets_an_imbue_run_longer() {
    let (mut world, a, uid, _) = versed(WEAPON, arena(MANGNYANG));
    send(&mut world, a, fight::cast(9402));
    let told = over(&mut world, a, 195).into_iter();
    let mut longer = told.filter_map(|(_, packet)| match packet {
        Packet::BuffAdd(buff) => Some(buff.skill_fields),
        _ => None,
    });
    assert_eq!(longer.next().as_deref(), Some(&1000_u32.to_le_bytes()[..]));
    assert!(world.boosts(uid).imbue.is_some());
    steps(&mut world, 30);
    assert!(world.boosts(uid).imbue.is_none());
}

/// It poisons five of those within 100 units, as soon as one is there and then every 3 s, for
/// 30 s. In a town nobody lays it [F OpenVSRO, e404152d5].
#[test]
fn a_trap_poisons_five_every_3_s() {
    let (mut world, a, ..) = versed(TRAP, arena(MANGNYANG));
    assert_eq!(refused(&mut world, a, fight::cast(9432)), Some(0x3018));

    let (mut world, a, ..) = versed(TRAP, outside(&MANGNYANG.repeat(7)));
    send(&mut world, a, fight::cast(9432));
    let turns = turns(&over(&mut world, a, 35 * 30));
    let first = turns[0].0;
    let expected: Vec<_> = (0..10).map(|n| (first + 90 * n, 5)).collect();
    assert_eq!(turns, expected);
    assert_eq!(world.skill_objects().count(), 0);
}

/// Its caster need not see who comes, but goes for its time, and it goes with him
/// [F OpenVSRO, e404152d5].
#[test]
fn a_trap_strikes_far_from_its_caster_while_he_lives() {
    let (mut world, a, uid, mob) = versed(TRAP, arena(MANGNYANG));
    let here = world.player(uid).unwrap().character.position;
    let position = Position {
        x: here.x + 900.0,
        ..here
    };
    let model = world.monster(mob).unwrap().ref_id;
    let far = world.place_monster(model, position).unwrap();
    assert!(!world.knows(a, far));
    let ends = world.steps() + 900;
    world.add_skill_object(SkillObject {
        skill: 9432,
        caster: uid,
        guild: None,
        position,
        ends,
        strikes_at: 0,
    });
    let hp = |world: &World| world.monster(far).unwrap().hp;
    let before = hp(&world);
    steps(&mut world, 11);
    assert!(hp(&world) < before);
    assert_eq!(world.monster(mob).unwrap().hp, 9000);
    world.player_mut(uid).unwrap().character.hp = 0;
    steps(&mut world, 9);
    assert_eq!(world.skill_objects().count(), 0);
}
