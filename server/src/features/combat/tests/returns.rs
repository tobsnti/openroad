//! Who strikes one that gives back a part of each hit.

use packets::agent::ingame::{ActionKind, CharacterDied, ObjectActionUpdate, SkillEvent};
use packets::Packet;

use super::blow::bite;
use super::foes::{crowd, hp, BLUE, RED};
use super::hero;
use super::kill::levels;
use crate::features::buff::api as buff;
use crate::features::combat::blow::give_back;
use crate::features::movement::api::mount;
use crate::features::testing::fight::{against, attack, lair, learn_one, over, MANGNYANG};
use crate::features::testing::{frames, horse_row, send, HORSE};
use crate::world::World;

/// SKILL_EU_WARLOCK_SOULA_RETURN_A_01, here for every hit and without its weapon.
const PAIN: &str = "11110 711 1 2 0 1166 120000 91 230 dura 45000 dmgr 100 30 30 150";

/// What `told` says of the hits that `uid` got back: whether they killed it, and what each took.
fn given(told: &[(u64, Packet)], uid: u32) -> Vec<(bool, Vec<u32>)> {
    let given = told.iter().filter_map(|(_, packet)| match packet {
        Packet::SkillEvent(SkillEvent::Damage {
            killing_blow,
            target,
            damage,
            ..
        }) if *target == uid => Some((*killing_blow, damage.clone())),
        _ => None,
    });
    given.collect()
}

/// Has the buff `id` on `uid`.
fn buffed(world: &mut World, uid: u32, id: u32) {
    let pain = world.refdata().buff(id).unwrap();
    buff::finish(world, uid, &pain, 0, Some(uid));
}

/// The Mangnyang, 10 units away, bites Hero twice, who has the buff `line`, once `before` is
/// done with them: their uids and what it is [`given`].
fn bitten(
    line: &str,
    before: impl FnOnce(&mut World, [u32; 2]),
) -> (World, [u32; 2], Vec<(bool, Vec<u32>)>) {
    let mut refdata = lair(MANGNYANG, "0");
    refdata.add_characters(&horse_row()).unwrap();
    let pain = learn_one(&mut refdata, line, false);
    let (mut world, s, uid, mob) = against(refdata, hero());
    buffed(&mut world, uid, pain);
    before(&mut world, [uid, mob]);
    frames(&mut world, s);
    bite(&mut world, uid, 40.0, false);
    let told = over(&mut world, s, 1);
    (world, [uid, mob], given(&told, mob))
}

/// What a monster is given back counts for nobody, unless it dies of it. It is given nothing
/// from as far away as the range, or by who rides [F OpenVSRO, e404152d5].
#[test]
fn a_monster_is_given_back_a_part_of_each_hit() {
    let (world, [uid, mob], told) = bitten(PAIN, |_, _| {});
    let part = (239 - hp(&world, uid)) / 2 * 30 / 100;
    assert!(part > 0);
    assert_eq!(told, [(false, vec![part; 2])]);
    let monster = world.monster(mob).unwrap();
    let left = (monster.hp, monster.hurt_by.clone());
    assert_eq!(left, (54 - 2 * part, vec![]));

    let weak = |world: &mut World, [_, mob]: [u32; 2]| world.monster_mut(mob).unwrap().hp = 1;
    let (world, [uid, mob], told) = bitten(PAIN, weak);
    assert_eq!(told, [(true, vec![part; 2])]);
    let monster = world.monster(mob).unwrap();
    let left = (monster.hp, monster.hurt_by.clone());
    assert_eq!(left, (0, vec![(uid, 1)]));

    let near = PAIN.replace("150", "10");
    assert_eq!(bitten(&near, |_, _| {}).2, []);
    let rides = |world: &mut World, [uid, _]: [u32; 2]| mount(world, uid, HORSE, 983);
    assert_eq!(bitten(PAIN, rides).2, []);
}

/// One that dies of its own bite lies still for the 5 s that its body stays.
#[test]
fn a_monster_that_dies_of_its_own_bite_bites_no_more() {
    let mut refdata = lair(MANGNYANG, "0");
    let whole = PAIN.replace("30 30", "100 100");
    let pain = learn_one(&mut refdata, &whole, false);
    let (mut world, s, uid, mob) = against(refdata, hero());
    buffed(&mut world, uid, pain);
    world.monster_mut(mob).unwrap().hp = 1;
    world.hurt(uid, mob, 1);
    let told = over(&mut world, s, 600);
    let mut told = told.into_iter().map(|(_, packet)| packet);
    let dies = |packet| match packet {
        Packet::SkillEvent(SkillEvent::Damage {
            killing_blow,
            target,
            ..
        }) => killing_blow && target == mob,
        _ => false,
    };
    assert!(told.any(dies));
    let bites = told.filter(|packet| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, .. }) => *source == mob,
        _ => false,
    });
    assert_eq!(bites.count(), 0);
}

#[test]
fn a_character_is_given_back_a_part_of_each_hit() {
    let mut refdata = levels();
    let pain = learn_one(&mut refdata, PAIN, false);
    let (mut world, all) = crowd(refdata, &[], &[RED, BLUE]);
    let ((s, uid), (_, foe)) = (all[0], all[1]);
    buffed(&mut world, foe, pain);
    frames(&mut world, s);
    send(&mut world, s, attack(foe));
    let told = over(&mut world, s, 2);
    let dealt = told.iter().find_map(|(_, packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
            kind: ActionKind::Attack { damage },
            ..
        }) => damage.as_ref(),
        _ => None,
    });
    let hits = dealt.unwrap().entities[0].hits.iter();
    let parts = hits.map(|hit| hit.value().unwrap().amount * 30 / 100);
    let parts: Vec<u32> = parts.filter(|part| *part > 0).collect();
    assert_eq!(hp(&world, uid), 239 - parts.iter().sum::<u32>());
    assert_eq!(given(&told, uid), [(false, parts)]);
}

/// [F OpenVSRO, e404152d5].
#[test]
fn a_character_dies_of_its_own_hits_by_a_monster_or_a_foe_in_free_battle() {
    let causes = [
        ([0, 0], false, CharacterDied::NOBODY),
        ([RED, BLUE], false, CharacterDied::FREE_BATTLE),
        ([0, 0], true, CharacterDied::MONSTER),
    ];
    for (capes, of_monster, cause) in causes {
        let (mut world, all) = crowd(levels(), &[], &capes);
        let (s, uid) = all[0];
        let mob = world.monsters().next().unwrap().0;
        let by = if of_monster { mob } else { all[1].1 };
        give_back(&mut world, uid, 7, &[239], by);
        let died = over(&mut world, s, 1);
        let died = died.into_iter().find_map(|(_, packet)| match packet {
            Packet::CharacterDied(died) => Some(died.death_cause),
            _ => None,
        });
        assert_eq!(died, Some(cause));
    }
}
