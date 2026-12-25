//! Buffs in-process: the cast and what it costs, what is told to whom, how
//! long a buff runs, and which one bars another.

use bytes::Bytes;
use packets::agent::prelude::{
    ActionCommand, ActionKind, ActionTarget, BuffAdd, BuffRemove, EntityBarsUpdate,
    MovementRequest, ObjectActionRequest, ObjectActionResponse, ObjectActionUpdate, SkillEnd,
    BARS_FLAG_MP,
};
use packets::Packet;

use crate::features::testing::fight::{arena, armed, attack, over};
use crate::features::testing::{character, frames, opcodes, row, send, shard, steps, REGION};
use crate::features::travel::api::start_teleport;
use crate::store::Character;
use crate::world::{Event, Reason, SessionId, World};

/// The skills the hero learned, in the columns the server reads of the user's
/// rows: id, GroupID, level, Activity, casting time, duration, reuse,
/// Action_Overlap, MP and the parameters. The imbues
/// SKILL_CH_FIRE_GIGONGTA_A_01 and _A_07 and SKILL_CH_COLD_GIGONGTA_A_01; the
/// protections SKILL_CH_COLD_GANGGI_A_01 and SKILL_CH_FIRE_GANGGI_A_01, which
/// run for 21 days; and SKILL_EU_WARLOCK_SOULA_RETURN_A_01, with a parameter
/// that is not known here (`'dmgr'`).
const SKILLS: &str = "\
    124 271 1 1 0 0 5000 1 52 dura 5000 att 8 100 16 26 100 bu 30 25 1 getv 1296122196\n\
    1375 271 7 1 0 0 5000 1 132 dura 5000 att 8 100 40 66 100 bu 54 25 13 getv 1296122196\n\
    90 237 1 1 0 0 5000 1 52 dura 5000 att 8 100 13 19 100 fz 30 5 fb 30 25 getv 1296122196\n\
    93 240 1 2 1000 1000 2000 2 72 cbuf dura -1875767296 dura 1814400000 defp 2 0 0\n\
    133 280 1 2 1000 1000 5000 3 137 cbuf dura -1875767296 dura 1814400000 defp 0 6 0\n\
    11110 711 1 2 0 1166 120000 91 230 dura 45000 dmgr 35 30 30 150 reqi 6 10";

/// The number a skill row has for the parameter `key`: its letters. A number
/// stays what it is.
fn number(word: &str) -> String {
    let letters = |key: &str| key.bytes().fold(0, |n, b| n << 8 | i64::from(b));
    let number = word.parse().unwrap_or_else(|_| letters(word));
    number.to_string()
}

/// The hero, who learned [`SKILLS`] and has `mp`, holds the sword next to the
/// Tiger Woman (10 units east), and a second character, who sees the hero,
/// stands 10 units east of her. The hero's and the second's sessions, the
/// hero's uid and the Tiger Woman's.
fn versed(mp: u32) -> (World, [SessionId; 2], u32, u32) {
    let mut refdata = arena("1954\t25000\t979.0\t0.0\t1419.0\r\n");
    let mut skills = Vec::new();
    for line in SKILLS.lines() {
        let words: Vec<String> = line.split(' ').map(number).collect();
        let columns = [1, 2, 7, 8, 12, 13, 14, 18, 53].into_iter().chain(69..);
        let any_weapon = [(50, "255"), (51, "255"), (68, "3")];
        let values = columns.zip(words.iter().map(String::as_str));
        let values: Vec<_> = values.chain(any_weapon).collect();
        refdata.add_skills(&row(119, &values)).unwrap();
        skills.push(words[0].parse().unwrap());
    }
    let caster = Character {
        skills,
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

fn cast(skill: u32) -> ObjectActionRequest {
    ObjectActionRequest::Execute(ActionCommand::CastSkill {
        ref_skill_id: skill,
        target: ActionTarget::None,
    })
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
    let cast = ObjectActionUpdate::Success {
        unknown: 0x3000,
        skill_id: skill,
        source: hero,
        instance,
        target: 0,
        kind: ActionKind::None,
    };
    let ended = SkillEnd::Success {
        instance,
        target: 0,
        kind: ActionKind::None,
    };
    let buff = BuffAdd {
        unique_id: hero,
        ref_skill_id: skill,
        buff_instance_id: instance + 1,
        skill_fields: Bytes::new(),
    };
    [
        Packet::ObjectActionUpdate(cast),
        Packet::SkillEnd(ended),
        Packet::BuffAdd(buff),
    ]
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
    let paid = EntityBarsUpdate {
        unique_id: hero,
        source: 4,
        flag: BARS_FLAG_MP,
        hp: None,
        mp: Some(mp - 52),
        unknown16: None,
        bad_status: None,
        bad_status_levels: Vec::new(),
    };
    let started = [Packet::ObjectActionResponse(started)];
    let paid = [Packet::EntityBarsUpdate(paid)];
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
/// (0xB0BD) and the hero pays its 72 MP, and another 30 later, its
/// Action_ActionDuration, the hero's turn is over (`02 00`) [V original
/// server].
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
    let runs = [(31, 0xB071), (31, 0xB0BD), (31, 0x3057), (61, 0xB074)];
    assert_eq!(sent, [&cast[..], &runs[..]].concat());
    let told = frames(&mut world, b);
    assert_eq!(told[0].0, 0xB023);
    assert_eq!(told[1..], encoded(&buffed(hero, 93, instance_of(&told))));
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

/// A teleport takes the imbue from the character. Its client is not told of
/// the end while it loads the world, when it takes no such frame, and an imbue
/// that was barred is taken as soon as it is back.
#[test]
fn a_teleport_ends_an_imbue_untold() {
    let (mut world, [a, _], hero, _) = versed(239);
    send(&mut world, a, cast(1375));
    let here = world.player(hero).unwrap().character.position;
    assert!(start_teleport(&mut world, hero, here));
    assert_eq!(removals(&mut world, a, 200), []);
    world.receive(a, 0x34B6, Bytes::new());
    world.receive(a, 0x3012, Bytes::new());
    frames(&mut world, a);
    send(&mut world, a, cast(124));
    assert_eq!(frames(&mut world, a)[0], (0xB074, vec![1, 0]));
}
