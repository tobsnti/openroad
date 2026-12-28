//! What an item gives for a time, and its use (0x704C).

use packets::agent::item_param::param_code;

use super::running::{runs, start};
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.item_use((3, 3, 13, 14), may_use_scroll, use_scroll);
    r.item_use((3, 3, 3, 10), may_use_one, use_one);
}

/// "Cannot be used": for a scroll with a stream that this server does not carry out,
/// and for an item whose parameter it does not know [U].
const UNKNOWN: u16 = 0x183E;

/// "The selected item cannot be used together or the skill is already in use."
const OVERLAPS: u16 = 0x1894;

/// What the item `item` (TypeIDs 3/3/3/10) gives [V PK2].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Effect {
    pub item: u32,
    /// Which parameter it is ([`param_code`]).
    pub code: u32,
    /// How many percent it adds.
    pub percent: u32,
    /// How long it runs, from the use of the item.
    pub seconds: u32,
}

/// The effect of the item `ref_id`, if it has one that this server knows.
pub(super) fn effect_of(refdata: &RefData, ref_id: u32) -> Option<Effect> {
    let row = refdata.item(ref_id)?;
    if row.type_ids() != Some((3, 3, 3, 10)) {
        return None;
    }
    let param = |n| u32::try_from(row.param(n)?).ok();
    let (seconds, code, percent) = (param(1)?, param(2)?, param(3)?);
    let known = [
        param_code::EXP,
        param_code::SKILL_EXP,
        param_code::SKILL_EXP_EVENT,
    ];
    known.contains(&code).then_some(Effect {
        item: ref_id,
        code,
        percent,
        seconds,
    })
}

/// The effects of the scroll `ref_id`, or none if it has a stream that is no
/// `UIU1`. The streams stand in the `Desc` beside each of `Param2` to `Param5`
/// that is 1 [F OpenVSRO, e404152d5: `RefObjItem::Read`].
fn of_scroll(refdata: &RefData, ref_id: u32) -> Option<Vec<Effect>> {
    let row = refdata.item(ref_id)?;
    let lists = (2..=5).filter(|n| row.param(*n) == Some(1));
    let listed = lists.filter_map(|n| row.param_desc(n)).flat_map(streams);
    let effects: Option<Vec<Effect>> = listed
        .map(|(tag, name)| match tag {
            "UIU1" => effect_of(refdata, refdata.item_named(name)?),
            _ => None,
        })
        .collect();
    effects.filter(|effects| !effects.is_empty())
}

/// The streams of a `Desc` as the tag and the rest of each: `[UIU1:A],[UIL1:B, A, 9, 1]`
/// gives `("UIU1", "A")` and `("UIL1", "B, A, 9, 1")`.
fn streams(desc: &str) -> Vec<(&str, &str)> {
    let parts = desc.split(']').filter_map(|part| {
        let part = part.trim_start_matches([',', ' ']).strip_prefix('[')?;
        let (tag, name) = part.split_once(':')?;
        Some((tag, name.trim()))
    });
    parts.collect()
}

fn may_use_scroll(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    let effects = of_scroll(world.refdata(), ref_id).ok_or(UNKNOWN)?;
    may_run(world, uid, &effects)
}

fn use_scroll(world: &mut World, uid: u32, ref_id: u32) {
    let effects = of_scroll(world.refdata(), ref_id).expect("it was asked for its effects");
    start(world, uid, &effects);
}

fn may_use_one(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    let one = effect_of(world.refdata(), ref_id).ok_or(UNKNOWN)?;
    may_run(world, uid, &[one])
}

fn use_one(world: &mut World, uid: u32, ref_id: u32) {
    let one = effect_of(world.refdata(), ref_id).expect("it was asked for its effect");
    start(world, uid, &[one]);
}

/// None starts while one of its parameter runs on the character `uid`
/// [F OpenVSRO, e404152d5: `CGItemExpendable::UseTimedJobItem`]. The original
/// also makes a scroll wait for the time that its row names (`COOLTIME`), which
/// this server does not do for any item yet [U].
fn may_run(world: &World, uid: u32, effects: &[Effect]) -> Result<(), u16> {
    match effects.iter().any(|one| runs(world, uid, one.code)) {
        true => Err(OVERLAPS),
        false => Ok(()),
    }
}
