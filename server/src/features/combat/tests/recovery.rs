//! Recovery in-process (studio slice 11): a character regenerates every 4 s, a
//! potion heals in five parts or at once, and the next of its kind waits. A zombie
//! does not regenerate, and a potion hurts it.

use packets::agent::ingame::CharacterActionRequest;
use packets::agent::prelude::{ItemUseRequest, MovementRequest};

use super::super::ailment::bring;
use crate::features::testing::fight::learn_one;
use crate::features::testing::{
    character, empty_shard, enter, frames, model_row, row, send, steps, MODEL, REGION,
};
use crate::refdata::RefData;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// `ITEM_ETC_HP_POTION_01`, `ITEM_ETC_MP_POTION_01`, `ITEM_ETC_ALL_POTION_01` and
/// `ITEM_ETC_HP_SPOTION_01`, which heals 25 percent, of the user's itemdata, five of
/// each in the bag, and the type words their uses carry (`0xb04c.log:22`).
const HP_POTION: (u32, u8, u16) = (4, 13, 0x08EC);
const MP_POTION: (u32, u8, u16) = (11, 14, 0x10EC);
const VIGOR_POTION: (u32, u8, u16) = (18, 15, 0x18EC);
const HP_GRAIN: (u32, u8, u16) = (9, 16, 0x08EC);

/// ITEM_ETC_CURE_ALL_03 with its 108 points, but against zombies only.
const PILL: (u32, u8, u16) = (57, 17, 0x316C);

/// MSKILL_CH_TIGERWOMAN_ATTACK03, by which Tiger Girl makes a zombie for 54 s.
const TIGER_GIRLS: &str = "198 0 26 2 3003 1997 5500 0 0 att 10 367 281 321 100 zb 72 100";

/// A model from Europe, of which the user's characterdata has none.
const EUROPEAN: u32 = 14717;

/// A potion's itemdata row as far as the server reads it: TypeID 3/3/1/`kind` and
/// its `params`, `Param1` to `Param4`.
fn potion_row(ref_id: u32, kind: &str, params: [&str; 4]) -> String {
    let id = ref_id.to_string();
    let named = [(0, "1"), (1, &id), (2, "POTION")];
    let kind = [(9, "3"), (10, "3"), (11, "1"), (12, kind)];
    let heal: Vec<_> = [118, 120, 122, 124].into_iter().zip(params).collect();
    row(161, &[&named[..], &kind[..], &heal].concat())
}

/// Hero, level 10 with STR 100 and INT 50 (maxima 1195 and 597), in the
/// game at step 7 with `hp` and `mp`; what its client was sent is dropped.
fn entered(hp: u32, mp: u32) -> (World, SessionId, u32) {
    entered_as(MODEL, hp, mp)
}

/// Hero of the model `ref_id`, as [`entered`] else.
fn entered_as(ref_id: u32, hp: u32, mp: u32) -> (World, SessionId, u32) {
    let mut refdata = RefData::default();
    let european = model_row(EUROPEAN, [1, 1, 0], [16, 50]);
    let mut european: Vec<&str> = european.split('\t').collect();
    european[14] = "1";
    refdata.add_characters(&european.join("\t")).unwrap();
    let potions = [
        (HP_POTION, "1", ["120", "0", "0", "0"]),
        (MP_POTION, "2", ["0", "0", "120", "0"]),
        (VIGOR_POTION, "3", ["120", "0", "120", "0"]),
        (HP_GRAIN, "1", ["0", "25", "0", "0"]),
    ];
    let mut bag = Vec::from(potions.map(|((ref_id, slot, _), kind, params)| {
        refdata
            .add_items(&potion_row(ref_id, kind, params))
            .unwrap();
        Item::new(slot, ref_id, 5)
    }));
    let (pill, slot, _) = PILL;
    let id = pill.to_string();
    let named = [(0, "1"), (1, &id), (2, "PILL"), (128, "108")];
    let kind = [(9, "3"), (10, "3"), (11, "2"), (12, "6")];
    let pill_row = row(161, &[&named[..], &kind].concat());
    refdata.add_items(&pill_row).unwrap();
    bag.push(Item::new(slot, pill, 1));
    learn_one(&mut refdata, TIGER_GIRLS, true);
    let hero = Character {
        ref_id,
        strength: 100,
        intellect: 50,
        hp,
        mp,
        bag,
        ..character("Hero", 969.0, 1419.0)
    };
    // The world has run before Hero joins: its timer is its own.
    let mut world = empty_shard(refdata, |_| {}, vec![hero]);
    steps(&mut world, 7);
    let (s, uid) = enter(&mut world, "Hero");
    frames(&mut world, s);
    (world, s, uid)
}

fn drink(world: &mut World, session: SessionId, (_, slot, type_id): (u32, u8, u16)) {
    let request = ItemUseRequest::Simple { slot, type_id };
    send(world, session, request);
}

/// The bodies of the frames with `opcode` sent so far.
fn bodies(world: &mut World, session: SessionId, opcode: u16) -> Vec<Vec<u8>> {
    let frames = frames(world, session).into_iter();
    frames.filter(|f| f.0 == opcode).map(|f| f.1).collect()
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
    steps(&mut world, 119);
    assert_eq!(bodies(&mut world, s, 0x3057), Vec::<Vec<u8>>::new());
    world.step();
    assert_eq!(
        bodies(&mut world, s, 0x3057),
        [bars(uid, 0x10, Some(109), None)]
    );
}

/// 80/1000 of 1195 are 95.
#[test]
fn who_sits_regains_ten_times_as_much() {
    let (mut world, s, uid) = entered(100, 597);
    send(&mut world, s, CharacterActionRequest::sit_stand());
    steps(&mut world, 120);
    let regained = [bars(uid, 0x10, Some(195), None)];
    assert_eq!(bodies(&mut world, s, 0x3057), regained);
}

