//! A stall from its opening to its end, played byte for byte between four
//! clients, and the rules around it. No capture has a stall: what is expected
//! here is the original's [F OpenVSRO, 3fd41c714].

mod decoration;
mod network;

use bytes::Bytes;
use packets::agent::entity_spawn::{parse_single_spawn, SpawnKind};
use packets::agent::ingame::CharacterActionRequest;
use packets::agent::stall::{StallCreateRequest, StallTalkRequest};

use super::state::Stalls;
use crate::clock::unix_now;
use crate::features::combat::api::kill;
use crate::features::jobs::goes_by;
use crate::features::murder::testing::guilty;
use crate::features::testing::scene::{item, itemdata, with_bag, Scene, BLADE, POTION, TRADE_GOOD};
use crate::features::testing::transport::{add_suits, SUITS};
use crate::features::testing::{
    character, enter, frames, item_log, pet_is_out, pet_rows, send, shard, steps, teleport,
    unnumbered,
};
use crate::outfit::SUIT_SLOT;
use crate::persist::rows::Value;
use crate::store::{Character, Item};
use crate::world::{Event, Reason, SessionId, World};

const A: usize = 0;
const B: usize = 1;
const C: usize = 2;

/// Ada sells, the others stand by. Bela's first free slot is 14, Cleo is poor,
/// and Dora's bag is full.
fn cast() -> Vec<Character> {
    let wares = [
        item(13, BLADE, 1),
        item(14, POTION, 5),
        item(15, TRADE_GOOD, 1),
        item(16, POTION, 7),
    ];
    vec![
        with_bag("Ada", 1000, 0..0, &wares),
        with_bag("Bela", 500, 13..14, &[]),
        with_bag("Cleo", 100, 13..14, &[]),
        with_bag("Dora", 500, 13..109, &[]),
    ]
}

fn scene() -> Scene {
    let mut refdata = itemdata();
    refdata.add_characters(&pet_rows()).unwrap();
    let (world, who) = shard(refdata, |_| {}, cast());
    Scene { world, who }
}

/// Ada opens a stall called "Shop"; everybody sees it.
const OPEN: &str = "
    A> 70B1 0400 53686F70
    A< 30B8 {A} 0400 53686F70 00000000
    A< B0B1 01
    B< 30B8 {A} 0400 53686F70 00000000
    C< 30B8 {A} 0400 53686F70 00000000
    D< 30B8 {A} 0400 53686F70 00000000
";

/// She puts five potions into slot 0 for 120 gold, and goes on sale.
const STOCK: &str = "
    A> 70BA 02 00 0E 0500 7800000000000000 01000000 0000
    A< B0BA 01 02 0000 00 00000000 04000000 0500 0E 0500 7800000000000000 FF
    A> 70BA 05 01 0000
    A< B0BA 01 05 01 0000
";

/// Bela comes in.
const ENTER: &str = "
    B> 70B3 {A}
    A< 30B7 02 {B}
    B< B0B3 01 {A} 0000 01 00
       00 00000000 04000000 0500 0E 0500 7800000000000000 FF 00
";

/// The whole life of a stall: its owner opens it, stocks it, leaves a note and
/// goes on sale; two visitors come, one buys, and both leave the same way they
/// would have to; and it closes.
#[test]
fn a_stall_from_its_opening_to_its_end() {
    let mut scene = scene();
    scene.play(OPEN);
    scene.play(STOCK);
    scene.play(ENTER);
    scene.play(
        "
        A> 70BA 06 0500 48656C6C6F
        A< B0BA 01 06 0500 48656C6C6F
        B< B0BA 01 06 0500 48656C6C6F
        C> 70B3 {A}
        A< 30B7 02 {C}
        B< 30B7 02 {C}
        C< B0B3 01 {A} 0500 48656C6C6F 01 00
           00 00000000 04000000 0500 0E 0500 7800000000000000 FF 01 {B}
        B> 70B4 00
        A< 304E 01 6004000000000000 00
        A< 30B7 03 00 0400 42656C61 FF
        B< 304E 01 7C01000000000000 00
        B< B0B4 01 00
        B< 30B7 03 00 0400 42656C61 FF
        C< 30B7 03 00 0400 42656C61 FF
        C> 70B5
        A< 30B7 01 {C}
        B< 30B7 01 {C}
        C< B0B5 01
        A> 70B2
        A< 30B9 {A} 173C
        A< B0B2 01
        B< 30B9 {A} 173C
        C< 30B9 {A} 173C
        D< 30B9 {A} 173C
        ",
    );
    let bela = scene.character(B);
    assert_eq!(bela.gold, 380);
    let bag = unnumbered(&bela.bag);
    assert!(bag.contains(&item(14, POTION, 5)), "{bag:?}");
    let ada = scene.character(A);
    assert_eq!(ada.gold, 1120);
    let left: Vec<u8> = ada.bag.iter().map(|item: &Item| item.slot).collect();
    assert_eq!(left, [13, 15, 16]);
    // The potions are Ada's second item, and she is the first character.
    let lines = [
        [0x50, 2, 1, 0, 0, 120],
        [0x50, 1, 2, 0, 0, 120],
        [0x4B, 1, 2, 2, POTION, 5],
        [0x4D, 2, 1, 2, POTION, 5],
    ];
    let lines = lines.map(|line| line.map(Value::from).to_vec());
    assert_eq!(item_log(scene.world), lines);
}

