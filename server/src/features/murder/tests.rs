//! Characters that strike others who are no foes of theirs. No capture has one: what is
//! expected here is the original's [F OpenVSRO, e404152d5].

use packets::agent::entity_spawn::SpawnKind;
use packets::agent::ingame::{
    ActionKind, LogoutRequest, ObjectActionRequest, ObjectActionUpdate, BARS_SOURCE_GUARD,
};
use packets::Packet;

use super::crimes::{self, Crimes, MOST_MURDERS, MOST_POINTS};
use super::testing::guilty;
use crate::clock::unix_now;
use crate::features::combat::api::{engage, slay};
use crate::features::testing::fight::{
    arena, armed, attack, cast as cast_around, learn_one, over, MANGNYANG,
};
use crate::features::testing::{
    character, frames, of, own_record, record, send, shard, steps, teleport, REGION,
};
use crate::refdata::RefData;
use crate::store::Character;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{SessionId, World};

const DAY: u64 = 86_400;

/// Characters of `levels` with `skills`, 5 units apart from (969, 1419) on, where they may
/// fight.
fn field(mut refdata: RefData, skills: &[u32], levels: &[u8]) -> (World, Vec<(SessionId, u32)>) {
    refdata
        .add_regions(&format!("{REGION}\t0\t0\tx\tx\t1\t1\t-1\n"))
        .unwrap();
    refdata.add_levels("20\t282000\t53\t0\t0\t470").unwrap();
    let all = (0..).zip(levels).map(|(at, &level)| Character {
        level,
        max_level: level,
        skills: skills.to_vec(),
        ..armed(character(
            &format!("No{at}"),
            969.0 + 5.0 * at as f32,
            1419.0,
        ))
    });
    shard(refdata, |_| {}, all.collect())
}

/// The marks the client of `session` was told of, each with whose it is.
fn marks(world: &mut World, session: SessionId) -> Vec<(u32, u8)> {
    let told = frames(world, session).into_iter();
    let marks = told.filter_map(|(opcode, body)| match body[..] {
        [a, b, c, d, 7, mark] if opcode == 0x30BF => Some((u32::from_le_bytes([a, b, c, d]), mark)),
        _ => None,
    });
    marks.collect()
}

/// The client of `session` strikes `target` once.
fn strike(world: &mut World, session: SessionId, target: u32) {
    send(world, session, attack(target));
    world.step();
    send(world, session, ObjectActionRequest::Cancel);
}

fn hp(world: &mut World, uid: u32) -> &mut u32 {
    &mut world.player_mut(uid).unwrap().character.hp
}

/// Ada strikes Bela, who did nothing, and everybody sees what she is. Bela may strike back and
/// is one herself by it. Nineteen seconds after the last blow both still are, and a moment later
/// neither.
#[test]
fn who_strikes_an_innocent_is_marked_for_a_while() {
    let (mut world, cast) = field(arena(MANGNYANG), &[], &[20; 3]);
    let [(ada, a), (bela, b), (cleo, _)] = cast[..] else {
        panic!("three characters");
    };
    strike(&mut world, ada, b);
    assert_eq!(marks(&mut world, cleo), [(a, 1)]);
    strike(&mut world, bela, a);
    assert_eq!(marks(&mut world, cleo), [(b, 1)]);
    steps(&mut world, 19 * STEPS_PER_SECOND);
    assert_eq!(marks(&mut world, cleo), []);
    steps(&mut world, 2 * STEPS_PER_SECOND);
    assert_eq!(marks(&mut world, cleo), [(a, 0), (b, 0)]);
}

/// Ada kills Bela, who did nothing. She is told that she did, what she is now, and how it
/// counts, and so are who sees her and who meets her later.
#[test]
fn who_kills_an_innocent_is_a_murderer() {
    let (mut world, cast) = field(arena(MANGNYANG), &[], &[20; 3]);
    let [(ada, a), (bela, b), (cleo, _)] = cast[..] else {
        panic!("three characters");
    };
    *hp(&mut world, b) = 1;
    strike(&mut world, ada, b);
    let of_it = |(opcode, body): &(u16, Vec<u8>)| match opcode {
        0x30BF => body[4] == 7,
        _ => matches!(opcode, 0x30CD | 0x30CE | 0x30D3),
    };
    let mut told = frames(&mut world, ada);
    told.retain(of_it);
    let points = (0x30CD, 1200_u32.to_le_bytes().to_vec());
    let mark = (0x30BF, of(a, &[7, 2]));
    assert_eq!(
        told,
        [(0x30D3, vec![1, 0]), mark, points, (0x30CE, vec![1])]
    );
    assert!(frames(&mut world, bela).contains(&(0x3011, vec![3])));
    assert_eq!(marks(&mut world, cleo), [(a, 2)]);

    let a = teleport(&mut world, ada, 969.0, 1419.0);
    let entered = frames(&mut world, ada);
    let own = own_record(&world, &entered);
    let stats = own.stats.unwrap();
    let counted = (stats.pk_penalty, stats.daily_pk, stats.total_pk);
    assert_eq!(counted, (1200, 1, 1));
    assert_eq!(own.extras.unwrap().pvp_state, 2);
    let SpawnKind::Player { bytes, .. } = record(&mut world, cleo, a).kind else {
        panic!("Ada is a player");
    };
    assert_eq!(bytes.mark, 2);
}

