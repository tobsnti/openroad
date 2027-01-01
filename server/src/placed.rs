//! NPCs and gate buildings: where they stand, what their models offer and the
//! record that shows each to a client. How a click on one is answered is not
//! here but with the requests (`features/npc/`). Of an item on the ground, what
//! it is, where it lands and its record are here, too.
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

use std::f32::consts::TAU;
use std::ops::RangeInclusive;

use packets::agent::character_data::{EntityState, ItemTypeData};
use packets::agent::entity_spawn::{Interaction, Pass, SpawnKind, SpawnedEntity};
use packets::agent::prelude::SelectEntityResponse;
use sro_textdata::itemdata::ItemDataRow;
use sro_textdata::teleport::TeleportTable;

use crate::blue::BlueValues;
use crate::held::held_item;
use crate::refdata::RefData;
use crate::sight;
use crate::store::{Item, Position};
use crate::tick::STEPS_PER_SECOND;
use crate::world::World;

#[derive(Clone, Debug, PartialEq)]
pub struct Npc {
    pub ref_id: u32,
    pub position: Position,
}

/// A gate building, or the gate that a character opened with an item.
#[derive(Clone, Debug, PartialEq)]
pub struct Gate {
    pub ref_id: u32,
    pub position: Position,
    pub opened: Option<Opened>,
}

/// A gate that a character opened: only that one may go through.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    /// The character's name.
    pub by: String,
    pub item: u32,
    /// The item's seventh parameter, 1 with every Dimension Hole [V PK2]; what for is [U].
    pub unknown: u8,
    pub to: Position,
}

/// The service of a gate that leads to a place of its own: one that a character opened, or one
/// that a module put up ([`crate::registrar::Registrar::passage`]).
pub(crate) const PASSAGE: u8 = 0x1C;

impl Gate {
    /// What a click on it offers, ascending: the services of its building's teleport point
    /// ([`services`]), and [`PASSAGE`] if a character opened it [F OpenVSRO, e404152d5].
    pub(crate) fn services(&self, table: &TeleportTable) -> Vec<u8> {
        let mut offered = services(table, self.ref_id);
        offered.extend(self.opened.as_ref().map(|_| PASSAGE));
        offered
    }

    /// The code name of its building.
    pub(crate) fn code_name<'a>(&self, table: &'a TeleportTable) -> Option<&'a str> {
        let building = table.buildings.get(&i32::try_from(self.ref_id).ok()?)?;
        Some(&building.codename)
    }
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

/// How many steps an item is kept for its owner: 30 s [F OpenVSRO, 3fd41c714].
/// The vSRO server told the end of it 29.85 to 30.14 s after the drop, 2129
/// times [V capture, peer vSRO].
const KEPT: u64 = 30 * STEPS_PER_SECOND;

/// How far from `dropper`, a monster or a character, lands what it drops
/// [F OpenVSRO, e404152d5], unless a wall is nearer ([`near`]). Of 1,524 drops
/// of the vSRO server 1,501 lay so far away, and 23 before a wall
/// [V capture, peer vSRO].
fn scatter(world: &World, dropper: u32) -> RangeInclusive<f32> {
    let monster = world.monster(dropper);
    match monster.map(|monster| monster.data.rarity & 0xf) {
        Some(3 | 8) => 10.0..=30.0,
        Some(4) => 10.0..=40.0,
        Some(5) => 20.0..=100.0,
        _ => 8.0..=20.0,
    }
}

/// `dropper`, which is at `from`, drops `what`, and the clients that see where
/// it lands are shown it. It is kept for the player `jid`, if there is one.
pub(crate) fn lay(
    world: &mut World,
    what: Dropped,
    dropper: u32,
    from: Position,
    jid: Option<u32>,
) {
    let now = world.steps();
    let decay_ms = world.refdata().decay_ms(what.ref_id());
    let until = now + KEPT;
    let scatter = scatter(world, dropper);
    let item = GroundItem {
        what,
        position: near(world, from, scatter),
        owner: jid.map(|jid| Owner { jid, until }),
        dropper,
        decays: now + u64::from(decay_ms) * STEPS_PER_SECOND / 1000,
    };
    let uid = world.place_ground_item(item);
    sight::item_dropped(world, uid);
}

/// A place on the ground as far as `scatter` says from `at`, in any direction
/// and with any heading, or before the first wall on the way there.
pub(crate) fn near(world: &mut World, at: Position, scatter: RangeInclusive<f32>) -> Position {
    let chance = world.chance();
    let (angle, roll) = (chance.f32() * TAU, chance.f32());
    let heading = chance.u16(..);
    let distance = scatter.start() + roll * (scatter.end() - scatter.start());
    let place = world.refdata().ground.beside(at, angle, distance);
    Position {
        heading,
        ..place.unwrap_or_else(|stop| stop)
    }
}

