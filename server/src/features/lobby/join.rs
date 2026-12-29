//! From the lobby into the world. 0x7001 names a character of the account. The
//! answer is 0xB001; then the character comes into the world
//! ([`travel::load`]).

use packets::agent::prelude::{CharacterJoinRequest, CharacterJoinResponse};
use packets::Packet;

use super::{deletion, NO_SUCH_CHARACTER};
use crate::blue;
use crate::features::travel::api as travel;
use crate::held::report_unknown;
use crate::values;
use crate::world::{Event, Phase, Reason, SessionId, World};

const DELETED: u16 = 0x402;
/// "Login failed" with the code appended [V original handler].
const LOGIN_FAILED: u16 = 0x415;

/// 0x7001.
pub(super) fn join(
    world: &mut World,
    session: SessionId,
    request: CharacterJoinRequest,
) -> Result<(), Reason> {
    let Some(Phase::Lobby(account)) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    let named = world
        .characters(session)
        .find(|c| c.name == request.character_name)
        .cloned();
    let Some(mut character) = named else {
        refuse(world, session, NO_SUCH_CHARACTER);
        return Ok(());
    };
    if deletion::is_deleted(world, character.id) {
        refuse(world, session, DELETED);
        return Ok(());
    }
    let Some(speeds) = world.refdata().character(character.ref_id) else {
        let ref_id = character.ref_id;
        world.report(Event::NoRefData { session, ref_id });
        refuse(world, session, LOGIN_FAILED);
        return Ok(());
    };
    // A stored HP or MP above the maximum, as the bench's 1000 at level 10,
    // enters as the maximum (decision 0025 E2), and none, as of who left dead,
    // as 40 % of it [F OpenVSRO, e404152d5]. No buff runs yet.
    let boosts = blue::boosts(&character.equipment, world.refdata());
    let (max_hp, max_mp) = values::maxima(&character, &boosts);
    let enters_with = |stored: u32, max: u32| match stored {
        0 => max * 40 / 100,
        _ => max.min(stored),
    };
    character.hp = enters_with(character.hp, max_hp);
    character.mp = enters_with(character.mp, max_mp);
    let worn = character.equipment.iter().map(|item| item.ref_id);
    let avatar = character.avatar.iter().map(|item| item.ref_id);
    let carried = character.bag.iter().map(|item| item.ref_id);
    report_unknown(world, session, worn.chain(avatar).chain(carried));
    let joined = CharacterJoinResponse {
        result: 1,
        error: None,
    };
    world.send(session, Packet::CharacterJoinResponse(joined));
    travel::load(world, session, account, character, speeds);
    Ok(())
}

/// The original ends the session of whom it refuses [F OpenVSRO, e404152d5].
fn refuse(world: &mut World, session: SessionId, code: u16) {
    let refused = CharacterJoinResponse {
        result: 2,
        error: Some(code),
    };
    world.send(session, Packet::CharacterJoinResponse(refused));
    world.enter(session, Phase::Closed);
}
