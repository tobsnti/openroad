//! Monsters and a sword to fight them with, for the tests of the modules: the
//! rows of the user's data, as far as the server reads them.

use bytes::Bytes;
use packets::agent::ingame::{
    ActionCommand, ActionTarget, LinkInstance, ObjectActionRequest, ObjectActionResponse,
    ObjectActionUpdate,
};
use packets::Packet;

use super::{frames, of, row, send, shard, steps};
use crate::refdata::RefData;
use crate::registrar::Death;
use crate::store::{Character, Item};
use crate::world::{SessionId, World};

/// The columns of [`MONSTERS`]: id, rarity, walk and run speed, radius, level,
/// HP, PD, PAR, ER and EXP.
const COLUMNS: [usize; 11] = [1, 15, 46, 47, 50, 57, 59, 71, 73, 75, 79];

/// MOB_CH_MANGNYANG, a normal monster, and MOB_CH_TIGERWOMAN, a unique one.
/// Without the skills of their rows they do not fight back.
pub(crate) const MONSTERS: [[&str; 11]; 2] = [
    ["1933", "0", "8", "22", "6", "1", "54", "7", "1", "27", "24"],
    [
        "1954", "3", "20", "90", "28", "20", "598720", "42", "20", "65", "451200",
    ],
];

/// The Mangnyang's two attacks (`skilldata_5000.txt`), by the arguments of
/// their `'att'` and `'mc'`: one hit of 200 % and two of 100 %.
const BITES: [(&str, &str, &str, &str); 2] =
    [("160", "2400", "200", "1"), ("161", "2500", "100", "2")];

/// A row of characterdata for a monster of [`MONSTERS`], with `more` columns.
pub(crate) fn monster_row(values: [&str; 11], more: &[(usize, &str)]) -> String {
    let kind = [(9, "1"), (10, "2"), (11, "1"), (12, "1")];
    let values: Vec<_> = COLUMNS.into_iter().zip(values).collect();
    row(105, &[&kind[..], &values[..], more].concat())
}

/// The sword of the bench (`itemdata_5000.txt:1683`), with its attack and CHR.
const SWORD: u32 = 3632;

/// The sword's row with a durability, 0 for a sword that a fight does not wear
/// down.
pub(crate) fn sword(durability: &str) -> String {
    let kind = [(1, "3632"), (9, "3"), (10, "1"), (11, "6"), (12, "2")];
    let white = [(94, "6"), (95, "15"), (96, "16"), (97, "16"), (98, "18")];
    let more = [(63, durability), (116, "3"), (117, "15")];
    row(160, &[&kind[..], &white[..], &more[..]].concat())
}

/// The Mangnyang (1933) and the Tiger Woman (1954) where the rows of `npcpos`
/// put them, the sword, and the basic attack with it
/// (`skilldata_5000.txt:2`).
pub(crate) fn arena(npcpos: &str) -> RefData {
    let mut refdata = RefData::default();
    for values in MONSTERS {
        refdata.add_characters(&monster_row(values, &[])).unwrap();
    }
    refdata.add_npcs(npcpos).unwrap();
    refdata.add_items(&sword("0")).unwrap();
    let base = [(1, "2"), (3, "SKILL_CH_SWORD_BASE_01"), (7, "1"), (8, "2")];
    let times = [
        (13, "1200"),
        (14, "1200"),
        (50, "2"),
        (51, "3"),
        (57, "255"),
    ];
    let params = ["6386804", "5", "60", "0", "0", "60", "28003", "2", "2"];
    let params: Vec<_> = (69..).zip(params).collect();
    let base = row(119, &[&base[..], &times[..], &params[..]].concat());
    refdata.add_skills(&base).unwrap();
    refdata
}

/// [`arena`] with a Mangnyang that fights back: with the HR and CHR of its row
/// and its attacks, whose hits land `casting` ms after the blow.
pub(crate) fn lair(npcpos: &str, casting: &str) -> RefData {
    lair_with(npcpos, casting, "")
}

