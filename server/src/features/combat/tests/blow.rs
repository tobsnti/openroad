use packets::agent::ingame::{ActionKind, ObjectActionUpdate, SkillEvent};
use packets::Packet;

use super::hero;
use crate::features::buff::api as buff;
use crate::features::combat::blow::strike;
use crate::features::movement::api::{dismount, mount};
use crate::features::testing::fight::{
    against, armed, lair, learn_aid, learn_one, over, DIVIDE, MANGNYANG,
};
use crate::features::testing::{
    character, found_party, frames, horse_row, opcodes, shard, steps, HORSE,
};
use crate::refdata::AttackSkill;
use crate::store::Character;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

/// Hero on a horse beside a Mangnyang, whose hits land `casting` ms after the
/// blow: his session, his unique id, the horse's and the monster's.
fn hunted(casting: &str) -> (World, SessionId, u32, u32, u32) {
    let mut refdata = lair(MANGNYANG, casting);
    refdata.add_characters(&horse_row()).unwrap();
    let (mut world, s, uid, mob) = against(refdata, hero());
    mount(&mut world, uid, HORSE, 983);
    let horse = world.mover(uid);
    frames(&mut world, s);
    (world, s, uid, horse, mob)
}

/// The HP of Hero, and of the horse if he has one.
fn left(world: &World, uid: u32) -> (u32, Option<u32>) {
    let hp = world.player(uid).unwrap().character.hp;
    (hp, world.mount(uid).map(|mount| mount.hp))
}

/// The blow names the horse and takes its HP, which its rider alone is told.
/// The one that takes the last of them ends the ride, and the next is Hero's
/// [F OpenVSRO, 3fd41c714].
#[test]
fn a_horse_takes_the_blows_for_its_rider() {
    let (mut world, s, uid, horse, mob) = hunted("0");
    let bite = world.refdata().monster_attacks(1933, 0)[0];
    strike(&mut world, mob, uid, bite);
    let (239, Some(hp)) = left(&world, uid) else {
        panic!("the horse alone is hurt");
    };
    assert!(hp < 983);
    let sent: Vec<Packet> = over(&mut world, s, 1).into_iter().map(|f| f.1).collect();
    let [Packet::ObjectActionUpdate(ObjectActionUpdate::Success { target, kind, .. }), Packet::EntityStateUpdate(fights), Packet::EntityBarsUpdate(bars)] =
        &sent[..]
    else {
        panic!("a blow, a fight and what is left");
    };
    let ActionKind::Attack {
        damage: Some(dealt),
    } = kind
    else {
        panic!("it hits at once: {kind:?}");
    };
    assert_eq!((*target, dealt.entities[0].target), (horse, horse));
    assert_eq!(fights.unique_id, uid);
    let told = (bars.unique_id, bars.source, bars.flag, bars.hp, bars.mp);
    assert_eq!(told, (horse, 1, 7, Some(hp), Some(0)));

    world.mount_mut(uid).unwrap().hp = 1;
    strike(&mut world, mob, uid, bite);
    let sent = opcodes(&frames(&mut world, s));
    assert_eq!(sent, [0xB070, 0x30D0, 0x3016, 0x30C9, 0xB0CB]);
    assert_eq!(left(&world, uid), (239, None));

    strike(&mut world, mob, uid, bite);
    assert!(left(&world, uid).0 < 239);
}

/// A blow with a casting time that began at a horse finds nobody when the horse
/// is gone.
#[test]
fn a_blow_at_a_horse_does_not_land_on_who_got_off() {
    let (mut world, s, uid, _, mob) = hunted("500");
    let bite = world.refdata().monster_attacks(1933, 0)[0];
    strike(&mut world, mob, uid, bite);
    dismount(&mut world, uid);
    frames(&mut world, s);
    steps(&mut world, STEPS_PER_SECOND);
    assert_eq!(frames(&mut world, s), []);
    assert_eq!(left(&world, uid), (239, None));
}

/// SKILL_EU_WARRIOR_GUARDA_PHYSICAL_A_01 and SKILL_EU_WARRIOR_GUARDA_MAGIC_A_01, here with
/// the sword.
const TAKING: [&str; 2] = [
    "8532 544 1 2 0 1166 2000 40 26 lnks 1 1500 2 1 dura 1800000 lkdr 4 33 0 reqi 6 2",
    "8547 545 1 2 0 1166 2000 41 39 lnks 2 1500 2 1 dura 1800000 lkdr 8 36 0 reqi 6 2",
];

/// Near ties Hero to itself with the skill `id`.
fn tie(world: &mut World, uids: [u32; 3], id: u32) {
    let link = world.refdata().buff(id).unwrap();
    buff::finish(world, uids[1], &link, 0, Some(uids[0]));
}

/// A part of two hits: which of Hero, Near and Third took it, or `None` for a horse,
/// whether it killed, and the damage of each.
type Part = (Option<usize>, bool, Vec<u32>);

