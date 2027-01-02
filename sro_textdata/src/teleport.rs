//! Teleporter network, from `teleportdata.txt` + `teleportlink.txt`, shared
//! by the client (the NPC's window, gates, world map) and the server (decision
//! 0028 E10). The caller hands over the files already decoded from UTF-16.
//!
//! Idea: teleportdata declares every teleporter (an id, the characterdata ref
//! id of the NPC or gate building that owns it, an `SN_ZONE_*` display key
//! and the arrival region/position); teleportlink declares the directed
//! source → destination edges with an optional level gate. The table is
//! keyed both ways: owner ref id → teleporter (to find the teleporter of a
//! clicked NPC or gate) and teleporter id → info (to name the destinations).
//! Gate *buildings* have no characterdata rows — their codenames and display
//! names come from teleportbuilding.txt (`buildings`), and the spawn path
//! turns their spawn records into invisible click anchors.
//!
//! Corpus notes (v1.188 Media): teleportlink has 23 columns and **col 3 is
//! the gold fee** — an earlier version of this note said the table carried no
//! fee at all because cols 4-6 (which *are* all-zero) were read one place to
//! the left. 45 of 231 rows are priced, and the prices are semantically
//! obvious: every continent-gate hop is 5,000 (`GATE_CH`↔`GATE_WC`↔`GATE_KT`↔
//! `GATE_CA`↔`GATE_EU`), every ferry/flyship/tunnel hop is 500, and the two
//! `GATE_SD*` rows charge 40,000 to Jangan / 30,000 to Hotan. Col 7 is a link type code
//! (2×255, 0×59, 1×50, 4×1); only type 1 rows carry a level range in cols
//! 8/9 (min/max, min 0 = ungated). 114 of 260 teleportdata rows use owner
//! ref 0 (dungeon/arena gates) — indexed by nobody, or they'd all collide on
//! the same key.

use std::collections::HashMap;

use crate::npcpos::region;
pub use crate::teleportbuilding::GateBuilding;
use crate::teleportbuilding::{self, GateBuildingRow};
use crate::{LoadError, Row, Source, Table};

/// A point in world units, region-local, as the tables write it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Point {
    pub fn new(x: f32, y: f32, z: f32) -> Point {
        Point { x, y, z }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TeleportTable {
    /// Owner (NPC/building) characterdata ref id → teleporter id.
    pub by_owner_ref: HashMap<i32, u32>,
    pub info: HashMap<u32, TeleportInfo>,
    /// Source teleporter id → outgoing links.
    pub links: HashMap<u32, Vec<TeleportLink>>,
    /// Gate-building ref id → building row (teleportbuilding.txt — these
    /// refs have no characterdata rows; the spawn path names them from here
    /// and the dialog resolves npcchat speech via the codename).
    pub buildings: HashMap<i32, GateBuilding>,
}

#[derive(Debug, Clone)]
pub struct TeleportInfo {
    pub codename: String,
    /// `SN_ZONE_*` display key (textdataname).
    pub name_key: String,
    /// Owning NPC/building characterdata ref; 0 for standalone circle-area
    /// gates (dungeon/arena entrances).
    pub owner_ref: i32,
    /// Arrival/placement region. Negative textdata values (dungeon regions,
    /// bit 15) wrap into the u16 id space like `zonenames.rs` does.
    pub region: u16,
    /// Placement/arrival point, region-local for overworld rows and raw
    /// dungeon-local for dungeon rows.
    pub position: Point,
    /// Trigger radius of the circle area on the ground.
    pub radius: f32,
    /// Col 10: a character may keep the owner as its return point. The
    /// original server gives the owner service 7 for it [V original server];
    /// in v1.188 the seven town gates have it.
    pub can_be_resurrect_pos: bool,
    /// Col 11: the original server gives the owner service 9 for it
    /// [V original server]; in v1.188 only `GATE_TD` has it.
    pub can_goto_resurrect_pos: bool,
    /// The world that it is in, by its number in `gameworlddata.txt`; 1 is the one that all share.
    pub world: u16,
}

#[derive(Debug, Clone)]
pub struct TeleportLink {
    pub destination: u32,
    /// What it asks of who takes it, in the order in which the original checks it.
    pub restrictions: Vec<LinkRestriction>,
    /// Gold charged for the hop (`teleportlink.txt` col 3), `0` = free.
    /// The client renders it through `UIIT_CTL_TELEPORT_RESULT` and picks
    /// `_FREE_RESULT` when this is 0.
    pub fee: u64,
}

/// One of up to five things a link asks of who takes it, by its type in the table
/// [F OpenVSRO, e404152d5]. The original knows two more, 3 and 7, which no link of the user's
/// data has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkRestriction {
    /// Type 1: a level from the first one to the second.
    Levels(u32, u32),
    /// Type 2: no transport out. So it is with 192 of the 231 links in the user's data, and
    /// not with the ferries and airships.
    NoTransport,
    /// Type 4: a piece of this item in the bag.
    Has(u32),
    /// Type 5: the same, and the link takes it.
    Takes(u32),
    /// Type 6: no suit of a job.
    NoSuit,
}

