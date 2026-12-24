//! Death by the admin's `kill` and the death window's way back (0x3053),
//! in-process (studio decision 0028 E8, E9).

use std::sync::Arc;

use bytes::Bytes;
use packets::agent::ingame::{
    ActionCommand, ActionTarget, CharacterStatsUpdate, GetUpRequest, MovementRequest,
    ObjectActionRequest,
};
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest};
use packets::Packet;
use server::refdata::RefData;
use server::store::{login, Character, MemoryStore, Position, Store};
use server::world::{Event, Phase, Reason, SessionId, World};

/// Jangan's gate (`teleportdata.txt:1`): the return point, arrival at
/// (969, 0, 1369) in region 25000.
const GATE: &str = "1\t1\tGATE_CH\t2094\tSN_ZONE_22001\t25000\t969\t0\t1369\t150\t1\t0\t1\n";

/// A level-10 character with 20 strength and intellect (239 HP and MP at
/// most), short of both.
fn character(name: &str, x: f32) -> Character {
    Character {
        id: 0,
        name: name.to_owned(),
        ref_id: 1907,
        scale: 0x22,
        level: 10,
        max_level: 10,
        exp: 0,
        skill_exp: 0,
        gold: 0,
        skill_points: 0,
        strength: 20,
        intellect: 20,
        stat_points: 0,
        hp: 100,
        mp: 50,
        inventory_size: 109,
        masteries: Vec::new(),
        skills: Vec::new(),
        position: Position {
            region: 25000,
            x,
            y: 0.0,
            z: 1419.0,
            heading: 0x4000,
        },
        return_point: 2094,
        returned_from: None,
        died_at: None,
        equipment: Vec::new(),
        avatar: Vec::new(),
        bag: Vec::new(),
    }
}

/// Hero (account `a`) and Bystander (`b`) next to each other in the game;
/// what their clients were sent and what was reported so far is dropped.
/// Their sessions and Hero's uid.
fn entered() -> (World, SessionId, SessionId, u32) {
    entered_with(100)
}

/// [`entered`], Hero with `hp`.
fn entered_with(hp: u32) -> (World, SessionId, SessionId, u32) {
    let mut refdata = RefData::default();
    let mut row = vec![String::from("0"); 105];
    (row[1], row[9], row[10], row[11], row[46], row[47]) = (
        "1907".into(),
        "1".into(),
        "1".into(),
        "0".into(),
        "16".into(),
        "50".into(),
    );
    refdata.add_characters(&row.join("\t")).unwrap();
    refdata.add_teleports([GATE, "", ""]).unwrap();
    let mut store = MemoryStore::default();
    let hero = Character {
        hp,
        ..character("Hero", 969.0)
    };
    store.add_account("a", "a", vec![hero]);
    store.add_account("b", "b", vec![character("Bystander", 979.0)]);
    let store = Arc::new(store);
    let mut world = World::seeded(store.clone(), refdata, 19);
    let mut enter = |user: &str, name: &str| {
        let account = login(store.as_ref(), user, user).unwrap();
        let characters = store.characters(account);
        let token = world
            .admit(account, user, characters, store.storage(account))
            .unwrap();
        let s = world.connect();
        let login = AgentLoginRequest {
            token,
            username: user.to_owned(),
            password: String::new(),
            content_id: 22,
            mac_address: [0; 6],
        };
        send(&mut world, s, Packet::AgentLoginRequest(login));
        world.receive(s, 0x7007, Bytes::from_static(&[0x02]));
        let join = CharacterJoinRequest {
            character_name: name.to_owned(),
        };
        send(&mut world, s, Packet::CharacterJoinRequest(join));
        world.receive(s, 0x3012, Bytes::new());
        s
    };
    let (a, b) = (enter("a", "Hero"), enter("b", "Bystander"));
    let Some(Phase::Game { uid, .. }) = world.phase(a) else {
        panic!("Hero is in the game");
    };
    world.take_frames(a);
    world.take_frames(b);
    world.take_events();
    (world, a, b, uid)
}

fn send(world: &mut World, session: SessionId, packet: Packet) {
    let (opcode, body) = packet.into_serialize();
    world.receive(session, opcode, body);
}

fn frames(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let frames = world.take_frames(session).into_iter();
    frames.map(|f| (f.opcode, f.body.to_vec())).collect()
}

/// A body that opens with `uid`.
fn of(uid: u32, rest: &[u8]) -> Vec<u8> {
    [&uid.to_le_bytes()[..], rest].concat()
}

/// Hero dies as the vSRO server's characters died (2026-08-12 13:58:23,
/// `packet_dump/0x3011.log:4`, `0x30bf.log:90-91`, `0x3057.log:278`,
/// `0x30d2.log:4`): cause 4, combat state 0, life state 2, HP 0 and the empty
/// state board. The Bystander sees the two states; the dead die once.
#[test]
fn a_killed_character_dies_as_on_the_vsro_server() {
    let (mut world, a, b, hero) = entered();
    assert!(server::death::kill(&mut world, hero));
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
    assert!(!server::death::kill(&mut world, hero));
}