#[test]
fn who_sits_gets_up_to_open_a_stall() {
    let mut scene = scene();
    let ada = scene.who[A].0;
    send(&mut scene.world, ada, CharacterActionRequest::sit_stand());
    steps(&mut scene.world, 45);
    for (session, _) in scene.who.clone() {
        frames(&mut scene.world, session);
    }
    scene.play(
        "
        A> 70B1 0400 53686F70
        A< 30BF {A} 01 00
        A< 30B8 {A} 0400 53686F70 00000000
        A< B0B1 01
        B< 30BF {A} 01 00
        B< 30B8 {A} 0400 53686F70 00000000
        C< 30BF {A} 01 00
        C< 30B8 {A} 0400 53686F70 00000000
        D< 30BF {A} 01 00
        D< 30B8 {A} 0400 53686F70 00000000
        ",
    );
}

/// What an owner may not do, and the codes for it.
#[test]
fn a_refused_change_is_told_to_the_owner_alone() {
    let mut scene = scene();
    scene.play(OPEN);
    scene.play(ENTER_EMPTY);
    pet_is_out(&mut scene.world, scene.who[A].1, 13);
    scene.character_mut(A).bag[3].awake_until = unix_now() + 3600;
    for (request, code) in [
        // No such slot; a worn item; nothing there; what called a pet that is out; what is
        // awake, as a devil's spirit is; a trade good.
        ("02 0A 0E 0500 0000000000000000 01000000 0000", 0x3C10),
        ("02 00 06 0100 0000000000000000 01000000 0000", 0x3C06),
        ("02 00 20 0100 0000000000000000 01000000 0000", 0x3C06),
        ("02 00 0D 0100 0000000000000000 01000000 0000", 0x3C3A),
        ("02 00 10 0700 0000000000000000 01000000 0000", 0x3C55),
        ("02 00 0F 0100 0000000000000000 01000000 0000", 0x3C2D),
        // A part of the stack; a price too high; no group.
        ("02 00 0E 0400 0000000000000000 01000000 0000", 0x3C07),
        ("02 00 0E 0500 00E40B5402000000 01000000 0000", 0x3C08),
        ("02 00 0E 0500 0000000000000000 00000000 0000", 0x3C3C),
        // An empty slot has no price and nothing to take out.
        ("01 00 0500 0000000000000000 0000", 0x3C10),
        ("03 00 0000", 0x3C10),
        // No such mode, neither on nor off sale, no title.
        ("04 03", 0x3C2B),
        ("05 02 0000", 0x3C31),
        ("07 0000", 0x3C09),
    ] {
        scene.play(&format!("A> 70BA {request}\nA< B0BA 02 {}", code_hex(code)));
    }
    scene.play(
        "
        B> 70BA 05 01 0000
        B< B0BA 02 2A3C
        ",
    );
}

const ENTER_EMPTY: &str = "
    B> 70B3 {A}
    A< 30B7 02 {B}
    B< B0B3 01 {A} 0000 00 00 FF 00
";

fn code_hex(code: u16) -> String {
    let [low, high] = code.to_le_bytes();
    format!("{low:02X}{high:02X}")
}

