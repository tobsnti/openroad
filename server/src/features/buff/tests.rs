//! Buffs in-process: the cast and what it costs, what is told to whom, how
//! long a buff runs, and which one bars another.

use bytes::Bytes;
use packets::agent::character_data::ActiveBuff;
use packets::agent::prelude::{
    ActionCommand, ActionKind, ActionTarget, BuffAdd, BuffRemove, CharacterStatsUpdate,
    DamageContent, EntityBarsUpdate, EntitySpeedUpdate, HitEffect, MovementRequest,
    ObjectActionRequest, ObjectActionResponse, ObjectActionUpdate, SkillEnd, BARS_FLAG_HP,
    BARS_FLAG_MP,
};
use packets::Packet;

use crate::boosts::{Boosts, Value};
use crate::durability::set_wear;
use crate::features::combat::api::kill;
use crate::features::testing::fight::{
    against, arena, armed, attack, cancel, cast, lair, learn, learn_one, over, MANGNYANG,
};
use crate::features::testing::{
    arrive, character, frames, opcodes, record, row, send, shard, steps, teleport, REGION,
};
use crate::features::travel::api::start_teleport;
use crate::store::{Character, Item};
use crate::values::{self, maxima};
use crate::world::{Event, Reason, SessionId, World};

mod disguise;
mod earned;
mod feed;
mod ground;
mod hidden;
mod music;
mod others;
mod passive;
mod scroll;

/// The skills the hero learned, rows of the user's as [`learn`] takes them: the
/// imbues SKILL_CH_FIRE_GIGONGTA_A_01 and _A_07 and SKILL_CH_COLD_GIGONGTA_A_01;
/// the protections SKILL_CH_COLD_GANGGI_A_01 and SKILL_CH_FIRE_GANGGI_A_01, which
/// run for 21 days; SKILL_CH_SPEAR_SPIN_A_01 and SKILL_EU_ROG_DAGGERA_SPEED_A_01,
/// which run for 15 s; SKILL_EU_WARLOCK_SOULA_RETURN_A_01, here with a parameter
/// that is not known (`'bldr'`); the heal SKILL_CH_WATER_SELFHEAL_A_01; and
/// an attack, SKILL_CH_SWORD_SMASH_A_01.
const SKILLS: &str = "\
    124 271 1 1 0 0 5000 1 52 dura 5000 att 8 100 16 26 100 bu 30 25 1 getv 1296122196\n\
    1375 271 7 1 0 0 5000 1 132 dura 5000 att 8 100 40 66 100 bu 54 25 13 getv 1296122196\n\
    90 237 1 1 0 0 5000 1 52 dura 5000 att 8 100 13 19 100 fz 30 5 fb 30 25 getv 1296122196\n\
    93 240 1 2 1000 1000 2000 2 72 cbuf dura -1875767296 dura 1814400000 defp 2 0 0\n\
    133 280 1 2 1000 1000 5000 3 137 cbuf dura -1875767296 dura 1814400000 defp 0 6 0\n\
    44 199 1 2 0 0 60000 335544401 20 dura 15000 defp 0 37 0\n\
    9834 628 1 1 0 0 120000 78 30 dura 15000 hst2 48\n\
    11110 711 1 2 0 1166 120000 91 230 dura 45000 bldr 35 30 30 reqi 6 10\n\
    143 290 1 2 1 1000 2100 0 16 heal 89 0 0 0\n\
    3 3 1 2 411 1022 3000 33554432 19 att 5 143 15 18 143";

/// The hero, who learned [`SKILLS`] and has `mp`, holds the sword next to the
/// Tiger Woman (10 units east), and a second character, who sees the hero,
/// stands 10 units east of her. The hero's and the second's sessions, the
/// hero's uid and the Tiger Woman's.
fn versed(mp: u32) -> (World, [SessionId; 2], u32, u32) {
    let mut refdata = arena("1954\t25000\t979.0\t0.0\t1419.0\r\n");
    let caster = Character {
        skills: learn(&mut refdata, SKILLS),
        mp,
        ..armed(character("Hero", 969.0, 1419.0))
    };
    let second = character("Second", 989.0, 1419.0);
    let (world, cast) = shard(refdata, |_| {}, vec![caster, second]);
    let [(a, uid), (b, _)] = cast[..] else {
        panic!("two characters");
    };
    let tiger = world.monsters().next().unwrap().0;
    (world, [a, b], uid, tiger)
}

/// `packets` as the frames they are sent as.
fn encoded(packets: &[Packet]) -> Vec<(u16, Vec<u8>)> {
    let sent = packets.iter().cloned().map(Packet::into_serialize);
    sent.map(|(op, body)| (op, body.to_vec())).collect()
}

