//! Imbues in-process: the cast and what it costs, what is told to whom, how
//! long an imbue runs, and which one bars another.

use bytes::Bytes;
use packets::agent::ingame::{
    ActionCommand, ActionKind, ActionTarget, BuffAdd, BuffRemove, EntityBarsUpdate,
    ObjectActionRequest, ObjectActionResponse, ObjectActionUpdate, SkillEnd, BARS_FLAG_MP,
};
use packets::Packet;

use crate::features::testing::fight::{arena, armed, attack, over};
use crate::features::testing::{character, frames, row, send, shard, steps};
use crate::features::travel::api::start_teleport;
use crate::store::Character;
use crate::world::{SessionId, World};

/// SKILL_CH_FIRE_GIGONGTA_A_01 and _A_07 and SKILL_CH_COLD_GIGONGTA_A_01 in
/// the columns the server reads of the user's rows (skilldata_5000.txt:124,
/// :1348 and :90): id, GroupID, level, MP and the 'att' adds. Each is a cast
/// imbue (Activity 1, column 68 3) of 5 s ('dura' and Action_ReuseDelay) for
/// any weapon, with Action_Overlap 1.
const IMBUES: &str = "124\t271\t1\t52\t16\t26\n\
                      1375\t271\t7\t132\t40\t66\n\
                      90\t237\t1\t52\t13\t19";