/// An item for a slot that is taken goes into the first free one, each item
/// once, and all of it is told to who is there. On sale, nothing of this goes.
#[test]
fn everyone_at_the_stall_sees_what_its_owner_changes() {
    let mut scene = scene();
    scene.play(OPEN);
    scene.play(ENTER_EMPTY);
    scene.play(
        "
        A> 70BA 02 00 0E 0500 7800000000000000 01000000 0000
        A< B0BA 01 02 0000 00 00000000 04000000 0500 0E 0500 7800000000000000 FF
        B< B0BA 01 02 0000 00 00000000 04000000 0500 0E 0500 7800000000000000 FF
        A> 70BA 02 00 0E 0500 7800000000000000 01000000 0000
        A< B0BA 02 133C
        A> 70BA 02 00 10 0700 0000000000000000 01000000 0000
        A< B0BA 01 02 0000 00 00000000 04000000 0500 0E 0500 7800000000000000
           01 00000000 04000000 0700 10 0700 0000000000000000 FF
        B< B0BA 01 02 0000 00 00000000 04000000 0500 0E 0500 7800000000000000
           01 00000000 04000000 0700 10 0700 0000000000000000 FF
        A> 70BA 01 00 0500 FFE30B5402000000 0000
        A< B0BA 01 01 00 0500 FFE30B5402000000 0000
        B< B0BA 01 01 00 0500 FFE30B5402000000 0000
        A> 70BA 03 00 0000
        A< B0BA 01 03 0000 01 00000000 04000000 0700 10 0700 0000000000000000 FF
        B< B0BA 01 03 0000 01 00000000 04000000 0700 10 0700 0000000000000000 FF
        A> 70BA 07 0500 4368656170
        A< 30BB {A} 0500 4368656170
        A< B0BA 01 07
        B< 30BB {A} 0500 4368656170
        B< B0BA 01 07
        C< 30BB {A} 0500 4368656170
        D< 30BB {A} 0500 4368656170
        A> 70BA 04 02
        A< B0BA 01 04 02
        B< B0BA 01 04 02
        A> 70BA 05 01 0000
        A< B0BA 01 05 01 0000
        B< B0BA 01 05 01 0000
        A> 70BA 01 01 0700 0100000000000000 0000
        A< B0BA 02 2B3C
        A> 70BA 03 01 0000
        A< B0BA 02 2B3C
        A> 70BA 07 0100 58
        A< B0BA 02 2B3C
        A> 70BA 06 0000
        A< B0BA 01 06 0000
        B< B0BA 01 06 0000
        ",
    );
}

/// A title is 1 to 64 bytes. Who asks or is asked for a trade, or is asked into
/// a party, neither opens nor enters a stall. A murderer opens none.
#[test]
fn a_refused_opening() {
    let mut scene = scene();
    scene.play("A> 70B1 0000\nA< B0B1 02 093C");
    let too_long = "58".repeat(65);
    scene.play(&format!("A> 70B1 4100 {too_long}\nA< B0B1 02 093C"));
    scene.play(OPEN);
    scene.play(
        "
        B> 7081 {C}
        C< 3080 01 {B}
        B> 70B1 0100 58
        B< B0B1 02 163C
        C> 70B3 {A}
        C< B0B3 02 163C
        ",
    );
    let mut scene = self::scene();
    let uid = scene.who[A].1;
    guilty(&mut scene.world, uid, 1);
    for (session, _) in scene.who.clone() {
        frames(&mut scene.world, session);
    }
    scene.play("A> 70B1 0100 58\nA< B0B1 02 393C");
}

/// Who wears the suit of a job opens no stall until it has taken the suit off.
#[test]
fn who_wears_a_job_suit_opens_no_stall() {
    let mut scene = scene();
    let ada = scene.who[A].1;
    let worn = &mut scene.world.player_mut(ada).unwrap().character.equipment;
    worn.push(Item::one(SUIT_SLOT, 1));
    scene.play("A> 70B1 0400 53686F70\nA< B0B1 02 3B3C");
    let worn = &mut scene.world.player_mut(ada).unwrap().character.equipment;
    worn.retain(|item| item.slot != SUIT_SLOT);
    scene.play(OPEN);
}