/// The instance of the first cast in the frames `sent`.
fn instance_of(sent: &[(u16, Vec<u8>)]) -> u32 {
    let instance = |(op, body): &(u16, Vec<u8>)| {
        let body = Bytes::copy_from_slice(body);
        match Packet::deserialize(*op, body) {
            Ok(Packet::ObjectActionUpdate(ObjectActionUpdate::Success { instance, .. })) => {
                Some(instance)
            }
            _ => None,
        }
    };
    sent.iter().find_map(instance).unwrap()
}

/// `session` casts the buff `skill`, which has no casting time: one step starts
/// it and the next has it run, if it does not run at once. Its instance.
fn run_buff(world: &mut World, session: SessionId, skill: u32) -> u32 {
    send(world, session, cast(skill));
    steps(world, 2);
    instance_of(&frames(world, session)) + 1
}

/// The skill of the sword's basic attack ([`arena`]).
const SWING: u32 = 2;

/// What `session` is answered (0xB074) and which skills it sees `hero` use
/// (0xB070) over `steps` steps, each with the step it came in ([`over`]).
fn actions(
    world: &mut World,
    session: SessionId,
    hero: u32,
    steps: u64,
) -> (Vec<(u64, ObjectActionResponse)>, Vec<(u64, u32)>) {
    let (mut answers, mut casts) = (vec![], vec![]);
    for (step, packet) in over(world, session, steps) {
        match packet {
            Packet::ObjectActionResponse(answer) => answers.push((step, answer)),
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                skill_id, source, ..
            }) if source == hero => casts.push((step, skill_id)),
            _ => {}
        }
    }
    (answers, casts)
}

/// The buffs `session` is told have ended (0xB072) over `steps` steps, with
/// the step it came in ([`over`]).
fn removals(world: &mut World, session: SessionId, steps: u64) -> Vec<(u64, BuffRemove)> {
    let sent = over(world, session, steps).into_iter();
    let removed = |(step, packet)| match packet {
        Packet::BuffRemove(removed) => Some((step, removed)),
        _ => None,
    };
    sent.filter_map(removed).collect()
}

/// What who knows `hero` is told when it casts the buff `skill` as the action
/// `instance`: the cast, its end and the buff of the next instance.
fn buffed(hero: u32, skill: u32, instance: u32) -> [Packet; 3] {
    let instances = [instance, instance + 1];
    told(hero, skill, 0x3000, instances, [0, 0, hero])
}

/// The cast of `skill` with `word` as the action `instance`, its end and what it
/// adds as the instance `added`; whom each of the three names.
fn told(
    hero: u32,
    skill: u32,
    word: u16,
    [instance, added]: [u32; 2],
    [target, ends_on, on]: [u32; 3],
) -> [Packet; 3] {
    let cast = ObjectActionUpdate::Success {
        unknown: word,
        skill_id: skill,
        source: hero,
        instance,
        target,
        kind: ActionKind::None,
    };
    let ended = SkillEnd::Success {
        instance,
        target: ends_on,
        kind: ActionKind::None,
    };
    let buff = BuffAdd {
        unique_id: on,
        ref_skill_id: skill,
        buff_instance_id: added,
        skill_fields: Bytes::new(),
    };
    [
        Packet::ObjectActionUpdate(cast),
        Packet::SkillEnd(ended),
        Packet::BuffAdd(buff),
    ]
}

/// The HP and the MP of `uid`, if told, from `source` (0x3057).
fn bars(uid: u32, source: u16, hp: Option<u32>, mp: Option<u32>) -> Packet {
    let hp_told = hp.map_or(0, |_| BARS_FLAG_HP);
    Packet::EntityBarsUpdate(EntityBarsUpdate {
        unique_id: uid,
        source,
        flag: hp_told | mp.map_or(0, |_| BARS_FLAG_MP),
        hp,
        mp,
        unknown16: None,
        bad_status: None,
        bad_status_levels: Vec::new(),
    })
}

/// FIRE A_01 without an attack is answered `01 00`. The hero and the second
/// character, who sees it, are told of the cast (0xB070 with the word 0x3000,
/// no target, no action), its end (0xB071) and the buff (0xB0BD of the next
/// instance, nothing behind it), as with 37 of 37 casts [V capture, peer
/// vSRO]. The hero alone is told of the 52 MP it pays (0x3057 from 4).
#[test]
fn an_imbue_is_cast_at_once_and_its_mp_told_to_its_caster_alone() {
    let (mut world, [a, b], hero, _) = versed(239);
    let mp = world.player(hero).unwrap().character.mp;
    send(&mut world, a, cast(124));
    let sent = frames(&mut world, a);
    let told = buffed(hero, 124, instance_of(&sent));
    let started = ObjectActionResponse::Started { queue_len: 0 };
    let started = [Packet::ObjectActionResponse(started)];
    let paid = [bars(hero, 4, None, Some(mp - 52))];
    let all = [&started[..], &told[..], &paid[..]].concat();
    assert_eq!(sent, encoded(&all));
    assert_eq!(frames(&mut world, b), encoded(&told));
}

