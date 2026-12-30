//! Death by the admin's `kill` and the death window's way back (0x3053),
//! in-process (studio decision 0028 E8, E9).

use bytes::Bytes;
use packets::agent::ingame::{
    ActionCommand, ActionTarget, CharacterStatsUpdate, GetUpRequest, MovementRequest,
    ObjectActionRequest, BODY_STATE_UNTOUCHABLE, LIFE_STATE_ALIVE, LIFE_STATE_DEAD,
};

use crate::features::combat::api::{engage, kill, play_scene, strike};
use crate::features::testing::fight::{lair, untouchable_for};
use crate::features::testing::{
    character, enter, frames, of, opcodes, record, send, shard, steps, teleport, REGION,
};
use crate::features::travel::api::start_teleport;
use crate::gameworld::HALL;
use crate::refdata::RefData;
use crate::store::{Character, Position};
use crate::tick::STEPS_PER_SECOND;
use crate::world::{Event, Phase, Reason, SessionId, World};

/// Jangan's gate (`teleportdata.txt:1`): the return point, arrival at
/// (969, 0, 1369) in region 25000.
const GATE: &str = "1\t1\tGATE_CH\t2094\tSN_ZONE_22001\t25000\t969\t0\t1369\t150\t1\t0\t1\n";

/// Hero, short of HP and MP (239 at most), and Bystander next to each other
/// in the game. Their sessions and Hero's uid.
fn entered() -> (World, SessionId, SessionId, u32) {
    entered_with(100)
}

/// [`entered`], Hero with `hp`.
fn entered_with(hp: u32) -> (World, SessionId, SessionId, u32) {
    let mut refdata = RefData::default();
    refdata.add_teleports([GATE, "", ""]).unwrap();
    let mut hero = Character {
        hp,
        mp: 50,
        ..character("Hero", 969.0, 1419.0)
    };
    hero.position.heading = 0x4000;
    let bystander = character("Bystander", 979.0, 1419.0);
    let (world, cast) = shard(refdata, |_| {}, vec![hero, bystander]);
    let [(a, uid), (b, _)] = cast[..] else {
        panic!("two characters");
    };
    (world, a, b, uid)
}

/// Hero dies as the vSRO server's characters died (2026-08-12 13:58:23,
/// `packet_dump/0x3011.log:4`, `0x30bf.log:90-91`, `0x3057.log:278`,
/// `0x30d2.log:4`): cause 4, combat state 0, life state 2, HP 0 and the empty
/// state board. The Bystander sees the two states; the dead die once.
#[test]
fn a_killed_character_dies_as_on_the_vsro_server() {
    let (mut world, a, b, hero) = entered();
    engage(&mut world, hero);
    for session in [a, b] {
        assert_eq!(frames(&mut world, session), [(0x30BF, of(hero, &[8, 1]))]);
    }
    assert!(kill(&mut world, hero));
    let states = [(0x30BF, of(hero, &[8, 0])), (0x30BF, of(hero, &[0, 2]))];
    let died = [
        vec![(0x3011, vec![4])],
        states.to_vec(),
        vec![(0x3057, of(hero, &[1, 0, 1, 0, 0, 0, 0]))],
        vec![(0x30D2, vec![0, 0, 0, 0])],
    ];
    assert_eq!(frames(&mut world, a), died.concat());
    assert_eq!(frames(&mut world, b), states);
    assert_eq!(world.player(hero).unwrap().character.hp, 0);
    assert!(!kill(&mut world, hero));
}

/// Who dies outside a fight is not told that one is over: the original tells
/// only what changes [F OpenVSRO, e404152d5]. Each captured death ended a fight
/// (`packet_dump/0x30bf.log:87-110`).
#[test]
fn a_death_outside_a_fight_ends_none() {
    let (mut world, _, b, hero) = entered();
    assert!(kill(&mut world, hero));
    assert_eq!(frames(&mut world, b), [(0x30BF, of(hero, &[0, 2]))]);
}

/// Hero, level 17 with 35 EXP, dies of a Mangnyang's blow. He loses 3,235 EXP,
/// which his client is told as the vSRO server told it (`0x3056.log`, 2026-08-11
/// 09:45:51), and so falls to level 16 and is told his new values (0x303D).
#[test]
fn a_monsters_blow_costs_exp_and_a_level() {
    let mut refdata = lair("1933\t25000\t979.0\t0.0\t1419.0\r\n", "0");
    let levels = ["16\t127840\t1\t0\t0\t376", "17\t161798\t1\t0\t0\t400"];
    refdata.add_levels(&levels.join("\r\n")).unwrap();
    let hero = Character {
        level: 17,
        max_level: 17,
        exp: 35,
        hp: 1,
        ..character("Hero", 969.0, 1419.0)
    };
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (s, hero) = cast[0];
    let mob = world.monsters().next().unwrap().0;
    let bite = world.refdata().monster_attacks(1933, 0)[0];
    strike(&mut world, mob, hero, bite);
    let seen = frames(&mut world, s);
    let codes = [
        0xB070, 0x30BF, 0x3056, 0x303D, 0x3011, 0x30BF, 0x30BF, 0x3057, 0x30D2,
    ];
    assert_eq!(opcodes(&seen), codes);
    let lost = [&(-3_235_i64).to_le_bytes()[..], &[0; 9]].concat();
    assert_eq!(seen[2].1, of(hero, &lost));
    let c = &world.player(hero).unwrap().character;
    assert_eq!((c.level, c.max_level, c.exp), (16, 17, 124_640));
}

