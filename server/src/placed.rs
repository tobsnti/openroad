//! NPCs and gate buildings: where they stand, what their models offer and the
//! record that shows each to a client. How a click on one is answered is not
//! here but with the requests (`features/npc/`). Of an item on the ground, what
//! it is and its record are here, too.
//!
//! NPCs stand where the user's data puts them: the server places one per NPC
//! row of `npcpos.txt` when it starts. The vSRO server does the same; every NPC
//! measured in its captures stands at its `npcpos.txt` row (0x3019, refs
//! 2003-2014 in region 25000) [V capture, peer vSRO].
//!
//! The file places more than NPCs: of its 12,367 rows in the user's data,
//! 12,110 are monsters and 12 name models that are not in the client's data
//! (the user's characterdata). The original client reads a monster's record
//! with more bytes [V original handler], and what is not in the client's data
//! is not sent to it. So only NPC models (`RefData::is_npc`) are placed here;
//! monsters come from their nests (`features/monster`), and the rest is counted
//! and skipped.
//!
//! Gate buildings stand where `teleportbuilding.txt` places them, as the vSRO
//! server stood the Jangan gate (ref 2094 at 25000 / 1254, -6, 1374, 20 of 20
//! records) [V capture, peer vSRO]. Each of the user's 55 placed buildings owns
//! a teleporter (`teleportdata.txt`), whose row gives it its services
//! ([`services`]).

use packets::agent::character_data::EntityState;
use packets::agent::entity_spawn::{Interaction, SpawnKind, SpawnedEntity};
use sro_textdata::itemdata::ItemDataRow;
use sro_textdata::teleport::TeleportTable;

use crate::refdata::RefData;
use crate::sight;
use crate::store::{Item, Position};

#[derive(Clone, Debug, PartialEq)]
pub struct Npc {
    pub ref_id: u32,
    pub position: Position,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gate {
    pub ref_id: u32,
    pub position: Position,
}

/// For whom an item on the ground is kept, and how long.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Owner {
    /// The JID of the player it was dropped for: two characters of one account
    /// had the same number in their gold [V capture, peer vSRO].
    pub jid: u32,
    /// The step from which anybody may pick it up.
    pub until: u64,
}

/// What fell to the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dropped {
    /// A pile of gold: its model and how much it holds.
    Gold { ref_id: u32, amount: u32 },
    /// An item as it is in a bag. Its slot says nothing here.
    Item(Item),
}

impl Dropped {
    pub(crate) fn ref_id(&self) -> u32 {
        match self {
            Dropped::Gold { ref_id, .. } => *ref_id,
            Dropped::Item(item) => item.ref_id,
        }
    }
}

/// An item on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundItem {
    pub what: Dropped,
    pub position: Position,
    /// `None` once anybody may pick it up.
    pub owner: Option<Owner>,
    /// The monster or the character that dropped it.
    pub dropper: u32,
    /// The step it goes at.
    pub decays: u64,
}

/// What a click on these NPCs offers besides their teleport services, as the
/// vSRO server sends it in the NPC's spawn and in its selection (0xB045)
/// [V capture, peer vSRO]. The original gives them by the NPC's code name, except
/// for 02, the talk, which its quests and events add [F OpenVSRO, e404152d5].
const OPTIONS: [(u32, &[u8]); 10] = [
    (2003, &[0x01, 0x02, 0x04, 0x20]), // NPC_CH_SMITH
    (2004, &[0x01, 0x02, 0x04]),       // NPC_CH_ARMOR
    (2005, &[0x01, 0x02]),             // NPC_CH_POTION
    (2008, &[0x01, 0x02]),             // NPC_CH_ACCESSORY
    (2009, &[0x01, 0x02, 0x0B]),       // NPC_CH_HORSE
    (2013, &[0x01, 0x03]),             // NPC_CH_WAREHOUSE_M
    (2014, &[0x01, 0x03]),             // NPC_CH_WAREHOUSE_W
    (2021, &[0x01, 0x02, 0x0F]),       // NPC_CH_GENARAL_SP, selection only
    (2037, &[0x08]),                   // NPC_CH_SOLDIER_SO1, selection only
    (3861, &[0x02]),                   // NPC_CH_EVENT_KISAENG1, selection only
];

/// The NPCs the original server gives service 0x1E, the guides, by a part of
/// their code name [V original server]: 2031 and 19497 in the user's data.
const GUIDES: [&str; 2] = ["NPC_CH_SOLDIER_EM1", "NPC_EU_ADVICE3"];
const GUIDE_SERVICE: u8 = 0x1E;

/// The option of a talk.
pub(crate) const TALK: u8 = 0x02;

/// What NPC model `ref_id` offers, ascending, as the original writes an NPC's
/// services [V original server]: the options of [`OPTIONS`], the services of
/// the teleport point the model owns ([`services`]) and 0x1E for a
/// guide. An NPC that gives a quest talks [F OpenVSRO, e404152d5]. One with none
/// of these offers nothing.
pub(crate) fn options(refdata: &RefData, ref_id: u32) -> Vec<u8> {
    let captured = OPTIONS.iter().find(|(id, _)| *id == ref_id);
    let mut options = captured.map_or(Vec::new(), |(_, options)| options.to_vec());
    options.extend(services(refdata.teleports(), ref_id));
    let name = refdata.code_name(ref_id).unwrap_or_default();
    if GUIDES.iter().any(|guide| name.contains(guide)) {
        options.push(GUIDE_SERVICE);
    }
    if refdata.quests().iter().any(|quest| quest.npc == ref_id) {
        options.push(TALK);
    }
    options.sort_unstable();
    options.dedup();
    options
}