/// FIRE A_01 while the hero attacks the Tiger Woman is answered `01 01` and
/// cast at once, and the hero swings on: the vSRO server swung 726 ms after
/// such a cast (`.` 0xb070.log:148) [V capture, peer vSRO].
#[test]
fn an_imbue_does_not_wait_behind_an_attack() {
    let (mut world, [a, _], hero, tiger) = versed(239);
    send(&mut world, a, attack(tiger));
    over(&mut world, a, 10);
    send(&mut world, a, cast(124));
    let (answers, casts) = actions(&mut world, a, hero, 80);
    assert_eq!(
        answers,
        [(0, ObjectActionResponse::Started { queue_len: 1 })]
    );
    assert_eq!(casts[0], (0, 124));
    assert!(casts[1..].iter().any(|c| c.1 == SWING), "{casts:?}");
}

/// COLD protection, asked for on the way, is answered `01 01`. In the next
/// step the hero stops (0xB023) and casts it (0xB070), and who sees the hero is
/// told; 30 steps (1000 ms) later the cast ends (0xB071), the buff runs
/// (0xB0BD), the hero is told its values and pays the 72 MP, and another 30
/// later, its Action_ActionDuration, the hero's turn is over (`02 00`)
/// [V original server].
#[test]
fn a_buff_runs_once_its_casting_time_has_passed() {
    let (mut world, [a, b], hero, _) = versed(239);
    let south = MovementRequest::ToLocation {
        region: REGION,
        x: 969,
        y: 0,
        z: 1219,
    };
    send(&mut world, a, south);
    steps(&mut world, 5);
    frames(&mut world, a);
    frames(&mut world, b);
    send(&mut world, a, cast(93));
    let mut sent = Vec::new();
    for step in 0..=61 {
        let seen = opcodes(&frames(&mut world, a));
        sent.extend(seen.into_iter().map(|opcode| (step, opcode)));
        world.step();
    }
    let cast = [(0, 0xB074), (1, 0xB023), (1, 0xB070)];
    let runs = [(31, 0xB071), (31, 0xB0BD), (31, 0x303D), (31, 0x3057)];
    assert_eq!(sent, [&cast[..], &runs[..], &[(61, 0xB074)]].concat());
    let told = frames(&mut world, b);
    assert_eq!(told[0].0, 0xB023);
    assert_eq!(told[1..], encoded(&buffed(hero, 93, instance_of(&told))));
}

/// SELFHEAL_A_01 gives the hero 89 HP, but no more than it lacks. It is cast as
/// an attack is, with the word 0x3002, and told as a buff of the instance 0, which
/// does not run. Who sees the hero is told of its HP (0x3057 from 0x40), the hero
/// alone of the 16 MP. Without a wound it is cast and paid as well
/// [F OpenVSRO, e404152d5].
#[test]
fn a_heal_gives_its_caster_hp_and_does_not_run() {
    for (lost, healed) in [(100, 89), (50, 50), (0, 0)] {
        let (mut world, [a, b], hero, _) = versed(239);
        let c = &mut world.player_mut(hero).unwrap().character;
        c.hp = maxima(c, &Boosts::default()).0 - lost;
        let (hp, mp) = (c.hp, c.mp);
        send(&mut world, a, cast(143));
        steps(&mut world, 3);
        let sent = frames(&mut world, a);
        let instances = [instance_of(&sent), 0];
        let mut seen = told(hero, 143, 0x3002, instances, [0, 0, hero]).to_vec();
        if healed > 0 {
            seen.push(bars(hero, 0x40, Some(hp + healed), None));
        }
        let started = ObjectActionResponse::Started { queue_len: 1 };
        let started = [Packet::ObjectActionResponse(started)];
        let paid = [bars(hero, 4, None, Some(mp - 16))];
        let all = [&started[..], &seen[..], &paid[..]].concat();
        assert_eq!(sent, encoded(&all));
        assert_eq!(frames(&mut world, b), encoded(&seen));
        teleport(&mut world, b, 989.0, 1419.0);
        let shown = record(&mut world, b, hero).state.unwrap();
        assert_eq!(shown.buffs, []);
    }
}

