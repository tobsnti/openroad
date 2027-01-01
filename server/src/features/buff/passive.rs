//! What the passive skills of a character add to its values, as long as it wears what they
//! ask for.
//!
//! Idea: a passive skill is a buff without an end in the original, which it takes off and puts
//! on again with the gear. Here nothing runs: whoever reckons with a value asks what adds to
//! it ([`Registrar::lasting_boosts`]), and the skills answer by what the character wears then.

use crate::boosts::Boosts;
use crate::durability::is_broken;
use crate::refdata::{PassiveBoosts, RefData};
use crate::registrar::Registrar;
use crate::store::{Character, Item};

pub(super) fn register(r: &mut Registrar) {
    r.lasting_boosts(boosts);
}

/// How many pieces a set of armour has.
const SET: usize = 6;

fn boosts(c: &Character, refdata: &RefData) -> Boosts {
    let passives = refdata.passive_boosts(&c.skills);
    let fitting = passives.filter(|passive| fits(passive, &c.equipment, refdata));
    fitting.map(|passive| passive.boosts).sum()
}

/// Whether `equipment` has the gear that `passive` asks for, all of it or a piece of it
/// [F OpenVSRO, e404152d5].
fn fits(passive: &PassiveBoosts, equipment: &[Item], refdata: &RefData) -> bool {
    let mut asked = passive.gear.iter().flatten().copied();
    let has = |gear| wears(equipment, gear, refdata);
    match passive.all_gear {
        true => asked.all(has),
        false => passive.gear[0].is_none() || asked.any(has),
    }
}

/// Whether `equipment` has an unbroken piece of the TypeID3 `kind` and the TypeID4 `of`, or, if
/// that is 0, a set of armour of this kind of which one piece at least is not broken
/// [F OpenVSRO, e404152d5].
fn wears(equipment: &[Item], (kind, of): (u8, u8), refdata: &RefData) -> bool {
    let of_kind = |item: &&Item| {
        let gear = refdata.gear(item.ref_id);
        gear.is_some_and(|(its_kind, its)| its_kind == kind && (of == 0 || its == of))
    };
    let mut pieces = equipment.iter().filter(of_kind);
    let enough = of != 0 || pieces.clone().count() == SET;
    enough && pieces.any(|item| !is_broken(item, refdata))
}
