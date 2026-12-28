//! What an apprentice puts by as it hunts, and what it and its leader make of it.
//!
//! Idea: each kill of an apprentice puts points into its savings, for a day from the first
//! one on. Once they are an hour old it may share them (0x7483): the leader gets a fifth of
//! them, and the apprentice the rest from the leader. Such a gift lasts a day as well, and
//! each kill takes some points of it, for as many percent more EXP and SP-EXP. So whoever
//! hunts gets the more out of an academy, and its leader with it
//! [F OpenVSRO, e404152d5: CGObjPC::OnGainExpInCamp, CGObjPC::OnCampBuffNoticeReq].

use packets::agent::academy::{ACADEMY_APPRENTICE, ACADEMY_GUARDIAN};
use packets::agent::academy_savings::{
    AcademyGift, AcademyGiftTime, AcademyGifts, AcademyPassRequest, AcademySavings,
    AcademySavingsTime,
};
use packets::Packet;

use super::graduate::may_graduate;
use super::roster::{academy, academy_mut, academy_of, in_the_game, player, Academies, Member};
use crate::clock::unix_now;
use crate::registrar::{KillBonus, Phases, Registrar};
use crate::tick::Stage;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.on_enter(enters);
    r.kill_bonus(by_a_kill);
    r.handle(pass_on, Phases::GAME);
    r.timer(Stage::Timers, run_down);
}

/// How many minutes savings grow, and how many a gift lasts.
const LASTS: u64 = 24 * 60;

/// How many minutes old savings must be to be shared.
const AN_HOUR: u64 = 60;

/// What a whole monster puts by, and the most a kill takes from a gift.
const PER_KILL: u32 = 10;

/// Points of a member: its savings, or a gift.
#[derive(Clone, Copy)]
pub(super) struct Points {
    /// Who gave them, by the character's id in the store. The savings are from the member
    /// itself.
    pub from: u32,
    pub left: u32,
    /// In Unix time.
    pub since: u64,
}

impl Points {
    fn new(from: u32, left: u32) -> Self {
        let since = unix_now();
        Self { from, left, since }
    }

    /// In minutes, at `now`.
    fn age(&self, now: u64) -> u64 {
        now.saturating_sub(self.since) / 60
    }

    fn minutes_left(&self, now: u64) -> u32 {
        LASTS.saturating_sub(self.age(now)) as u32
    }

    fn gift(&self) -> AcademyGift {
        AcademyGift {
            minutes_left: self.minutes_left(unix_now()),
            member_id: self.from,
            points: self.left,
        }
    }
}

/// A gift of `member_id` that is no more.
fn ended(member_id: u32) -> AcademyGift {
    AcademyGift {
        minutes_left: 0,
        member_id,
        points: 0,
    }
}

impl Member {
    fn savings(&self) -> Option<&Points> {
        self.points.iter().find(|p| p.from == self.character)
    }

    fn gifts(&self) -> impl Iterator<Item = &Points> {
        self.points.iter().filter(|p| p.from != self.character)
    }
}

/// A character is in the game. Its client is told of the points it has. A gift whose time
/// went by meanwhile is no more.
fn enters(world: &mut World, uid: u32) {
    let Some((number, place)) = academy_of(world, uid) else {
        return;
    };
    let now = unix_now();
    let member = &mut academy_mut(world, number).members[place];
    let id = member.character;
    let points = &mut member.points;
    points.retain(|p| p.from == id || p.minutes_left(now) > 0);
    let gifts: Vec<AcademyGift> = member.gifts().map(Points::gift).collect();
    let savings = member.savings().copied();
    let session = player(world, uid).session;
    if !gifts.is_empty() {
        world.send(session, Packet::AcademyGifts(AcademyGifts::Kept { gifts }));
    }
    let Some(savings) = savings else {
        return;
    };
    let points = savings.left;
    let told = match savings.minutes_left(now) {
        0 => AcademySavings::TimeOver {
            minutes_left: 0,
            points,
        },
        minutes_left => AcademySavings::Going {
            minutes_left,
            points,
        },
    };
    world.send(session, Packet::AcademySavings(told));
}

/// For [`Registrar::kill_bonus`]. A guardian has nothing of it, and an apprentice only until
/// it has the level to graduate.
fn by_a_kill(world: &mut World, uid: u32, part: f32) -> KillBonus {
    let Some((number, place)) = academy_of(world, uid) else {
        return KillBonus::default();
    };
    let member = &academy(world, number).members[place];
    if member.role == ACADEMY_GUARDIAN || may_graduate(member) {
        return KillBonus::default();
    }
    let cumulated = match member.role {
        ACADEMY_APPRENTICE => save(world, uid, part),
        _ => None,
    };
    let (percent, accumulated) = spend(world, uid);
    KillBonus {
        percent,
        cumulated,
        accumulated,
    }
}

/// The apprentice `uid` puts by `part` of what a whole monster is worth, cut off, unless the
/// time of its savings is over. How many points they have then.
fn save(world: &mut World, uid: u32, part: f32) -> Option<u32> {
    let (number, place) = academy_of(world, uid)?;
    let member = &academy(world, number).members[place];
    if member.savings().is_none() {
        let savings = Points::new(member.character, 0);
        let points = &mut academy_mut(world, number).members[place].points;
        points.push(savings);
        let begun = AcademySavings::Begun {
            minutes_left: LASTS as u32,
            points: 0,
        };
        let session = player(world, uid).session;
        world.send(session, Packet::AcademySavings(begun));
    }
    let member = &mut academy_mut(world, number).members[place];
    let id = member.character;
    let savings = member.points.iter_mut().find(|p| p.from == id)?;
    if savings.minutes_left(unix_now()) == 0 {
        return None;
    }
    savings.left += (part * PER_KILL as f32) as u32;
    Some(savings.left)
}

