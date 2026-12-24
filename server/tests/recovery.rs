//! Recovery in-process (studio slice 11): a character regenerates every 4 s,
//! a potion heals in five parts, and the next potion of a kind waits a second.

use std::sync::Arc;

use bytes::Bytes;
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest, ItemUseRequest};
use packets::Packet;
use server::refdata::RefData;
use server::store::{login, Character, Item, MemoryStore, Position, Store};
use server::world::{Phase, SessionId, World};

/// `ITEM_ETC_HP_POTION_01` and `ITEM_ETC_MP_POTION_01`
/// (`itemdata_5000.txt:4,10`), five of each in the bag, and the type words
/// their uses carry (`0xb04c.log:22`).
const HP_POTION: (u32, u8, u16) = (4, 13, 0x08EC);
const MP_POTION: (u32, u8, u16) = (11, 14, 0x10EC);

/// A potion's itemdata row as far as the server reads it: TypeID
/// 3/3/1/`kind` and 120 in `Param<param>`, as in the user's data.
fn potion_row(ref_id: u32, kind: &str, param: usize) -> String {
    let mut row = vec![String::from("0"); 161];
    (row[0], row[1], row[2]) = ("1".into(), ref_id.to_string(), "POTION".into());
    for (at, tid) in [(9, "3"), (10, "3"), (11, "1"), (12, kind)] {
        row[at] = tid.into();
    }
    row[118 + 2 * (param - 1)] = "120".into();
    row.join("\t")
}

/// Hero, level 10 with STR 100 and INT 50 (maxima 1195 and 597), in the
/// game at step 7 with `hp` and `mp`; what its client was sent is dropped.
fn entered(hp: u32, mp: u32) -> (World, SessionId, u32) {
    let mut refdata = RefData::default();
    let mut model = vec![String::from("0"); 105];
    (model[1], model[9], model[10], model[11]) =
        ("1907".into(), "1".into(), "1".into(), "0".into());
    (model[46], model[47]) = ("16".into(), "50".into());
    refdata.add_characters(&model.join("\t")).unwrap();
    refdata.add_items(&potion_row(HP_POTION.0, "1", 1)).unwrap();
    refdata.add_items(&potion_row(MP_POTION.0, "2", 3)).unwrap();
    let potions = [HP_POTION, MP_POTION].map(|(ref_id, slot, _)| Item {
        slot,
        ref_id,
        count: 5,
    });
    let hero = Character {
        id: 0,
        name: "Hero".to_owned(),
        ref_id: 1907,
        scale: 0x22,
        level: 10,
        max_level: 10,
        exp: 0,
        skill_exp: 0,
        gold: 0,
        skill_points: 0,
        strength: 100,
        intellect: 50,
        stat_points: 0,
        hp,
        mp,
        inventory_size: 109,
        masteries: Vec::new(),
        skills: Vec::new(),
        position: Position {
            region: 25000,
            x: 976.0,
            y: -6.0,
            z: 1834.0,
            heading: 0,
        },
        return_point: 2095,
        returned_from: None,
        died_at: None,
        equipment: Vec::new(),
        avatar: Vec::new(),
        bag: potions.to_vec(),
    };
    let mut store = MemoryStore::default();
    store.add_account("a", "a", vec![hero]);
    let store = Arc::new(store);
    let mut world = World::seeded(store.clone(), refdata, 19);
    // The world has run before Hero joins: its timer is its own.
    for _ in 0..7 {
        world.step();
    }
    let account = login(store.as_ref(), "a", "a").unwrap();
    let characters = store.characters(account);
    let token = world
        .admit(account, "a", characters, store.storage(account))
        .unwrap();
    let s = world.connect();
    let login = AgentLoginRequest {
        token,
        username: "a".to_owned(),
        password: String::new(),
        content_id: 22,
        mac_address: [0; 6],
    };
    send(&mut world, s, Packet::AgentLoginRequest(login));
    world.receive(s, 0x7007, Bytes::from_static(&[0x02]));
    let join = CharacterJoinRequest {
        character_name: "Hero".to_owned(),
    };
    send(&mut world, s, Packet::CharacterJoinRequest(join));
    world.receive(s, 0x3012, Bytes::new());
    world.take_frames(s);
    let Some(Phase::Game { uid, .. }) = world.phase(s) else {
        panic!("Hero is in the game");
    };
    (world, s, uid)
}

fn send(world: &mut World, session: SessionId, packet: Packet) {
    let (opcode, body) = packet.into_serialize();
    world.receive(session, opcode, body);
}