/// [`lair`], where the attacks of the Mangnyang have the arguments `more` too.
pub(crate) fn lair_with(npcpos: &str, casting: &str, more: &str) -> RefData {
    let mut refdata = arena(npcpos);
    let hits = [(77, "27"), (78, "2"), (83, "160"), (84, "161")];
    let own = [&hits[..], &[(81, "3"), (82, "3000")]].concat();
    let mangnyang = monster_row(MONSTERS[0], &own);
    refdata.add_characters(&mangnyang).unwrap();
    add_bites(&mut refdata, casting, more);
    refdata
}

/// The attacks 160 and 161 of the Mangnyang, whose hits land `casting` ms after the blow, with the
/// arguments `more` too.
pub(crate) fn add_bites(refdata: &mut RefData, casting: &str, more: &str) {
    for (id, duration, percent, hits) in BITES {
        let times = [(12, casting), (13, duration), (14, "3000")];
        let kind = [(1, id), (8, "2"), (21, "10"), (66, "100"), (67, "80")];
        let params = [
            "6386804", "5", percent, "17", "19", "100", "28003", "2", hits,
        ];
        let params = params.into_iter().chain(more.split_whitespace());
        let params: Vec<_> = (69..).zip(params).collect();
        let bite = row(119, &[&kind[..], &times[..], &params[..]].concat());
        refdata.add_skills(&bite).unwrap();
    }
}

/// Robbers of level 16 of the user's data: a thief and a hunter of China, and a thief of
/// Europe.
pub(crate) const THIEF: u32 = 2372;
pub(crate) const HUNTER: u32 = 7735;
pub(crate) const THIEF_OF_EUROPE: u32 = 15160;

/// Adds these to [`lair`], whose Mangnyang they strike like.
pub(crate) fn add_robbers(refdata: &mut RefData) {
    let robbers = [
        (THIEF, "MOB_THIEF_NPC_0151", "2"),
        (HUNTER, "MOB_HUNTER_NPC_0151", "3"),
        (THIEF_OF_EUROPE, "MOB_EU_THIEF_NPC_0151", "2"),
    ];
    for (id, name, side) in robbers {
        let values = [
            &*id.to_string(),
            "0",
            "20",
            "52",
            "4",
            "16",
            "628",
            "42",
            "16",
            "57",
            "376",
        ];
        let hits = [(77, "57"), (78, "2"), (83, "160"), (84, "161")];
        let own = [&hits[..], &[(2, name), (12, side), (81, "3"), (82, "3000")]].concat();
        refdata.add_characters(&monster_row(values, &own)).unwrap();
    }
}

/// `character` with the sword in its hand.
pub(crate) fn armed(character: Character) -> Character {
    Character {
        equipment: vec![Item::one(6, SWORD)],
        ..character
    }
}

/// The Mangnyang at (979, 1419), where [`arena`] and [`lair`] put it.
pub(crate) const MANGNYANG: &str = "1933\t25000\t979.0\t0.0\t1419.0\r\n";

/// `hero` with the sword in the game, in a world of `refdata`: its session,
/// its uid and the first monster's.
pub(crate) fn against(refdata: RefData, hero: Character) -> (World, SessionId, u32, u32) {
    let (world, cast) = shard(refdata, |_| {}, vec![armed(hero)]);
    let monster = world.monsters().next().expect("it is placed").0;
    (world, cast[0].0, cast[0].1, monster)
}

/// The number a skill row has for the parameter `key`: its letters. A number
/// stays what it is.
fn number(word: &str) -> String {
    let letters = |key: &str| key.bytes().fold(0, |n, b| n << 8 | i64::from(b));
    let number = word.parse().unwrap_or_else(|_| letters(word));
    number.to_string()
}

/// The link SKILL_EU_WARRIOR_GUARDA_DIVIDE_A_01, for others of the party alone
/// ([`learn_aid`]), here with the sword of [`arena`].
pub(crate) const DIVIDE: &str = "8527 543 1 2 0 500 2000 75 17 \
    lnks 0 1500 2 1 dura 300000 lkdd 35 reqi 6 2";