/// COLD protection, asked for 10 steps into a swing of 39, waits behind it
/// (`01 02`) and is cast as it ends (`02 01`); 60 steps later the hero's turn
/// is over (`02 00`), and it swings no more.
#[test]
fn a_buff_waits_behind_a_swing_and_ends_the_attack() {
    let (mut world, [a, _], hero, tiger) = versed(239);
    send(&mut world, a, attack(tiger));
    over(&mut world, a, 10);
    send(&mut world, a, cast(93));
    let (answers, casts) = actions(&mut world, a, hero, 200);
    let waits = (0, ObjectActionResponse::Started { queue_len: 2 });
    let starts = (30, ObjectActionResponse::Ended { queue_len: 1 });
    let ends = (90, ObjectActionResponse::Ended { queue_len: 0 });
    assert_eq!(
        (answers, casts),
        (vec![waits, starts, ends], vec![(30, 93)])
    );
}

/// A swing bars the next cast for its duration, even cancelled: COLD
/// protection is then taken and ends without a word (`02 00`) [V original
/// server].
#[test]
fn a_cancelled_swing_bars_a_buff() {
    let (mut world, [a, _], hero, tiger) = versed(239);
    send(&mut world, a, attack(tiger));
    steps(&mut world, 1);
    send(&mut world, a, ObjectActionRequest::Cancel);
    frames(&mut world, a);
    send(&mut world, a, cast(93));
    let (answers, casts) = actions(&mut world, a, hero, 60);
    let taken = (0, ObjectActionResponse::Started { queue_len: 1 });
    let ended = (1, ObjectActionResponse::Ended { queue_len: 0 });
    assert_eq!((answers, casts), (vec![taken, ended], vec![]));
}

/// The hero has the 72 MP of COLD protection as it starts to cast it, and pays
/// 52 of them for an imbue meanwhile: the cast fails, which who sees the hero
/// is told (0xB071 `02`), and costs nothing [F OpenVSRO, e404152d5].
#[test]
fn a_buff_fails_if_the_mp_is_short_when_its_cast_ends() {
    let (mut world, [a, b], hero, _) = versed(72);
    send(&mut world, a, cast(93));
    world.step();
    let instance = instance_of(&frames(&mut world, b));
    send(&mut world, a, cast(124));
    frames(&mut world, b);
    let mp = world.player(hero).unwrap().character.mp;
    steps(&mut world, 60);
    let failed = SkillEnd::Failure { error: 0, instance };
    assert_eq!(frames(&mut world, b), encoded(&[Packet::SkillEnd(failed)]));
    assert!(world.player(hero).unwrap().character.mp >= mp);
}

/// COLD and FIRE protection, which hold the places 2 and 3, run beside each
/// other. Asked for again, COLD protection is refused (0xB070 `02 0C 30`): a
/// buff that is kept (`'cbuf'`) gives way to none [V original server].
#[test]
fn buffs_of_two_places_run_beside_each_other() {
    let (mut world, [a, b], hero, _) = versed(239);
    for skill in [93, 133] {
        send(&mut world, a, cast(skill));
        steps(&mut world, 61);
        let told = opcodes(&frames(&mut world, b));
        assert_eq!(told[..3], [0xB070, 0xB071, 0xB0BD], "{skill}");
    }
    frames(&mut world, a);
    world.player_mut(hero).unwrap().character.mp = 239;
    send(&mut world, a, cast(93));
    let held = (0xB070, vec![2, 0x0C, 0x30]);
    let refused = (0xB074, vec![3, 0, 4, 0x40]);
    assert_eq!(frames(&mut world, a), [held, refused]);
}

/// A buff that would do less here than its row says is not cast.
#[test]
fn a_buff_with_a_parameter_that_is_not_known_is_not_cast() {
    let (mut world, [a, _], _, _) = versed(239);
    world.take_events();
    send(&mut world, a, cast(11110));
    let reason = Reason::NotHandled;
    let events = world.take_events();
    assert!(matches!(events[..], [Event::Rejected { reason: r, .. }] if r == reason));
    assert!(frames(&mut world, a).is_empty());
}

/// SPEAR SPIN adds 37 to its caster's magical defence (`'defp' 0 37`), and to
/// nothing else the 0x303D shows. The 0x303D without them comes in the first step
/// in which more than its 15 s have passed. The caster alone is told.
#[test]
fn a_buff_adds_to_its_casters_values_until_it_ends() {
    let (mut world, [a, b], ..) = versed(239);
    send(&mut world, a, cast(44));
    let sent = over(&mut world, a, 500).into_iter();
    let told = sent.filter_map(|(step, packet)| match packet {
        Packet::CharacterStatsUpdate(values) => Some((step, values)),
        _ => None,
    });
    let told: Vec<_> = told.collect();
    let [(start, with), (end, without)] = &told[..] else {
        panic!("{told:?}");
    };
    assert_eq!(end - start, 451);
    let boosted = CharacterStatsUpdate {
        mag_defense: without.mag_defense + 37,
        ..without.clone()
    };
    assert_eq!(*with, boosted);
    assert!(!opcodes(&frames(&mut world, b)).contains(&0x303D));
}

