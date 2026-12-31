//! What a character is at with an NPC: it has selected it, talks to it, or has
//! a menu of it open such as a store.
//!
//! Idea: its client asks for that, and `features/npc` answers. But others deal
//! with a character at an NPC too, as who founds a guild there, so what it is at
//! is kept here.

use std::collections::BTreeMap;

use packets::agent::prelude::CloseTalkResponse;
use packets::agent::quest::{TalkMenu, TalkMenuAnswer, TALK_FIRST_ENTRY};
use packets::Packet;

use crate::placed::{self, options, Npc};
use crate::registrar::{Phases, Registrar};
use crate::tick::Stage;
use crate::walk::distance;
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Visits>();
    r.on_leave(|world, uid| {
        world.state_mut::<Visits>().0.remove(&uid);
    });
    r.on_interrupt(interrupted);
    r.dimension("occupation", occupation);
    r.handle(answer, Phases::GAME);
    r.timer(Stage::Timers, speak);
}

/// The value the original gives a character's occupation when an NPC agrees to
/// talk about an option: 5 for a talk, 9 for the consignment, 6 for any other
/// menu such as a store, and none for the trade between the towns with who has no
/// rates for it [F OpenVSRO, e404152d5]. With the store of a warehouse keeper
/// open the vSRO server left both walks (0x7021) unanswered, as the rule of 6
/// says, and answered the six just before and after (`c2s/0x7021.log`,
/// 2026-08-17 12:02) [V capture, peer vSRO].
pub(crate) fn occupation(world: &World, uid: u32) -> u8 {
    let visit = world.state::<Visits>().0.get(&uid);
    let has_rates = |npc| {
        let trader = world.npc(npc).map_or(0, |npc| npc.ref_id);
        world.refdata().quotations_of(trader).next().is_some()
    };
    match visit.and_then(|visit| visit.talk) {
        None => 0,
        Some((npc, placed::TRADE)) if !has_rates(npc) => 0,
        Some((_, placed::TALK | 0x0A)) => TALK,
        Some((_, placed::CONSIGNMENT)) => CONSIGNMENT,
        Some(_) => MENU,
    }
}

/// The occupation while an NPC talks.
const TALK: u8 = 5;

/// The occupation while an NPC's menu is open.
pub(crate) const MENU: u8 = 6;

/// The occupation while the merchant of the consignment deals with the character.
pub(crate) const CONSIGNMENT: u8 = 9;

/// What each character began with an NPC, by its uid.
#[derive(Default)]
struct Visits(BTreeMap<u32, Visit>);

#[derive(Default)]
struct Visit {
    /// The NPC it talks to and the option its client chose: from an answered
    /// talk (0x7046) until its close (0x704B).
    talk: Option<(u32, u8)>,
    /// It selected an NPC, and no close has ended that yet.
    greeted: bool,
    /// The NPC agreed to talk and has yet to say what about.
    silent: bool,
    /// What the character can say to what the NPC said last.
    entries: Vec<Entry>,
}

/// Something a character can say to an NPC that talks to it.
pub struct Entry {
    /// The key of its text.
    text: String,
    then: fn(&mut World, u32, u32),
    about: u32,
}

impl Entry {
    /// `then` is what comes of it: it gets the character's uid and `about`, such
    /// as the number of a quest.
    pub(crate) fn new(
        text: impl Into<String>,
        then: fn(&mut World, uid: u32, about: u32),
        about: u32,
    ) -> Self {
        let text = text.into();
        Self { text, then, about }
    }
}

/// The character `uid` talks to the NPC `npc` from now on, about `option`.
pub(crate) fn begin(world: &mut World, uid: u32, npc: u32, option: u8) {
    let visit = visit(world, uid);
    visit.talk = Some((npc, option));
    visit.silent = option == placed::TALK;
    visit.entries.clear();
}

/// An NPC that agreed to talk names what there is to talk about
/// ([`Registrar::topics`]). It does so a step later, as the client has to get the
/// answer to its request (0xB046) first.
fn speak(world: &mut World) {
    let visits = world.state_mut::<Visits>().0.iter_mut();
    let silent = visits.filter_map(|(&uid, visit)| {
        std::mem::take(&mut visit.silent).then_some((uid, visit.talk?.0))
    });
    let talks: Vec<(u32, u32)> = silent.collect();
    for (uid, npc) in talks {
        let entries = world.topics(uid, npc);
        let name = world
            .npc(npc)
            .and_then(|npc| world.refdata().code_name(npc.ref_id));
        if let Some(name) = name.filter(|_| !entries.is_empty()) {
            let text = format!("SN_{name}_QS");
            say(world, uid, text, entries);
        }
    }
}

/// The NPC that talks to the character `uid` says the text with the key `text`
/// and gives it the choice of `entries`.
pub(crate) fn say(world: &mut World, uid: u32, text: String, entries: Vec<Entry>) {
    let keys = entries.iter().map(|entry| entry.text.clone()).collect();
    visit(world, uid).entries = entries;
    if let Some(session) = world.session_of(uid) {
        let menu = TalkMenu::List {
            text,
            entries: keys,
        };
        world.send(session, Packet::TalkMenu(menu));
    }
}

