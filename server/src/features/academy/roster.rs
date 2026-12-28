//! Who is in which academy. The members in the game are told of every change.

use std::collections::BTreeMap;

use packets::agent::academy::{
    Academy as Record, AcademyDate, AcademyEntry, AcademyMember, AcademyPlace, AcademyUpdate,
    ACADEMY_APPRENTICE, ACADEMY_GUARDIAN, ACADEMY_LEADER,
};
use packets::Packet;

use super::codes::{APPRENTICES_FULL, GUARDIANS_FULL};
use super::honor::{self, Ranking};
use super::penalty::DAY;
use super::presence;
use super::savings::Points;
use crate::clock::{civil_time, unix_now};
use crate::persist::tables::Known;
use crate::persist::Kept;
use crate::registrar::{Group, Registrar};
use crate::sight;
use crate::store::{Character, Position};
use crate::world::{Player, SessionId, World, WORLD_AND_LAYER};

pub(super) fn register(r: &mut Registrar) {
    let steps = &[
        include_str!("migrations/0001_academies.sql"),
        include_str!("migrations/0002_graduation.sql"),
        include_str!("migrations/0003_savings.sql"),
    ];
    r.persist::<Academies>("academy", steps);
    r.member_class(Group::Academy, class);
}

/// The academies by their number.
pub(super) struct Academies {
    pub open: Kept<Academy>,
    /// The number of each member's academy, by the character's id in the store.
    pub of: BTreeMap<u32, u32>,
    /// How the last academy of a character ended for it whose client loaded a place then,
    /// by the character's id in the store ([`missed`]). Not stored.
    pub missed: BTreeMap<u32, AcademyUpdate>,
    /// The last minute in which the members heard how long their points last
    /// ([`super::savings`]), in Unix time. Not stored.
    pub minute: u64,
    /// Not stored.
    pub ranking: Ranking,
}

#[derive(Clone)]
pub(super) struct Academy {
    /// In Unix time.
    pub founded: u64,
    /// The notice's title and its text.
    pub title: String,
    pub notice: String,
    /// How many apprentices have graduated.
    pub graduates: u32,
    /// The points for what they thought of it, added up ([`super::graduate`]).
    pub rating: i32,
    pub members: Vec<Member>,
}

#[derive(Clone)]
pub(super) struct Member {
    /// The character's id in the store.
    pub character: u32,
    pub who: Known,
    /// [`AcademyMember::role`].
    pub role: u8,
    pub joined_at_level: u8,
    /// In Unix time.
    pub joined: u64,
    /// What the leader and the guardians get for a graduate.
    pub honor_points: u32,
    /// Its savings, and what others gave it.
    pub points: Vec<Points>,
    pub is_offline: bool,
    /// Where the others were last told that it is, since the server started.
    pub position: Option<Position>,
}

/// The number of the academy the character `uid` is in, and its place in it.
pub(super) fn academy_of(world: &World, uid: u32) -> Option<(u32, usize)> {
    place_of(world, world.player(uid)?.character.id)
}

/// [`academy_of`] by the character's id in the store: it need not be in the game.
fn place_of(world: &World, character: u32) -> Option<(u32, usize)> {
    let number = *world.state::<Academies>().of.get(&character)?;
    let mut members = academy(world, number).members.iter();
    let place = members.position(|m| m.character == character)?;
    Some((number, place))
}

/// For [`Registrar::member_class`]. A guardian counts as the leader does
/// [F OpenVSRO, e404152d5: CPSCharacterSelect::OnDeleteClicked].
fn class(world: &World, character: u32) -> u8 {
    match place_of(world, character) {
        None => 0,
        Some((number, place)) => match academy(world, number).members[place].role {
            ACADEMY_APPRENTICE => 1,
            _ => 2,
        },
    }
}

/// The academy with the number `number`, which [`academy_of`] gave.
pub(super) fn academy(world: &World, number: u32) -> &Academy {
    let open = &world.state::<Academies>().open;
    open.get(number).expect("the academy is open")
}

pub(super) fn academy_mut(world: &mut World, number: u32) -> &mut Academy {
    let open = &mut world.state_mut::<Academies>().open;
    open.get_mut(number).expect("the academy is open")
}