fn drink(world: &mut World, session: SessionId, (_, slot, type_id): (u32, u8, u16)) {
    let request = ItemUseRequest::Simple { slot, type_id };
    send(world, session, Packet::ItemUseRequest(request));
}

/// The bodies of the frames with `opcode` sent so far.
fn bodies(world: &mut World, session: SessionId, opcode: u16) -> Vec<Vec<u8>> {
    let frames = world.take_frames(session).into_iter();
    frames
        .filter(|f| f.opcode == opcode)
        .map(|f| f.body.to_vec())
        .collect()
}

/// A 0x3057 body: `uid`, its source, the flag and the values it carries.
fn bars(uid: u32, source: u16, hp: Option<u32>, mp: Option<u32>) -> Vec<u8> {
    let flag = u8::from(hp.is_some()) | u8::from(mp.is_some()) << 1;
    let values = hp.into_iter().chain(mp).flat_map(u32::to_le_bytes);
    let head = [
        &uid.to_le_bytes()[..],
        &source.to_le_bytes()[..],
        &[flag][..],
    ]
    .concat();
    head.into_iter().chain(values).collect()
}

/// Every 4 s Hero regains 8/1000 of its maximum HP, 9 of 1195, as at the
/// vSRO server; its full MP goes unmentioned.
#[test]
fn a_character_regains_eight_thousandths_of_its_maxima_every_four_seconds() {
    let (mut world, s, uid) = entered(100, 597);
    for _ in 0..119 {
        world.step();
    }
    assert_eq!(bodies(&mut world, s, 0x3057), Vec::<Vec<u8>>::new());
    world.step();
    assert_eq!(
        bodies(&mut world, s, 0x3057),
        [bars(uid, 0x10, Some(109), None)]
    );
}

/// The HP potion heals Hero 177 (120 grown by STR 100 and level 10) in five
/// parts of 35, one after the use's answer and effect and one on each of the
/// next four beats; the fourth beat also regenerates.
#[test]
fn a_potion_heals_a_fifth_with_its_use_and_a_fifth_each_second() {
    let (mut world, s, uid) = entered(100, 597);
    drink(&mut world, s, HP_POTION);
    let used: Vec<u16> = world.take_frames(s).iter().map(|f| f.opcode).collect();
    assert_eq!(used, [0xB04C, 0x305C, 0x3057]);
    let mut later = Vec::new();
    for step in 1..=120 {
        world.step();
        later.extend(bodies(&mut world, s, 0x3057).into_iter().map(|b| (step, b)));
    }
    let part = |step, hp| (step, bars(uid, 0x20, Some(hp), None));
    let healed = [part(30, 170), part(60, 205), part(90, 240), part(120, 275)];
    let regen = (120, bars(uid, 0x10, Some(284), None));
    assert_eq!(later, [&healed[..], &[regen]].concat());
}

/// A second HP potion within the second is refused with 0x185B, as at the
/// vSRO server (`0xb04c.log:24`), and stays in the bag; an MP potion is not
/// held up. A second on, the HP potion is taken.
#[test]
fn the_next_potion_of_a_kind_waits_a_second() {
    let (mut world, s, uid) = entered(100, 100);
    drink(&mut world, s, HP_POTION);
    drink(&mut world, s, HP_POTION);
    drink(&mut world, s, MP_POTION);
    let answers = [
        vec![1, 13, 4, 0, 0xEC, 0x08],
        vec![2, 0x5B, 0x18],
        vec![1, 14, 4, 0, 0xEC, 0x10],
    ];
    let frames = world.take_frames(s);
    let of = |opcode| frames.iter().filter(move |f| f.opcode == opcode);
    let answered: Vec<Vec<u8>> = of(0xB04C).map(|f| f.body.to_vec()).collect();
    assert_eq!(answered, answers);
    let healed: Vec<Vec<u8>> = of(0x3057).map(|f| f.body.to_vec()).collect();
    let first = [
        bars(uid, 0x20, Some(135), None),
        bars(uid, 0x20, None, Some(132)),
    ];
    assert_eq!(healed, first);
    for _ in 0..29 {
        world.step();
    }
    drink(&mut world, s, HP_POTION);
    assert_eq!(bodies(&mut world, s, 0xB04C), [vec![2, 0x5B, 0x18]]);
    world.step();
    drink(&mut world, s, HP_POTION);
    assert_eq!(
        bodies(&mut world, s, 0xB04C),
        [vec![1, 13, 3, 0, 0xEC, 0x08]]
    );
}