/// The first beat finds Hero still sitting down, the second finds it sitting.
#[test]
fn who_sits_down_regains_nothing_yet() {
    let (mut world, s, uid) = entered(100, 597);
    steps(&mut world, 100);
    send(&mut world, s, CharacterActionRequest::sit_stand());
    steps(&mut world, 140);
    let regained = [bars(uid, 0x10, Some(195), None)];
    assert_eq!(bodies(&mut world, s, 0x3057), regained);
}

/// A run of 10 s takes the first two beats; the third finds Hero standing.
#[test]
fn who_goes_regains_nothing() {
    let (mut world, s, uid) = entered(100, 597);
    let run = MovementRequest::ToLocation {
        region: REGION,
        x: 1469,
        y: 0,
        z: 1419,
    };
    send(&mut world, s, run);
    steps(&mut world, 360);
    let regained = [bars(uid, 0x10, Some(109), None)];
    assert_eq!(bodies(&mut world, s, 0x3057), regained);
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

/// A second HP potion right after the first is refused with 0x185B, as at the
/// vSRO server (`0xb04c.log:24`), and stays in the bag; an MP potion is not
/// held up.
#[test]
fn the_next_potion_of_a_kind_waits() {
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
}

/// The next one is taken after 1.1 s, but a European's after 15.1 s, and after 4.1 s
/// if the first healed a percentage.
#[test]
fn how_long_the_next_potion_waits() {
    let cases = [
        (MODEL, HP_POTION, 33),
        (EUROPEAN, HP_POTION, 453),
        (MODEL, HP_GRAIN, 123),
        (EUROPEAN, HP_GRAIN, 123),
    ];
    for (model, potion, wait) in cases {
        let (mut world, s, _) = entered_as(model, 100, 100);
        drink(&mut world, s, potion);
        steps(&mut world, wait - 1);
        drink(&mut world, s, potion);
        world.step();
        drink(&mut world, s, potion);
        let answers = bodies(&mut world, s, 0xB04C).into_iter();
        let taken: Vec<bool> = answers.map(|body| body[0] == 1).collect();
        assert_eq!(taken, [true, false, true], "{model} {potion:?}");
    }
}

/// The first part of a second HP potion heals at once, the others after those of
/// the first potion.
#[test]
fn potions_heal_one_after_another() {
    let (mut world, s, _) = entered(100, 597);
    let mut healed = Vec::new();
    for step in 0..300 {
        if [0, 33].contains(&step) {
            drink(&mut world, s, HP_POTION);
        }
        let bars = bodies(&mut world, s, 0x3057).into_iter();
        healed.extend(bars.filter(|body| body[4] == 0x20).map(|_| step));
        world.step();
    }
    assert_eq!(healed, [0, 30, 33, 60, 90, 120, 150, 180, 210, 240]);
}

/// A grain of 25 percent heals its 298 HP at once. If that is more than Hero lacks,
/// the potion at work ends.
#[test]
fn a_potion_of_a_percentage_heals_at_once() {
    let (mut world, s, uid) = entered(100, 597);
    drink(&mut world, s, HP_GRAIN);
    let healed = bars(uid, 0x20, Some(398), None);
    assert_eq!(bodies(&mut world, s, 0x3057), [healed]);

    let (mut world, s, uid) = entered(1095, 597);
    drink(&mut world, s, HP_POTION);
    steps(&mut world, 33);
    drink(&mut world, s, HP_GRAIN);
    frames(&mut world, s);
    world.player_mut(uid).unwrap().character.hp = 100;
    steps(&mut world, 80);
    assert!(bodies(&mut world, s, 0x3057).is_empty());
}

/// A vigor potion heals HP and MP together. The next one waits, an HP potion does
/// not.
#[test]
fn a_vigor_potion_heals_both() {
    let (mut world, s, uid) = entered(100, 100);
    drink(&mut world, s, VIGOR_POTION);
    let first = bars(uid, 0x20, Some(135), Some(132));
    assert_eq!(bodies(&mut world, s, 0x3057), [first]);
    drink(&mut world, s, VIGOR_POTION);
    drink(&mut world, s, HP_POTION);
    let answers = [vec![2, 0x5B, 0x18], vec![1, 13, 4, 0, 0xEC, 0x08]];
    assert_eq!(bodies(&mut world, s, 0xB04C), answers);
}

/// A potion takes the HP off a zombie at once that it would give, but never the last, and
/// gives it its MP at once. It regains nothing by itself until its state ends, here by a
/// pill [F OpenVSRO, e404152d5].
#[test]
fn a_potion_hurts_a_zombie() {
    let (mut world, s, uid) = entered(200, 100);
    bring(&mut world, uid, uid, 198, 1);
    frames(&mut world, s);
    drink(&mut world, s, HP_POTION);
    drink(&mut world, s, MP_POTION);
    let hurt = bars(uid, 0x20, Some(200 - 177), None);
    let healed = bars(uid, 0x20, None, Some(100 + 160));
    assert_eq!(bodies(&mut world, s, 0x3057), [hurt, healed]);
    steps(&mut world, 240);
    assert!(bodies(&mut world, s, 0x3057).is_empty());
    drink(&mut world, s, HP_POTION);
    let last = bars(uid, 0x20, Some(1), None);
    assert_eq!(bodies(&mut world, s, 0x3057), [last]);

    drink(&mut world, s, PILL);
    steps(&mut world, 120);
    let regained = bars(uid, 0x10, Some(1 + 9), Some(260 + 4));
    let told = bodies(&mut world, s, 0x3057);
    assert_eq!(told.last(), Some(&regained));
}