/// `GATE_RC_MOUNTAIN_GATE`, the one point with a link whose
/// BindInteractionMask is 0, so that the original gives it no 8
/// [V Shard, _RefTeleport.BindInteractionMask]. The client's tables lack the
/// column, so this one value stands here (studio decision 0029).
const MOUNTAIN_GATE_POINT: u32 = 160;

/// The services the teleport point of model `ref_id` gives it, ascending, as
/// the original server gives them when it loads its teleport tables
/// [V original server]: 7 for `can_be_resurrect_pos` (a return point a
/// character may keep), 8 for a point with a link of its own, 9 for
/// `can_goto_resurrect_pos`. For 8 the original also wants the point's
/// BindInteractionMask to be 1, a column its teleport table has and the
/// client's lacks. It is 1 at every NPC teleporter and at every gate with a
/// link but the Roc's mountain gate ([`MOUNTAIN_GATE_POINT`])
/// [V Shard, _RefTeleport.BindInteractionMask].
pub(crate) fn services(table: &TeleportTable, ref_id: u32) -> Vec<u8> {
    let Some(id) = point(table, ref_id) else {
        return Vec::new();
    };
    let Some(info) = table.info.get(&id) else {
        return Vec::new();
    };
    let linked = id != MOUNTAIN_GATE_POINT && table.links.get(&id).is_some_and(|l| !l.is_empty());
    let offered = [
        (info.can_be_resurrect_pos, 0x07),
        (linked, 0x08),
        (info.can_goto_resurrect_pos, 0x09),
    ];
    offered
        .into_iter()
        .filter_map(|(offers, service)| offers.then_some(service))
        .collect()
}

/// The teleport point model `ref_id` owns, if any.
pub(crate) fn point(table: &TeleportTable, ref_id: u32) -> Option<u32> {
    let owner = i32::try_from(ref_id).ok()?;
    table.by_owner_ref.get(&owner).copied()
}

/// The NPC as its record in a group spawn shows it, for the spawn writer. A
/// standing NPC as the vSRO server sends it [V capture, peer vSRO]: alive,
/// speeds 0, 0 and 100, no buffs, and when it offers something, interaction
/// flag 2 with its options. It faces as its nest says (8 of 8 NPCs); a server
/// without `refnest.tsv` does not know that, and it faces 0.
pub(crate) fn npc_entity(uid: u32, npc: &Npc, refdata: &RefData) -> SpawnedEntity {
    let options = options(refdata, npc.ref_id);
    let flags = if options.is_empty() { 0 } else { 2 };
    SpawnedEntity {
        ref_id: npc.ref_id,
        unique_id: uid,
        position: npc.position.into(),
        name: None,
        guild: None,
        movement: Some(sight::standing(npc.position.heading)),
        state: Some(EntityState {
            life_state: 1,
            unk: 0,
            motion_state: 0,
            body_state: 0,
            walk_speed: 0.0,
            run_speed: 0.0,
            hwan_speed: 100.0,
            buffs: Vec::new(),
        }),
        spawn_rarity: None,
        talk_options: options,
        interaction: Some(Interaction {
            flags,
            ..Interaction::default()
        }),
        kind: SpawnKind::Npc,
    }
}

/// The 12 bytes after a building's position in its spawn record, all 20 of
/// the Jangan gate's alike [V capture, peer vSRO]; their layout is [U].
const RECORD_TAIL: [u8; 12] = [1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0];

/// The building as its record in a group spawn shows it.
pub(crate) fn gate_entity(uid: u32, gate: &Gate) -> SpawnedEntity {
    SpawnedEntity {
        ref_id: gate.ref_id,
        unique_id: uid,
        position: gate.position.into(),
        name: None,
        guild: None,
        movement: None,
        state: None,
        spawn_rarity: None,
        talk_options: Vec::new(),
        interaction: None,
        kind: SpawnKind::Structure { tail: RECORD_TAIL },
    }
}

/// The item as its record in a spawn shows it: the rarity of its row, which one
/// with magic options has 1 above it (no item here has any yet)
/// [F OpenVSRO, e404152d5], and its owner's JID while it is kept for one (none
/// on 20 of 20 items seen again more than 30 s after their drop)
/// [V capture, peer vSRO]. A record holds one of the amount of gold, the plus of
/// equipment and the name of who made an event item, as its row wants it. No
/// item here has a plus or a maker.
pub(crate) fn item_entity(uid: u32, item: &GroundItem, refdata: &RefData) -> SpawnedEntity {
    let amount = match item.what {
        Dropped::Gold { amount, .. } => Some(amount),
        Dropped::Item(_) => None,
    };
    let ref_id = item.what.ref_id();
    SpawnedEntity {
        ref_id,
        unique_id: uid,
        position: item.position.into(),
        name: None,
        guild: None,
        movement: None,
        state: None,
        spawn_rarity: refdata.item(ref_id).map(ItemDataRow::rarity),
        talk_options: Vec::new(),
        interaction: None,
        kind: SpawnKind::Item {
            amount,
            name: Some(String::new()),
            opt_level: Some(0),
            owner: item.owner.map(|owner| owner.jid),
        },
    }
}
