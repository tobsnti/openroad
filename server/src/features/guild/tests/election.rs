//! Another master for a guild whose own stays away. The members are Hero, the master, Kiro and
//! Rin, and have the ids 1 to 3. The number of an election is that of the guild, 1.

use packets::agent::guild_leadership::{
    GuildElectionParticipateRequest, GuildElectionStartRequest, GuildElectionVoteRequest, NO_CHOICE,
};

use super::master::hand_over;
use super::members::leave;
use super::*;
use crate::clock::unix_now;
use crate::features::guild::election::{DAY, MASTER_AWAY, MEMBER_AWAY};
use crate::features::testing::{enter, steps};
use crate::tick::STEPS_PER_SECOND;

/// 0x7105 from `session`.
fn begin(world: &mut World, session: SessionId, npc: u32) {
    let request = GuildElectionStartRequest { npc_unique_id: npc };
    send(world, session, request);
}

/// 0x7106 from `session`.
fn look_up(world: &mut World, session: SessionId, election_id: u32) {
    send(
        world,
        session,
        GuildElectionParticipateRequest { election_id },
    );
}

/// 0x7107 from `session`, for who stands at this place of the list.
fn vote(world: &mut World, session: SessionId, npc: u32, (election_id, choice): (u32, u8)) {
    let request = GuildElectionVoteRequest {
        npc_unique_id: npc,
        election_id,
        choice,
    };
    send(world, session, request);
}

/// 0x3908 of this kind.
fn news(kind: u8, tail: &[u8]) -> (u16, Vec<u8>) {
    (0x3908, [&[kind, 1, 0, 0, 0][..], tail].concat())
}

/// 600,000 ms.
const TEN_MINUTES: [u8; 4] = [0xC0, 0x27, 0x09, 0];

fn began() -> (u16, Vec<u8>) {
    news(1, &[&[0][..], &TEN_MINUTES].concat())
}

/// The member went out of the game so many days ago.
fn away(world: &mut World, member: u32, days: u64) {
    let seen = &mut roster::guild_mut(world, 1).seen;
    seen.insert(member, unix_now() - days * DAY);
}

/// Hero went so many days ago. The others have selected the NPC.
fn without_master(days: u64) -> (World, [(SessionId, u32); 3], u32) {
    let (mut world, cast, npc) = two();
    let [(hero, _), (kiro, _), (rin, rin_uid)] = cast;
    invite(&mut world, hero, rin_uid);
    answer(&mut world, rin, &[1, 1]);
    world.disconnect(hero);
    away(&mut world, 1, days);
    for session in [kiro, rin] {
        select(&mut world, session, npc);
    }
    drop_frames(&mut world, &cast[1..]);
    (world, cast, npc)
}

/// Kiro votes for itself and then for Rin, which is half of the two on the list. With its own
/// vote Rin has all.
#[test]
fn the_members_elect_another_master() {
    let (mut world, [_, (kiro, _), (rin, _)], npc) = without_master(MASTER_AWAY);
    begin(&mut world, kiro, npc);
    assert_eq!(told(&mut world, kiro), [began(), (0xB105, vec![1])]);
    assert_eq!(told(&mut world, rin), [began()]);

    vote(&mut world, kiro, npc, (1, 0));
    vote(&mut world, kiro, npc, (1, 1));
    let votes = [news(4, &[NO_CHOICE, 0, 1]), news(4, &[0, 1, 1])];
    assert_eq!(told(&mut world, kiro), votes);
    assert_eq!(told(&mut world, rin), votes);
    look_up(&mut world, rin, 1);
    let head = [&[1, 1, 0, 0, 0][..], &TEN_MINUTES].concat();
    let list = [&head[..], &[2, 2, 0, 0, 0, 0, 3, 0, 0, 0, 1]].concat();
    assert_eq!(told(&mut world, rin), [(0xB106, list)]);

    vote(&mut world, rin, npc, (1, 1));
    let mut roles = vec![22, 2, 0x54];
    roles.extend([3, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 1]);
    roles.extend([1, 0, 0, 0, 10, 0, 0, 0, 0, 0]);
    let elected = [news(3, &[1, 3, 0, 0, 0]), (0x38F5, roles)];
    assert_eq!(told(&mut world, kiro), elected);
    assert_eq!(told(&mut world, rin)[..2], elected);
    look_up(&mut world, rin, 1);
    assert_eq!(told(&mut world, rin), [(0xB106, refusal(0x5006))]);
}