impl LinkRestriction {
    fn new([kind, first, second]: [u32; 3]) -> Option<Self> {
        Some(match kind {
            1 => Self::Levels(first, second),
            2 => Self::NoTransport,
            4 => Self::Has(first),
            5 => Self::Takes(first),
            6 => Self::NoSuit,
            _ => return None,
        })
    }
}

/// One row of `teleportdata.txt`: `service|id|codename|owner_ref|name_strid|region|x|y|z|radius|…`.
#[derive(Debug, Clone, Row)]
#[row(files = ["teleportdata.txt"], columns = 13, service)]
pub struct TeleportDataRow {
    #[row(key)]
    id: u32,
    codename: String,
    owner_ref: i32,
    name_key: String,
    #[row(with = region)]
    region: u16,
    x: f32,
    y: f32,
    z: f32,
    radius: f32,
    #[row(with = flag)]
    can_be_resurrect_pos: bool,
    #[row(with = flag)]
    can_goto_resurrect_pos: bool,
    world: u16,
}

/// One row of `teleportlink.txt`: `service|source|dest|fee|0|0|0`, and then
/// `type|data|data` five times ([`LinkRestriction`]).
#[derive(Debug, Clone, Row)]
#[row(files = ["teleportlink.txt"], columns = 22, service)]
pub struct TeleportLinkRow {
    source: u32,
    destination: u32,
    fee: u64,
    #[row(skip = 3)]
    restrictions: [u32; 15],
}

fn flag(raw: &str) -> Option<bool> {
    raw.trim().parse::<u8>().ok().map(|value| value != 0)
}

impl TeleportTable {
    pub fn load<S: Source + ?Sized>(source: &S) -> Result<Self, LoadError> {
        Ok(Self::new(
            Table::load(source)?,
            Table::load(source)?,
            Table::load(source)?,
        ))
    }

    /// The three files' text, already decoded: `teleportdata.txt`,
    /// `teleportlink.txt`, `teleportbuilding.txt`.
    pub fn parse(data: &str, links: &str, buildings: &str) -> Result<Self, LoadError> {
        Ok(Self::new(
            Table::parse(data)?,
            Table::parse(links)?,
            Table::parse(buildings)?,
        ))
    }

    fn new(
        data: Table<TeleportDataRow>,
        links: Table<TeleportLinkRow>,
        buildings: Table<GateBuildingRow>,
    ) -> Self {
        let mut table = TeleportTable {
            buildings: teleportbuilding::buildings(buildings),
            ..TeleportTable::default()
        };
        for row in data.into_rows() {
            if row.owner_ref != 0 {
                table.by_owner_ref.insert(row.owner_ref, row.id);
            }
            table.info.insert(
                row.id,
                TeleportInfo {
                    codename: row.codename,
                    name_key: row.name_key,
                    owner_ref: row.owner_ref,
                    region: row.region,
                    position: Point::new(row.x, row.y, row.z),
                    radius: row.radius,
                    can_be_resurrect_pos: row.can_be_resurrect_pos,
                    can_goto_resurrect_pos: row.can_goto_resurrect_pos,
                    world: row.world,
                },
            );
        }
        for row in links.into_rows() {
            let (restrictions, _) = row.restrictions.as_chunks::<3>();
            let restrictions = restrictions.iter().copied();
            table
                .links
                .entry(row.source)
                .or_default()
                .push(TeleportLink {
                    destination: row.destination,
                    restrictions: restrictions.filter_map(LinkRestriction::new).collect(),
                    fee: row.fee,
                });
        }
        table
    }

    /// The outgoing destinations of the teleporter owned by `owner_ref`.
    /// `None` when the ref owns no teleporter OR the teleporter has no
    /// outgoing links (7 real teleporters are link-less — offering them a
    /// teleport line would open an empty window).
    pub fn destinations(&self, owner_ref: i32) -> Option<(u32, &[TeleportLink])> {
        let id = *self.by_owner_ref.get(&owner_ref)?;
        let links = self.links.get(&id).map(Vec::as_slice).unwrap_or(&[]);
        (!links.is_empty()).then_some((id, links))
    }
}

#[cfg(test)]
mod test {
    use super::LinkRestriction::*;
    use super::*;