/// The character `uid` founds an academy and leads it; the academy's number.
pub(super) fn found(world: &mut World, uid: u32) -> u32 {
    let character = &player(world, uid).character;
    let mut leader = Member::new(character, ACADEMY_LEADER);
    leader.is_offline = false;
    leader.position = Some(character.position);
    let number = world.next_number("academy");
    let academies = world.state_mut::<Academies>();
    academies.of.insert(leader.character, number);
    let academy = Academy {
        founded: leader.joined,
        title: String::new(),
        notice: String::new(),
        graduates: 0,
        rating: 0,
        members: vec![leader],
    };
    academies.open.insert(number, academy);
    number
}

/// The character `uid` becomes a member of the academy `number`, as what its level makes
/// it. First the others hear of one that is not in the game, and the member gets the whole
/// academy; then all hear that it is there
/// [F OpenVSRO, e404152d5: CTrainingCampManager::OnAddMember].
pub(super) fn join(world: &mut World, number: u32, uid: u32) {
    let (session, character) = {
        let player = player(world, uid);
        (player.session, &player.character)
    };
    let member = Member::new(character, role_at(character.level));
    let joined = AcademyUpdate::Joined {
        member: member.record(number, String::new()),
    };
    tell(world, number, joined);
    let academies = world.state_mut::<Academies>();
    academies.of.insert(member.character, number);
    academy_mut(world, number).members.push(member);
    presence::is_at(world, uid);
    let entry = AcademyEntry {
        result: 1,
        academy: Some(record(world, number)),
        error_code: None,
    };
    let entered = AcademyUpdate::Entered { entry };
    world.send(session, Packet::AcademyUpdate(entered));
    presence::comes_in(world, uid);
}

/// The member at `place` of the academy `number` goes, and what it gave the others of its
/// savings with it, as their clients know. All hear `how`, the member too
/// [F OpenVSRO, e404152d5: CTrainingCamp::OnMemberDeleted].
pub(super) fn leave(world: &mut World, number: u32, place: usize, how: AcademyUpdate) -> Member {
    tell(world, number, how.clone());
    let members = &mut academy_mut(world, number).members;
    let member = members.remove(place);
    for other in members {
        other.points.retain(|p| p.from != member.character);
    }
    let_go(world, &member, how);
    member
}

/// The academy `number` is no more, and all its members hear it, once
/// [F OpenVSRO, e404152d5: CTrainingCamp::NotifyDisbanded].
pub(super) fn disband(world: &mut World, number: u32) {
    tell(world, number, AcademyUpdate::Disbanded);
    let academy = world.state_mut::<Academies>().open.remove(number);
    for member in academy.expect("the academy is open").members {
        let_go(world, &member, AcademyUpdate::Disbanded);
    }
}

/// `member` is in no academy any more. `how` was told to the members in the game; one that
/// teleports takes no frame, and gets it when it is back.
fn let_go(world: &mut World, member: &Member, how: AcademyUpdate) {
    let character = member.character;
    let loads = !member.is_offline && in_the_game(world, character).is_none();
    let academies = world.state_mut::<Academies>();
    academies.of.remove(&character);
    if loads {
        academies.missed.insert(character, how);
    }
}

/// How the character lost its academy while its client loaded a place, if it did. It is
/// given once.
pub(super) fn missed(world: &mut World, character: u32) -> Option<AcademyUpdate> {
    world.state_mut::<Academies>().missed.remove(&character)
}

/// The sessions of the members that are in the game. The client of one that teleports takes
/// no frame, and is sent the whole academy when it is back.
pub(super) fn present(world: &World, number: u32) -> Vec<SessionId> {
    let of = &world.state::<Academies>().of;
    let members = world
        .players()
        .filter(|(_, p)| of.get(&p.character.id) == Some(&number));
    members.map(|(_, player)| player.session).collect()
}

/// Sends `update` to the members that are in the game.
pub(super) fn tell(world: &mut World, number: u32, update: AcademyUpdate) {
    let sessions = present(world, number);
    world.broadcast(&sessions, Packet::AcademyUpdate(update));
}

pub(super) fn player(world: &World, uid: u32) -> &Player {
    let player = world.player(uid);
    player.expect("a character in the game has a player")
}

