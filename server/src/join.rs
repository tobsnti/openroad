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

use std::slice;
use std::time::{SystemTime, UNIX_EPOCH};

use bytes::BytesMut;
use packets::agent::character_data::{
    write_character_info, write_item_section, CharacterStats, CollectionBook, EntityMovement,
    EntityState, EquipmentData, InventoryItem, ItemClass, ItemClassResolver, ItemTypeData, JobInfo,
    KnownSkill, Mastery, MissingSection, ParsedCharacterData, ParsedCharacterInfo, PlayerExtras,
    RentInfo, COS_STATE_NEVER_SUMMONED,
};
use packets::agent::prelude::{
    CelestialPosition, CharacterDataBegin, CharacterDataBody, CharacterDataEnd,
    CharacterJoinResponse,
};
use packets::Packet;

use crate::clock::{game_time, server_time};
use crate::death;
use crate::progress;
use crate::refdata::{CharacterRef, RefData};
use crate::sight;
use crate::store::{AccountId, Character, Item};
use crate::world::{Event, Phase, Player, Reason, SessionId, World};

/// The client words 0x40D as "Invalid character name." [V original handler];
/// it has no text for a character of another account.
const NOT_THE_ACCOUNTS: u16 = 0x40D;
/// "Login failed" with the code appended [V original handler].
const LOGIN_FAILED: u16 = 0x415;

/// 0x7001.
pub(crate) fn join(world: &mut World, session: SessionId, packet: Packet) -> Result<(), Reason> {
    let Packet::CharacterJoinRequest(request) = packet else {
        unreachable!("0x7001 decodes to CharacterJoinRequest");
    };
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
    let worn = character.equipment.iter().chain(&character.avatar);
    let worn = worn.map(|(_, ref_id)| *ref_id);
    let carried = character.bag.iter().map(|item| item.ref_id);
    report_unknown(world, session, worn.chain(carried));
    let joined = CharacterJoinResponse {
        result: 1,
        error: None,
    };
    world.send(session, Packet::CharacterJoinResponse(joined));
    load(world, session, account, character, speeds, false);
    Ok(())
}