/// The towns, as the code names of their NPCs begin after `NPC_`.
const TOWNS: [&str; 7] = ["CH", "WC", "KT", "EU", "CA", "SD_M_AREA", "SD_T_AREA"];

/// What an NPC of a town offers by its trade, which its code name has next: the
/// smiths repair, the stables keep animals, the guilds are founded at the
/// fourth, and the others are masters of the traders (0x14), the thieves and the
/// hunters, the officials with whom guilds apply for a fortress, the managers who keep the
/// taxes of one, the aides who see to its structures, or its smiths and trainers
/// [F OpenVSRO, e404152d5].
const TRADES: [(&str, &[u8]); 16] = [
    ("SMITH", &[0x04, 0x20]),
    ("ARMOR", &[0x04]),
    ("HORSE", &[STORE, STABLE]),
    ("GUILD", &[STORE, 0x0F]),
    ("DOCTOR", &[0x14]),
    ("DESIGNER", &[0x14]),
    ("MERCHANT", &[0x14]),
    ("THIEF", &[0x15]),
    ("GENARAL_SW", &[0x16]),
    ("MINISTER", &[0x16]),
    ("HUNTER", &[0x16]),
    ("FORTRESS_OFFICIAL", &[STORE, OFFICIAL]),
    ("FORTRESS_MANAGER", &[MANAGER]),
    ("FORTRESS_BATTLEAIDE", &[STORE, WAR_AIDE]),
    ("FORTRESS_SMITH", &[0x04, SMITH_OF_FORTRESS]),
    ("FORTRESS_TRAINER", &[TRAINER_OF_FORTRESS]),
];

/// Who founds the guilds in Jangan. The general of this name in Donwhang does
/// not.
const GUILDS_IN_JANGAN: &str = "NPC_CH_GENARAL_SP";

/// The master of the thieves in their den. [`FENCE`] and `NPC_TD_THIEF_A` to `_D`
/// beside it are none.
const THIEVES_IN_THE_DEN: &str = "NPC_TD_THIEF_SELL";

/// Who buys robbed goods, in the den of the thieves.
const FENCE: &str = "NPC_TD_THIEF_BUY";

/// The guides, 2031 and 19497 in the user's data [V original server].
const GUIDES: [&str; 2] = ["NPC_CH_SOLDIER_EM1", "NPC_EU_ADVICE3"];

/// The options of a store, of a talk, of a warehouse, of a stable, of the trade
/// between the towns, of the one with robbed goods, of the manager, the official, the war aide,
/// the smith and the trainer of a fortress, of the winch of a gate, of a guide and of the consignment.
const STORE: u8 = 0x01;
pub(crate) const TALK: u8 = 0x02;
pub(crate) const WAREHOUSE: u8 = 0x03;
pub(crate) const STABLE: u8 = 0x0B;
pub(crate) const TRADE: u8 = 0x0C;
pub(crate) const ROBBED_GOODS: u8 = 0x0D;
pub(crate) const MANAGER: u8 = 0x17;
pub(crate) const OFFICIAL: u8 = 0x18;
pub(crate) const WAR_AIDE: u8 = 0x19;
pub(crate) const SMITH_OF_FORTRESS: u8 = 0x1A;
pub(crate) const TRAINER_OF_FORTRESS: u8 = 0x1B;
pub(crate) const WINCH: u8 = SelectEntityResponse::WINCH;
const GUIDE: u8 = 0x1E;
/// The manager of the Battle Arena.
pub(crate) const ARENA: u8 = SelectEntityResponse::ARENA;
pub(crate) const CONSIGNMENT: u8 = 0x23;
/// Calls a party into a part of the Forgotten World.
pub(crate) const PARTY_CALL: u8 = 0x27;
/// Leads out of the cave of a fortress.
pub(crate) const CAVE_EXIT: u8 = 0x28;
/// Leads out of a part of the Forgotten World.
pub(crate) const WORLD_EXIT: u8 = 0x29;

/// The NPCs a vSRO server's records give a talk [V capture, peer vSRO] while
/// this one has no quest of theirs yet.
const TALKERS: [u32; 7] = [2003, 2004, 2005, 2008, 2009, 2021, 3861];

/// The herb dealers, who talk about taking skills back, which is a quest of theirs in the
/// original [F OpenVSRO, e404152d5].
pub(crate) const HERB_DEALERS: [&str; 5] = [
    "NPC_CH_POTION",
    "NPC_WC_POTION",
    "NPC_KT_POTION",
    "NPC_EU_POTION",
    "NPC_CA_POTION",
];