/// SKILL_EU_ROG_STEALTHA_HIDING_A_01, here without its weapon.
pub(crate) const HIDING: &str = "9374 588 1 2 140 526 20000 419430448 53 dura 60000 \
    hide 1 3 50 getv STDU getv STSP skc 12 10 0";

/// Hides the one of `session`, who learned [`HIDING`].
pub(crate) fn hide(world: &mut World, session: SessionId) {
    send(world, session, cast(9374));
    steps(world, 25);
}

/// Puts the skill rows `skills` into `refdata` ([`learn_one`]); their ids. An
/// attack of its own (Activity 2 with `'att'`, `'tant'` or `'tnt2'`) is cast at a target.
pub(crate) fn learn(refdata: &mut RefData, skills: &str) -> Vec<u32> {
    let keys = [" att ", " tant ", " tnt2 "];
    let strikes = |line: &str| keys.iter().any(|key| line.contains(key));
    let attacks = |line: &str| line.split(' ').nth(3) == Some("2") && strikes(line);
    let ids = skills
        .lines()
        .map(|line| learn_one(refdata, line, attacks(line)));
    ids.collect()
}

/// Puts the skill row `line` into `refdata`, for any weapon, cast at a target or
/// not; its id.
pub(crate) fn learn_one(refdata: &mut RefData, line: &str, targeted: bool) -> u32 {
    let targeted = if targeted { "1" } else { "0" };
    learn_for(refdata, line, &[(22, targeted)])
}

/// The same for a skill that is cast on a character within 150 units, one of the
/// party if it divides the hits on them, a dead one if it raises it, on its caster
/// only if `own`.
pub(crate) fn learn_aid(refdata: &mut RefData, line: &str, own: bool) -> u32 {
    let own = if own { "1" } else { "0" };
    let ally = if line.contains(" lkdd ") { "0" } else { "1" };
    let dead = if line.contains(" resu ") { "1" } else { "0" };
    let whom = [(26, own), (27, ally), (28, "1"), (33, dead)];
    let target = [&[(21, "150"), (22, "1")][..], &whom].concat();
    learn_for(refdata, line, &target)
}

/// Puts the skill row `line` with the target columns `target` into `refdata`; its
/// id. It has these columns of the user's: id, GroupID, level, Activity, casting
/// time, duration, reuse, Action_Overlap, MP and the parameters, of which column
/// 68 comes first: 0 for what works once, a heal, a cure or what calms monsters, 3 for any
/// other. A heal that counts the weapon is one that monsters mind (column 67). The skill 124
/// has the code name `SKILL_124`.
pub(crate) fn learn_for(refdata: &mut RefData, line: &str, target: &[(usize, &str)]) -> u32 {
    let words: Vec<String> = line.split(' ').map(number).collect();
    let columns = [1, 2, 7, 8, 12, 13, 14, 18, 53].into_iter().chain(69..);
    let name = format!("SKILL_{}", words[0]);
    let at_once = [" heal ", " curt ", " dtnt "];
    let at_once = at_once.iter().any(|key| line.contains(key));
    let at_once = at_once && !line.contains(" dura ");
    let kind = if at_once { "0" } else { "3" };
    let of_weapon = [" mwhh ", " mwmh "].iter().any(|key| line.contains(key));
    let minded = if of_weapon { "72" } else { "0" };
    let any_weapon = [(3, name.as_str()), (50, "255"), (51, "255")];
    let values = columns.zip(words.iter().map(String::as_str));
    let values = values.chain(any_weapon).chain([(67, minded), (68, kind)]);
    let values = values.chain(target.iter().copied());
    refdata
        .add_skills(&row(119, &values.collect::<Vec<_>>()))
        .unwrap();
    words[0].parse().unwrap()
}

/// The cast of `skill`, a buff, on oneself.
pub(crate) fn cast(skill: u32) -> ObjectActionRequest {
    ObjectActionRequest::Execute(ActionCommand::CastSkill {
        ref_skill_id: skill,
        target: ActionTarget::None,
    })
}

