//! The trades of 2026-08-20 between two clients and the vSRO server, played
//! again byte for byte (packet_dump/admin6 is A, admin4 is B), and the rules
//! around them, which are the original's [F OpenVSRO, 3fd41c714].

use std::ops::Range;

use bytes::Bytes;

use super::state::Trades;
use crate::features::combat::api::kill;
use crate::features::testing::fight::{arena, armed, attack};
use crate::features::testing::{
    character, enter, frames, opcodes, row, send, shard, steps, teleport,
};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// A stack of one potion, a blade, a rarer blade and a stack of 19 bolts, as
/// the two traders held them, and a trade good, which cannot be traded: their
/// refs, type ids, CanTrade and durability in the user's itemdata.
pub(super) const POTION: u32 = 4;
pub(super) const BLADE: u32 = 0x6B;
const RARE_BLADE: u32 = 0xFD4;
pub(super) const BOLTS: u32 = 0x288F;
pub(super) const TRADE_GOOD: u32 = 2147;
const ITEMS: [(u32, [&str; 4], &str, &str); 5] = [
    (POTION, ["3", "3", "1", "1"], "1", "0"),
    (BLADE, ["3", "1", "6", "3"], "1", "65"),
    (RARE_BLADE, ["3", "1", "6", "3"], "1", "79"),
    (BOLTS, ["3", "3", "4", "2"], "1", "0"),
    (TRADE_GOOD, ["3", "3", "8", "1"], "0", "0"),
];

pub(super) fn itemdata() -> RefData {
    let rows = ITEMS.map(|(ref_id, [a, b, c, d], can_trade, durability)| {
        let id = ref_id.to_string();
        let type_ids = [(9, a), (10, b), (11, c), (12, d)];
        let rest = [
            (1, &*id),
            (16, can_trade),
            (63, durability),
            (64, durability),
        ];
        row(161, &[&type_ids[..], &rest[..]].concat())
    });
    let mut refdata = RefData::default();
    refdata.add_items(&rows.join("\n")).unwrap();
    refdata
}

pub(super) fn item(slot: u8, ref_id: u32, count: u16) -> Item {
    Item {
        slot,
        ref_id,
        count,
    }
}

fn with_bag(name: &str, gold: u64, filled: Range<u8>, held: &[Item]) -> Character {
    let own = |slot: &u8| held.iter().all(|item| item.slot != *slot);
    let filler = filled.filter(own).map(|slot| item(slot, POTION, 9));
    Character {
        gold,
        bag: filler.chain(held.iter().copied()).collect(),
        ..character(name, 969.0, 1419.0)
    }
}

/// Ada and Bela are the two of 2026-08-20: their gold, what they traded, and
/// the first free slots of their bags, 46 and 65. Cleo and Dora stand by.
fn cast() -> Vec<Character> {
    let ada = [item(0x29, BLADE, 1), item(0x2A, BOLTS, 19)];
    let bela = [item(0x18, POTION, 1), item(0x19, RARE_BLADE, 1)];
    vec![
        with_bag("Ada", 79_262, 13..46, &ada),
        with_bag("Bela", 16_002, 13..65, &bela),
        with_bag("Cleo", 500, 13..15, &[]),
        with_bag("Dora", 500, 13..15, &[]),
    ]
}

/// A world and the characters in it. A script names them A, B, C and D.
struct Scene {
    world: World,
    who: Vec<(SessionId, u32)>,
}

fn scene() -> Scene {
    let (world, who) = shard(itemdata(), |_| {}, cast());
    Scene { world, who }
}

const ASK: &str = "
    A> 7081 {B}
    B< 3080 01{A}
    B> 3080 0101
    A< B081 01{B}
    B< 3085 {A}
";

const A: usize = 0;
const B: usize = 1;
const C: usize = 2;
const D: usize = 3;