/// SKILL_EU_WARRIOR_FRENZYA_HEALTH_A_01 and SKILL_EU_ROG_BOWP_MAD_BOW_UP_A_01, here without
/// their weapons: the first gives 583 HP for 35 % of the damage, and says of a threat what only
/// an attack is asked for [F OpenVSRO, e404152d5]. The second costs half of the HP.
#[test]
fn a_buff_costs_its_caster_a_part_of_its_values() {
    let costly = [
        "8452 538 1 2 500 1166 120000 44 52 dura 900000 hpi 583 0 tnt2 0 300 \
         pmdg 900000 35 35 2",
        "9501 609 1 2 0 1166 20000 73 52 dura 900000 dru 75 0 apau 18 0 \
         pmhp 900000 0 50 2 pmdp 900000 40 0 2",
    ];
    let mut refdata = arena(MANGNYANG);
    let hero = Character {
        skills: costly
            .map(|line| learn_one(&mut refdata, line, false))
            .into(),
        mp: 239,
        ..character("Hero", 969.0, 1419.0)
    };
    let (mut world, s, uid, _) = against(refdata, hero);
    let mut with = |skill| {
        send(&mut world, s, cast(skill));
        steps(&mut world, 60);
        let boosts = world.boosts(uid);
        let (hp, _) = maxima(&world.player(uid).unwrap().character, &boosts);
        (hp, boosts.on(Value::Dealt, 100.0))
    };
    assert_eq!([with(8452), with(9501)], [(822, 65.0), (411, 65.0)]);
}

/// The rogue's speed (`'hst2' 48`) makes its caster 48 % faster for its 15 s.
/// Who sees it is told so (0x30D0) after the 0xB0BD, and after the 0xB072 that
/// it goes at its model's speeds again [F OpenVSRO, e404152d5].
#[test]
fn a_buff_makes_its_caster_faster_until_it_ends() {
    let (mut world, [a, b], hero, _) = versed(239);
    let c = &world.player(hero).unwrap().character;
    let model = world.refdata().character(c.ref_id).unwrap();
    let speeds = |factor: f32| EntitySpeedUpdate {
        unique_id: hero,
        walk_speed: model.walk_speed * factor,
        run_speed: model.run_speed * factor,
    };
    let (fast, slow) = (speeds(1.48), speeds(1.0));
    send(&mut world, a, cast(9834));
    steps(&mut world, 500);
    let mut sent = frames(&mut world, b);
    sent.retain(|(op, _)| [0xB0BD, 0x30D0, 0xB072].contains(op));
    assert_eq!(opcodes(&sent), [0xB0BD, 0x30D0, 0xB072, 0x30D0]);
    let told = [fast, slow].map(Packet::EntitySpeedUpdate);
    assert_eq!(encoded(&told), [sent[1].clone(), sent[3].clone()]);
}

/// What a buff adds counts in its caster's fights. With this made-up one the
/// sword reaches 100 units further (`'ru'`), so that the hero hits the
/// Mangnyang from 70 units away without a step, its hits deal a hundred times
/// as much (`'dru' 9900`), and it blocks every bite (`'br' 15 100`).
#[test]
fn a_buff_counts_in_its_casters_fights() {
    let plain = fight(None);
    assert!(plain.x > 909.0);
    assert!(!plain.bites.is_empty() && !plain.bites.contains(&0));
    let most = *plain.hits.iter().max().unwrap();
    let buff = "9 9 1 1 0 0 0 0 1 dura 60000 ru 100 dru 9900 0 br 15 100";
    let buffed = fight(Some(buff));
    assert_eq!(buffed.x, 909.0);
    assert!(!buffed.hits.is_empty() && buffed.hits.iter().all(|hit| *hit > most));
    assert!(!buffed.bites.is_empty() && buffed.bites.iter().all(|bite| *bite == 0));
}

/// Each hit carries the imbue that runs, and none does once that has ended. This
/// made-up one adds over 200 to a hit, which takes 20 at most without it.
#[test]
fn a_hit_carries_the_imbue_that_runs() {
    let imbue = "9 9 1 1 0 0 0 0 1 dura 5000 att 8 100 1000 1000 100";
    let hits = fight(Some(imbue)).hits;
    let carried = hits.iter().take_while(|hit| **hit > 200).count();
    assert!((2..hits.len()).contains(&carried), "{hits:?}");
    assert!(hits[carried..].iter().all(|hit| *hit <= 20), "{hits:?}");
}