/// 0x30D4: which entry of the last menu ([`say`]) the character chose. A number
/// that is none of them ends the talk [F OpenVSRO, e404152d5].
fn answer(world: &mut World, session: SessionId, request: TalkMenuAnswer) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let entries = std::mem::take(&mut visit(world, uid).entries);
    if entries.is_empty() {
        return Err(Reason::NotHandled);
    }
    let number = request.answer.checked_sub(TALK_FIRST_ENTRY);
    match number.and_then(|number| entries.get(usize::from(number))) {
        Some(entry) => (entry.then)(world, uid, entry.about),
        None => dismiss(world, uid),
    }
    Ok(())
}

/// The character `uid` selected an NPC.
pub(crate) fn greet(world: &mut World, uid: u32) {
    visit(world, uid).greeted = true;
}

/// Ends what the character `uid` began with an NPC: its talk or menu, and with a
/// talk also the selection before it. After a menu that is left for the next
/// close [F OpenVSRO, e404152d5]; whether after the consignment, too, is [U].
/// Whether there was anything.
pub(crate) fn end(world: &mut World, uid: u32) -> bool {
    let occupation = occupation(world, uid);
    if let (Some((npc, _)), TALK | MENU) = (visit(world, uid).talk, occupation) {
        world.talk_ends(uid, npc);
    }
    let visit = visit(world, uid);
    let ended = occupation != 0 || visit.greeted;
    visit.talk = None;
    visit.silent = false;
    visit.entries.clear();
    visit.greeted &= occupation == MENU;
    ended
}

fn visit(world: &mut World, uid: u32) -> &mut Visit {
    world.state_mut::<Visits>().0.entry(uid).or_default()
}

/// The talk of the character `uid`, if it is in one, ends when it dies, and its
/// client is told as if that had closed it. A wish to log out leaves an open
/// menu as it is [U].
fn interrupted(world: &mut World, uid: u32) {
    let died = world.player(uid).is_some_and(|player| player.dead);
    if !died || occupation(world, uid) == 0 {
        return;
    }
    dismiss(world, uid);
}

/// Ends the talk of the character `uid` from the NPC's side: its client is told
/// as if that had closed it.
pub(crate) fn dismiss(world: &mut World, uid: u32) {
    end(world, uid);
    if let Some(session) = world.session_of(uid) {
        let closed = Packet::CloseTalkResponse(CloseTalkResponse::Success);
        world.send(session, closed);
    }
}

/// How far a character may stand from the NPC it deals with
/// [F OpenVSRO, e404152d5].
const REACH: f32 = 300.0;

// The original's codes for an NPC a character cannot deal with
// [F OpenVSRO, e404152d5].
pub(crate) const UNKNOWN: u16 = 0;
/// The one with a text, "Cannot find target".
pub(crate) const NO_NPC: u16 = 3;
const TOO_FAR: u16 = 4;
/// There is nothing between the character and the NPC.
pub(crate) const NOT_TALKING: u16 = 0x1C0D;

/// The NPC `npc`, if the character `uid` was shown it and stands near it.
pub(crate) fn near(world: &World, uid: u32, npc: u32) -> Result<&Npc, u16> {
    let player = world
        .player(uid)
        .expect("a character in the game has a player");
    if !world.knows(player.session, npc) {
        return Err(UNKNOWN);
    }
    let npc = world.npc(npc).ok_or(NO_NPC)?;
    if distance(player.character.position, npc.position) > REACH {
        return Err(TOO_FAR);
    }
    Ok(npc)
}

/// The model of the NPC `npc`, if the character `uid` may use what the NPC
/// offers as `option`, or the code of the refusal: it stands near it and has it
/// selected, a talk is not needed [F OpenVSRO, e404152d5].
pub(crate) fn counter(world: &World, uid: u32, npc: u32, option: u8) -> Result<u32, u16> {
    let ref_id = near(world, uid, npc)?.ref_id;
    let session = world.session_of(uid);
    if session.and_then(|session| world.selected(session)) != Some(npc) {
        return Err(NOT_TALKING);
    }
    let offers = options_for(world, uid, ref_id).contains(&option);
    offers.then_some(ref_id).ok_or(NO_NPC)
}

/// What an NPC of the model `ref_id` offers the character `uid`: one that does not work for it in
/// a fortress offers it nothing at all, not even a repair [F OpenVSRO, e404152d5].
pub(crate) fn options_for(world: &World, uid: u32, ref_id: u32) -> Vec<u8> {
    let mut options = options(world.refdata(), ref_id);
    if !options.iter().all(|option| world.serves(uid, *option)) {
        options.clear();
    }
    options
}

/// The NPC the character `uid` talks to, about whatever.
pub(crate) fn partner(world: &World, uid: u32) -> Option<u32> {
    let (npc, _) = world.state::<Visits>().0.get(&uid)?.talk?;
    Some(npc)
}