/// Whom a visitor asks for: somebody it was not shown, somebody without a stall,
/// and somebody too far away. Who is at no stall cannot leave one.
#[test]
fn a_refused_visit() {
    let mut scene = scene();
    scene.play(OPEN);
    scene.play(
        "
        B> 70B3 FFFFFFFF
        B< B0B3 02 0000
        B> 70B3 {C}
        B< B0B3 02 2A3C
        B> 70B5
        B< B0B5 02 0F3C
        ",
    );
    move_to(&mut scene, B, 969.0, 1519.5);
    scene.play("B> 70B3 {A}\nB< B0B3 02 0400");
    move_to(&mut scene, B, 969.0, 1518.5);
    scene.play(ENTER_EMPTY);
}

/// The character teleports to (`x`, `z`). What the clients are sent on the way
/// is dropped.
fn move_to(scene: &mut Scene, who: usize, x: f32, z: f32) {
    let session = scene.who[who].0;
    scene.who[who].1 = teleport(&mut scene.world, session, x, z);
    for (session, _) in &scene.who {
        scene.world.take_frames(*session);
    }
}

/// Seven visitors fit in; the eighth is told what one is told where no stall is.
#[test]
fn a_full_stall_takes_nobody() {
    let names = [
        "Ada", "Bela", "Cleo", "Dora", "Eva", "Finn", "Gero", "Hans", "Ida",
    ];
    let cast = names.map(|name| character(name, 969.0, 1419.0)).to_vec();
    let (mut world, who) = shard(itemdata(), |_| {}, cast);
    let owner = who[0].1;
    let open = StallCreateRequest {
        title: "Shop".into(),
    };
    send(&mut world, who[0].0, open);
    let mut entered = Vec::new();
    for (session, _) in &who[1..] {
        frames(&mut world, *session);
        send(&mut world, *session, StallTalkRequest { unique_id: owner });
        entered.push(frames(&mut world, *session)[0].1[..].starts_with(&[1]));
    }
    assert_eq!(entered, [true, true, true, true, true, true, true, false]);
}

/// Why a buy comes to nothing. Nobody loses or gains anything by it.
#[test]
fn a_refused_buy() {
    let mut scene = scene();
    scene.play(OPEN);
    scene.play(ENTER_EMPTY);
    scene.play(
        "
        B> 70B4 00
        B< B0B4 02 2E3C
        A> 70B4 00
        A< B0B4 02 0F3C
        C> 70B4 00
        C< B0B4 02 0F3C
        B> 70B5
        A< 30B7 01 {B}
        B< B0B5 01
        ",
    );
    scene.play(STOCK);
    let before = scene.held();
    for (visitor, slot, code) in [
        ("B", "01", 0x3C10),
        ("B", "0A", 0x3C10),
        ("C", "00", 0x3C11),
        ("D", "00", 0x3C12),
    ] {
        scene.play(&format!(
            "
            {visitor}> 70B3 {{A}}
            A< 30B7 02 {{{visitor}}}
            {visitor}< B0B3 01 {{A}} 0000 01 00
               00 00000000 04000000 0500 0E 0500 7800000000000000 FF 00
            {visitor}> 70B4 {slot}
            {visitor}< B0B4 02 {}
            {visitor}> 70B5
            A< 30B7 01 {{{visitor}}}
            {visitor}< B0B5 01
            ",
            code_hex(code)
        ));
    }
    assert_eq!(scene.held(), before);
}

/// A stall ends with its owner's life, its log-out, its teleport and its
/// session, and 0x30B9 says which it was. A visitor that goes so leaves it.
#[test]
fn a_stall_ends_with_its_owner() {
    let ends: [(fn(&mut World, SessionId, u32), u16); 4] = [
        (|world, _, uid| assert!(kill(world, uid)), 0x3C0E),
        (|world, session, _| log_out(world, session), 0x3C15),
        (|world, session, _| go_away(world, session), 0x3C15),
        (|world, session, _| world.disconnect(session), 0x3C15),
    ];
    for (end, why) in ends {
        let mut scene = scene();
        scene.play(OPEN);
        scene.play(ENTER_EMPTY);
        let [(a, ada), (b, bela), (c, _), _] = scene.who[..] else {
            panic!("four are in the game");
        };
        let world = &mut scene.world;
        end(world, b, bela);
        let left = [&[1][..], &bela.to_le_bytes()].concat();
        assert!(frames(world, a).contains(&(0x30B7, left)), "{why:#06X}");
        end(world, a, ada);
        let closed = [&ada.to_le_bytes()[..], &why.to_le_bytes()].concat();
        assert!(frames(world, c).contains(&(0x30B9, closed)), "{why:#06X}");
        assert!(world.state::<Stalls>().of(ada).is_none());
    }
}