/// A kill of the member `uid` takes points of its oldest gift, each for one percent more.
/// How many percent, and while the member has a gift still, whose it was and what is left.
fn spend(world: &mut World, uid: u32) -> (u32, Option<(u32, u32)>) {
    let Some((number, place)) = academy_of(world, uid) else {
        return (0, None);
    };
    let now = unix_now();
    let member = &mut academy_mut(world, number).members[place];
    let id = member.character;
    let mut points = member.points.iter_mut();
    let Some(gift) = points.find(|p| p.from != id && p.minutes_left(now) > 0) else {
        return (0, None);
    };
    let taken = gift.left.min(PER_KILL);
    gift.left -= taken;
    let (from, left) = (gift.from, gift.left);
    if left == 0 {
        is_spent(world, uid, from);
    }
    let has_more = academy(world, number).members[place].gifts().count() > 0;
    (taken, has_more.then_some((from, left)))
}

/// The gift of `from` to the member `uid` is used up, or its time is over.
fn is_spent(world: &mut World, uid: u32, from: u32) {
    let Some((number, place)) = academy_of(world, uid) else {
        return;
    };
    let points = &mut academy_mut(world, number).members[place].points;
    points.retain(|p| p.from != from);
    let gifts = vec![ended(from)];
    let session = player(world, uid).session;
    world.send(session, Packet::AcademyGifts(AcademyGifts::Spent { gifts }));
}

/// 0x7483. As in the original, one that has nothing to share yet is not answered.
fn pass_on(world: &mut World, session: SessionId, _: AcademyPassRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let Some((number, place)) = academy_of(world, uid) else {
        return Ok(());
    };
    let academy = academy(world, number);
    let (member, leader) = (&academy.members[place], academy.leader().character);
    let savings = member.savings().copied();
    let Some(savings) = savings.filter(|savings| savings.age(unix_now()) >= AN_HOUR) else {
        return Ok(());
    };
    let Some((leader_uid, _)) = in_the_game(world, leader) else {
        world.send(session, Packet::AcademyGifts(AcademyGifts::LeaderAway));
        return Ok(());
    };
    let points = &mut academy_mut(world, number).members[place].points;
    points.retain(|p| p.from != savings.from);
    give(world, leader_uid, savings.from, savings.left / 5);
    world.send(session, Packet::AcademySavings(AcademySavings::Passed));
    give(world, uid, leader, savings.left * 4 / 5);
    Ok(())
}

/// The member `uid` gets `points` from the member `from`, in the place of what it still had
/// from it.
fn give(world: &mut World, uid: u32, from: u32, points: u32) {
    let Some((number, place)) = academy_of(world, uid) else {
        return;
    };
    let gift = Points::new(from, points);
    let points = &mut academy_mut(world, number).members[place].points;
    points.retain(|p| p.from != from);
    points.push(gift);
    let gifts = vec![gift.gift()];
    let session = player(world, uid).session;
    world.send(session, Packet::AcademyGifts(AcademyGifts::Given { gifts }));
}

/// The member `uid` has another level. An apprentice that may graduate by it has no points
/// any more [F OpenVSRO, e404152d5: CGObjPC::SetLevel].
pub(super) fn has_risen(world: &mut World, uid: u32) {
    let Some((number, place)) = academy_of(world, uid) else {
        return;
    };
    let member = &academy(world, number).members[place];
    if member.role != ACADEMY_APPRENTICE || !may_graduate(member) {
        return;
    }
    let (saved, gifts) = (member.savings().is_some(), member.gifts());
    let gifts: Vec<AcademyGift> = gifts.map(|gift| ended(gift.from)).collect();
    academy_mut(world, number).members[place].points.clear();
    let session = player(world, uid).session;
    if saved {
        let outgrown = AcademySavings::Outgrown;
        world.send(session, Packet::AcademySavings(outgrown));
    }
    if !gifts.is_empty() {
        let outgrown = AcademyGifts::Outgrown { gifts };
        world.send(session, Packet::AcademyGifts(outgrown));
    }
}

/// Once a minute, the members in the game hear how long their points last.
fn run_down(world: &mut World) {
    let minute = unix_now() / 60;
    let last = &mut world.state_mut::<Academies>().minute;
    if std::mem::replace(last, minute) != minute {
        tell_times(world, minute * 60);
    }
}

/// The members in the game hear how long their points last at `now`, on every tenth minute
/// and in the last ten, as in the original
/// [F OpenVSRO, e404152d5: CGObjPC::NotifyTrainingCampExpBuff].
pub(super) fn tell_times(world: &mut World, now: u64) {
    let members: Vec<u32> = world.players().map(|(uid, _)| uid).collect();
    for uid in members {
        let Some((number, place)) = academy_of(world, uid) else {
            continue;
        };
        let member = &academy(world, number).members[place];
        let (id, points) = (member.character, member.points.clone());
        let session = player(world, uid).session;
        for points in points {
            let (minutes_left, member_id) = (points.minutes_left(now), points.from);
            let packet = match minutes_left {
                0 if member_id != id => {
                    is_spent(world, uid, member_id);
                    continue;
                }
                // Told once: the savings stay where they are.
                0 if points.age(now) == LASTS => {
                    let points = points.left;
                    Packet::AcademySavings(AcademySavings::TimeOver {
                        minutes_left,
                        points,
                    })
                }
                0 => continue,
                11.. if minutes_left % 10 != 0 => continue,
                _ if member_id == id => {
                    Packet::AcademySavingsTime(AcademySavingsTime { minutes_left })
                }
                _ => Packet::AcademyGiftTime(AcademyGiftTime {
                    minutes_left,
                    member_id,
                }),
            };
            world.send(session, packet);
        }
    }
}