/// The Mangnyang strikes `uid` twice with `attack`, `magical` or not; the skill of its row.
pub(super) fn bite(world: &mut World, uid: u32, attack: f32, magical: bool) -> AttackSkill {
    let bite = AttackSkill {
        hits: 2,
        percent: 100,
        adds: (attack, attack),
        magical,
        critical: false,
        ..world.refdata().monster_attacks(1933, 0)[0]
    };
    let mob = world.monsters().next().unwrap().0;
    strike(world, mob, uid, bite);
    bite
}

/// A monster gets a part of what it deals as HP, but no more than whom it strikes had, and
/// none above its most [F OpenVSRO, e404152d5].
#[test]
fn a_monster_drains_whom_it_strikes() {
    let drained = |percent: u32, had: u32| {
        let (mut world, _, uid, mob) = against(lair(MANGNYANG, "0"), hero());
        world.monster_mut(mob).unwrap().hp = 10;
        of(&mut world, uid).hp = had;
        let bite = AttackSkill {
            hits: 1,
            percent: 100,
            adds: (60.0, 60.0),
            critical: false,
            drains: [percent, 0],
            ..world.refdata().monster_attacks(1933, 0)[0]
        };
        strike(&mut world, mob, uid, bite);
        (had - left(&world, uid).0, world.monster(mob).unwrap().hp)
    };
    let (dealt, hp) = drained(50, 239);
    assert!(dealt > 5, "{dealt}");
    assert_eq!(hp, 10 + dealt / 2);
    assert_eq!(drained(100, 5), (5, 15));
    assert_eq!(drained(1000, 239).1, 54);
}

/// What Hero, Near and Third have [`left`] when Hero took two hits of `attack`, `magical`
/// or not, with the link [`DIVIDE`] on him that Near cast, and the parts that Third is told
/// of after them. Their party has `setup`, and `before` is done with them first.
fn divided(
    (attack, magical): (f32, bool),
    setup: u8,
    before: impl FnOnce(&mut World, [u32; 3]),
) -> ([(u32, Option<u32>); 3], Vec<Part>) {
    let mut refdata = lair(MANGNYANG, "0");
    refdata.add_characters(&horse_row()).unwrap();
    let links = [DIVIDE, TAKING[0], TAKING[1]];
    let near = Character {
        skills: Vec::from(links.map(|link| learn_aid(&mut refdata, link, false))),
        ..armed(character("Near", 989.0, 1419.0))
    };
    let third = character("Third", 969.0, 1439.0);
    let (mut world, all) = shard(refdata, |_| {}, vec![hero(), near, third]);
    found_party(&mut world, &all, setup);
    let uids = [0, 1, 2].map(|n| all[n].1);
    tie(&mut world, uids, 8527);
    before(&mut world, uids);
    frames(&mut world, all[2].0);

    let bite = bite(&mut world, uids[0], attack, magical);
    let told = over(&mut world, all[2].0, 1).into_iter();
    let told = told.skip_while(|(_, packet)| !matches!(packet, Packet::ObjectActionUpdate(_)));
    let parts = told.filter_map(|(_, packet)| match packet {
        Packet::SkillEvent(SkillEvent::Damage {
            ref_skill_id,
            killing_blow,
            target,
            damage,
        }) => {
            assert_eq!(ref_skill_id, bite.cast.skill);
            let who = uids.iter().position(|uid| *uid == target);
            Some((who, killing_blow, damage))
        }
        _ => None,
    });
    let parts = parts.collect();
    (uids.map(|uid| left(&world, uid)), parts)
}

fn of(world: &mut World, uid: u32) -> &mut Character {
    &mut world.player_mut(uid).unwrap().character
}