impl Scene {
    /// Plays `script`: `A> 7082` is a frame from the client of A, and the `<`
    /// lines behind it are all that it makes the server send, for each client
    /// in this order. `{B}` stands for the unique id of B.
    fn play(&mut self, script: &str) {
        let mut lines = script.lines().map(str::trim).filter(|l| !l.is_empty());
        let mut line = lines.next();
        while let Some(request) = line {
            let (name, frame) = request.split_once("> ").expect("a request");
            let frame = self.bytes(frame);
            let (opcode, body) = frame.split_at(2);
            let opcode = u16::from_be_bytes([opcode[0], opcode[1]]);
            let session = self.who["ABCD".find(name).expect("a name")].0;
            self.world
                .receive(session, opcode, Bytes::copy_from_slice(body));
            let mut told = Vec::new();
            line = lines.next();
            while let Some(answer) = line.filter(|line| line.contains("< ")) {
                told.push(answer);
                line = lines.next();
            }
            self.told(&told.join("\n"), request);
        }
    }

    /// Checks that `told`, the `<` lines of a script, is all that the clients
    /// were sent since the last check.
    fn told(&mut self, told: &str, after: &str) {
        for (name, (session, _)) in "ABCD".chars().zip(self.who.clone()) {
            let own = format!("{name}< ");
            let own = told
                .lines()
                .filter_map(|line| line.trim().strip_prefix(&own));
            let expected: Vec<Vec<u8>> = own.map(|frame| self.bytes(frame)).collect();
            let sent = frames(&mut self.world, session).into_iter();
            let sent: Vec<Vec<u8>> = sent
                .map(|(opcode, body)| [&opcode.to_be_bytes()[..], &body].concat())
                .collect();
            assert_eq!(hex(&sent), hex(&expected), "{name} after `{after}`");
        }
    }

    /// The opcode, high byte first, and the body of a frame in a script.
    fn bytes(&self, frame: &str) -> Vec<u8> {
        let mut frame = frame.to_owned();
        for (name, (_, uid)) in "ABCD".chars().zip(&self.who) {
            let uid = hex(&[uid.to_le_bytes().to_vec()]).remove(0);
            frame = frame.replace(&format!("{{{name}}}"), &uid);
        }
        frame.retain(|c| !c.is_whitespace());
        let digits = (0..frame.len()).step_by(2);
        digits
            .map(|at| u8::from_str_radix(&frame[at..at + 2], 16).expect("hex"))
            .collect()
    }

    fn character(&self, at: usize) -> &Character {
        &self.world.player(self.who[at].1).unwrap().character
    }

    fn character_mut(&mut self, at: usize) -> &mut Character {
        let uid = self.who[at].1;
        &mut self.world.player_mut(uid).unwrap().character
    }

    /// Bag, by slot, and gold of everybody.
    fn held(&self) -> Vec<(Vec<Item>, u64)> {
        let held = |at| {
            let mut bag = self.character(at).bag.clone();
            bag.sort_by_key(|item| item.slot);
            (bag, self.character(at).gold)
        };
        (0..self.who.len()).map(held).collect()
    }
}

fn hex(frames: &[Vec<u8>]) -> Vec<String> {
    let hex = |frame: &Vec<u8>| frame.iter().map(|b| format!("{b:02x}")).collect();
    frames.iter().map(hex).collect()
}

