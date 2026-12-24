//! From the lobby into the world.
//!
//! 0x7001 names a character of the account. The answer is 0xB001, then the
//! character record as the client reads it (0x34A5, 0x3013, 0x34A6) and the
//! in-game time (0x3020). The client then loads the world and says so with
//! 0x3012. Until then the session gets no other frame: a chat or notice frame
//! in that window crashes the original client, whose chat path reads the
//! guild window before it exists [V original handler].
//!
//! The record is built from the stored character. What the store does not
//! hold yet is set to what a character without it carries in the 243 captured
//! vSRO records [V capture, peer vSRO], each value marked where it is set.

use packets::agent::character_data::{
    write_character_info, CharacterStats, CollectionBook, EntityMovement, EntityState,
    InventoryItem, JobInfo, KnownSkill, Mastery, MissingSection, ParsedCharacterData,
    ParsedCharacterInfo, PlayerExtras,
};
use packets::agent::prelude::{
    CelestialPosition, CharacterDataBegin, CharacterDataBody, CharacterDataEnd,
    CharacterJoinRequest, CharacterJoinResponse, GameReady,
};
use packets::Packet;

use crate::clock::{game_time, server_time, unix_now};
use crate::features::berserk::api as berserk;
use crate::features::lobby::api as lobby;
use crate::held::{held_item, report_unknown, report_unwritable};
use crate::refdata::{CharacterRef, RefData};
use crate::registrar::{Phases, Registrar};
use crate::sight;
use crate::store::{AccountId, Character, Item};
use crate::values;
use crate::world::{Event, Phase, Player, Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(join, Phases::LOBBY);
    r.handle(game_ready, Phases::JOINING);
}

const DELETED: u16 = 0x402;
/// The account has no character of the name.
const NO_SUCH_CHARACTER: u16 = 0x40B;
/// "Login failed" with the code appended [V original handler].
const LOGIN_FAILED: u16 = 0x415;

