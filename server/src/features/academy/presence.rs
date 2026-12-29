//! What a member and its academy are told while it comes and goes, rises and moves, and who
//! hears a line to the academy.

use packets::agent::academy::{AcademyData, AcademyMemberChange, AcademyUpdate};
use packets::agent::chat::chat_type;
use packets::Packet;

use super::codes::NO_ACADEMY_TO_TALK_TO;
use super::roster::{self, academy, academy_mut, academy_of, place, player, tell};
use super::savings;
use crate::registrar::Registrar;
use crate::sight::{shown_name, square};
use crate::tick::Stage;
use crate::world::{Player, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.on_enter(enters);
    r.on_leave(leaves);
    r.channel(chat_type::ACADEMY, hearers);
    r.timer(Stage::Timers, tell_changes);
}

/// A character is in the game, by its login or a teleport. The client of a member is sent
/// the whole academy each time.
fn enters(world: &mut World, uid: u32) {
    let player = player(world, uid);
    let (session, character) = (player.session, player.character.id);
    if let Some((number, _)) = academy_of(world, uid) {
        is_at(world, uid);
        let academy = roster::record(world, number);
        world.send(session, Packet::AcademyData(AcademyData { academy }));
        comes_in(world, uid);
    } else if let Some(how) = roster::missed(world, character) {
        world.send(session, Packet::AcademyUpdate(how));
    }
}

/// The member `uid` is where its character is.
pub(super) fn is_at(world: &mut World, uid: u32) {
    let position = player(world, uid).character.position;
    if let Some((number, place)) = academy_of(world, uid) {
        academy_mut(world, number).members[place].position = Some(position);
    }
}

/// The member `uid` is in the game: the others hear where, and then all, unless it was in
/// the game before, that it is. Its own client shows the notice's title then.
pub(super) fn comes_in(world: &mut World, uid: u32) {
    tell_place(world, uid);
    let Some((number, place)) = academy_of(world, uid) else {
        return;
    };
    let member = &mut academy_mut(world, number).members[place];
    let member_id = member.character;
    if std::mem::replace(&mut member.is_offline, false) {
        let change = AcademyMemberChange::Offline { offline: false };
        tell(world, number, AcademyUpdate::Member { member_id, change });
    }
}

/// A character leaves the world. A member that teleports is still in the game; of one whose
/// session ends the others hear that it is not.
fn leaves(world: &mut World, uid: u32) {
    if world.session_of(uid).is_some() {
        return;
    }
    let member_id = player(world, uid).character.id;
    roster::missed(world, member_id);
    let Some((number, place)) = academy_of(world, uid) else {
        return;
    };
    let member = &mut academy_mut(world, number).members[place];
    if std::mem::replace(&mut member.is_offline, true) {
        return;
    }
    let change = AcademyMemberChange::Offline { offline: true };
    tell(world, number, AcademyUpdate::Member { member_id, change });
}

/// Tells the academies which of their members have another level or model since the last step, and
/// the others which are in another block of 320 by 320: as often as the original tells a party
/// [F OpenVSRO, e404152d5: CGObjPC::NotifyRelations].
fn tell_changes(world: &mut World) {
    let changed = |(uid, player): (u32, &Player)| {
        let (number, place) = academy_of(world, uid)?;
        let (member, c) = (&academy(world, number).members[place], &player.character);
        let who = &member.who;
        let is_other = (who.ref_id, who.level, who.max_level) != (c.ref_id, c.level, c.max_level);
        let has_moved = member.position.map(square) != Some(square(c.position));
        (is_other || has_moved).then_some((uid, is_other, has_moved))
    };
    let changed: Vec<(u32, bool, bool)> = world.players().filter_map(changed).collect();
    for (uid, is_other, has_moved) in changed {
        if is_other {
            tell_other(world, uid);
        }
        if has_moved {
            is_at(world, uid);
            tell_place(world, uid);
        }
    }
}

/// The level first, then the highest one where it is another, and the model
/// [F OpenVSRO, e404152d5: CTrainingCamp::SendMemberChanged].
fn tell_other(world: &mut World, uid: u32) {
    let c = &player(world, uid).character;
    let (member_id, ref_id, level, highest) = (c.id, c.ref_id, c.level, c.max_level);
    let Some((number, place)) = academy_of(world, uid) else {
        return;
    };
    let who = &mut academy_mut(world, number).members[place].who;
    let was = std::mem::replace(&mut who.level, level);
    let was_highest = std::mem::replace(&mut who.max_level, highest);
    let was_model = std::mem::replace(&mut who.ref_id, ref_id);
    let level = (was != level).then_some(AcademyMemberChange::Level { level });
    let highest = AcademyMemberChange::HighestLevel { level: highest };
    let highest = (was_highest != who.max_level).then_some(highest);
    let model = (was_model != ref_id).then_some(AcademyMemberChange::Model { ref_id });
    for change in level.into_iter().chain(highest).chain(model) {
        tell(world, number, AcademyUpdate::Member { member_id, change });
    }
    savings::has_risen(world, uid);
}

/// Tells the others where the member `uid` is ([`is_at`]).
fn tell_place(world: &mut World, uid: u32) {
    let Some((number, at)) = academy_of(world, uid) else {
        return;
    };
    let member = &academy(world, number).members[at];
    let moved = AcademyUpdate::Moved {
        member_id: member.character,
        shown_name: shown_name(world, uid),
        place: member.position.map(place).unwrap_or_default(),
    };
    let mut others = roster::present(world, number);
    others.retain(|session| Some(*session) != world.session_of(uid));
    world.broadcast(&others, Packet::AcademyUpdate(moved));
}

/// Who hears a line of the character `uid` to its academy: the members that are in the game.
fn hearers(world: &World, uid: u32) -> Result<Vec<SessionId>, u16> {
    let (number, _) = academy_of(world, uid).ok_or(NO_ACADEMY_TO_TALK_TO)?;
    Ok(roster::present(world, number))
}