/// The whole trade, from the question to both 0x3087 and the requests A sent
/// behind it, in the captured bytes. The one difference: the captured blade of
/// B is +8, and the server keeps no plus yet. The items lie then where the
/// next character records (0x3013) of the two had them: A's in 46 and 47, B's
/// in 65, and the slots of what they gave are empty.
#[test]
fn a_trade_goes_byte_for_byte_as_at_the_vsro_server() {
    let mut scene = scene();
    scene.play(ASK);
    scene.play(
        "
        A> 7034 0d 6400000000000000
        A< B034 01 0d 6400000000000000
        A> 7034 04 29 00
        A< 308C {A} 01 29 00 00000000 6b000000 00 0000000000000000 41000000 00 0100 0200
        A< B034 01 04 29 00
        B> 7034 04 18 00
        B< 308C {B} 01 18 00 00000000 04000000 0100
        B< B034 01 04 18 00

        A> 7082
        A< 308C {A} 01 29 00 00000000 6b000000 00 0000000000000000 41000000 00 0100 0200
        A< B082 01
        B< 308C {A} 01 00 00000000 6b000000 00 0000000000000000 41000000 00 0100 0200
        B< 3089 02 6400000000000000
        B< 3086

        B> 7034 0d 8813000000000000
        B< B034 01 0d 8813000000000000
        B> 7034 04 19 01
        B< 308C {B} 02 18 00 00000000 04000000 0100 19 01 00000000 d40f0000 00 0000000000000000 4f000000 00 0100 0200
        B< B034 01 04 19 01
        B> 7082
        B< 308C {B} 02 18 00 00000000 04000000 0100 19 01 00000000 d40f0000 00 0000000000000000 4f000000 00 0100 0200
        B< B082 01
        A< 308C {B} 02 00 00000000 04000000 0100 01 00000000 d40f0000 00 0000000000000000 4f000000 00 0100 0200
        A< 3089 02 8813000000000000
        A< 3086

        A> 7083
        A< B083 01
        B> 7083
        B< 304E 01 5e2b000000000000 00
        B< B083 01
        B< 3087
        A< 304E 01 c248010000000000 00
        A< 3087

        A> 7082
        A< B082 02 1b18
        A> 7083
        A< B083 02 1b18
        A> 7084
        A< B084 02 1b18
        A> 7034 0d 6400000000000000
        A< B034 02 1b18
        A> 7034 04 2a 00
        A< B034 02 1b18
        ",
    );
    let lies = |at, slot: u8| {
        let mut bag = scene.character(at).bag.iter();
        bag.find(|held| held.slot == slot).copied()
    };
    assert_eq!(lies(A, 46), Some(item(46, POTION, 1)));
    assert_eq!(lies(A, 47), Some(item(47, RARE_BLADE, 1)));
    assert_eq!(lies(B, 65), Some(item(65, BLADE, 1)));
    for (at, slot) in [(A, 41), (A, 48), (B, 24), (B, 25), (B, 66)] {
        assert_eq!(lies(at, slot), None, "{at} {slot}");
    }
    assert_eq!(scene.character(A).gold, 79_262 - 100 + 5000);
    assert_eq!(scene.character(B).gold, 16_002 - 5000 + 100);
}

/// The questions of that day that came to nothing: asking oneself and nobody,
/// standing too far apart, asking the same one twice, a no, and no answer for
/// 30 s; and three requests from within an open trade, which got no answer.
#[test]
fn a_question_ends_as_at_the_vsro_server() {
    let mut scene = scene();
    scene.play(
        "
        A> 7081 {A}
        A< B081 02 0300
        A> 7081 ffffff00
        A< B081 02 0300
        A> 7081 {B}
        B< 3080 01 {A}
        A> 7081 {B}
        B> 3080 0100
        A< 3088 2818
        B< 3088 2818
        A> 7081 {B}
        B< 3080 01 {A}
        ",
    );
    steps(&mut scene.world, 900);
    scene.told("A< 3088 2618\nB< 3088 2618", "30 s");
    scene.play(ASK);
    scene.play(
        "
        A> 7081 {B}
        A> 7081 {A}
        A> 7081 ffffff00
        ",
    );
    scene.play(
        "
        B> 7084
        B< 3088 2c18
        B< B084 01
        A< 3088 2c18
        ",
    );
    scene.character_mut(B).position.x += 320.0;
    scene.play(
        "
        A> 7081 {B}
        A< B081 02 0400
        ",
    );
    scene.character_mut(B).position.x -= 1.0;
    scene.play("A> 7081 {B}\nB< 3080 01 {A}");
    scene.character_mut(B).position.y += 320.0;
    scene.play(
        "
        B> 3080 0101
        A< 3088 0400
        B< 3088 0400
        ",
    );
}