/// Who struck first or is a murderer may be killed. The EXP is that of a monster of the level,
/// 470, and 9 % for the even levels, and for a murderer twice as much. The dead has less on its
/// conscience then.
#[test]
fn it_is_no_murder_if_the_dead_brought_it_on_itself() {
    for points in [0, 250] {
        let (mut world, cast) = field(arena(MANGNYANG), &[], &[20; 2]);
        let [(ada, a), (bela, b)] = cast[..] else {
            panic!("two characters");
        };
        if points > 0 {
            guilty(&mut world, b, points);
        } else {
            strike(&mut world, bela, a);
        }
        *hp(&mut world, b) = 1;
        strike(&mut world, ada, b);
        assert!(world.player(b).unwrap().dead);
        assert_eq!(world.guilt(a).points, 0);
        let exp = world.player(a).unwrap().character.exp;
        let won = if points > 0 { 2 * 512 } else { 512 };
        assert_eq!(exp, won);
        assert_eq!(world.guilt(b).points, points.saturating_sub(200));
    }
}

/// Why the first of two of `levels` may not strike the second, who did nothing, if it may not,
/// with `crimes`.
fn refusal(levels: [u8; 2], crimes: Crimes) -> Option<u16> {
    let (mut world, cast) = field(arena(MANGNYANG), &[], &levels);
    let [(ada, a), (_, b)] = cast[..] else {
        panic!("two characters");
    };
    world.act(|world| crimes::settle(world, a, |_| crimes));
    send(&mut world, ada, attack(b));
    let mut seen = over(&mut world, ada, 2).into_iter();
    let starts = seen.find_map(|(_, packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Failure { error }) => Some(Some(error)),
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { .. }) => Some(None),
        _ => None,
    });
    starts.expect("it starts or is refused")
}

/// Both have to be of level 20, and there is a limit to what one may do, in all and on a day.
#[test]
fn nobody_strikes_the_innocent_without_end() {
    let none = Crimes::default();
    assert_eq!(refusal([20, 20], none), None);
    assert_eq!(refusal([19, 20], none), Some(0x3016));
    assert_eq!(refusal([20, 19], none), Some(0x3017));
    let crimes = |points, today| Crimes {
        points,
        today,
        day: (unix_now() / DAY) as u32,
        ..none
    };
    assert_eq!(refusal([20, 20], crimes(MOST_POINTS, 0)), Some(0x3015));
    assert_eq!(refusal([20, 20], crimes(1, MOST_MURDERS)), Some(0x3014));
    let nearly = crimes(MOST_POINTS - 1, MOST_MURDERS - 1);
    assert_eq!(refusal([20, 20], nearly), None);
}

/// A skill around Ada, who did nothing, hits a murderer, but neither who struck somebody nor who
/// did nothing. One whom she struck herself it hits as well.
#[test]
fn an_area_leaves_the_innocent_alone() {
    let mut refdata = arena(MANGNYANG);
    let around = "1 0 1 2 0 1000 0 0 1 att 1 100 100 100 0 efr 1 1 40 8 0 24";
    let skill = learn_one(&mut refdata, around, false);
    let (mut world, cast) = field(refdata, &[skill], &[20; 5]);
    // Who strikes another stands beside it.
    let [(_, innocent), (ada, _), (_, murderer), (bela, assaulter), (_, struck)] = cast[..] else {
        panic!("five characters");
    };
    for (_, uid) in &cast {
        *hp(&mut world, *uid) = 5_000;
    }
    guilty(&mut world, murderer, 1);
    strike(&mut world, bela, struck);
    let mut hit = |struck: Option<u32>| {
        if let Some(struck) = struck {
            strike(&mut world, ada, struck);
        }
        steps(&mut world, 3 * STEPS_PER_SECOND);
        frames(&mut world, ada);
        send(&mut world, ada, cast_around(skill));
        let mut seen = over(&mut world, ada, STEPS_PER_SECOND).into_iter();
        let damage = seen.find_map(|(_, packet)| match packet {
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success {
                kind: ActionKind::Attack { damage },
                ..
            }) => damage,
            _ => None,
        });
        let hit = damage.unwrap().entities.into_iter().map(|e| e.target);
        let mut hit: Vec<u32> = hit.filter(|uid| world.player(*uid).is_some()).collect();
        hit.sort_unstable();
        hit
    };
    assert_eq!(hit(None), [murderer]);
    assert_eq!(hit(Some(innocent)), [innocent, murderer, assaulter]);
}

