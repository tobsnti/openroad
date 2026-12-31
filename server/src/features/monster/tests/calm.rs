//! Skills that let monsters feel less threatened.

use packets::agent::ingame::{ActionCommand, ActionTarget, ObjectActionRequest};
use packets::Packet;

use super::hero;
use crate::features::monster::fight::foe;
use crate::features::testing::fight::{cast, lair, learn, learn_aid, over};
use crate::features::testing::{character, row, send, shard};
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// SKILL_EU_WARLOCK_CONFUSIONA_AGGROLOW_A_01 and SKILL_EU_BARD_FORGETA_AGGRO_A_01, here with
/// any weapon and for 29 MP.
const MIRAGE: &str = "11149 717 1 2 334 1166 10000 0 29 efr 1 1 250 4 0 16 dtnt 2544 0 mwdt 567";
const WAVE: &str = "11406 746 1 2 0 2000 5000 1291845632 29 efr 1 2 100 4 0 16 ovl2 34 \
    dtnt 2464 0 mwdt 850 getv BDMD";

/// Hero, who learned both and holds ITEM_EU_STAFF_01_A, and Second, 140 units east of him,
/// in the game with a Mangnyang so far `east` of Hero each.
fn pair(east: &[f32]) -> (World, [(SessionId, u32); 2], Vec<u32>) {
    let at = |east| format!("1933\t25000\t{}\t0.0\t1419.0\r\n", 969.0 + east);
    let mut refdata = lair(&east.iter().map(at).collect::<String>(), "0");
    let mut skills = learn(&mut refdata, MIRAGE);
    skills.push(learn_aid(&mut refdata, WAVE, true));
    let kind = [(1, "11185"), (9, "3"), (10, "1"), (11, "6"), (12, "15")];
    let attack = [
        (94, "6"),
        (100, "28"),
        (101, "37"),
        (102, "35"),
        (103, "45"),
    ];
    let staff = row(160, &[kind, attack].concat());
    refdata.add_items(&staff).unwrap();
    let hero = Character {
        skills,
        intellect: 68,
        equipment: vec![Item::one(6, 11185)],
        ..hero()
    };
    let second = character("Second", 1109.0, 1419.0);
    let (world, cast) = shard(refdata, |_| {}, vec![hero, second]);
    let mut mobs: Vec<_> = world
        .monsters()
        .map(|(uid, m)| (m.position.x, uid))
        .collect();
    mobs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mobs = mobs.into_iter().map(|(_, uid)| uid).collect();
    (world, [cast[0], cast[1]], mobs)
}

/// On whom the client of `session` sees a skill work once within half a second after it
/// `asked` for it.
fn seen_on(world: &mut World, session: SessionId, asked: ObjectActionRequest) -> Vec<u32> {
    send(world, session, asked);
    let seen = over(world, session, 15).into_iter();
    let on = seen.filter_map(|(_, packet)| match packet {
        Packet::BuffAdd(add) if add.buff_instance_id == 0 => Some(add.unique_id),
        _ => None,
    });
    on.collect()
}

/// Hero threatens the Mangnyang with 3450. A Mirage takes 2544 and 567 % of the middle of
/// the 28 and 35 of his staff off that, and it turns to Second once he threatens it with more
/// than the 728 that are left [F OpenVSRO, e404152d5].
#[test]
fn a_mirage_makes_a_monster_mind_its_caster_less() {
    let (mut world, [(s, hero), (_, second)], mobs) = pair(&[10.0]);
    world.hurt(hero, mobs[0], 3000);
    over(&mut world, s, 9);
    world.hurt(second, mobs[0], 727);
    assert_eq!(seen_on(&mut world, s, cast(11149)), mobs);
    for whom in [hero, second] {
        world.hurt(second, mobs[0], 1);
        assert_eq!(foe(&world, mobs[0]), Some(whom));
    }
}

/// The four nearest of five let go of Hero, whom they mind less than that.
#[test]
fn a_mirage_makes_four_monsters_let_go() {
    let (mut world, [(s, hero), _], mobs) = pair(&[20.0, 45.0, 70.0, 95.0, 120.0]);
    mobs.iter().for_each(|mob| world.hurt(hero, *mob, 50));
    assert_eq!(seen_on(&mut world, s, cast(11149)), mobs[..4]);
    let foes = mobs.iter().map(|mob| foe(&world, *mob));
    assert_eq!(
        foes.collect::<Vec<_>>(),
        [None, None, None, None, Some(hero)]
    );
}

/// With no monster within 250 units it is seen on its caster [F OpenVSRO, e404152d5].
#[test]
fn a_mirage_for_nobody_is_seen_on_its_caster() {
    let (mut world, [(s, hero), _], _) = pair(&[300.0]);
    assert_eq!(seen_on(&mut world, s, cast(11149)), [hero]);
}

/// A Discord Wave on Second is for the monsters within 100 units of him, and makes them mind
/// him less, not its caster.
#[test]
fn a_discord_wave_calms_the_monsters_around_another() {
    let (mut world, [(s, hero), (_, second)], mobs) = pair(&[10.0, 150.0, 165.0]);
    for (mob, whom) in mobs.iter().zip([second, second, hero]) {
        world.hurt(whom, *mob, 50);
    }
    let wave = ObjectActionRequest::Execute(ActionCommand::CastSkill {
        ref_skill_id: 11406,
        target: ActionTarget::Entity { unique_id: second },
    });
    assert_eq!(seen_on(&mut world, s, wave), mobs[1..]);
    let foes = mobs.iter().map(|mob| foe(&world, *mob));
    assert_eq!(foes.collect::<Vec<_>>(), [Some(second), None, Some(hero)]);
}
