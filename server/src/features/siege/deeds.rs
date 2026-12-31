//! The deeds in a war, which the original calls siege quests: whoever brings down a tower, a gate,
//! a heart, a flag or a command post, or so many guards or characters, gets an item or SP-EXP
//! for it, and those of its party around it get theirs [F OpenVSRO, e404152d5].
//!
//! Idea: a deed is that of the character who did the most damage to what fell. A monster keeps
//! by itself who hurt it. For characters this module does, and it looks at who died only at the
//! end of the step, for the blow that killed is told after the death.

use std::collections::BTreeMap;

use packets::agent::ingame::CharacterDied;
use sro_textdata::characterdata::{GuardKind, StructureKind};
use sro_textdata::siegereward::RefSiegeQuest;

use super::ranks::sharers;
use super::reward::sp_exp;
use super::war;
use crate::features::inventory::api::{stow, tell_given, GIVEN};
use crate::features::progress::api::gain;
use crate::monster::Monster;
use crate::registrar::{Death, Registrar};
use crate::store::Item;
use crate::tick::Stage;
use crate::world::World;

/// The kind of a deed for a character that dies ([`RefSiegeQuest::kind`]).
const CHARACTER: u8 = 7;

/// The kinds of what a deed brings.
const ITEM: u8 = 1;
const SP_EXP: u8 = 2;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Deeds>();
    r.on_strike(struck);
    r.on_death(died);
    r.on_leave(|world, uid| {
        world.state_mut::<Deeds>().hurt.remove(&uid);
    });
    r.timer(Stage::World, tick);
}

#[derive(Default)]
struct Deeds {
    /// How many of a kind a character has brought down in this war, by its id in the store, as
    /// it may leave the game and come back.
    counts: BTreeMap<(u32, u8), u8>,
    /// Who hurt each character since one last killed it, the first in front, and how much.
    hurt: BTreeMap<u32, Vec<(u32, u32)>>,
    /// Who died in this step, and by whom.
    fallen: Vec<(u32, u32)>,
}

/// The war is over, and the next one begins without any.
pub(super) fn forget(world: &mut World) {
    *world.state_mut::<Deeds>() = Deeds::default();
    let stand = world.monsters();
    let stand = stand.filter(|(_, monster)| monster.structure.is_some() || monster.guard.is_some());
    let stand: Vec<u32> = stand.map(|(uid, _)| uid).collect();
    for uid in stand {
        let monster = world.monster_mut(uid).expect("it stands there");
        monster.hurt_by.clear();
    }
}

fn struck(world: &mut World, by: u32, uid: u32, damage: u32) {
    if !war::is_on(world) {
        return;
    }
    let hurt = world.state_mut::<Deeds>().hurt.entry(uid).or_default();
    match hurt.iter_mut().find(|(other, _)| *other == by) {
        Some((_, sum)) => *sum = sum.saturating_add(damage),
        None => hurt.push((by, damage)),
    }
}

fn died(world: &mut World, death: Death) {
    if death.cause == CharacterDied::FORTRESS_WAR {
        let fallen = &mut world.state_mut::<Deeds>().fallen;
        fallen.push((death.uid, death.by));
    }
}

fn tick(world: &mut World) {
    let deeds = world.state_mut::<Deeds>();
    let fallen = std::mem::take(&mut deeds.fallen).into_iter();
    let fallen = fallen.map(|(uid, by)| (deeds.hurt.remove(&uid).unwrap_or_default(), by));
    for (hurt, by) in fallen.collect::<Vec<_>>() {
        count(world, CHARACTER, &hurt, by);
    }
}

/// The last hit of `by` brought down the structure or the guard `uid`.
pub(super) fn brought_down(world: &mut World, by: u32, uid: u32) {
    let monster = world.monster_mut(uid).expect("it was just struck");
    let hurt = std::mem::take(&mut monster.hurt_by);
    if let Some(kind) = kind_of(monster) {
        count(world, kind, &hurt, by);
    }
}

/// What kind of deed it is to bring it down, if it is one. What a tablet called is none.
fn kind_of(monster: &Monster) -> Option<u8> {
    if let Some(structure) = monster.structure {
        return match structure.kind {
            StructureKind::Tower => Some(1),
            StructureKind::Gate => Some(2),
            StructureKind::Heart => Some(3),
            StructureKind::CommandPost => Some(5),
            StructureKind::Defence | StructureKind::Barricade => None,
        };
    }
    match monster.guard?.kind {
        GuardKind::Flag => Some(4),
        GuardKind::Guard => Some(6),
        GuardKind::Monster => None,
    }
}

/// One more of `kind` for whoever did the most of the damage, or for `by`, whose hit was the
/// last, if that one is gone. The deeds that this ends are paid.
fn count(world: &mut World, kind: u8, hurt: &[(u32, u32)], by: u32) {
    let hurt = hurt.iter().filter(|(uid, _)| *uid != 0);
    // The first of those who did as much.
    let most = hurt.rev().max_by_key(|(_, damage)| *damage);
    let most = most.map(|(uid, _)| *uid);
    let is_there = |uid: &u32| world.player(*uid).is_some();
    let Some(uid) = most.filter(is_there).or(Some(by).filter(is_there)) else {
        return;
    };
    let id = world.player(uid).expect("it is there").character.id;
    let of_kind = world.refdata().war_rewards().deeds.rows().iter();
    let of_kind = of_kind.filter(|deed| deed.kind == kind).cloned();
    let of_kind: Vec<RefSiegeQuest> = of_kind.collect();
    let counts = &mut world.state_mut::<Deeds>().counts;
    let count = counts.entry((id, kind)).or_default();
    *count = count.saturating_add(1);
    let done = of_kind.iter().filter(|deed| deed.count == *count);
    let done: Vec<&RefSiegeQuest> = done.collect();
    if done.iter().any(|deed| !deed.goes_on) {
        *count = 0;
    }
    for deed in done {
        pay(world, uid, deed.id);
    }
}

/// The character `uid` gets what the deed brings. In a party each that is alive and near gets the
/// item, and an equal part of the SP-EXP for the average level of them all.
fn pay(world: &mut World, uid: u32, deed: u32) {
    let party = world.comrades(uid);
    let levels = party.iter().filter_map(|uid| world.player(*uid));
    let levels: u32 = levels.map(|p| u32::from(p.character.level)).sum();
    let count = party.len() as u32;
    let level = (levels / count) as u8;
    let sharers = sharers(world, uid);
    let rows = world.refdata().war_rewards().of_deeds.rows().iter();
    let rows: Vec<_> = rows.filter(|row| row.quest == deed).copied().collect();
    for row in rows {
        for &uid in &sharers {
            match row.kind {
                ITEM => {
                    let session = world.player(uid).expect("it is near").session;
                    let item = Item::new(0, row.item, row.value as u16);
                    if let Ok(got) = stow(world, uid, item, GIVEN) {
                        tell_given(world, session, &got);
                    }
                }
                SP_EXP => {
                    gain(world, uid, uid, 0, sp_exp(world, level, row.value) / count);
                }
                _ => {}
            }
        }
    }
}