/// The unique id of the character and its player, if it is in the game.
pub(super) fn in_the_game(world: &World, character: u32) -> Option<(u32, &Player)> {
    let mut players = world.players();
    players.find(|(_, player)| player.character.id == character)
}

/// The whole academy as the wire has it.
pub(super) fn record(world: &World, number: u32) -> Record {
    let academy = academy(world, number);
    let member = |m: &Member| {
        let name = in_the_game(world, m.character).map(|(uid, _)| shown_name(world, uid));
        m.record(number, name.unwrap_or_default())
    };
    Record {
        academy_id: number,
        founded: date(academy.founded),
        honor_rank: honor::rank_of(world, number),
        notice_title: academy.title.clone(),
        notice: academy.notice.clone(),
        members: academy.members.iter().map(member).collect(),
    }
}

/// What the others see over the head of the character `uid`: in the suit of a job its
/// alias. The map of a client finds a member in sight by it.
pub(super) fn shown_name(world: &World, uid: u32) -> String {
    let shown = sight::character(world, uid, player(world, uid));
    shown.name.unwrap_or_default()
}

/// How many guardians and apprentices an academy has room for.
const GUARDIANS: usize = 2;
const APPRENTICES: usize = 5;

/// The lowest level of a guardian. An apprentice stays one when it gets there.
const GUARDIAN_LEVEL: u8 = 40;

/// The role of a character of `level` that joins.
pub(super) fn role_at(level: u8) -> u8 {
    if level < GUARDIAN_LEVEL {
        ACADEMY_APPRENTICE
    } else {
        ACADEMY_GUARDIAN
    }
}

impl Academy {
    /// Whether one more may come in as `role`, or the code of an academy that is full.
    pub fn room_for(&self, role: u8) -> Result<(), u16> {
        let (room, full) = match role {
            ACADEMY_GUARDIAN => (GUARDIANS, GUARDIANS_FULL),
            _ => (APPRENTICES, APPRENTICES_FULL),
        };
        (self.count(role) < room).then_some(()).ok_or(full)
    }

    /// How many members have the role `role`.
    pub fn count(&self, role: u8) -> usize {
        self.members.iter().filter(|m| m.role == role).count()
    }

    pub fn leader(&self) -> &Member {
        let mut members = self.members.iter();
        let leader = members.find(|member| member.is_leader());
        leader.expect("an academy has a leader")
    }
}

impl Member {
    /// The character as a new member that is not in the game.
    fn new(character: &Character, role: u8) -> Self {
        Self {
            character: character.id,
            who: Known::of(character),
            role,
            joined_at_level: character.level,
            joined: unix_now(),
            honor_points: 0,
            points: Vec::new(),
            is_offline: true,
            position: None,
        }
    }

    pub fn is_leader(&self) -> bool {
        self.role == ACADEMY_LEADER
    }

    /// Whether it came less than a day ago.
    pub fn is_new(&self) -> bool {
        unix_now() < self.joined + DAY
    }

    /// `shown_name` is [`shown_name`], empty if it is not in the game.
    fn record(&self, academy_id: u32, shown_name: String) -> AcademyMember {
        AcademyMember {
            academy_id,
            member_id: self.character,
            ref_id: self.who.ref_id,
            name: self.who.name.clone(),
            role: self.role,
            joined_at_level: self.joined_at_level,
            joined: date(self.joined),
            level: self.who.level,
            highest_level: self.who.max_level,
            honor_points: self.honor_points,
            offline: self.is_offline,
            place: self.position.map(place).unwrap_or_default(),
            shown_name,
        }
    }
}

/// Truncated, in a dungeon to the low 16 bits too
/// [F OpenVSRO, e404152d5: CTrainingCamp::OnMemberMoved].
pub(super) fn place(at: Position) -> AcademyPlace {
    let [x, y, z] = [at.x, at.y, at.z].map(|value| value as i32 as i16);
    AcademyPlace {
        world: WORLD_AND_LAYER,
        region: at.region,
        x,
        y,
        z,
    }
}

fn date(unix_seconds: u64) -> AcademyDate {
    let [year, month, day, hour, minute, second] = civil_time(unix_seconds).map(|part| part as u16);
    AcademyDate {
        year,
        month,
        day,
        hour,
        minute,
        second,
        fraction: 0,
    }
}