/// The character comes into the world under a new unique id, and its client is
/// sent its record; it then loads the world and says so with 0x3012. The join
/// and a teleport end here, a teleport `rising` from death among them
/// ([`crate::death`]).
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
pub(crate) fn game_ready(world: &mut World, session: SessionId, _: Packet) -> Result<(), Reason> {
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

/// An item worn, in the bag or in the storage: no rent, then what a client
/// reads for its class. The store keeps its ref and its count, so the rest is
/// that of a new item of its kind:
/// - Equipment as the vSRO server sends it (2751 worn items in 240 records)
///   [V capture, peer vSRO]: plus 0, variance 0 and no magic options (most),
///   the durability its itemdata starts it with, and the two binding lists
///   empty (all).
/// - A stack has its count [V original handler], a stone assimilation 0 and a
///   card no options [U].
/// - A pet's scroll was never summoned ([`COS_STATE_NEVER_SUMMONED`]).
/// - A transformation scroll has no monster and a magic cube no elixirs [U].
///
/// `None` for an item the user's itemdata lacks ([`report_unknown`]): the
/// client could not tell where its record ends.
pub(crate) fn held_item(item: &Item, refdata: &RefData) -> Option<InventoryItem> {
    let data = match refdata.items().item_class(item.ref_id) {
        ItemClass::Equipment => ItemTypeData::Equipment(EquipmentData {
            opt_level: 0,
            variance: 0,
            durability: refdata.new_durability(item.ref_id),
            mag_params: Vec::new(),
            socket_tag: 1,
            sockets: Vec::new(),
            elixir_tag: 2,
            adv_elixirs: Vec::new(),
        }),
        ItemClass::Container { tid3: 1, .. } => ItemTypeData::CosPet {
            state: COS_STATE_NEVER_SUMMONED,
            cos_ref_id: None,
            name: None,
            rent_seconds: None,
            unk: None,
        },
        ItemClass::Container { tid3: 2, .. } => ItemTypeData::TransformScroll { mask_ref_id: 0 },
        ItemClass::Container { tid3: 3, .. } => ItemTypeData::MagicCube { elixir_count: 0 },
        ItemClass::Container { .. } => ItemTypeData::Unknown,
        ItemClass::Expendable { tid3, tid4 } => ItemTypeData::Expendable {
            stack_count: item.count,
            assimilation_prob: (tid3 == 11 && matches!(tid4, 1 | 2)).then_some(0),
            mag_params: Vec::new(),
        },
        ItemClass::Unknown => return None,
    };
    Some(InventoryItem {
        slot: item.slot,
        rent: RentInfo::default(),
        ref_id: item.ref_id,
        data,
    })
}

/// Reports the items among `held` that [`held_item`] leaves out, so that none
/// goes unnoticed: they stay where they are stored.
pub(crate) fn report_unknown(
    world: &mut World,
    session: SessionId,
    held: impl Iterator<Item = u32>,
) {
    for ref_id in held {
        if world.refdata().items().item_class(ref_id) == ItemClass::Unknown {
            world.report(Event::UnknownItem { session, ref_id });
        }
    }
}

/// Reports that `section` cannot be written, and which of its `items` have data
/// that does not fit their class.
pub(crate) fn report_unwritable<'a>(
    world: &mut World,
    session: SessionId,
    section: &'static str,
    items: impl Iterator<Item = &'a InventoryItem>,
) {
    let classes = world.refdata().items();
    let fits = |item| write_item_section(&mut BytesMut::new(), 0, slice::from_ref(item), classes);
    let unfit = items.filter(|item| fits(*item).is_none());
    let items = unfit
        .map(|item| (item.ref_id, classes.item_class(item.ref_id)))
        .collect();
    world.report(Event::Unwritable {
        session,
        section,
        items,
    });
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
            .filter_map(|(slot, ref_id)| {
                let one = Item {
                    slot,
                    ref_id,
                    count: 1,
                };
                held_item(&one, refdata)
            })
            .collect()
    };
    ParsedCharacterInfo {
        stats: Some(stats),
        inventory_size: Some(c.inventory_size),
        inventory: Some(
            worn(&c.equipment)
                .into_iter()
                .chain(c.bag.iter().filter_map(|item| held_item(item, refdata)))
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

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use super::*;
    use crate::store::MemoryStore;

    fn item(ref_id: u32) -> Item {
        Item {
            slot: 13,
            ref_id,
            count: 1,
        }
    }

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

    /// A flute written as a stack, as it once was, is named with its class.
    #[test]
    fn the_report_names_the_items_that_do_not_fit() {
        let mut refdata = RefData::default();
        for (ref_id, tid2) in [("4", "3"), ("7488", "2")] {
            let mut row = vec!["0"; 60];
            (row[1], row[9], row[10], row[11], row[12]) = (ref_id, "3", tid2, "1", "1");
            refdata.add_items(&row.join("\t"));
        }
        let potion = held_item(&item(4), &refdata).expect("a known class");
        let flute = InventoryItem {
            ref_id: 7488,
            ..potion.clone()
        };
        let mut world = World::new(Arc::new(MemoryStore::default()), refdata);
        let s = world.connect();
        report_unwritable(&mut world, s, "storage", [potion, flute].iter());
        let unwritable = Event::Unwritable {
            session: s,
            section: "storage",
            items: vec![(7488, ItemClass::Container { tid3: 1, tid4: 1 })],
        };
        assert_eq!(world.take_events(), [unwritable]);
    }

    /// Whatever an NPC sells or a monster will drop can be carried into the
    /// game: every item of the user's itemdata has a record.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn every_item_of_the_user_has_a_record() {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
        let refdata = RefData::load(Path::new(&dir)).unwrap();
        let classes = refdata.items();
        assert!(classes.0.len() > 10_000, "{} items", classes.0.len());
        for id in classes.0.keys() {
            let ref_id = u32::try_from(*id).unwrap();
            let written = held_item(&item(ref_id), &refdata)
                .and_then(|item| write_item_section(&mut BytesMut::new(), 109, &[item], classes));
            assert!(
                written.is_some(),
                "{ref_id}: {:?}",
                classes.item_class(ref_id)
            );
        }
    }
}
