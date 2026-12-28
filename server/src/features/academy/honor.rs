//! The honor of the academies: the rank each has by it, and the list of the best (0x7478) at a
//! keeper of a warehouse.
//!
//! Idea: what its graduates thought of an academy ([`super::graduate`]) counts once a night.
//! The best academies are listed then, and the place in that list makes the honor rank of an
//! academy. Both stay as they are until the next night, whatever happens meanwhile
//! [F OpenVSRO, e404152d5: CTrainingCampManager::OnQueryCompleted]. Who is listed is the rule
//! the game's own help tells (`SRO_GGW_TC_GRADE`). The rank gives the leader buffs, while it
//! has it.
//!
//! **Stated deviations:** which places have which rank is ours, as only the original's
//! database knows it [U]. A night is midnight in UTC, in the original where its server stands.
//! And each start of the server ranks the academies, in the original only the first of a day.
//! A leader has its buffs within a second, in the original at once.

use std::cmp::Reverse;

use packets::agent::academy::{
    AcademyRanking, AcademyRankingRequest, AcademyRankingResponse, AcademyUpdate, RankedAcademy,
};
use packets::Packet;

use super::codes::WRONG_NPC;
use super::roster::{academy, academy_of, tell, Academies};
use crate::clock::today;
use crate::placed::WAREHOUSE;
use crate::registrar::{Phases, Registrar};
use crate::talk::counter;
use crate::tick::Stage;
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.handle(list, Phases::GAME);
    r.timer(Stage::Timers, by_night);
    r.earned_buffs(&BUFFS, earned);
}

/// An academy that is listed has more points than these.
const TOO_FEW_POINTS: i32 = 10;

/// The last place of each honor rank, from the first rank on. Nobody is listed behind them.
const LAST_PLACES: [u32; 4] = [5, 15, 30, 50];

/// The honor rank of an academy that is not listed.
const NO_RANK: u8 = 5;

/// The skills whose buffs a leader has: that of its academy's honor rank and those of all
/// ranks behind it. SKILL_TC_COPPER_BUFF_01, SILVER, GOLD and CROWN, from the last rank on
/// [F OpenVSRO, e404152d5: CTrainingCamp::EngageHonorBuffs].
static BUFFS: [u32; 4] = [12000, 12001, 12002, 12003];

/// The best academies, as the last night left them.
#[derive(Default)]
pub(super) struct Ranking {
    /// The day of that night ([`today`]).
    pub day: u32,
    /// Each with its number, from the first place on.
    listed: Vec<(u32, RankedAcademy)>,
}

impl Ranking {
    fn rank_of(&self, number: u32) -> u8 {
        let mut listed = self.listed.iter();
        let found = listed.find(|(listed, _)| *listed == number);
        found.map_or(NO_RANK, |(_, academy)| academy.honor_rank)
    }
}

pub(super) fn rank_of(world: &World, number: u32) -> u8 {
    world.state::<Academies>().ranking.rank_of(number)
}

/// Once a day, the academies are ranked again.
fn by_night(world: &mut World) {
    if world.state::<Academies>().ranking.day != today() {
        rank(world);
    }
}

/// Ranks the academies. The members of one that has another honor rank now hear of it.
fn rank(world: &mut World) {
    let open = &world.state::<Academies>().open;
    let honored = open.iter().filter(|(_, a)| a.rating > TOO_FEW_POINTS);
    let mut best: Vec<_> = honored.map(|(n, a)| (Reverse(a.rating), n)).collect();
    best.sort_unstable();
    let [.., last] = LAST_PLACES;
    let places = (1..=last).zip(best);
    let ranking = Ranking {
        day: today(),
        listed: places
            .map(|(place, (_, number))| (number, entry(world, number, place)))
            .collect(),
    };
    let academies = world.state_mut::<Academies>();
    let before = std::mem::replace(&mut academies.ranking, ranking);
    let numbers: Vec<u32> = academies.open.iter().map(|(number, _)| number).collect();
    for number in numbers {
        let honor_rank = rank_of(world, number);
        if honor_rank != before.rank_of(number) {
            tell(world, number, AcademyUpdate::HonorRank { honor_rank });
        }
    }
}

/// The buffs that the character `uid` has of its academy ([`BUFFS`]).
fn earned(world: &World, uid: u32) -> &'static [u32] {
    let Some((number, place)) = academy_of(world, uid) else {
        return &[];
    };
    match academy(world, number).members[place].is_leader() {
        true => &BUFFS[..usize::from(NO_RANK - rank_of(world, number))],
        false => &[],
    }
}

/// The line of the academy `number` in the list.
fn entry(world: &World, number: u32, place: u32) -> RankedAcademy {
    let academy = academy(world, number);
    let leader = academy.leader();
    let better = LAST_PLACES.iter().filter(|last| **last < place);
    RankedAcademy {
        place,
        honor_rank: better.count() as u8 + 1,
        leader: leader.who.name.clone(),
        level: leader.who.level,
        highest_level: leader.who.max_level,
        graduates: academy.graduates,
        guild: world.guild_name(leader.character).to_owned(),
    }
}

/// 0x7478. Everybody may read the list.
fn list(
    world: &mut World,
    session: SessionId,
    request: AcademyRankingRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let listed = &world.state::<Academies>().ranking.listed;
    let answer = match counter(world, uid, request.npc_unique_id, WAREHOUSE) {
        Ok(_) => AcademyRankingResponse {
            result: 1,
            ranking: Some(AcademyRanking {
                academies: listed.iter().map(|(_, academy)| academy.clone()).collect(),
            }),
            error_code: None,
        },
        Err(_) => AcademyRankingResponse {
            result: 2,
            ranking: None,
            error_code: Some(WRONG_NPC),
        },
    };
    world.send(session, Packet::AcademyRankingResponse(answer));
    Ok(())
}