/// 0x7001.
fn join(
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
    if lobby::is_deleted(world, character.id) {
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
    // enters as the maximum (decision 0025 E2).
    let (max_hp, max_mp) = values::maxima(&character);
    (character.hp, character.mp) = (character.hp.min(max_hp), character.mp.min(max_mp));
    let worn = character.equipment.iter().map(|item| item.ref_id);
    let avatar = character.avatar.iter().map(|item| item.ref_id);
    let carried = character.bag.iter().map(|item| item.ref_id);
    report_unknown(world, session, worn.chain(avatar).chain(carried));
    let joined = CharacterJoinResponse {
        result: 1,
        error: None,
    };
    world.send(session, Packet::CharacterJoinResponse(joined));
    load(world, session, account, character, speeds);
    Ok(())
}

/// The character comes into the world under a new unique id, and its client is
/// sent its record; it then loads the world and says so with 0x3012. The join
/// and a teleport end here.
pub(crate) fn load(
    world: &mut World,
    session: SessionId,
    account: AccountId,
    character: Character,
    speeds: CharacterRef,
) {
    let uid = world.next_uid();
    let points = berserk::points(world, character.id);
    let info = record(&character, points, uid, speeds, account, world.refdata());
    let player = Player {
        session,
        character,
        walk_speed: speeds.walk_speed,
        run_speed: speeds.run_speed,
        walk: None,
        dead: false,
        scroll_due: None,
        beat: world.steps(),
    };
    world.add_player(uid, player);
    world.enter(session, Phase::Joining { account, uid });
    send_record(world, session, uid, &info);
}

/// The character record as the client reads it (0x34A5, 0x3013, 0x34A6) and
/// the in-game time (0x3020). If it cannot be written, this one session ends;
/// its character is in the world already and is stored like any that leaves.
fn send_record(world: &mut World, session: SessionId, uid: u32, info: &ParsedCharacterInfo) {
    let raw = match write_character_info(info, world.refdata().items()) {
        Ok(raw) => raw,
        Err(MissingSection(section)) => {
            let items = info.inventory.iter().chain(&info.avatar_items).flatten();
            report_unwritable(world, session, section, items);
            return world.enter(session, Phase::Closed);
        }
    };
    let (day, hour, minute) = game_time(world.steps());
    world.send(session, Packet::CharacterDataBegin(CharacterDataBegin));
    world.send(
        session,
        Packet::CharacterDataBody(CharacterDataBody { raw }),
    );
    world.send(session, Packet::CharacterDataEnd(CharacterDataEnd));
    let time = CelestialPosition {
        unique_id: uid,
        day,
        hour,
        minute,
    };
    world.send(session, Packet::CelestialPosition(time));
}

/// 0x3012: the client has loaded the world.
fn game_ready(world: &mut World, session: SessionId, _: GameReady) -> Result<(), Reason> {
    let Some(Phase::Joining { account, uid }) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    world.enter(session, Phase::Game { account, uid });
    if let Some(values) = world
        .player(uid)
        .map(|p| values::packet(&p.character, world.refdata()))
    {
        world.send(session, Packet::CharacterStatsUpdate(values));
    }
    sight::update(world, uid);
    world.entered(uid);
    world.report(Event::Joined { session, uid });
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

fn record(
    c: &Character,
    berserk_points: u8,
    uid: u32,
    speeds: CharacterRef,
    account: AccountId,
    refdata: &RefData,
) -> ParsedCharacterInfo {
    let at = c.position;
    let stats = CharacterStats {
        server_time: server_time(unix_now()),
        ref_id: c.ref_id,
        scale: c.scale,
        level: c.level,
        max_level: c.max_level,
        exp: c.exp,
        skill_exp: c.skill_exp,
        gold: c.gold,
        skill_points: c.skill_points,
        stat_points: c.stat_points,
        berserk_points,
        unk_u32: 0, // 243 of 243
        hp: c.hp,
        mp: c.mp,
        // No auto-invest or PK record yet.
        auto_invest_exp: 0,
        daily_pk: 0,
        total_pk: 0,
        pk_penalty: 0,
        berserk_level: 0,
        free_pvp: 0,
    };
    let spawn = ParsedCharacterData {
        unique_id: uid,
        ref_id: c.ref_id,
        region: at.region,
        x: at.x,
        y: at.y,
        z: at.z,
        heading: at.heading,
    };
    // Standing and facing its heading: 243 of 243.
    let movement = EntityMovement {
        has_destination: false,
        move_type: 1,
        source: Some(0),
        angle: Some(at.heading),
        ..Default::default()
    };
    let state = EntityState {
        life_state: 0, // with the next three: 243 of 243
        unk: 0,
        motion_state: 0,
        body_state: 0,
        walk_speed: speeds.walk_speed,
        run_speed: speeds.run_speed,
        hwan_speed: 100.0, // 243 of 243; no characterdata column is known for it
        buffs: Vec::new(),
    };
    // No job: 158 of 243.
    let job = JobInfo {
        job_name: String::new(),
        job_type: 0,
        job_level: 1,
        job_exp: 0,
        job_contribution: 0,
        job_reward: 0,
    };
    let extras = PlayerExtras {
        pvp_state: 0, // with the next two: 243 of 243
        transport_flag: 0,
        in_combat: 0,
        transport_id: None,
        pvp_flag: 255,  // 243 of 243
        guide_flag: 0,  // no guide seen yet [U]
        jid: account.0, // the account; the captures carry 1 to 8 [U]
        gm: false,
        activation_flag: 7, // 234 of 243, meaning unknown
        hotkeys: Vec::new(),
        auto_hp: 0,
        auto_mp: 0,
        auto_universal: 0,
        auto_potion_delay: 0,
        blocked_whispers: Vec::new(),
        unk_u32: 0x0001_0001, // 243 of 243, meaning unknown
        unk_list: Vec::new(), // 243 of 243 carry none
    };
    let masteries = c.masteries.iter();
    let shown = |mut items: Vec<Item>| -> Vec<InventoryItem> {
        items.sort_unstable_by_key(|item| item.slot);
        let items = items.iter();
        items.filter_map(|item| held_item(item, refdata)).collect()
    };
    ParsedCharacterInfo {
        stats: Some(stats),
        inventory_size: Some(c.inventory_size),
        inventory: Some(
            shown(c.equipment.clone())
                .into_iter()
                .chain(c.bag.iter().filter_map(|item| held_item(item, refdata)))
                .collect(),
        ),
        avatar_inventory_size: Some(5), // 243 of 243
        avatar_items: Some(shown(c.avatar.clone())),
        masteries: Some(
            masteries
                .map(|&(id, level)| Mastery { id, level })
                .collect(),
        ),
        // Each enabled, the value of live servers (`KnownSkill::enabled`).
        skills: Some(
            c.skills
                .iter()
                .map(|&id| KnownSkill { id, enabled: 1 })
                .collect(),
        ),
        mastery_skill_unknown: Some([0, 0]), // 243 of 243
        completed_quests: Some(Vec::new()),
        // Active quests and buffs stay out until their layout is read [U].
        active_quests: Some(Vec::new()),
        collection: Some(CollectionBook::default()), // 243 of 243 have none started
        spawn: Some(spawn),
        movement: Some(movement),
        state: Some(state),
        name: Some(c.name.clone()),
        job: Some(job),
        extras: Some(extras),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::store::MemoryStore;

    /// [`held_item`] gives every item what its class reads, so nothing causes
    /// this today. If something does, one session ends and no other.
    #[test]
    fn a_record_that_cannot_be_written_ends_only_its_session() {
        let mut world = World::new(Arc::new(MemoryStore::default()), RefData::default());
        let (s, other) = (world.connect(), world.connect());
        send_record(&mut world, s, 1, &ParsedCharacterInfo::default());
        let unwritable = Event::Unwritable {
            session: s,
            section: "stats",
            items: Vec::new(),
        };
        assert_eq!(world.take_events(), [unwritable, Event::Closed(s)]);
        assert_eq!(world.phase(s), Some(Phase::Closed));
        assert_eq!(world.phase(other), Some(Phase::Title));
    }
}