/// A cast lands under the imbue it began under, even if its caster ends that
/// meanwhile [F OpenVSRO, e404152d5].
#[test]
fn a_cast_keeps_the_imbue_it_began_under() {
    let smash = |imbued: bool| {
        let (mut world, [a, _], hero, tiger) = versed(239);
        if imbued {
            run_buff(&mut world, a, 124);
        }
        let smash = ActionCommand::CastSkill {
            ref_skill_id: 3,
            target: ActionTarget::Entity { unique_id: tiger },
        };
        send(&mut world, a, ObjectActionRequest::Execute(smash));
        steps(&mut world, 2);
        if imbued {
            send(&mut world, a, cancel(124, None));
        }
        assert_eq!(world.boosts(hero).imbue, None);
        let sent = over(&mut world, a, 20).into_iter();
        let mut dealt = sent.filter_map(|(_, packet)| match packet {
            Packet::SkillEnd(SkillEnd::Success {
                kind: ActionKind::Attack { damage },
                ..
            }) => damage,
            _ => None,
        });
        amounts(&dealt.next().unwrap())[0]
    };
    assert!(smash(true) > smash(false));
}

/// What each hit of `damage` on its first target takes, 0 for a blocked one.
fn amounts(damage: &DamageContent) -> Vec<u32> {
    let hits = damage.entities[0].hits.iter();
    let amount = |effect| match effect {
        HitEffect::Damage { value, .. } => value.amount,
        _ => 0,
    };
    hits.map(|hit| amount(hit.effect)).collect()
}

/// Where the hero stands after 10 s of a fight that it began 70 units away from
/// the Mangnyang, and what its hits and the bites took.
struct Fight {
    x: f32,
    hits: Vec<u32>,
    bites: Vec<u32>,
}

fn fight(buff: Option<&str>) -> Fight {
    let mut refdata = lair(MANGNYANG, "0");
    let hero = Character {
        skills: learn(&mut refdata, buff.unwrap_or_default()),
        ..character("Hero", 909.0, 1419.0)
    };
    let (mut world, session, hero, mob) = against(refdata, hero);
    world.monster_mut(mob).unwrap().hp = 1_000_000;
    if buff.is_some() {
        send(&mut world, session, cast(9));
    }
    send(&mut world, session, attack(mob));
    let (mut hits, mut bites) = (vec![], vec![]);
    for (_, packet) in over(&mut world, session, 300) {
        let Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
            source,
            kind: ActionKind::Attack {
                damage: Some(dealt),
            },
            ..
        }) = packet
        else {
            continue;
        };
        let by = if source == hero {
            &mut hits
        } else {
            &mut bites
        };
        by.extend(amounts(&dealt));
    }
    let x = world.player(hero).unwrap().character.position.x;
    Fight { x, hits, bites }
}

/// FIRE A_01 ends in the 151st step after its 0xB0BD, the first in which more
/// than its 5000 ms ('dura') have passed, and by time alone: the hero's
/// attack does not end it [V original server]. Who knows the hero is told
/// (0xB072 of the buff's instance).
#[test]
fn an_imbue_ends_once_its_duration_has_passed() {
    let (mut world, [a, b], _, tiger) = versed(239);
    send(&mut world, a, cast(124));
    let buff = instance_of(&frames(&mut world, a)) + 1;
    send(&mut world, a, attack(tiger));
    frames(&mut world, b);
    let removed = BuffRemove {
        buff_instance_ids: vec![buff],
    };
    assert_eq!(removals(&mut world, b, 200), [(151, removed.clone())]);
    let removed = encoded(&[Packet::BuffRemove(removed)]);
    assert!(frames(&mut world, a).contains(&removed[0]));
}

/// FIRE A_01 ends as soon as the hero asks for it (0x7074 `01 05`), answered
/// `01 01` as it attacks. SPEAR SPIN runs on, and the hero swings on (ADR-0009).
#[test]
fn a_buff_ends_when_its_caster_asks_while_the_attack_goes_on() {
    let (mut world, [a, b], hero, tiger) = versed(239);
    let [_, imbue] = [44, 124].map(|skill| run_buff(&mut world, a, skill));
    send(&mut world, a, attack(tiger));
    steps(&mut world, 10);
    frames(&mut world, a);
    frames(&mut world, b);
    send(&mut world, a, cancel(124, None));
    let started = ObjectActionResponse::Started { queue_len: 1 };
    let started = Packet::ObjectActionResponse(started);
    let removed = Packet::BuffRemove(BuffRemove {
        buff_instance_ids: vec![imbue],
    });
    assert_eq!(frames(&mut world, b), encoded(&[removed.clone()]));
    assert_eq!(frames(&mut world, a), encoded(&[started, removed]));
    let (answers, casts) = actions(&mut world, a, hero, 80);
    assert!(answers.is_empty(), "{answers:?}");
    assert!(casts.iter().any(|c| c.1 == SWING), "{casts:?}");
}