/// A murderer of level 20 gets one point less for the Mangnyang, which is of level 1, and one of
/// level 1 five.
#[test]
fn a_murderer_works_off_its_points() {
    for (level, left) in [(20, 99), (1, 95)] {
        let (mut world, cast) = field(arena(MANGNYANG), &[], &[level]);
        let (ada, a) = cast[0];
        guilty(&mut world, a, 100);
        frames(&mut world, ada);
        let mob = world.monsters().next().unwrap().0;
        world.act(|world| {
            slay(world, Some(a), mob);
        });
        assert_eq!(world.guilt(a).points, left);
        let points = (0x30CD, left.to_le_bytes().to_vec());
        assert!(frames(&mut world, ada).contains(&points));
    }
}

/// In a town a murderer regains nothing: every fourth second its guard takes 2 % of 239 HP, and
/// kills it as a monster does, which costs a murderer 60 skill points.
#[test]
fn the_guard_of_a_town_strikes_a_murderer() {
    let hero = Character {
        level: 11,
        max_level: 11,
        hp: 100,
        skill_points: 100,
        ..character("Ada", 969.0, 1419.0)
    };
    let (mut world, cast) = shard(RefData::default(), |_| {}, vec![hero]);
    let (ada, a) = cast[0];
    let max = {
        let boosts = world.boosts(a);
        crate::values::maxima(&world.player(a).unwrap().character, &boosts).0
    };
    let taken = max / 50;
    guilty(&mut world, a, 700);
    steps(&mut world, 4 * STEPS_PER_SECOND);
    assert_eq!(*hp(&mut world, a), 100 - taken);
    let [low, high] = BARS_SOURCE_GUARD.to_le_bytes();
    let told = of(a, &[low, high, 1, (100 - taken) as u8, 0, 0, 0]);
    assert!(frames(&mut world, ada).contains(&(0x3057, told)));
    *hp(&mut world, a) = 1;
    steps(&mut world, 4 * STEPS_PER_SECOND);
    let told = frames(&mut world, ada);
    assert!(told.contains(&(0x3011, vec![4])));
    assert!(told.contains(&(0x304E, vec![2, 40, 0, 0, 0, 1])));
    world.step();
    assert_eq!(world.guilt(a).points, 100);
}

/// Nobody logs out of a fight it has as a murderer (0x801).
#[test]
fn a_murderer_does_not_log_out_of_a_fight() {
    let (mut world, cast) = field(RefData::default(), &[], &[20]);
    let (ada, a) = cast[0];
    guilty(&mut world, a, 700);
    world.act(|world| engage(world, a));
    frames(&mut world, ada);
    send(&mut world, ada, LogoutRequest { mode: 1 });
    assert_eq!(frames(&mut world, ada), [(0xB005, vec![2, 1, 8])]);
}

/// The first murder brings 1,200 points, as the second does, and one of somebody 11 levels
/// below counts five times on the day. As long as there are points nothing is forgiven, and
/// after that one murder every other day.
#[test]
fn a_murder_is_forgiven_two_days_after_the_last_point() {
    let now = 20_000 * DAY;
    let crimes = Crimes::default().murdered(0, now).murdered(11, now);
    assert_eq!((crimes.points, crimes.murders, crimes.today), (2400, 2, 6));
    let later = crimes.as_of(now + 30 * DAY);
    assert_eq!((later.murders, later.today), (2, 0));
    let atoned = Crimes {
        points: 0,
        ..crimes
    };
    let atoned = atoned.as_of(now);
    let left = |days| atoned.as_of(now + days * DAY).murders;
    assert_eq!([1, 2, 3, 4].map(left), [2, 1, 1, 0]);
    assert_eq!(atoned.as_of(now + 4 * DAY), Crimes::default());
}
