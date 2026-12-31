//! The marks that a character has as long as its player wants them, and that everyone sees: the
//! sprout by the name of a beginner, for a character up to level 19, and the mark over the head
//! of a helper, for anyone [F OpenVSRO, e404152d5].

use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity};
use packets::agent::name_flags::{
    NameFlagsRequest, NameFlagsUpdate, BEGINNER_MAX_LEVEL, NAME_FLAG_BEGINNER, NAME_FLAG_HELPER,
};
use packets::Packet;

use crate::persist::Kept;
use crate::registrar::{Phases, Registrar};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    let steps = &[
        include_str!("migrations/0001_beginner_marks.sql"),
        include_str!("migrations/0002_helper_marks.sql"),
    ];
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

/// By the characters' ids in the store. Who has none has no entry.
pub(super) struct Marks(pub Kept<Mark>);

/// Which marks it is, as the packets have them.
#[derive(Clone)]
pub(super) struct Mark(pub u8);

/// 0x7402. What is refused or changes nothing is not answered. Who may not have the sprout gets
/// nothing of what it asks for along with it [F OpenVSRO, e404152d5].
fn request(world: &mut World, session: SessionId, wish: NameFlagsRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let wanted = wish.name_flags & (NAME_FLAG_BEGINNER | NAME_FLAG_HELPER);
    if wanted & NAME_FLAG_BEGINNER == 0 || is_beginner(world, uid) {
        mark(world, uid, wanted);
    }
    Ok(())
}

/// The character `uid` rose to a level it never had: it may be no beginner any more.
pub(super) fn rises(world: &mut World, uid: u32) {
    if !is_beginner(world, uid) {
        let left = flags(world, id(world, uid)) & !NAME_FLAG_BEGINNER;
        mark(world, uid, left);
    }
}

fn is_beginner(world: &World, uid: u32) -> bool {
    let player = world.player(uid).expect("in the game");
    player.character.max_level <= BEGINNER_MAX_LEVEL
}

/// The character `uid` has the marks `name_flags` from now on. Whoever sees it is told of a
/// change.
fn mark(world: &mut World, uid: u32, name_flags: u8) {
    let character = id(world, uid);
    if name_flags == flags(world, character) {
        return;
    }
    let marks = &mut world.state_mut::<Marks>().0;
    if name_flags == 0 {
        marks.remove(character);
    } else {
        marks.insert(character, Mark(name_flags));
    }
    let told = NameFlagsUpdate {
        unique_id: uid,
        name_flags,
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::NameFlagsUpdate(told));
}

/// What the records of the character with the id `character` have.
fn flags(world: &World, character: u32) -> u8 {
    let mark = world.state::<Marks>().0.get(character);
    mark.map_or(0, |mark| mark.0)
}

fn look(world: &World, uid: u32, shown: &mut SpawnedEntity) {
    if let SpawnKind::Player { bytes, .. } = &mut shown.kind {
        bytes.name_flags |= flags(world, id(world, uid));
    }
}

fn id(world: &World, uid: u32) -> u32 {
    world.player(uid).expect("in the game").character.id
}
