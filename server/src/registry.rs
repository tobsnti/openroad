//! What the server does with each client opcode, in one table.
//!
//! Two kinds, because the original client treats requests differently. Two
//! of them lock their group in the client until the answer arrives — talking
//! to an NPC (0x7046) and leaving a stall (0x70B5) [V original handler] — so a
//! `Locked` handler RETURNS its answer: the type allows exactly one, and a
//! body that does not decode still gets the refusal. An `Answer` handler sends
//! any number of frames, or reports why it did not act. An opcode without an
//! entry is reported, not answered.

use packets::Packet;

use crate::world::{Reason, SessionId, World};
use crate::{
    bag, chat, combat, consignment, death, join, lobby, logout, movement, npc, party, progress,
    question, scroll, skills, storage, teleport,
};

pub enum Handling {
    Locked {
        answer: fn(&mut World, SessionId, Packet) -> Packet,
        refusal: fn() -> Packet,
    },
    Answer(fn(&mut World, SessionId, Packet) -> Result<(), Reason>),
}

pub fn handling(opcode: u16) -> Option<Handling> {
    Some(match opcode {
        0x2001 => Handling::Answer(lobby::identify),
        0x2002 => Handling::Answer(lobby::keep_alive),
        0x3012 => Handling::Answer(join::game_ready),
        0x3053 => Handling::Answer(death::get_up),
        0x3080 => Handling::Answer(question::answer),
        0x34B6 => Handling::Answer(teleport::reset_complete),
        0x7059 => Handling::Answer(teleport::designate),
        0x705A => Handling::Answer(teleport::request),
        0x705B => Handling::Answer(scroll::cancel),
        0x6103 => Handling::Answer(lobby::login),
        0x7001 => Handling::Answer(join::join),
        0x7005 => Handling::Answer(logout::request),
        0x7006 => Handling::Answer(logout::cancel),
        0x7021 => Handling::Answer(movement::request),
        0x7025 => Handling::Answer(chat::say),
        0x7007 => Handling::Answer(lobby::lobby),
        0x7045 => Handling::Answer(npc::select),
        0x7074 => Handling::Answer(combat::request),
        0x7046 => Handling::Locked {
            answer: npc::talk,
            refusal: npc::talk_refusal,
        },
        0x704B => Handling::Answer(npc::close),
        0x7034 => Handling::Answer(bag::operation),
        0x7060 => Handling::Answer(party::create),
        0x704C => Handling::Answer(bag::use_item),
        0x703C => Handling::Answer(storage::open),
        0x7050 | 0x7051 => Handling::Answer(progress::raise_stat),
        0x70A1 => Handling::Answer(skills::learn_skill),
        0x70A2 => Handling::Answer(skills::raise_mastery),
        0x750E => Handling::Answer(consignment::list),
        _ => return None,
    })
}