/// There is no such NPC, and Rin is in no guild. Hero is in the game, went a day too late, and
/// then an election runs already.
#[test]
fn who_cannot_start_an_election_is_told_why() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], npc) = two();
    for session in [kiro, rin] {
        select(&mut world, session, npc);
    }
    let refuses = |world: &mut World, session, npc, code| {
        world.take_frames(session);
        begin(world, session, npc);
        assert_eq!(told(world, session), [(0xB105, refusal(code))]);
    };
    refuses(&mut world, kiro, 4711, 3);
    refuses(&mut world, rin, npc, 0x4C0D);
    refuses(&mut world, kiro, npc, 0x4C33);
    world.disconnect(hero);
    away(&mut world, 1, MASTER_AWAY - 1);
    refuses(&mut world, kiro, npc, 0x4C33);
    away(&mut world, 1, MASTER_AWAY);
    begin(&mut world, kiro, npc);
    refuses(&mut world, kiro, npc, 0x4C37);
}

/// Rin comes back after it was away for too long, and is told of the election with its guild. It
/// has no vote. Kiro, alone on the list, votes for nobody that is there, and in an election that
/// does not run.
#[test]
fn only_who_was_there_lately_has_a_vote() {
    let (mut world, [_, (kiro, _), (rin, _)], npc) = without_master(MASTER_AWAY);
    world.disconnect(rin);
    away(&mut world, 3, MEMBER_AWAY + 1);
    begin(&mut world, kiro, npc);
    let (rin, _) = enter(&mut world, "Rin");
    let election = [&[1, 1, 0, 0, 0, 0][..], &TEN_MINUTES].concat();
    assert!(told(&mut world, rin)[1].1.ends_with(&election));

    select(&mut world, rin, npc);
    drop_frames(&mut world, &[(kiro, 0)]);
    let tries = [
        (rin, npc, (1, 0), 0x5008),
        (kiro, npc, (1, 1), 0x5008),
        (kiro, npc, (2, 0), 0x5006),
        (kiro, 4711, (1, 0), 3),
    ];
    for (session, npc, choice, code) in tries {
        vote(&mut world, session, npc, choice);
        assert_eq!(told(&mut world, session), [(0xB107, refusal(code))]);
    }
    vote(&mut world, kiro, npc, (1, 0));
    assert!(roster::guild(&world, 1).members[1].is_master());
}

/// Neither may Hero, who is back, hand the guild over.
#[test]
fn who_is_on_the_list_stays_in_the_guild() {
    let (mut world, [_, (kiro, _), (rin, _)], npc) = without_master(MASTER_AWAY);
    begin(&mut world, kiro, npc);
    let (hero, _) = enter(&mut world, "Hero");
    drop_frames(&mut world, &[(hero, 0), (kiro, 0), (rin, 0)]);
    leave(&mut world, kiro, npc);
    assert_eq!(told(&mut world, kiro), [(0xB0F2, refusal(0x4C38))]);
    expel(&mut world, hero, "Rin");
    hand_over(&mut world, hero, npc, 3);
    let refused = [(0xB0F4, refusal(0x4C39)), (0xB103, refusal(0x4C1E))];
    assert_eq!(told(&mut world, hero), refused);
}

/// The members hear what is left of it from its second minute on.
#[test]
fn without_a_winner_the_old_master_stays() {
    let (mut world, [_, (kiro, _), (rin, _)], npc) = without_master(MASTER_AWAY);
    begin(&mut world, kiro, npc);
    told(&mut world, rin);
    let mut hears = |seconds| {
        steps(&mut world, seconds * STEPS_PER_SECOND);
        told(&mut world, rin)
    };
    assert_eq!(hears(60), []);
    assert_eq!(hears(10), [news(5, &530_000u32.to_le_bytes())]);
    let election = &mut roster::guild_mut(&mut world, 1).election;
    election.as_mut().expect("it still runs").over = 80 * STEPS_PER_SECOND;
    steps(&mut world, 10 * STEPS_PER_SECOND);
    assert_eq!(told(&mut world, rin), [news(3, &[2])]);
    assert!(roster::guild(&world, 1).members[0].is_master());
}

#[test]
fn how_long_the_master_is_away_outlives_the_server() {
    let (world, ..) = without_master(MASTER_AWAY);
    let mut world = restart(world);
    let (kiro, _) = enter(&mut world, "Kiro");
    let npc = general(&world);
    select(&mut world, kiro, npc);
    begin(&mut world, kiro, npc);
    assert_eq!(told(&mut world, kiro).pop(), Some((0xB105, vec![1])));
}