/// The dead keep where they died, which kind 5 of 0x705A goes back to; the
/// original likely keeps it before it sends 0x3011 [U].
#[test]
fn a_death_keeps_where_the_character_died() {
    let (mut world, _, _, hero) = entered();
    let stood = world.player(hero).unwrap().character.position;
    assert!(server::death::kill(&mut world, hero));
    let kept = world.player(hero).unwrap().character.died_at;
    assert_eq!(
        kept,
        Some(Position {
            heading: 0,
            ..stood
        })
    );
}

/// Option 1 of the death window teleports Hero to Jangan's gate with HP and
/// MP at the maxima its client is told (0x303D). Once the client has loaded
/// the world, Hero lives (life state 1) and is untouchable (body state 2)
/// for 6.2 s, 186 steps.
#[test]
fn the_death_window_returns_to_the_return_point_untouchable() {
    let (mut world, a, _, hero) = entered();
    server::death::kill(&mut world, hero);
    frames(&mut world, a);
    send(
        &mut world,
        a,
        Packet::GetUpRequest(GetUpRequest { option: 1 }),
    );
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
    assert_eq!(arrived[arrived.len() - 2..], risen);

    let states = |world: &mut World| {
        let frames = frames(world, a).into_iter();
        frames.filter(|f| f.0 == 0x30BF).collect::<Vec<_>>()
    };
    for _ in 0..185 {
        world.step();
    }
    assert!(states(&mut world).is_empty());
    world.step();
    assert_eq!(states(&mut world), [(0x30BF, of(uid, &[4, 0]))]);
}

/// The dead neither walk nor strike, and the risen do not strike while they are
/// untouchable. A walk goes unanswered; a strike is refused with 0xB074 `03`,
/// no action that runs or waits, and 0x4004.
#[test]
fn the_dead_do_not_act_and_the_untouchable_do_not_strike() {
    let (mut world, a, _, hero) = entered();
    let turn = || Packet::MovementRequest(MovementRequest::ToAngle { angle: 90 });
    let target = ActionTarget::Entity { unique_id: 1 };
    let strike = ObjectActionRequest::Execute(ActionCommand::Attack(target));
    let strike = || Packet::ObjectActionRequest(strike.clone());
    let refused = [(0xB074, vec![3, 0, 0x04, 0x40])];
    server::death::kill(&mut world, hero);
    frames(&mut world, a);
    send(&mut world, a, turn());
    assert!(frames(&mut world, a).is_empty());
    send(&mut world, a, strike());
    assert_eq!(frames(&mut world, a), refused);

    let window = GetUpRequest { option: 1 };
    send(&mut world, a, Packet::GetUpRequest(window));
    world.receive(a, 0x34B6, Bytes::new());
    world.receive(a, 0x3012, Bytes::new());
    frames(&mut world, a);
    send(&mut world, a, strike());
    assert_eq!(frames(&mut world, a), refused);
    send(&mut world, a, turn());
    let answers = frames(&mut world, a);
    assert_eq!(answers.iter().map(|f| f.0).collect::<Vec<_>>(), [0xB021]);
}

/// The death window is a dead character's, and only its option 1 is taken:
/// option 2, on the spot, the vSRO server left unanswered (5 of 5).
#[test]
fn the_death_window_acts_on_option_1_of_the_dead_only() {
    let (mut world, a, _, hero) = entered();
    let refused = || Event::Rejected {
        session: a,
        opcode: 0x3053,
        len: 1,
        reason: Reason::NotHandled,
    };
    send(
        &mut world,
        a,
        Packet::GetUpRequest(GetUpRequest { option: 1 }),
    );
    assert!(frames(&mut world, a).is_empty());
    assert_eq!(world.take_events(), [refused()]);

    server::death::kill(&mut world, hero);
    frames(&mut world, a);
    send(
        &mut world,
        a,
        Packet::GetUpRequest(GetUpRequest { option: 2 }),
    );
    assert!(frames(&mut world, a).is_empty());
    assert_eq!(world.take_events(), [refused()]);
    assert!(world.player(hero).is_some_and(|p| p.character.hp == 0));
}

/// A character that enters with HP 0 is alive, as in the original (atlas
/// 8.12b) [V original server]: it has no death window, and it can die.
#[test]
fn a_character_entering_with_no_hp_is_alive() {
    let (mut world, a, _, hero) = entered_with(0);
    send(
        &mut world,
        a,
        Packet::GetUpRequest(GetUpRequest { option: 1 }),
    );
    assert!(frames(&mut world, a).is_empty());
    assert!(server::death::kill(&mut world, hero));
}