/// The dead keep where they died, which kind 5 of 0x705A goes back to; the
/// original likely keeps it before it sends 0x3011 [U].
#[test]
fn a_death_keeps_where_the_character_died() {
    let (mut world, _, _, hero) = entered();
    let stood = world.player(hero).unwrap().character.position;
    assert!(kill(&mut world, hero));
    let kept = world.player(hero).unwrap().character.died_at;
    assert_eq!(
        kept,
        Some(Position {
            heading: 0,
            ..stood
        })
    );
}

/// A client that comes into sight of the dead Hero is shown him dead (0x3015).
#[test]
fn who_comes_later_is_shown_the_dead_as_dead() {
    let (mut world, _, b, hero) = entered();
    kill(&mut world, hero);
    teleport(&mut world, b, 979.0, 1419.0);
    let shown = record(&mut world, b, hero).state.unwrap();
    assert_eq!(shown.life_state, LIFE_STATE_DEAD);
}

/// Option 1 of the death window teleports Hero to Jangan's gate with HP and
/// MP at the maxima its client is told (0x303D). Once the client has loaded
/// the world, Hero lives (life state 1) and is untouchable (body state 2)
/// for 6.2 s, 186 steps. A client that comes into sight of it meanwhile is shown
/// it so (0x3015).
#[test]
fn the_death_window_returns_to_the_return_point_untouchable() {
    let (mut world, a, b, hero) = entered();
    kill(&mut world, hero);
    frames(&mut world, a);
    send(&mut world, a, GetUpRequest { option: 1 });
    let left: Vec<u16> = frames(&mut world, a).iter().map(|f| f.0).collect();
    assert_eq!((left.first(), left.last()), (Some(&0x30D2), Some(&0x34B5)));
    world.receive(a, 0x34B6, Bytes::new());
    frames(&mut world, a);
    world.receive(a, 0x3012, Bytes::new());
    let Some(Phase::Game { uid, .. }) = world.phase(a) else {
        panic!("Hero is in the game again");
    };
    let arrived = frames(&mut world, a);
    let values = CharacterStatsUpdate::try_from(Bytes::from(arrived[0].1.clone())).unwrap();
    let c = &world.player(uid).unwrap().character;
    let at = (c.position.region, c.position.x, c.position.z);
    assert_eq!(at, (25000, 969.0, 1369.0));
    assert_eq!((c.hp, c.mp), (values.max_hp, values.max_mp));
    let risen = [(0x30BF, of(uid, &[0, 1])), (0x30BF, of(uid, &[4, 2]))];
    let states = arrived.into_iter().filter(|f| f.0 == 0x30BF);
    assert_eq!(states.collect::<Vec<_>>(), risen);

    let bystander = teleport(&mut world, b, 979.0, 1419.0);
    let shown = record(&mut world, b, uid).state.unwrap();
    let states = (shown.life_state, shown.body_state);
    assert_eq!(states, (LIFE_STATE_ALIVE, BODY_STATE_UNTOUCHABLE));

    let states = |world: &mut World| {
        let frames = frames(world, a).into_iter();
        frames.filter(|f| f.0 == 0x30BF).collect::<Vec<_>>()
    };
    assert_eq!(states(&mut world), [(0x30BF, of(bystander, &[4, 2]))]);
    steps(&mut world, 185);
    assert!(states(&mut world).is_empty());
    world.step();
    assert_eq!(states(&mut world), [(0x30BF, of(uid, &[4, 0]))]);
}

/// Nobody strikes whoever has just come, and in the hall in front of the shrines it is so for
/// longer than elsewhere.
#[test]
fn who_has_just_come_is_untouchable() {
    let (mut world, session, _, mut hero) = entered();
    for (region, lasts) in [(REGION, 186), (HALL, 450)] {
        let there = Position::at(region, 969.0, 0.0, 1419.0);
        assert!(start_teleport(&mut world, hero, there));
        assert_eq!(untouchable_for(&mut world, session), lasts, "{region}");
        hero = world.uid(session).unwrap();
    }
}

