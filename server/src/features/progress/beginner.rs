//! The sprout by the name of a beginner: a character up to level 19 has it as long as its player
//! wants it, and everyone sees it [F OpenVSRO, e404152d5].

use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::name_flags::{NameFlagsRequest, NameFlagsUpdate, NAME_FLAG_BEGINNER};
use packets::Packet;

use crate::persist::Kept;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    let steps = &[include_str!("migrations/0001_beginner_marks.sql")];
    r.persist::<Marks>("beginner_mark", steps);
    r.handle(request, Phases::GAME);
    r.look(look);
    r.record(
        |record| record.stats.as_mut().map(|stats| &mut stats.name_flags),
        |world, c| flags(world, c.id),
    );
    r.on_erase(|world, character| {
        world.state_mut::<Marks>().0.remove(character.id);
    });
}

/// The highest level a character may ever have had for it.
const LAST_LEVEL: u8 = 19;

/// By the characters' ids in the store. Who has none has no entry.
pub(super) struct Marks(pub Kept<Mark>);

#[derive(Clone)]
pub(super) struct Mark;

/// 0x7402. What is refused or changes nothing is not answered.
fn request(world: &mut World, session: SessionId, wish: NameFlagsRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    mark(world, uid, wish.name_flags & NAME_FLAG_BEGINNER != 0);
    Ok(())
}

/// The character `uid` rose to a level it never had: it may be no beginner any more.
pub(super) fn rises(world: &mut World, uid: u32) {
    let character = id(world, uid);
    mark(world, uid, flags(world, character) != 0);
}

/// The character `uid` has the mark from now on if it is `wanted` and the character still a
/// beginner. Whoever sees it is told of a change.
fn mark(world: &mut World, uid: u32, wanted: bool) {
    let c = &world.player(uid).expect("in the game").character;
    let (character, marked) = (c.id, wanted && c.max_level <= LAST_LEVEL);
    if marked == (flags(world, character) != 0) {
        return;
    }
    let marks = &mut world.state_mut::<Marks>().0;
    if marked {
        marks.insert(character, Mark);
    } else {
        marks.remove(character);
    }
    let told = NameFlagsUpdate {
        unique_id: uid,
        name_flags: flags(world, character),
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::NameFlagsUpdate(told));
}

/// What the records of the character with the id `character` have.
fn flags(world: &World, character: u32) -> u8 {
    let mark = world.state::<Marks>().0.get(character);
    mark.map_or(0, |_| NAME_FLAG_BEGINNER)
}

fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    if let SpawnKind::Player { bytes, .. } = &mut shown.kind {
        bytes.name_flags |= flags(world, id(world, uid));
    }
}

fn id(world: &World, uid: u32) -> u32 {
    world.player(uid).expect("in the game").character.id
}