    #[test]
    fn parses_teleporters_and_links() {
        let data = "1\t1\tGATE_CH\t2094\tSN_ZONE_22001\t25000\t969\t0\t1369\t150\t1\t0\t1\n\
                    1\t3\tGATE_NPC_CH_FERRY\t2011\tSN_ZONE_21002\t24993\t560\t140\t1460\t200\t0\t0\t1\n\
                    1\t8\tGATE_TD\t2197\tSN_ZONE_TD\t23962\t0\t0\t0\t0\t0\t0\t1\n\
                    1\t9\tGATE_JINSI\t0\tSN_ZONE_JINSI\t0\t0\t0\t0\t0\t0\t0\t1\n";
        // real 23-column rows: type 2 (plain, priced 5000), type 1 with min 0
        // (ungated, free), type 1 with min 90, and a disabled row
        let plain = "\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0";
        // no transports, as the second of its restrictions
        let second = format!("\t2{}", &plain[2..]);
        let links = format!(
            "1\t1\t3\t5000\t0\t0\t0\t2\t0\t0{plain}\n\
             1\t1\t8\t0\t0\t0\t0\t1\t0\t999{plain}\n\
             1\t1\t175\t500\t0\t0\t0\t1\t90\t999{second}\n\
             0\t1\t9\t0\t0\t0\t0\t2\t0\t0{plain}\n\
             1\t9\t162\t0\t0\t0\t0\t4\t23973\t0\t5\t23973\t0\t1\t80\t102\t6\t0\t0\t0\t0\t0\n"
        );
        let buildings =
            "1\t2094\tSTORE_CH_GATE\t????\txxx\tSN_NPC_CH_GATE\txxx\t0\t4\t1\t0\t0\t0\n";
        let table = TeleportTable::parse(data, &links, buildings).unwrap();
        let gate = table.buildings.get(&2094).unwrap();
        assert_eq!(gate.codename, "STORE_CH_GATE");
        assert_eq!(gate.name_key, "SN_NPC_CH_GATE");
        let (id, dests) = table.destinations(2094).unwrap();
        assert_eq!(id, 1);
        assert_eq!(dests.len(), 3);
        assert_eq!(dests[0].destination, 3);
        let asked = [0, 1, 2].map(|link: usize| dests[link].restrictions.as_slice());
        let of_level_90 = [Levels(90, 999), NoTransport];
        assert_eq!(asked, [&[NoTransport][..], &[Levels(0, 999)], &of_level_90]);
        let of_the_roc = [Has(23973), Takes(23973), Levels(80, 102), NoSuit];
        assert_eq!(table.links[&9][0].restrictions, of_the_roc);
        // col 3 is the gold fee, not another zero column: 5,000 for the
        // continent hop, free for the second link, 500 for the gated one
        assert_eq!(dests[0].fee, 5000);
        assert_eq!(dests[1].fee, 0);
        assert_eq!(dests[2].fee, 500);
        assert_eq!(table.info[&3].name_key, "SN_ZONE_21002");
        // position + radius parse (row 1: 969/0/1369, r=150)
        let info = &table.info[&1];
        assert_eq!(info.position, Point::new(969.0, 0.0, 1369.0));
        assert_eq!(info.radius, 150.0);
        assert_eq!(info.owner_ref, 2094);
        assert_eq!(table.info[&9].owner_ref, 0);
        // disabled link rows are skipped
        assert!(!dests.iter().any(|link| link.destination == 9));
        // a teleporter with no outgoing links offers no destinations
        assert!(table.destinations(2197).is_none());
        // owner ref 0 rows (dungeon gates) never index a teleporter
        assert!(table.destinations(0).is_none());
    }

    /// Cols 10 and 11 as the user's v1.188 data sets them: Jangan's gate may
    /// be kept as return point, `GATE_TD` has the other flag, a ferry neither.
    #[test]
    fn reads_the_two_resurrect_columns() {
        let data = "1\t1\tGATE_CH\t2094\tSN_ZONE_22001\t25000\t969\t0\t1369\t150\t1\t0\t1\t\n\
                    1\t8\tGATE_TD\t2197\tSN_ZONE_25022\t24758\t760\t-28\t900\t80\t0\t1\t1\t\n\
                    1\t3\tGATE_NPC_CH_FERRY\t2011\tSN_ZONE_21002\t24993\t560\t140\t1460\t200\t0\t0\t1\t\n";
        let table = TeleportTable::parse(data, "", "").unwrap();
        let flags = |id: u32| {
            let info = &table.info[&id];
            (info.can_be_resurrect_pos, info.can_goto_resurrect_pos)
        };
        assert_eq!(flags(1), (true, false));
        assert_eq!(flags(8), (false, true));
        assert_eq!(flags(3), (false, false));
    }
}