/// The end of the buff of `skill`, of a link that with `instance`.
pub(crate) fn cancel(skill: u32, instance: Option<u32>) -> ObjectActionRequest {
    ObjectActionRequest::Execute(ActionCommand::CancelBuff {
        ref_skill_id: skill,
        instance: LinkInstance(instance),
    })
}

/// Tells the modules that a blow of `by` killed the character `uid`, which dies of `cause`.
pub(crate) fn died(world: &mut World, uid: u32, by: u32, cause: u8) {
    let level = world.player(uid).unwrap().character.level;
    world.died(Death {
        uid,
        by,
        cause,
        level,
    });
}

/// The basic attack on `target`.
pub(crate) fn attack(target: u32) -> ObjectActionRequest {
    let target = ActionTarget::Entity { unique_id: target };
    ObjectActionRequest::Execute(ActionCommand::Attack(target))
}

/// Hero attacks the Mangnyang `mob` until it dies, within ten swings of 39
/// steps; what its client is sent in that step.
pub(crate) fn until_dead(world: &mut World, session: SessionId, mob: u32) -> Vec<(u16, Vec<u8>)> {
    send(world, session, attack(mob));
    for _ in 0..10 * 39 {
        world.step();
        let seen = frames(world, session);
        if seen.contains(&(0x30BF, of(mob, &[0, 2]))) {
            return seen;
        }
    }
    panic!("the Mangnyang lives");
}

/// The client of `session` loads the place its character teleports to: for how many steps the
/// character is untouchable there, as it is told.
pub(crate) fn untouchable_for(world: &mut World, session: SessionId) -> u64 {
    world.receive(session, 0x34B6, Bytes::new());
    world.receive(session, 0x3012, Bytes::new());
    let uid = world.uid(session).expect("the character is in the game");
    let told = |world: &mut World, state| {
        let frame = (0x30BF, of(uid, &[4, state]));
        frames(world, session).contains(&frame)
    };
    assert!(told(world, 2));
    let ends = (1..=900).find(|_| {
        world.step();
        told(world, 0)
    });
    ends.expect("it ends")
}

/// What the client of `session` is sent over `steps` steps, read, with the
/// step it came in.
pub(crate) fn over(world: &mut World, session: SessionId, steps: u64) -> Vec<(u64, Packet)> {
    let mut seen = Vec::new();
    for step in 0..steps {
        let sent = world.take_frames(session).into_iter();
        seen.extend(sent.map(|f| (step, Packet::deserialize(f.opcode, f.body).unwrap())));
        world.step();
    }
    seen
}

/// Whether what the client of `session` asks for is taken and only ends, without a code.
pub(crate) fn fizzles(world: &mut World, session: SessionId, asked: ObjectActionRequest) -> bool {
    frames(world, session);
    send(world, session, asked);
    let seen = over(world, session, 3)
        .into_iter()
        .map(|(_, packet)| packet);
    let about = |packet: &Packet| {
        matches!(
            packet,
            Packet::ObjectActionResponse(_) | Packet::ObjectActionUpdate(_)
        )
    };
    let seen: Vec<Packet> = seen.filter(about).collect();
    matches!(
        seen[..],
        [
            Packet::ObjectActionResponse(ObjectActionResponse::Started { queue_len: 1 }),
            Packet::ObjectActionResponse(ObjectActionResponse::Ended { queue_len: 0 }),
        ]
    )
}

/// The code that what the client of `session` asks for is refused with when it starts.
pub(crate) fn refused(
    world: &mut World,
    session: SessionId,
    asked: ObjectActionRequest,
) -> Option<u16> {
    frames(world, session);
    send(world, session, asked);
    let seen = over(world, session, 2).into_iter();
    let mut starts = seen.filter_map(|(_, packet)| match packet {
        Packet::ObjectActionUpdate(ObjectActionUpdate::Failure { error }) => Some(Some(error)),
        Packet::ObjectActionUpdate(ObjectActionUpdate::Success { .. }) => Some(None),
        _ => None,
    });
    starts.next().expect("it starts or is refused")
}