/// The hero, who learned [`IMBUES`] and has `mp`, holds the sword next to the
/// Tiger Woman (10 units east), and a second character, who sees the hero,
/// stands 10 units east of her. The hero's and the second's sessions, the
/// hero's uid and the Tiger Woman's.
fn imbuing(mp: u32) -> (World, [SessionId; 2], u32, u32) {
    let mut refdata = arena("1954\t25000\t979.0\t0.0\t1419.0\r\n");
    for line in IMBUES.lines() {
        let values: [&str; 6] = line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        let [id, group, level, cost, least, most] = values;
        let columns = [(1, id), (2, group), (7, level), (8, "1"), (14, "5000")];
        let more = [(18, "1"), (50, "255"), (51, "255"), (53, cost), (68, "3")];
        let params = [
            "1685418593",
            "5000",
            "6386804",
            "8",
            "100",
            least,
            most,
            "100",
        ];
        let params: Vec<_> = (69..).zip(params).collect();
        let imbue = row(119, &[&columns[..], &more[..], &params[..]].concat());
        refdata.add_skills(&imbue).unwrap();
    }
    let caster = Character {
        skills: vec![124, 1375, 90],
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

fn imbue(skill: u32) -> ObjectActionRequest {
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

/// What who knows `hero` is told when it casts the imbue `skill` as the
/// action `instance`: the cast, its end and the buff of the next instance.
fn imbued(hero: u32, skill: u32, instance: u32) -> [Packet; 3] {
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
    let (mut world, [a, b], hero, _) = imbuing(239);
    let mp = world.player(hero).unwrap().character.mp;
    send(&mut world, a, imbue(124));
    let sent = frames(&mut world, a);
    let told = imbued(hero, 124, instance_of(&sent));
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
    let (mut world, [a, _], hero, tiger) = imbuing(239);
    send(&mut world, a, attack(tiger));
    over(&mut world, a, 10);
    send(&mut world, a, imbue(124));
    let (mut answers, mut casts) = (vec![], vec![]);
    for (step, packet) in over(&mut world, a, 80) {
        match packet {
            Packet::ObjectActionResponse(r) => answers.push(r),
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                unknown, source, ..
            }) if source == hero => casts.push((step, unknown)),
            _ => {}
        }
    }
    assert_eq!(answers, [ObjectActionResponse::Started { queue_len: 1 }]);
    assert_eq!(casts[0], (0, 0x3000));
    assert!(casts[1..].iter().any(|c| c.1 == 0x3002), "{casts:?}");
}

/// FIRE A_01 ends in the 151st step after its 0xB0BD, the first in which more
/// than its 5000 ms ('dura') have passed, and by time alone: the hero's
/// attack does not end it [V original server]. Who knows the hero is told
/// (0xB072 of the buff's instance).
#[test]
fn an_imbue_ends_once_its_duration_has_passed() {
    let (mut world, [a, b], _, tiger) = imbuing(239);
    send(&mut world, a, imbue(124));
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
    let (mut world, [a, _], _, _) = imbuing(239);
    send(&mut world, a, imbue(124));
    steps(&mut world, 149);
    frames(&mut world, a);
    send(&mut world, a, imbue(124));
    let cooling = (0xB070, vec![2, 5, 0x30]);
    let refused = (0xB074, vec![3, 0, 4, 0x40]);
    assert_eq!(frames(&mut world, a), [cooling, refused.clone()]);
    world.step();
    frames(&mut world, a);
    send(&mut world, a, imbue(124));
    let taken = (0xB074, vec![1, 0]);
    assert_eq!(frames(&mut world, a)[0], taken);
    let (mut world, [a, _], _, _) = imbuing(51);
    send(&mut world, a, imbue(124));
    let no_mp = (0xB070, vec![2, 4, 0x30]);
    assert_eq!(frames(&mut world, a), [no_mp, refused]);
}

/// While FIRE A_07 runs, FIRE A_01, of its GroupID and a lower level, is
/// refused (0xB070 `02 0C 30`), and so is COLD A_01, of another GroupID, for
/// the overlap bit FIRE holds [V original server]; once FIRE has ended, COLD
/// is taken.
#[test]
fn an_imbue_is_refused_for_a_running_one_of_a_higher_level_or_its_bits() {
    let (mut world, [a, _], _, _) = imbuing(239);
    send(&mut world, a, imbue(1375));
    frames(&mut world, a);
    let held = (0xB070, vec![2, 0x0C, 0x30]);
    let refused = (0xB074, vec![3, 0, 4, 0x40]);
    for skill in [124, 90] {
        send(&mut world, a, imbue(skill));
        let sent = frames(&mut world, a);
        assert_eq!(sent, [held.clone(), refused.clone()], "{skill}");
    }
    steps(&mut world, 151);
    frames(&mut world, a);
    send(&mut world, a, imbue(90));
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
    let (mut world, [a, b], hero, _) = imbuing(239);
    send(&mut world, a, imbue(124));
    let first = instance_of(&frames(&mut world, a)) + 1;
    steps(&mut world, 150);
    frames(&mut world, a);
    frames(&mut world, b);
    send(&mut world, a, imbue(124));
    let sent = frames(&mut world, b);
    let instance = instance_of(&sent);
    let removed = |buff| BuffRemove {
        buff_instance_ids: vec![buff],
    };
    let old = Packet::BuffRemove(removed(first));
    let told = [&imbued(hero, 124, instance)[..], &[old][..]].concat();
    assert_eq!(sent, encoded(&told));
    assert_eq!(removals(&mut world, b, 200), [(151, removed(instance + 1))]);
}

/// A teleport takes the imbue from the character. Its client is not told of
/// the end while it loads the world, when it takes no such frame, and an imbue
/// that was barred is taken as soon as it is back.
#[test]
fn a_teleport_ends_an_imbue_untold() {
    let (mut world, [a, _], hero, _) = imbuing(239);
    send(&mut world, a, imbue(1375));
    let here = world.player(hero).unwrap().character.position;
    assert!(start_teleport(&mut world, hero, here));
    assert_eq!(removals(&mut world, a, 200), []);
    world.receive(a, 0x34B6, Bytes::new());
    world.receive(a, 0x3012, Bytes::new());
    frames(&mut world, a);
    send(&mut world, a, imbue(124));
    assert_eq!(frames(&mut world, a)[0], (0xB074, vec![1, 0]));
}