/// An item goes back into the bag, an empty offer locks, and a third lock, once
/// both are locked, ends the trade.
#[test]
fn an_offer_is_taken_back_and_locked_as_at_the_vsro_server() {
    let mut scene = scene();
    scene.play(ASK);
    scene.play(
        "
        A> 7034 04 2a 00
        A< 308C {A} 01 2a 00 00000000 8f280000 1300
        A< B034 01 04 2a 00
        A> 7034 05 00
        A< 308C {A} 00
        A< B034 01 05 00
        A> 7034 0d 0100000000000000
        A< B034 01 0d 0100000000000000
        A> 7082
        A< 308C {A} 00
        A< B082 01
        B< 308C {A} 00
        B< 3089 02 0100000000000000
        B< 3086
        B> 7082
        B< 308C {B} 00
        B< B082 01
        A< 308C {B} 00
        A< 3089 02 0000000000000000
        A< 3086
        A> 7082
        A< B082 02 1f18
        A< 3088 1f18
        B< 3088 1f18
        ",
    );
}

/// The client that asks to log out leaves the trade before it is answered, and
/// one that waits for a party's answer cannot ask to trade.
#[test]
fn a_logout_and_a_party_keep_from_trading_as_at_the_vsro_server() {
    let mut scene = scene();
    scene.play(ASK);
    scene.play(
        "
        B> 7005 01
        B< 3088 2b18
        B< B005 01 05 01
        A< 3088 2b18
        A> 7060 {C} 00
        C< 3080 02 {A} 00
        A> 7081 {D}
        A< B081 02 1d18
        ",
    );
}

/// Who trades, or is asked to, is asked into no party and applies for none.
#[test]
fn who_trades_is_busy_to_a_party() {
    for asked in ["A> 7081 {B}\nB< 3080 01 {A}", ASK] {
        let mut scene = scene();
        scene.play(asked);
        scene.play(
            "
            C> 7060 {A} 00
            C< B060 02 062c
            C> 7060 {B} 00
            C< B060 02 062c
            B> 706D 01000000
            B< B06D 02 062c
            ",
        );
    }
}

/// What cannot go into an offer, and what else the offers do not allow. None
/// of it ends the trade.
#[test]
fn an_offer_takes_only_what_the_original_takes() {
    let mut scene = scene();
    scene.character_mut(A).bag[3] = item(16, TRADE_GOOD, 1);
    scene.character_mut(B).inventory_size = 67;
    scene.play(ASK);
    scene.play(
        "
        A> 7034 04 06
        A< B034 02 0618
        A> 7034 04 2e
        A< B034 02 0918
        A> 7034 04 10
        A< B034 02 3a18
        A> 7034 05 00
        A< B034 02 2418
        A> 7034 04 29
        A< 308C {A} 01 29 00 00000000 6b000000 00 0000000000000000 41000000 00 0100 0200
        A< B034 01 04 29 00
        A> 7034 04 29
        A< B034 02 2d18
        A> 7034 05 01
        A< B034 02 0618
        A> 7034 04 2a
        A< 308C {A} 02 29 00 00000000 6b000000 00 0000000000000000 41000000 00 0100 0200 2a 01 00000000 8f280000 1300
        A< B034 01 04 2a 01
        A> 7034 04 0d
        A< B034 02 3618
        A> 7034 0d 0000000000000000
        A< B034 02 2918
        A> 7034 0d ffffffffffffffff
        A< B034 02 2918
        A> 7034 0d 9f35010000000000
        A< B034 02 0f18
        A> 7034 0d 9e35010000000000
        A< B034 01 0d 9e35010000000000
        ",
    );
}

