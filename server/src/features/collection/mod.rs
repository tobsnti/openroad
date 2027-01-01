//! The collection book of the talismans: who uses one (0x704C) enters it there, each
//! of them once [F OpenVSRO, e404152d5].
//!
//! Idea: the book has no packets of its own. A character's record (0x3013) says what is
//! in it, and from then on the client enters a talisman by itself when it hears that the
//! item was used (0xB04C) [F OpenVSRO, e404152d5]. The quests hear of a theme that is
//! complete ([`Registrar::on_collected`]).

mod tables;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use packets::agent::character_data::CollectedTalismans;

use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_collection.sql")];
    r.persist::<Books>("collection", steps);
    r.item_use((3, 3, 12, 5), may_enter, enter);
    r.collections(has);
    r.record(
        |record| record.collection.as_mut().map(|book| &mut book.themes),
        |world, c| CollectedTalismans::of(of(world, c.id).0),
    );
    r.on_erase(|world, character| {
        world.state_mut::<Books>().0.remove(character.id);
    });
}

// Why a talisman stays in the bag (0xB04C) [F OpenVSRO, e404152d5].
const HAS_NO_PLACE: u16 = 2;
const IS_ENTERED: u16 = 0x1818;

/// By the characters' ids in the store.
struct Books(Kept<Book>);

/// The talismans that a character entered, each by the number of its theme and its
/// slot there.
#[derive(Clone, Default)]
struct Book(BTreeSet<(u32, u32)>);

fn may_enter(world: &World, uid: u32, ref_id: u32) -> Result<(), u16> {
    let place = world.refdata().talisman(ref_id).ok_or(HAS_NO_PLACE)?;
    if of(world, id(world, uid)).0.contains(&place) {
        return Err(IS_ENTERED);
    }
    Ok(())
}

fn enter(world: &mut World, uid: u32, ref_id: u32) {
    let id = id(world, uid);
    let mut book = of(world, id);
    let place = world.refdata().talisman(ref_id);
    book.0.extend(place);
    world.state_mut::<Books>().0.insert(id, book);
    if let Some((theme, _)) = place.filter(|(theme, _)| has(world, id, *theme)) {
        world.collected(uid, theme);
    }
}

/// Whether the character with the id `character` in the store has every talisman of the theme
/// with the number `theme`.
fn has(world: &World, character: u32, theme: u32) -> bool {
    let of_theme = world.refdata().theme(theme);
    let book = world.state::<Books>().0.get(character);
    let entered = book.map_or(0, |book| book.0.range((theme, 0)..(theme + 1, 0)).count());
    of_theme.is_some_and(|theme| entered == theme.item_count as usize)
}

/// The id in the store of the character `uid`, who uses an item.
fn id(world: &World, uid: u32) -> u32 {
    let player = world.player(uid).expect("a user is a player");
    player.character.id
}

/// The book of the character with the id `character` in the store.
fn of(world: &World, character: u32) -> Book {
    let book = world.state::<Books>().0.get(character);
    book.cloned().unwrap_or_default()
}
