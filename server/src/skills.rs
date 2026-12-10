//! What skill points buy: a mastery's next level (0x70A2), by the rules of
//! the original server as the re-team read them in its GameServer
//! [V original server] (studio decision 0025 E4).

use packets::agent::ingame::{CharacterPointsUpdate, MasteryLearnResponse};
use packets::Packet;

use crate::world::{Phase, Reason, SessionId, World};

/// The original's refusals of a mastery level [V original server].
const NO_SUCH_MASTERY: u16 = 0x3801;
const SP_SHORT_FOR_MASTERY: u16 = 0x3802;
const ABOVE_THE_LEVEL: u16 = 0x3804;
const ABOVE_THE_TOTAL: u16 = 0x3805;

/// The most all masteries of a Chinese character may add up to
/// [V original server]. The user's data has only Chinese player models (26 of
/// 26, country 0), so the European cap (240, and twice the level) is not here.
const MASTERY_TOTAL: u32 = 330;

/// 0x70A2: one more level for a mastery of the character's. It must not pass
/// the character's level nor the total, and it costs leveldata column 2 of the
/// new level [F aegiscore, 076c63663]. On success the client hears its SP left
/// (0x304E 2), then `01` with the mastery and its new level. The original
/// client asks for one level (7 of 7) [V capture, peer original client]; a
/// request for more is refused unread, because the original raises one level
/// for it and takes the SP of all [V original server].
pub(crate) fn raise_mastery(
    world: &mut World,
    session: SessionId,
    packet: Packet,
) -> Result<(), Reason> {
    let Packet::MasteryLearnRequest(request) = packet else {
        unreachable!("0x70A2 decodes to MasteryLearnRequest");
    };
    let Some(Phase::Game { uid, .. }) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    if request.amount != 1 {
        return Err(Reason::NotHandled);
    }
    let c = &world
        .player(uid)
        .expect("a character in the game has a player")
        .character;
    let id = request.mastery_id;
    let total: u32 = c.masteries.iter().map(|(_, level)| u32::from(*level)).sum();
    let raised = match c.masteries.iter().find(|(m, _)| *m == id) {
        None => Err(NO_SUCH_MASTERY),
        Some(_) if total + 1 > MASTERY_TOTAL => Err(ABOVE_THE_TOTAL),
        Some((_, level)) if *level >= c.level => Err(ABOVE_THE_LEVEL),
        Some((_, level)) => {
            let next = level + 1;
            match world.refdata().levels().mastery_sp_cost(next) {
                Some(cost) if cost <= c.skill_points => Ok((next, cost)),
                _ => Err(SP_SHORT_FOR_MASTERY),
            }
        }
    };
    let answer = match raised {
        Ok((new_level, cost)) => {
            let c = &mut world
                .player_mut(uid)
                .expect("a character in the game has a player")
                .character;
            c.skill_points -= cost;
            if let Some(mastery) = c.masteries.iter_mut().find(|(m, _)| *m == id) {
                mastery.1 = new_level;
            }
            let sp = CharacterPointsUpdate::Sp {
                amount: c.skill_points,
                display: 0,
            };
            world.send(session, Packet::CharacterPointsUpdate(sp));
            MasteryLearnResponse::Success {
                mastery_id: id,
                new_level,
            }
        }
        Err(code) => MasteryLearnResponse::Failure(code),
    };
    world.send(session, Packet::MasteryLearnResponse(answer));
    Ok(())
}