/// Twelve items are the most, and a billion gold.
#[test]
fn an_offer_has_a_limit() {
    let mut scene = scene();
    scene.character_mut(A).gold = 5_000_000_000;
    scene.play(ASK);
    let a = scene.who[A].0;
    for slot in 13..25 {
        let put = Bytes::copy_from_slice(&[4, slot]);
        scene.world.receive(a, 0x7034, put);
        let sent = frames(&mut scene.world, a);
        assert_eq!(sent[1], (0xB034, vec![1, 4, slot, slot - 13]));
    }
    scene.play(
        "
        A> 7034 04 19
        A< B034 02 2118
        A> 7034 0d 00f2052a01000000
        A< B034 01 0d 00ca9a3b00000000
        ",
    );
}

/// A locked offer stays as it is until the trade ends. Changing it ends the
/// trade, and so does agreeing before both have locked and staging while the
/// other has not said yes.
#[test]
fn a_request_at_the_wrong_step_ends_the_trade() {
    let gold = "7034 0d 0100000000000000";
    let locked = "
        A> 7082
        A< 308C {A} 00
        A< B082 01
        B< 308C {A} 00
        B< 3089 02 0000000000000000
        B< 3086
    ";
    let staging = "A< 3088 1f18\nA< B034 02 1f18";
    let agreeing = "A< B083 02 1f18\nA< 3088 1f18";
    for (before, request, told) in [
        (locked, "7034 04 29", staging),
        (locked, "7034 05 00", staging),
        (locked, gold, staging),
        (locked, "7083", agreeing),
        ("", "7083", agreeing),
    ] {
        let mut scene = scene();
        scene.play(ASK);
        scene.play(before);
        scene.play(&format!("A> {request}\n{told}\nB< 3088 1f18"));
        scene.play("A> 7084\nA< B084 02 1b18");
    }
    let mut scene = scene();
    scene.play("A> 7081 {B}\nB< 3080 01 {A}");
    scene.play(&format!("A> {gold}\n{staging}\nB< 3088 1f18"));
}

/// While a trade is open its traders move nothing in their bags, and each may
/// lock twice as long as the other has not locked; what the partner sees then is
/// sent again.
#[test]
fn a_trade_holds_the_bag_and_not_the_lock() {
    let mut scene = scene();
    let moves = "A> 7034 00 29 2e 0100";
    let locked = "
        A> 7082
        A< 308C {A} 00
        A< B082 01
        B< 308C {A} 00
        B< 3089 02 0000000000000000
        B< 3086
    ";
    scene.play(ASK);
    scene.play(&format!("{moves}\nA< B034 02 3418"));
    scene.play(locked);
    scene.play(locked);
    scene.play("A> 7084\nA< 3088 2c18\nA< B084 01\nB< 3088 2c18");
    scene.play(&format!("{moves}\nA< B034 01 00 29 2e 0100 00"));
}

/// Locks the empty or filled offers of A and B, and A agrees.
fn lock_both(scene: &mut Scene) {
    for (at, opcode) in [(A, 0x7082), (B, 0x7082), (A, 0x7083)] {
        let session = scene.who[at].0;
        scene.world.receive(session, opcode, Bytes::new());
    }
    for (session, _) in &scene.who {
        frames(&mut scene.world, *session);
    }
}

/// The last yes completes nothing when nothing is offered, or when an offer is
/// not there any more: the trade ends, and both hold what they held.
#[test]
fn a_trade_that_cannot_be_completed_changes_nothing() {
    let nothing: fn(&mut Scene) = |_| {};
    let taken: fn(&mut Scene) = |scene| scene.character_mut(A).bag.retain(|i| i.slot != 0x29);
    let changed: fn(&mut Scene) = |scene| scene.character_mut(A).bag[0].count -= 1;
    let spent: fn(&mut Scene) = |scene| scene.character_mut(A).gold = 99;
    let crowded: fn(&mut Scene) = |scene| scene.character_mut(B).inventory_size = 65;
    for (offers, meanwhile, code) in [
        (&[][..], nothing, "2318"),
        (&["04 29"], taken, "4118"),
        (&["04 0d"], changed, "4118"),
        (&["0d 6400000000000000"], spent, "4118"),
        (&["04 29"], crowded, "4118"),
    ] {
        let mut scene = scene();
        scene.play(ASK);
        for offer in offers {
            let (a, frame) = (scene.who[A].0, scene.bytes(&format!("7034 {offer}")));
            scene
                .world
                .receive(a, 0x7034, Bytes::copy_from_slice(&frame[2..]));
        }
        lock_both(&mut scene);
        meanwhile(&mut scene);
        let before = scene.held();
        scene.play(&format!(
            "
            B> 7083
            B< B083 02 {code}
            B< 3088 {code}
            A< 3088 {code}
            "
        ));
        assert_eq!(scene.held(), before, "{code}");
        scene.play(ASK);
    }
}