/// The party that shares its EXP takes 35 % of each hit on who has the link, in equal
/// parts: each who lives and is within 1000 units, or the horse under them, and who sees
/// them is told (0xB0BC). Nobody takes less than 1, so a small hit is whole, and so is one
/// on a horse [F OpenVSRO, e404152d5].
#[test]
fn the_party_takes_a_part_of_each_hit() {
    let (whole, told) = divided((100.0, false), 0, |_, _| {});
    assert_eq!((whole[1..].to_vec(), told), (vec![(239, None); 2], vec![]));
    let hit = (239 - whole[0].0) / 2;
    let kept = hit * 65 / 100;
    let own = (239 - 2 * kept, None);
    let part = |of: u32, who, kills| (who, kills, vec![(hit - kept) / of; 2]);
    let half = |who| part(2, who, false);
    let lost = 2 * ((hit - kept) / 2);
    let halved = (239 - lost, None);
    let alone = (239 - 2 * (hit - kept), None);

    let cases: [(fn(&mut World, [u32; 3]), _, _); 5] = [
        (
            |_, _| {},
            [own, halved, halved],
            vec![half(Some(1)), half(Some(2))],
        ),
        (
            |world, uids| of(world, uids[2]).hp = 1,
            [own, halved, (0, None)],
            vec![half(Some(1)), part(2, Some(2), true)],
        ),
        (
            |world, uids| mount(world, uids[2], HORSE, 983),
            [own, halved, (239, Some(983 - lost))],
            vec![half(Some(1)), half(None)],
        ),
        (
            |world, uids| of(world, uids[2]).hp = 0,
            [own, alone, (0, None)],
            vec![part(1, Some(1), false)],
        ),
        (
            |world, uids| of(world, uids[2]).position.z = 418.0,
            [own, alone, (239, None)],
            vec![part(1, Some(1), false)],
        ),
    ];
    for (n, (before, left, parts)) in cases.into_iter().enumerate() {
        assert_eq!(divided((100.0, false), 1, before), (left, parts), "{n}");
    }

    let rides: fn(&mut World, [u32; 3]) = |world, uids| mount(world, uids[0], HORSE, 983);
    let ridden = divided((100.0, false), 1, rides);
    assert!(ridden.0[0].1 < Some(983));
    assert_eq!(ridden, divided((100.0, false), 0, rides));
    let small = divided((0.0, false), 1, |_, _| {});
    assert_eq!(small, ([(237, None), (239, None), (239, None)], vec![]));
}

/// SKILL_CH_COLD_SHIELD_A_01.
const SNOW: &str = "8092 483 1 2 0 1000 180000 973078611 98 dura 120000 dgmp 20";

/// The HP and the MP that two hits cost Hero, who has `mp` and the buff `line`.
fn cost(line: &str, mp: u32) -> (u32, u32) {
    let mut refdata = lair(MANGNYANG, "0");
    let snow = learn_one(&mut refdata, line, false);
    let (mut world, all) = shard(refdata, |_| {}, vec![hero()]);
    let uid = all[0].1;
    let snow = world.refdata().buff(snow).unwrap();
    buff::finish(&mut world, uid, &snow, 0, Some(uid));
    of(&mut world, uid).mp = mp;
    bite(&mut world, uid, 60.0, false);
    world.step();
    let hero = of(&mut world, uid);
    (239 - hero.hp, mp - hero.mp)
}

/// A shield of snow has its percent of each hit paid with MP, 3 for 2 points, and with HP
/// what there are no MP for [F OpenVSRO, e404152d5].
#[test]
fn a_shield_of_snow_pays_a_part_of_each_hit_with_mp() {
    let (whole, none) = cost(&SNOW.replace("dgmp 20", "dgmp 0"), 200);
    assert_eq!(none, 0);
    let part = whole / 2 * 20 / 100;
    let price = part * 3 / 2;
    assert_eq!(cost(SNOW, 200), (whole - 2 * part, 2 * price));
    let unpaid = (price - 1) * 2 / 3 + price * 2 / 3;
    assert_eq!(cost(SNOW, 1), (whole - 2 * part + unpaid, 1));
}

/// Who tied it to itself takes its percent of each hit of the kind the link is for, and the
/// party divides the rest. Who dies of the one takes no part of the other, and a hit on a
/// horse is whole [F OpenVSRO, e404152d5].
#[test]
fn who_holds_the_link_takes_a_part_first() {
    let hit = |magical| (239 - divided((60.0, magical), 0, |_, _| {}).0[0].0) / 2;
    for (magical, id, percent) in [(false, 8532, 33), (true, 8547, 36)] {
        let whole = hit(magical);
        let part = whole * percent / 100;
        let (left, told) = divided((60.0, magical), 0, |world, uids| tie(world, uids, id));
        assert_eq!(left.map(|of| 239 - of.0), [2 * (whole - part), 2 * part, 0]);
        assert_eq!(told, [(Some(1), false, vec![part; 2])]);
        let (left, told) = divided((60.0, !magical), 0, |world, uids| tie(world, uids, id));
        assert_eq!((left[0].0, told), (239 - 2 * hit(!magical), vec![]));
    }

    let part = hit(false) * 33 / 100;
    let rest = hit(false) - part;
    let half = (rest - rest * 65 / 100) / 2;
    for (hp, twice) in [(239, true), (1, false)] {
        let (_, told) = divided((60.0, false), 1, |world, uids| {
            tie(world, uids, 8532);
            of(world, uids[1]).hp = hp;
        });
        let mut parts = vec![(Some(1), !twice, vec![part; 2])];
        parts.extend(twice.then(|| (Some(1), false, vec![half; 2])));
        parts.push((Some(2), false, vec![half; 2]));
        assert_eq!(told, parts, "{hp} HP");
    }

    let (ridden, told) = divided((60.0, false), 0, |world, uids| {
        tie(world, uids, 8532);
        mount(world, uids[0], HORSE, 983);
    });
    assert_eq!((ridden[1], told), ((239, None), vec![]));
}