/// The hero's death ends its buffs, all in one 0xB072 and before it is shown
/// dead (0x30BF), but not COLD protection, which is kept (`'cbuf'`)
/// [F OpenVSRO, e404152d5].
#[test]
fn death_ends_the_buffs_that_are_not_kept() {
    let (mut world, [a, b], hero, _) = versed(239);
    send(&mut world, a, cast(93));
    steps(&mut world, 61);
    frames(&mut world, a);
    let ending = [124, 44].map(|skill| run_buff(&mut world, a, skill));
    frames(&mut world, b);
    kill(&mut world, hero);
    let removed = BuffRemove {
        buff_instance_ids: ending.into(),
    };
    let told = frames(&mut world, b);
    assert_eq!(opcodes(&told), [0xB072, 0x30BF]);
    assert_eq!(told[..1], encoded(&[Packet::BuffRemove(removed)]));
    teleport(&mut world, b, 989.0, 1419.0);
    let buffs = record(&mut world, b, hero).state.unwrap().buffs;
    let left: Vec<u32> = buffs.iter().map(|buff| buff.ref_skill_id).collect();
    assert_eq!(left, [93]);
}

/// Hero, who learned `buff`, with a Chinese shield: his session and his uid.
fn shielded(buff: &str) -> (World, SessionId, u32) {
    let mut refdata = arena(MANGNYANG);
    let skills = learn(&mut refdata, buff);
    // ITEM_CH_SHIELD_01_A_DEF (itemdata_15000.txt:491), but with 100 of physical defense
    let kind = [(1, "10886"), (9, "3"), (10, "1"), (11, "4"), (12, "1")];
    let shield = row(160, &[&kind[..], &[(63, "46"), (65, "100")]].concat());
    refdata.add_items(&shield).unwrap();
    let hero = character("Hero", 969.0, 1419.0);
    let (mut world, session, hero, _) = against(refdata, Character { skills, ..hero });
    let c = &mut world.player_mut(hero).unwrap().character;
    c.equipment.push(Item::one(7, 10886));
    (world, session, hero)
}

/// SKILL_CH_SWORD_SHIELDPD_A_01 takes 17 % of the physical defense of its caster's shield
/// from theirs and adds 27 % of it to their physical attack [F OpenVSRO, e404152d5].
#[test]
fn a_shield_turns_into_attack() {
    let buff = "30573 857 1 2 0 0 180000 268435548 98 dura 120000 spda 17 27 reqi 4 1";
    let (mut world, session, hero) = shielded(buff);
    let before = values::now(&world, hero);
    send(&mut world, session, cast(30573));
    steps(&mut world, 2);
    let with = values::now(&world, hero);
    assert_eq!(before.phy_defense - with.phy_defense, 17.0);
    assert_eq!(with.phy_base.0 - before.phy_base.0, 27.0);
    assert_eq!(with.phy_base.1 - before.phy_base.1, 27.0);
    assert!(opcodes(&frames(&mut world, session)).contains(&0x303D));
}

/// SKILL_CH_SWORD_SHIELD_A_01 names the Chinese shield (`'reqi' 4 1`): the buff
/// ends in the step after that breaks [F OpenVSRO, e404152d5].
#[test]
fn a_buff_ends_with_the_gear_it_names() {
    let buff = "27 182 1 2 0 0 60000 16777295 25 dura 15000 reqi 4 1 defp 48 0 0";
    let (mut world, session, hero) = shielded(buff);
    let instance = run_buff(&mut world, session, 27);
    assert_eq!(removals(&mut world, session, 30), []);
    set_wear(&mut world, hero, 7, 46);
    let removed = BuffRemove {
        buff_instance_ids: vec![instance],
    };
    assert_eq!(removals(&mut world, session, 30), [(1, removed)]);
}

/// A potion takes the skill 44 back, which runs beside another buff: it ends at once, and the
/// other goes on [F OpenVSRO, e404152d5].
#[test]
fn a_buff_ends_with_the_skill_of_its_caster() {
    let (mut world, [a, b], hero, _) = versed(239);
    let instance = run_buff(&mut world, a, 44);
    run_buff(&mut world, a, 9834);
    frames(&mut world, b);
    world.unlearned(hero, 44);
    let removed = BuffRemove {
        buff_instance_ids: vec![instance],
    };
    let told = frames(&mut world, b);
    assert_eq!(told, encoded(&[Packet::BuffRemove(removed)]));
}