/// How far a trade is when somebody leaves it: asked for, open, with one offer
/// locked, and with both locked and one yes.
fn at_stage(stage: usize) -> Scene {
    let mut scene = scene();
    scene.play("A> 7081 {B}\nB< 3080 01 {A}");
    let requests = [
        (B, 0x3080, &[1, 1][..]),
        (A, 0x7034, &[4, 0x29]),
        (B, 0x7034, &[13, 100, 0, 0, 0, 0, 0, 0, 0]),
        (A, 0x7082, &[]),
        (B, 0x7082, &[]),
        (A, 0x7083, &[]),
    ];
    for (at, opcode, body) in &requests[..[0, 3, 4, 6][stage]] {
        let session = scene.who[*at].0;
        scene
            .world
            .receive(session, *opcode, Bytes::from_static(body));
    }
    for (session, _) in scene.who.clone() {
        frames(&mut scene.world, session);
    }
    scene
}

/// Whoever goes, however far the trade is: the other is told, nobody lost or
/// gained anything, and the other can trade with somebody else at once.
#[test]
fn a_trade_ends_with_nothing_changed_when_a_trader_goes() {
    let teleports: fn(&mut Scene, usize) = |scene, at| {
        scene.who[at].1 = teleport(&mut scene.world, scene.who[at].0, 100.0, 100.0);
    };
    let dies: fn(&mut Scene, usize) = |scene, at| {
        assert!(kill(&mut scene.world, scene.who[at].1));
    };
    let disconnects: fn(&mut Scene, usize) = |scene, at| {
        let name = scene.character(at).name.clone();
        scene.world.disconnect(scene.who[at].0);
        scene.who[at] = enter(&mut scene.world, &name);
    };
    let calls_off: fn(&mut Scene, usize) = |scene, at| {
        let session = scene.who[at].0;
        scene.world.receive(session, 0x7084, Bytes::new());
    };
    for stage in 0..4 {
        for (goes, stays) in [(A, B), (B, A)] {
            for (go, code) in [
                (teleports, [0x2B, 0x18]),
                (dies, [0x2B, 0x18]),
                (disconnects, [0x2B, 0x18]),
                (calls_off, [0x2C, 0x18]),
            ] {
                let mut scene = at_stage(stage);
                let before = scene.held();
                go(&mut scene, goes);
                assert_eq!(scene.held(), before, "stage {stage}");
                let told = frames(&mut scene.world, scene.who[stays].0);
                let ended = |f: &&(u16, Vec<u8>)| f.0 == 0x3088;
                let ended: Vec<_> = told.iter().filter(ended).collect();
                assert_eq!(ended, [&(0x3088, code.to_vec())], "stage {stage}");
                assert!(scene
                    .world
                    .state::<Trades>()
                    .of(scene.who[stays].1)
                    .is_none());
                for (session, _) in scene.who.clone() {
                    frames(&mut scene.world, session);
                }
                let (stays, asked) = (scene.who[stays], scene.who[C]);
                let ask = Bytes::copy_from_slice(&asked.1.to_le_bytes());
                scene.world.receive(stays.0, 0x7081, ask);
                let popup = [&[1][..], &stays.1.to_le_bytes()].concat();
                assert_eq!(frames(&mut scene.world, asked.0), [(0x3080, popup)]);
            }
        }
    }
}