/// Nobody strikes who looks on at a scene. Its client is told of the scene (0x3CA2), and whoever
/// sees the character that it is untouchable, until the last scene is over. Witness:
/// [F OpenVSRO, e404152d5: CGObjPC::EnterScriptMode].
#[test]
fn nobody_strikes_who_looks_on_at_a_scene() {
    let (mut world, a, b, hero) = entered();
    let states = |world: &mut World| {
        let frames = frames(world, b).into_iter();
        frames.filter(|f| f.0 == 0x30BF).collect::<Vec<_>>()
    };
    let body = |state| (0x30BF, of(hero, &[4, state]));
    let scene = (0x3CA2, b"\x03\x00ROC\x01\x00\x00\x00".to_vec());

    world.act(|world| {
        assert!(play_scene(world, hero, "ROC", 1));
        assert!(!play_scene(world, u32::MAX, "ROC", 1));
    });
    assert_eq!(frames(&mut world, a), [body(2), scene]);
    assert_eq!(states(&mut world), [body(2)]);

    steps(&mut world, 10);
    world.act(|world| assert!(play_scene(world, hero, "ROC", 1)));
    steps(&mut world, STEPS_PER_SECOND - 1);
    assert!(states(&mut world).is_empty());
    world.step();
    assert_eq!(states(&mut world), [body(0)]);
}

/// The dead neither walk nor strike, and the risen do not strike while they are
/// untouchable. A walk goes unanswered; a strike is refused with 0xB074 `03`,
/// no action that runs or waits, and 0x4004.
#[test]
fn the_dead_do_not_act_and_the_untouchable_do_not_strike() {
    let (mut world, a, _, hero) = entered();
    let turn = MovementRequest::ToAngle { angle: 90 };
    let target = ActionTarget::Entity { unique_id: 1 };
    let strike = ObjectActionRequest::Execute(ActionCommand::Attack(target));
    let refused = [(0xB074, vec![3, 0, 0x04, 0x40])];
    kill(&mut world, hero);
    frames(&mut world, a);
    send(&mut world, a, turn.clone());
    assert!(frames(&mut world, a).is_empty());
    send(&mut world, a, strike.clone());
    assert_eq!(frames(&mut world, a), refused);

    send(&mut world, a, GetUpRequest { option: 1 });
    world.receive(a, 0x34B6, Bytes::new());
    world.receive(a, 0x3012, Bytes::new());
    frames(&mut world, a);
    send(&mut world, a, strike);
    assert_eq!(frames(&mut world, a), refused);
    send(&mut world, a, turn);
    assert_eq!(opcodes(&frames(&mut world, a)), [0xB021]);
}

/// The death window is a dead character's. Option 2 raises it on the spot, with 1 HP and
/// 40 % of its 239 HP and MP, if it never rose above level 10 [F OpenVSRO, e404152d5];
/// else the vSRO server left it unanswered (5 of 5).
#[test]
fn the_death_window_raises_on_the_spot_up_to_level_10() {
    let (mut world, a, _, hero) = entered();
    let refused = || Event::Rejected {
        session: a,
        opcode: 0x3053,
        len: 1,
        reason: Reason::NotHandled,
    };
    send(&mut world, a, GetUpRequest { option: 1 });
    assert!(frames(&mut world, a).is_empty());
    assert_eq!(world.take_events(), [refused()]);

    kill(&mut world, hero);
    frames(&mut world, a);
    world.player_mut(hero).unwrap().character.max_level = 11;
    send(&mut world, a, GetUpRequest { option: 2 });
    assert!(frames(&mut world, a).is_empty());
    assert_eq!(world.take_events(), [refused()]);

    world.player_mut(hero).unwrap().character.max_level = 10;
    send(&mut world, a, GetUpRequest { option: 2 });
    let risen = [
        (0x30BF, of(hero, &[0, 1])),
        (0x30BF, of(hero, &[4, 2])),
        (0x3057, of(hero, &[8, 1, 3, 96, 0, 0, 0, 145, 0, 0, 0])),
    ];
    assert_eq!(frames(&mut world, a), risen);
}

/// A character that enters with HP 0 is alive, as in the original (atlas
/// 8.12b) [V original server]: it has no death window and 40 % of its 239 HP, and it can die.
#[test]
fn a_character_entering_with_no_hp_is_alive() {
    let (mut world, a, _, hero) = entered_with(0);
    assert_eq!(world.player(hero).unwrap().character.hp, 95);
    send(&mut world, a, GetUpRequest { option: 1 });
    assert!(frames(&mut world, a).is_empty());
    assert!(kill(&mut world, hero));
}

/// Hero stood 50 units from the return point.
#[test]
fn who_leaves_dead_comes_back_alive_at_its_return_point() {
    let (mut world, a, _, hero) = entered();
    kill(&mut world, hero);
    world.disconnect(a);
    let (_, hero) = enter(&mut world, "Hero");
    let c = &world.player(hero).unwrap().character;
    assert_eq!(
        (c.position.region, c.position.x, c.position.z),
        (25000, 969.0, 1369.0)
    );
    assert_eq!((c.hp, c.mp), (95, 50));
}
