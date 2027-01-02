//! The marks over the NPCs that have to do with the quests of a character (0x30D6, 0x30D7):
//! who has one to give, who pays for one, and to whom one sends.
//!
//! Idea: the mark of an NPC follows from what it has to say ([`talk::matter`]). Whatever can
//! change that only notes the character ([`look_again`]), and at the end of the step its client
//! is told of the marks that are others by then.
//!
//! The original marks an NPC once for each quest, of which its client shows the first, and looks
//! again only when the character comes near or has talked to it. Here an NPC has one mark, that
//! of what matters most ([`RANKS`]), and it is up to date also far away.

use std::collections::{BTreeMap, BTreeSet};

use packets::agent::quest::{
    QuestMarkAdd, QuestMarkRemove, QUEST_MARK_COMPLETE, QUEST_MARK_HARD, QUEST_MARK_NEW,
    QUEST_MARK_OPEN,
};

use super::talk::{self, Matter};
use crate::quests::Quest;
use crate::registrar::Registrar;
use crate::tick::Stage;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Marks>();
    r.on_npcs(look_again);
    r.on_rise(|world, uid, _| look_again(world, uid));
    r.on_suit(look_again);
    r.on_leave(|world, uid| {
        let marks = world.state_mut::<Marks>();
        marks.old.remove(&uid);
        marks.shown.remove(&uid);
    });
    r.timer(Stage::Timers, renew);
}

#[derive(Default)]
struct Marks {
    /// The marks that the client of each character has, by the NPCs that they are over. All of
    /// them go by their unique ids.
    shown: BTreeMap<u32, BTreeMap<u32, Mark>>,
    /// The characters whose marks may be others by now.
    old: BTreeSet<u32>,
    /// The number of the last mark. The original gives none twice, either.
    last: u32,
}

#[derive(Clone, Copy)]
struct Mark {
    id: u32,
    kind: u8,
}

/// Which mark an NPC has that could have several.
const RANKS: [u8; 4] = [
    QUEST_MARK_COMPLETE,
    QUEST_MARK_NEW,
    QUEST_MARK_OPEN,
    QUEST_MARK_HARD,
];

/// Something changed that the marks of the character `uid` can depend on.
pub(super) fn look_again(world: &mut World, uid: u32) {
    world.state_mut::<Marks>().old.insert(uid);
}

/// Tells the clients of the characters that [`look_again`] noted which marks are others.
fn renew(world: &mut World) {
    for uid in std::mem::take(&mut world.state_mut::<Marks>().old) {
        let Some(session) = world.session_of(uid) else {
            continue;
        };
        let shown = world.state_mut::<Marks>().shown.remove(&uid);
        let mut shown = shown.unwrap_or_default();
        let near = world.known(session).into_iter();
        let npcs: BTreeSet<u32> = near.chain(shown.keys().copied()).collect();
        for npc in npcs {
            let kind = over(world, uid, npc);
            if shown.get(&npc).map(|mark| mark.kind) == kind {
                continue;
            }
            if let Some(mark) = shown.remove(&npc) {
                world.send(session, QuestMarkRemove { mark_id: mark.id }.into());
            }
            if let Some(kind) = kind {
                let last = &mut world.state_mut::<Marks>().last;
                *last += 1;
                let mark = Mark { id: *last, kind };
                shown.insert(npc, mark);
                if let Some(added) = added(world, npc, mark) {
                    world.send(session, added.into());
                }
            }
        }
        world.state_mut::<Marks>().shown.insert(uid, shown);
    }
}

/// The mark over the NPC `npc` for the character `uid`: of all that it has to do with the
/// quests, the first in [`RANKS`].
fn over(world: &World, uid: u32, npc: u32) -> Option<u8> {
    let model = world.npc(npc)?.ref_id;
    let quests = world.refdata().quests().iter();
    let quests = quests.filter(|quest| quest.concerns(model));
    let kinds: Vec<u8> = quests
        .filter_map(|quest| kind(world, uid, model, quest))
        .collect();
    RANKS.into_iter().find(|kind| kinds.contains(kind))
}

/// How many levels above that of a quest a character may be for the NPC to be marked with it.
/// It is given all the same.
pub(super) const EASY: u8 = 6;

/// The mark for what an NPC of the model `npc` has to do with `quest` for the character `uid`.
fn kind(world: &World, uid: u32, npc: u32, quest: &Quest) -> Option<u8> {
    let level = world.player(uid)?.character.level;
    Some(match talk::matter(world, uid, npc, quest)? {
        Matter::Reward => QUEST_MARK_COMPLETE,
        // Whoever comes back alone from a quest that is no hunt is done with it.
        Matter::Alone if !quest.is_hunt() => QUEST_MARK_COMPLETE,
        Matter::Visit { .. } => QUEST_MARK_NEW,
        Matter::Running(_)
        | Matter::Refill(Some(_))
        | Matter::Tomorrow(Some(_))
        | Matter::Visited { .. }
        | Matter::Meanwhile { .. } => QUEST_MARK_OPEN,
        // Where it has more for who did the quest, the mark is that of an offer.
        Matter::Offer { .. }
        | Matter::Alone
        | Matter::Full
        | Matter::Today
        | Matter::Refill(None)
        | Matter::Tomorrow(None)
        | Matter::Stocked => match level {
            _ if level < quest.level => QUEST_MARK_HARD,
            _ if level > quest.level + EASY => return None,
            _ => QUEST_MARK_NEW,
        },
    })
}

/// The packet that puts `mark` over the NPC `npc`: where that stands, in whole units, and which
/// one it is. All marks that the vSRO server sent had these flags [V capture, peer vSRO].
fn added(world: &World, npc: u32, mark: Mark) -> Option<QuestMarkAdd> {
    const FLAGS: u8 = 0x82;
    let at = world.npc(npc)?.position;
    let [x, y, z] = [at.x, at.y, at.z].map(|along| along as i32 as u32);
    Some(QuestMarkAdd {
        mark_id: mark.id,
        flags: FLAGS,
        mark: mark.kind,
        region: at.region,
        x,
        y,
        z,
        target_unique_id: Some(npc),
    })
}