/// The asker breaks off its attack when it asks, the other when the trade
/// opens. Each is told as if it had cancelled, twice since its sword swings,
/// and swings no more.
#[test]
fn a_fight_stops_for_a_trade() {
    let tiger = "1954\t25000\t979.0\t0.0\t1419.0\r\n";
    let cast = ["Ada", "Bela"].map(|name| armed(character(name, 969.0, 1419.0)));
    let (mut world, who) = shard(arena(tiger), |_| {}, cast.to_vec());
    let tiger = world.monsters().next().expect("it is placed").0;
    for (session, _) in &who {
        send(&mut world, *session, attack(tiger));
    }
    steps(&mut world, 30);
    for (session, _) in &who {
        frames(&mut world, *session);
    }
    let mut scene = Scene { world, who };
    scene.play(
        "
        A> 7081 {B}
        A< B074 0200
        A< B074 0200
        B< 3080 01{A}
        B> 3080 0101
        A< B081 01{B}
        B< B074 0200
        B< B074 0200
        B< 3085 {A}
        ",
    );
    steps(&mut scene.world, 90);
    for (session, _) in scene.who {
        let sent = opcodes(&frames(&mut scene.world, session));
        assert!(!sent.contains(&0xB070), "{sent:x?}");
    }
}

/// Who is dead, trades, or is asked something cannot be asked to trade.
#[test]
fn a_busy_character_is_not_asked() {
    let mut scene = scene();
    scene.play(ASK);
    scene.play(
        "
        C> 7081 {B}
        C< B081 02 1e18
        A> 7084
        A< 3088 2c18
        A< B084 01
        B< 3088 2c18
        A> 7081 {B}
        B< 3080 01 {A}
        C> 7081 {A}
        C< B081 02 1e18
        C> 7081 {B}
        C< B081 02 1e18
        B> 3080 0100
        A< 3088 2818
        B< 3088 2818
        A> 7060 {B} 00
        B< 3080 02 {A} 00
        C> 7081 {B}
        C< B081 02 1e18
        ",
    );
    let dora = scene.who[D].1;
    assert!(kill(&mut scene.world, dora));
    for (session, _) in scene.who.clone() {
        frames(&mut scene.world, session);
    }
    scene.play("C> 7081 {D}\nC< B081 02 1e18");
}

/// Who asks somebody else calls the first question off, and hears so as if it
/// had left that trade.
#[test]
fn asking_another_calls_the_first_question_off() {
    let mut scene = scene();
    scene.play(
        "
        A> 7081 {B}
        B< 3080 01 {A}
        A> 7081 {C}
        A< 3088 2c18
        A< B084 01
        B< 3088 2c18
        C< 3080 01 {A}
        B> 3080 0101
        C> 3080 0101
        A< B081 01 {C}
        C< 3085 {A}
        ",
    );
}

/// Two trades at the same time: neither sees the other's offers, and each
/// completes for itself.
#[test]
fn two_trades_do_not_mix() {
    let mut scene = scene();
    scene.play(ASK);
    scene.play(
        "
        C> 7081 {D}
        D< 3080 01 {C}
        D> 3080 0101
        C< B081 01 {D}
        D< 3085 {C}
        A> 7034 0d 6400000000000000
        A< B034 01 0d 6400000000000000
        C> 7034 0d 0100000000000000
        C< B034 01 0d 0100000000000000
        C> 7082
        C< 308C {C} 00
        C< B082 01
        D< 308C {C} 00
        D< 3089 02 0100000000000000
        D< 3086
        D> 7082
        D< 308C {D} 00
        D< B082 01
        C< 308C {D} 00
        C< 3089 02 0000000000000000
        C< 3086
        D> 7083
        D< B083 01
        C> 7083
        C< 304E 01 f301000000000000 00
        C< B083 01
        C< 3087
        D< 304E 01 f501000000000000 00
        D< 3087
        A> 7082
        A< 308C {A} 00
        A< B082 01
        B< 308C {A} 00
        B< 3089 02 6400000000000000
        B< 3086
        ",
    );
}