fn log_out(world: &mut World, session: SessionId) {
    world.receive(session, 0x7005, Bytes::from_static(&[1]));
}

fn go_away(world: &mut World, session: SessionId) {
    teleport(world, session, 1000.0, 1419.0);
}

/// Who comes near an open stall sees it in the record of its owner, who stands
/// there with the original's mode 4; a visitor has mode 2.
#[test]
fn a_stall_is_in_the_record_of_its_owner() {
    let mut scene = scene();
    scene.play(OPEN);
    scene.play(ENTER_EMPTY);
    scene.world.disconnect(scene.who[C].0);
    let (cleo, _) = enter(&mut scene.world, "Cleo");
    let seen = frames(&mut scene.world, cleo).into_iter();
    let tables = scene.world.refdata().spawn_tables();
    let mut modes = Vec::new();
    for (_, record) in seen.filter(|(opcode, _)| *opcode == 0x3015) {
        let (shown, _) = parse_single_spawn(&record, &tables).unwrap();
        if let SpawnKind::Player {
            interact_mode,
            stall,
            ..
        } = shown.kind
        {
            modes.push((shown.unique_id, interact_mode, stall));
        }
    }
    modes.sort();
    let [ada, bela, dora] = [A, B, 3].map(|at| scene.who[at].1);
    let shop = Some(("Shop".to_owned(), 0));
    assert_eq!(modes, [(ada, 4, shop), (bela, 2, None), (dora, 0, None)]);
}

/// What is said at a stall is heard by everyone at it and nobody else.
#[test]
fn the_chat_of_a_stall() {
    let mut scene = scene();
    scene.play(OPEN);
    scene.play(ENTER_EMPTY);
    scene.play(
        "
        B> 7025 09 01 0200 4869
        A< 3026 09 0400 42656C61 0200 4869
        B< B025 01 09 01
        B< 3026 09 0400 42656C61 0200 4869
        C> 7025 09 02 0200 4869
        C< B025 02 0500 09 02
        ",
    );
}

/// In the suit of its job a character goes by its alias at a stall too
/// [F OpenVSRO, e404152d5].
#[test]
fn who_wears_a_suit_goes_by_its_alias_at_a_stall() {
    let mut refdata = itemdata();
    add_suits(&mut refdata);
    let (world, who) = shard(refdata, |_| {}, cast());
    let mut scene = Scene { world, who };
    let bela = scene.who[B].1;
    goes_by(&mut scene.world, bela, "Fox");
    let worn = &mut scene.world.player_mut(bela).unwrap().character.equipment;
    worn.push(Item::one(SUIT_SLOT, SUITS[0]));
    scene.play(OPEN);
    scene.play(STOCK);
    scene.play(ENTER);
    scene.play(
        "
        B> 7025 09 01 0200 4869
        A< 3026 09 0300 466F78 0200 4869
        B< B025 01 09 01
        B< 3026 09 0300 466F78 0200 4869
        B> 70B4 00
        A< 304E 01 6004000000000000 00
        A< 30B7 03 00 0300 466F78 FF
        B< 304E 01 7C01000000000000 00
        B< B0B4 01 00
        B< 30B7 03 00 0300 466F78 FF
        ",
    );
}

/// Neither the owner nor a visitor walks away from a stall.
#[test]
fn nobody_walks_at_a_stall() {
    let mut scene = scene();
    scene.play(OPEN);
    scene.play(ENTER_EMPTY);
    scene.world.take_events();
    for who in [A, B] {
        let session = scene.who[who].0;
        let step = Bytes::from_static(&[1, 0xA8, 0x61, 0, 0, 0, 0, 0, 0]);
        scene.world.receive(session, 0x7021, step);
        let refused = Event::Rejected {
            session,
            opcode: 0x7021,
            len: 9,
            reason: Reason::Forbidden,
        };
        assert_eq!(scene.world.take_events(), [refused]);
    }
}
