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

use std::time::{SystemTime, UNIX_EPOCH};

use packets::agent::character_data::{
    write_character_info, CharacterStats, CollectionBook, EntityMovement, EntityState,
    EquipmentData, InventoryItem, ItemClass, ItemClassResolver, ItemTypeData, JobInfo, KnownSkill,
    Mastery, ParsedCharacterData, ParsedCharacterInfo, PlayerExtras, RentInfo,
};
use packets::agent::prelude::{
    CelestialPosition, CharacterDataBegin, CharacterDataBody, CharacterDataEnd,
    CharacterJoinRequest, CharacterJoinResponse, GameReady,
};
use packets::Packet;

use crate::clock::{game_time, server_time};
use crate::death;
use crate::progress;
use crate::refdata::{CharacterRef, RefData};
use crate::registrar::{Phases, Registrar};
use crate::sight;
use crate::store::{AccountId, Character, Item};
use crate::world::{Event, Phase, Player, Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(join, Phases::LOBBY);
    r.handle(game_ready, Phases::JOINING);
}

/// The client words 0x40D as "Invalid character name." [V original handler];
/// it has no text for a character of another account.
const NOT_THE_ACCOUNTS: u16 = 0x40D;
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
    let characters = world.characters(session).to_vec();
    let Some(character) = characters.iter().find(|c| c.name == request.character_name) else {
        world.send(session, refusal(NOT_THE_ACCOUNTS));
        return Ok(());
    };
    let Some(speeds) = world.refdata().character(character.ref_id) else {
        let ref_id = character.ref_id;
        world.report(Event::NoRefData { session, ref_id });
        world.send(session, refusal(LOGIN_FAILED));
        return Ok(());
    };
    // A stored HP or MP above the maximum, as the bench's 1000 at level 10,
    // enters as the maximum (decision 0025 E2).
    let mut character = character.clone();
    let (max_hp, max_mp) = progress::maxima(&character);
    (character.hp, character.mp) = (character.hp.min(max_hp), character.mp.min(max_mp));
    let joined = CharacterJoinResponse {
        result: 1,
        error: None,
    };
    world.send(session, Packet::CharacterJoinResponse(joined));
    load(world, session, account, character, speeds, false);
    Ok(())
}

/// The character record as the client reads it (0x34A5, 0x3013, 0x34A6) and
/// the in-game time (0x3020), under a new unique id; the client then loads
/// the world and says so with 0x3012. The join and a teleport end here, a
/// teleport `rising` from death among them ([`crate::death`]).
pub(crate) fn load(
    world: &mut World,
    session: SessionId,
    account: AccountId,
    character: Character,
    speeds: CharacterRef,
    rising: bool,
) {
    let uid = world.next_uid();
    let info = record(&character, uid, speeds, account, world.refdata());
    let raw = write_character_info(&info, world.refdata().items())
        .expect("the record has every section, and the bench lets only equipment be worn");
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
    let player = Player {
        session,
        character,
        walk_speed: speeds.walk_speed,
        run_speed: speeds.run_speed,
        walk: None,
        attack: None,
        queued: None,
        pickup: None,
        dead: false,
        rising,
        untouchable_until: None,
        scroll_due: None,
        logout: None,
        beat: world.steps(),
        cures: Vec::new(),
        reuse_at: [0; 2],
        criticals: Default::default(),
        blocks: Default::default(),
        cooldowns: Default::default(),
        locked_until: 0,
        buffs: Vec::new(),
    };
    world.add_player(uid, player);
    world.enter(session, Phase::Joining { account, uid });
}

/// 0x3012: the client has loaded the world.
fn game_ready(world: &mut World, session: SessionId, _: GameReady) -> Result<(), Reason> {
    let Some(Phase::Joining { account, uid }) = world.phase(session) else {
        return Err(Reason::NotHandled);
    };
    world.enter(session, Phase::Game { account, uid });
    if let Some(values) = world
        .player(uid)
        .map(|p| progress::values(&p.character, world.refdata()))
    {
        world.send(session, Packet::CharacterStatsUpdate(values));
    }
    sight::update(world, uid);
    death::arrived(world, uid);
    world.report(Event::Joined { session, uid });
    Ok(())
}

fn refusal(code: u16) -> Packet {
    let refused = CharacterJoinResponse {
        result: 2,
        error: Some(code),
    };
    Packet::CharacterJoinResponse(refused)
}

/// A worn item as a new one of its kind, as the vSRO server sends such an item
/// (2751 worn items in 240 records) [V capture, peer vSRO]: no rent (all), plus
/// 0, variance 0 and no magic options (most), the durability its itemdata
/// starts it with, and the two binding lists empty (all).
fn worn_item(slot: u8, ref_id: u32, refdata: &RefData) -> InventoryItem {
    InventoryItem {
        slot,
        rent: RentInfo::default(),
        ref_id,
        data: ItemTypeData::Equipment(EquipmentData {
            opt_level: 0,
            variance: 0,
            durability: refdata.new_durability(ref_id),
            mag_params: Vec::new(),
            socket_tag: 1,
            sockets: Vec::new(),
            elixir_tag: 2,
            adv_elixirs: Vec::new(),
        }),
    }
}

/// An item of the bag or the storage as the original reads it: equipment as a
/// new item of its kind ([`worn_item`]), anything else as a stack, no rent and
/// then its count [V original handler]. The assimilation byte of stones and
/// the options of cards are left out, as the fixture loader takes neither.
pub(crate) fn held_item(item: &Item, refdata: &RefData) -> InventoryItem {
    if refdata.items().item_class(item.ref_id) == ItemClass::Equipment {
        return worn_item(item.slot, item.ref_id, refdata);
    }
    InventoryItem {
        slot: item.slot,
        rent: RentInfo::default(),
        ref_id: item.ref_id,
        data: ItemTypeData::Expendable {
            stack_count: item.count,
            assimilation_prob: None,
            mag_params: Vec::new(),
        },
    }
}

fn record(
    c: &Character,
    uid: u32,
    speeds: CharacterRef,
    account: AccountId,
    refdata: &RefData,
) -> ParsedCharacterInfo {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let at = c.position;
    let stats = CharacterStats {
        server_time: server_time(now),
        ref_id: c.ref_id,
        scale: c.scale,
        level: c.level,
        max_level: c.max_level,
        exp: c.exp,
        skill_exp: c.skill_exp,
        gold: c.gold,
        skill_points: c.skill_points,
        stat_points: c.stat_points,
        // No berserk points, auto-invest or PK record yet.
        berserk_points: 0,
        unk_u32: 0, // 243 of 243
        hp: c.hp,
        mp: c.mp,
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
    let worn = |items: &[(u8, u32)]| -> Vec<InventoryItem> {
        let mut items = items.to_vec();
        items.sort_unstable();
        items
            .into_iter()
            .map(|(slot, ref_id)| worn_item(slot, ref_id, refdata))
            .collect()
    };
    ParsedCharacterInfo {
        stats: Some(stats),
        inventory_size: Some(c.inventory_size),
        inventory: Some(
            worn(&c.equipment)
                .into_iter()
                .chain(c.bag.iter().map(|item| held_item(item, refdata)))
                .collect(),
        ),
        avatar_inventory_size: Some(5), // 243 of 243
        avatar_items: Some(worn(&c.avatar)),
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