/// FIRE A_01 again within its 5 s reuse (150 steps) is refused (0xB070
/// `02 05 30`, 0xB074 `03 00 04 40`) and taken from then on; with less MP
/// than its 52 it is refused (0xB070 `02 04 30`) [V original server].
#[test]
fn an_imbue_is_refused_for_its_cooldown_and_for_the_mp() {
    let (mut world, [a, _], _, _) = versed(239);
    send(&mut world, a, cast(124));
    steps(&mut world, 149);
    frames(&mut world, a);
    send(&mut world, a, cast(124));
    let cooling = (0xB070, vec![2, 5, 0x30]);
    let refused = (0xB074, vec![3, 0, 4, 0x40]);
    assert_eq!(frames(&mut world, a), [cooling, refused.clone()]);
    world.step();
    frames(&mut world, a);
    send(&mut world, a, cast(124));
    let taken = (0xB074, vec![1, 0]);
    assert_eq!(frames(&mut world, a)[0], taken);
    let (mut world, [a, _], _, _) = versed(51);
    send(&mut world, a, cast(124));
    let no_mp = (0xB070, vec![2, 4, 0x30]);
    assert_eq!(frames(&mut world, a), [no_mp, refused]);
}

/// While FIRE A_07 runs, FIRE A_01, of its GroupID and a lower level, is
/// refused (0xB070 `02 0C 30`), and so is COLD A_01, of another GroupID, for
/// the place FIRE holds [V original server]; once FIRE has ended, COLD is
/// taken.
#[test]
fn an_imbue_is_refused_for_a_running_one_of_a_higher_level_or_its_place() {
    let (mut world, [a, _], _, _) = versed(239);
    send(&mut world, a, cast(1375));
    frames(&mut world, a);
    let held = (0xB070, vec![2, 0x0C, 0x30]);
    let refused = (0xB074, vec![3, 0, 4, 0x40]);
    for skill in [124, 90] {
        send(&mut world, a, cast(skill));
        let sent = frames(&mut world, a);
        assert_eq!(sent, [held.clone(), refused.clone()], "{skill}");
    }
    steps(&mut world, 151);
    frames(&mut world, a);
    send(&mut world, a, cast(90));
    let taken = (0xB074, vec![1, 0]);
    assert_eq!(frames(&mut world, a)[0], taken);
}

/// FIRE A_01 cast again as its first one runs out (its 5 s reuse is over a
/// step before its 5 s 'dura') takes the first one's place, its GroupID's and
/// level: who knows the hero is told of the cast, its end, the new buff and
/// then the end of the old one (0xB072) [V original server], which does not
/// end again.
#[test]
fn an_imbue_takes_the_place_of_a_running_one_of_its_group_and_level() {
    let (mut world, [a, b], hero, _) = versed(239);
    send(&mut world, a, cast(124));
    let first = instance_of(&frames(&mut world, a)) + 1;
    steps(&mut world, 150);
    frames(&mut world, a);
    frames(&mut world, b);
    send(&mut world, a, cast(124));
    let sent = frames(&mut world, b);
    let instance = instance_of(&sent);
    let removed = |buff| BuffRemove {
        buff_instance_ids: vec![buff],
    };
    let old = Packet::BuffRemove(removed(first));
    let told = [&buffed(hero, 124, instance)[..], &[old][..]].concat();
    assert_eq!(sent, encoded(&told));
    assert_eq!(removals(&mut world, b, 200), [(151, removed(instance + 1))]);
}

/// Who comes into sight of the hero is shown the buffs that run on it, each with
/// the instance its end (0xB072) will name [V capture, peer vSRO].
#[test]
fn who_comes_later_is_shown_the_buffs() {
    let (mut world, [a, b], hero, _) = versed(239);
    let running = [124, 9834].map(|skill| {
        send(&mut world, a, cast(skill));
        ActiveBuff {
            ref_skill_id: skill,
            buff_instance_id: instance_of(&frames(&mut world, a)) + 1,
            holder: None,
        }
    });
    teleport(&mut world, b, 989.0, 1419.0);
    let shown = record(&mut world, b, hero).state.unwrap();
    assert_eq!(shown.buffs, running);
}

/// A teleport takes the buffs from the character. Its client is not told of
/// their end while it loads the world, when it takes no such frame. An imbue
/// that was barred is taken as soon as it is back, and the character is as fast
/// again as before the rogue's speed.
#[test]
fn a_teleport_ends_the_buffs_untold() {
    let (mut world, [a, _], hero, _) = versed(239);
    let run = world.player(hero).unwrap().run_speed;
    send(&mut world, a, cast(1375));
    send(&mut world, a, cast(9834));
    assert!(world.player(hero).unwrap().run_speed > run);
    let here = world.player(hero).unwrap().character.position;
    assert!(start_teleport(&mut world, hero, here));
    assert_eq!(removals(&mut world, a, 200), []);
    let hero = arrive(&mut world, a);
    assert_eq!(world.player(hero).unwrap().run_speed, run);
    frames(&mut world, a);
    send(&mut world, a, cast(124));
    assert_eq!(frames(&mut world, a)[0], (0xB074, vec![1, 0]));
}
