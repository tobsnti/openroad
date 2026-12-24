//! Monsters and a sword to fight them with, for the tests of the modules: the
//! rows of the user's data, as far as the server reads them.

use packets::agent::ingame::{ActionCommand, ActionTarget, ObjectActionRequest};
use packets::Packet;

use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{SessionId, World};

/// The columns of [`MONSTERS`]: id, rarity, walk and run speed, level, HP, PD,
/// PAR, ER and EXP.
const COLUMNS: [usize; 10] = [1, 15, 46, 47, 57, 59, 71, 73, 75, 79];

/// MOB_CH_MANGNYANG, a normal monster, and MOB_CH_TIGERWOMAN, a unique one.
const MONSTERS: [[&str; 10]; 2] = [
    ["1933", "0", "8", "22", "1", "54", "7", "1", "27", "24"],
    [
        "1954", "3", "20", "90", "20", "598720", "42", "20", "65", "451200",
    ],
];

/// The sword of the bench (`itemdata_5000.txt:1683`), with its attack and CHR.
const SWORD: u32 = 3632;

/// A table row: `values` at their columns, 0 elsewhere.
pub(crate) fn row(width: usize, values: &[(usize, &str)]) -> String {
    let mut row = vec!["0"; width];
    for (at, value) in values {
        row[*at] = value;
    }
    row.join("\t")
}

/// The Mangnyang (1933) and the Tiger Woman (1954) where the rows of `npcpos`
/// put them, the sword, and the basic attack with it
/// (`skilldata_5000.txt:2`).
pub(crate) fn arena(npcpos: &str) -> RefData {
    let mut refdata = RefData::default();
    for values in MONSTERS {
        let kind = [(9, "1"), (10, "2"), (11, "1"), (12, "1")];
        let values: Vec<_> = COLUMNS.into_iter().zip(values).collect();
        refdata.add_characters(&row(80, &[&kind[..], &values[..]].concat()));
    }
    refdata.add_npcs(npcpos).unwrap();
    let kind = [(1, "3632"), (9, "3"), (10, "1"), (11, "6"), (12, "2")];
    let white = [(94, "6"), (95, "15"), (96, "16"), (97, "16"), (98, "18")];
    let chr = [(116, "3"), (117, "15")];
    refdata.add_items(&row(160, &[&kind[..], &white[..], &chr[..]].concat()));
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

/// `character` with the sword in its hand.
pub(crate) fn armed(character: Character) -> Character {
    Character {
        equipment: vec![(6, SWORD)],
        ..character
    }
}

/// The basic attack on `target`.
pub(crate) fn attack(target: u32) -> ObjectActionRequest {
    let target = ActionTarget::Entity { unique_id: target };
    ObjectActionRequest::Execute(ActionCommand::Attack(target))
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