/// What a click on NPC model `ref_id` offers, ascending, as the original sends
/// it in the NPC's spawn and in its selection (0xB045): what its code name says,
/// its store if it has one, a talk if it gives a quest, and the services of the
/// teleport point it owns ([`services`]) [F OpenVSRO, e404152d5]. All ten NPCs of
/// the captures have just that [V capture, peer vSRO].
///
/// The keepers of the warehouses have the consignment here. The original gives it
/// to a merchant of its own, Juel, who has neither a model nor a place in the
/// user's data.
///
/// Who sells trade goods is a `SPECIAL` by name. What the original adds for the others who work
/// in the fortresses is left out.
pub(crate) fn options(refdata: &RefData, ref_id: u32) -> Vec<u8> {
    let name = refdata.code_name(ref_id).unwrap_or_default();
    let mut options = services(refdata.teleports(), ref_id);
    options.extend(by_trade(name));
    if refdata.has_store(ref_id) {
        options.push(STORE);
    }
    if name.contains("SPECIAL") {
        options.push(TRADE);
    }
    if name == FENCE {
        options.extend([TRADE, ROBBED_GOODS]);
    }
    if name.contains("WAREHOUSE") {
        options.extend([STORE, WAREHOUSE, CONSIGNMENT]);
    }
    if name.starts_with("STRUCTURE_GATE_PULLEY") {
        options.push(WINCH);
    }
    if GUIDES.iter().any(|guide| name.contains(guide)) {
        options.push(GUIDE);
    }
    if name.contains("NPC_FWORLD_RECALL_PARTY") {
        options.push(PARTY_CALL);
    }
    if name == "NPC_SIEGE_DUNGEON_TELEPORT" {
        options.push(CAVE_EXIT);
    }
    if name.contains("NPC_INS_EXIT_TELEPORT") {
        options.push(WORLD_EXIT);
    }
    if name.contains("NPC_BATTLE_ARENA_MANAGER") {
        options.push(ARENA);
    }
    let mut quests = refdata.quests().iter();
    let has_a_quest = quests.any(|quest| quest.concerns(ref_id)) || HERB_DEALERS.contains(&name);
    if has_a_quest || TALKERS.contains(&ref_id) {
        options.push(TALK);
    }
    options.sort_unstable();
    options.dedup();
    options
}

/// What the NPC of this code name offers by its trade ([`TRADES`]).
fn by_trade(name: &str) -> &'static [u8] {
    let after = |town: &&str| {
        name.strip_prefix("NPC_")?
            .strip_prefix(*town)?
            .strip_prefix('_')
    };
    let trade = match name {
        GUILDS_IN_JANGAN => "GUILD",
        THIEVES_IN_THE_DEN => "THIEF",
        _ => TOWNS.iter().find_map(after).unwrap_or_default(),
    };
    let its = TRADES.iter().find(|(start, _)| trade.starts_with(start));
    its.map_or(&[], |(_, options)| options)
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
fn services(table: &TeleportTable, ref_id: u32) -> Vec<u8> {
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

/// The gate as its record in a spawn shows it. All 20 records of the Jangan gate say that
/// it stands there for everybody [V capture, peer vSRO].
pub(crate) fn gate_entity(uid: u32, gate: &Gate) -> SpawnedEntity {
    let (unknown, pass, opened_with) = match &gate.opened {
        Some(o) => (o.unknown, Pass::Character(o.by.clone()), o.item),
        None => (0, Pass::EVERYBODY, 0),
    };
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
        kind: SpawnKind::Structure {
            state: [1, 0],
            unknown,
            pass,
            opened_with,
        },
    }
}

/// The item as its record in a spawn shows it: the rarity of its row, which one
/// with blue values has 1 above it (what it lost for good is one to the client)
/// [F OpenVSRO, e404152d5], and its owner's JID while it is kept for one (none
/// on 20 of 20 items seen again more than 30 s after their drop)
/// [V capture, peer vSRO]. A record holds one of the amount of gold, the plus of
/// equipment and a name, as its row wants it: with a good that of who bought it, and
/// none with an event item.
pub(crate) fn item_entity(uid: u32, item: &GroundItem, world: &World) -> SpawnedEntity {
    let (amount, plus, blue, held) = match item.what {
        Dropped::Gold { amount, .. } => (Some(amount), 0, false, None),
        Dropped::Item(item) => {
            let blue = item.max_durability_cut > 0 || item.blue != BlueValues::NONE;
            (None, item.plus, blue, held_item(&item, world))
        }
    };
    let name = match held.map(|held| held.data) {
        Some(ItemTypeData::TradeGood { buyer, .. }) => buyer,
        _ => String::new(),
    };
    let ref_id = item.what.ref_id();
    let rarity = world.refdata().item(ref_id).map(ItemDataRow::rarity);
    SpawnedEntity {
        ref_id,
        unique_id: uid,
        position: item.position.into(),
        name: None,
        guild: None,
        movement: None,
        state: None,
        spawn_rarity: rarity.map(|rarity| rarity + u8::from(blue)),
        talk_options: Vec::new(),
        interaction: None,
        kind: SpawnKind::Item {
            amount,
            name: Some(name),
            opt_level: Some(plus),
            owner: item.owner.map(|owner| owner.jid),
        },
    }
}
