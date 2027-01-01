//! Where the structures of a fortress stand, and where a player builds a command post or a
//! barricade. What a structure can be built up to, and which fortress the gate of a winch is of.
//!
//! Idea: no table says it whole, so this joins what the server joins for the same places.
//! `eventzonedata.txt` names a place, what it is for, what stands there at first and its world;
//! the world leads to its fortress (`sro_textdata::gameworld`); `siegestructupgradedata.txt`
//! says what a command post is once it is built; and `navmesh/objectstring.ifo` says where the
//! object of that name stands on the map [V PK2]. A place for a barricade has no structure
//! until a player builds one [F OpenVSRO, e404152d5], so these tables are the only way to
//! know that it is there.

use std::collections::HashMap;

use sro_formats::object_ifo::NamedObject;
use sro_textdata::characterdata::{CharacterDataRow, StructureKind};
use sro_textdata::gameworld::{
    fortress_areas, fortress_of_world, EventZone, GameWorld, Region, StructureUpgrade, WorldSetting,
};
use sro_textdata::siegefortress::Fortress;
use sro_textdata::{LoadError, Table};

/// A place of a fortress where a structure stands, or where a guild can have a command post or a
/// barricade built.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildPlace {
    /// Its number in `eventzonedata.txt`, by which the server and 0x385F name it.
    pub id: u32,
    /// By the ids of `siegefortress.txt`.
    pub fortress_id: u32,
    pub kind: StructureKind,
    /// What stands there at first, by its code name in `characterdata`, and for a command post
    /// what is built there.
    pub shows: String,
    /// Where it is, as the server counts: the region and the place in it.
    pub region: u16,
    pub at: [f32; 3],
    /// Its turn about the upright axis, in radians.
    pub yaw: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FortressPlaces {
    /// Of all fortresses, in the order of `eventzonedata.txt`.
    places: Vec<BuildPlace>,
    /// The fortress of each gate, by the name of its place.
    gates: HashMap<String, u32>,
    /// The fortress that each region lies in.
    regions: HashMap<u16, u32>,
    /// What each structure can be built up to. All are code names in `characterdata`.
    steps: HashMap<String, Vec<String>>,
}

impl FortressPlaces {
    /// From the rows of `eventzonedata.txt`, `gameworlddata.txt`, `gameworldconfigdata.txt`,
    /// `siegestructupgradedata.txt` and `refregion.txt`, in that order, and the lines of
    /// `objectstring.ifo`. A place of no fortress in `fortresses`, or that the map does not name,
    /// is left out.
    pub fn parse(
        tables: [&str; 5],
        objects: &str,
        fortresses: &Table<Fortress>,
    ) -> Result<Self, LoadError> {
        let [zones, worlds, settings, upgrades, regions] = tables;
        let zones = Table::<EventZone>::parse(zones)?;
        let worlds = Table::<GameWorld>::parse(worlds)?;
        let settings = Table::<WorldSetting>::parse(settings)?;
        let upgrades = Table::<StructureUpgrade>::parse(upgrades)?;
        let regions = Table::<Region>::parse(regions)?;
        let on_map: HashMap<String, NamedObject> = objects
            .lines()
            .filter_map(NamedObject::parse)
            .map(|object| (object.name.clone(), object))
            .collect();
        let id_of = |fortress: &str| {
            let mut known = fortresses.rows().iter();
            Some(known.find(|row| row.codename == fortress)?.id)
        };
        let fortress_id =
            |zone: &EventZone| id_of(fortress_of_world(&worlds, &settings, &zone.world)?);
        let areas: HashMap<&str, &str> = fortress_areas(&settings).collect();
        let region = |region: &Region| {
            let fortress = areas.get(region.land.as_str())?;
            Some((region.id, id_of(fortress)?))
        };
        let gate = |zone: &EventZone| {
            let fortress_id = fortress_id(zone).filter(|_| zone.kind == "GATE")?;
            Some((zone.name.clone(), fortress_id))
        };
        let place = |zone: &EventZone| {
            let kind = match zone.kind.as_str() {
                "FORT_STONE" => StructureKind::Heart,
                "GUARD_TOWER" => StructureKind::Tower,
                "GATE" => StructureKind::Gate,
                "DEFENSIVE_POSITION" => StructureKind::Defence,
                "HEADQUARTERS" => StructureKind::CommandPost,
                "BARRICADE" => StructureKind::Barricade,
                _ => return None,
            };
            let fortress_id = fortress_id(zone)?;
            let object = on_map.get(&zone.name)?;
            let shows = match kind {
                StructureKind::CommandPost => {
                    let mut steps = upgrades.rows().iter();
                    let step = steps.find(|row| row.object == zone.object)?;
                    let [next, ..] = &step.next;
                    (next != "xxx").then(|| next.clone())?
                }
                _ => zone.object.clone(),
            };
            Some(BuildPlace {
                id: zone.id,
                fortress_id,
                kind,
                shows,
                region: object.region,
                at: object.position,
                yaw: object.yaw,
            })
        };
        let steps = |row: &StructureUpgrade| {
            let next = row.next.iter().filter(|next| *next != "xxx");
            (row.object.clone(), next.cloned().collect())
        };
        Ok(Self {
            places: zones.rows().iter().filter_map(place).collect(),
            gates: zones.rows().iter().filter_map(gate).collect(),
            regions: regions.rows().iter().filter_map(region).collect(),
            steps: upgrades.rows().iter().map(steps).collect(),
        })
    }

    /// The place of this number in `eventzonedata.txt`.
    pub fn get(&self, id: u32) -> Option<&BuildPlace> {
        self.places.iter().find(|place| place.id == id)
    }

    /// What the structure of this code name can be built up to. Only a tower of the first step
    /// has more than one to choose from.
    pub fn steps(&self, object: &str) -> &[String] {
        self.steps.get(object).map_or(&[], Vec::as_slice)
    }

    /// The fortress that `region` lies in.
    pub fn fortress_at(&self, region: u16) -> Option<u32> {
        self.regions.get(&region).copied()
    }

    /// The places for `kind`.
    pub fn of_kind(&self, kind: StructureKind) -> impl Iterator<Item = &BuildPlace> {
        self.places.iter().filter(move |place| place.kind == kind)
    }

    #[cfg(test)]
    pub fn with(mut self, place: BuildPlace) -> Self {
        self.places.push(place);
        self
    }

    #[cfg(test)]
    pub fn with_steps(mut self, object: &str, steps: &[&str]) -> Self {
        let steps = steps.iter().map(|step| step.to_string()).collect();
        self.steps.insert(object.to_owned(), steps);
        self
    }

    #[cfg(test)]
    pub fn with_region(mut self, region: u16, fortress_id: u32) -> Self {
        self.regions.insert(region, fortress_id);
        self
    }

    /// The fortress whose gate this NPC moves, if it is a winch: it has the name of the place of
    /// the gate where other models have that of the one they copy [F OpenVSRO, e404152d5].
    pub fn of_winch(&self, npc: &CharacterDataRow) -> Option<u32> {
        self.gates.get(npc.org_obj_code()?).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Transcribed from the user's tables: in the fortress Jangan two places for a barricade, one
    /// for a command post and one of a gate, and a place of the fortress Hotan, which
    /// `FORTRESSES` leaves out.
    const ZONES: &str = "1\t109\tSTRUCTURE_POS_JA_BARRICADE_01\tBARRICADE\t2\t0\t0\t0\t0\t\
        STRUCTURE_BARRICADE_05\tINS_FORT_JA\txxx\txxx\txxx\n\
        1\t110\tSTRUCTURE_POS_JA_BARRICADE_02\tBARRICADE\t2\t0\t0\t0\t0\t\
        STRUCTURE_BARRICADE_05\tINS_FORT_JA\txxx\txxx\txxx\n\
        1\t127\tSTRUCTURE_POS_JA_HEADQUARTERS_01\tHEADQUARTERS\t1\t0\t0\t0\t0\t\
        STRUCTURE_HEADQUARTERS_00\tINS_FORT_JA\txxx\txxx\txxx\n\
        1\t88\tSTRUCTURE_POS_JA_GATE_01\tGATE\t3\t0\t0\t0\t0\t\
        STRUCTURE_BIG_GATE_JA_01\tINS_FORT_JA\txxx\txxx\txxx\n\
        1\t203\tSTRUCTURE_POS_HT_BARRICADE_01\tBARRICADE\t2\t0\t0\t0\t0\t\
        STRUCTURE_BARRICADE_08\tINS_FORT_HT\txxx\txxx\txxx\n";
    const WORLDS: &str = "2\tINS_FORT_JA\t0\t1\t300\tGROUP_FORTRESS_JANGAN\t\n\
        4\tINS_FORT_HT\t0\t1\t300\tGROUP_FORTRESS_HOTAN\t\n";
    const SETTINGS: &str = "GROUP_FORTRESS_JANGAN\tREF_SIEGE_FORTRESS\tSTRING\tFORTRESS_JANGAN\t\n\
        GROUP_FORTRESS_JANGAN\tREF_REGION_BIND_ASSOC_SERVER\tSTRING\tFORT_JA_AREA\t\n\
        GROUP_FORTRESS_HOTAN\tREF_SIEGE_FORTRESS\tSTRING\tFORTRESS_HOTAN\t\n";
    const UPGRADES: &str = "1\tSTRUCTURE_HEADQUARTERS_00\tSTRUCTURE_HEADQUARTERS_00\t\
        STRUCTURE_HEADQUARTERS_01\txxx\txxx\txxx\t\n\
        1\tSTRUCTURE_HEADQUARTERS_01\tSTRUCTURE_HEADQUARTERS_00\txxx\txxx\txxx\txxx\t\n";
    const FORTRESSES: &str = "1\t1\tFORTRESS_JANGAN\t????\tSN_FORTRESS_JANGAN\tGATE_CH\t0\t300\t\
        30\t25\t63\t1000000\tetc\\fort_jangan.ddj\tNPC_CH_FORTRESS_OFFICIAL\t\n";

    /// The head of `objectstring.ifo` and rows of its shape, the floats by their bits. The
    /// places are chosen; the user's file has the names, not these.
    const OBJECTS: &str = "JMXVOBJI1000\r\n189\r\n\
        0x45480001 0x00000000 72 69 0x42c80000 0x41a00000 0x43480000 0x00000000 \
        \"STRUCTURE_POS_JA_BARRICADE_01\"\r\n\
        0x46470002 0x00000000 71 70 0x43960000 0x41a00000 0x43c80000 0x00000000 \
        \"STRUCTURE_POS_JA_HEADQUARTERS_01\"\r\n\
        0x46490001 0x00000000 73 70 0x42c80000 0x41a00000 0x42480000 0x3fc90fd7 \
        \"STRUCTURE_POS_JA_GATE_01\"\r\n";

    /// A place shows its own structure, and that of a command post the one it is built as. A
    /// place that the map does not name (110) and one of another fortress are none.
    #[test]
    fn a_fortress_knows_where_its_structures_stand_and_are_built() {
        let fortresses = Table::<Fortress>::parse(FORTRESSES).unwrap();
        // The region of its manager, and the one of the official in the town.
        let regions = "17990\t70\t70\tFORT_JA_AREA\t????\t1\t1001\n\
            25256\t168\t98\tCHINA\t????\t0\t1001\n";
        let tables = [ZONES, WORLDS, SETTINGS, UPGRADES, regions];
        let places = FortressPlaces::parse(tables, OBJECTS, &fortresses).unwrap();
        let place = |id, kind, shows: &str, region, at| BuildPlace {
            id,
            fortress_id: 1,
            kind,
            shows: shows.to_owned(),
            region,
            at,
            yaw: 0.0,
        };
        let barricade = place(
            109,
            StructureKind::Barricade,
            "STRUCTURE_BARRICADE_05",
            0x4548,
            [100.0, 20.0, 200.0],
        );
        let post = place(
            127,
            StructureKind::CommandPost,
            "STRUCTURE_HEADQUARTERS_01",
            0x4647,
            [300.0, 20.0, 400.0],
        );
        let gate = BuildPlace {
            yaw: f32::from_bits(0x3fc9_0fd7),
            ..place(
                88,
                StructureKind::Gate,
                "STRUCTURE_BIG_GATE_JA_01",
                0x4649,
                [100.0, 20.0, 50.0],
            )
        };
        assert_eq!(
            places.places,
            [barricade.clone(), post.clone(), gate.clone()]
        );
        assert_eq!([88, 110].map(|id| places.get(id)), [Some(&gate), None]);
        let steps = |object| places.steps(object).to_vec();
        assert_eq!(steps("STRUCTURE_HEADQUARTERS_00"), [post.shows.as_str()]);
        assert!(steps("STRUCTURE_HEADQUARTERS_01").is_empty());
        let barricades: Vec<_> = places.of_kind(StructureKind::Barricade).collect();
        assert_eq!(barricades, [&barricade]);
        let posts: Vec<_> = places.of_kind(StructureKind::CommandPost).collect();
        assert_eq!(posts, [&post]);
        let gate = ("STRUCTURE_POS_JA_GATE_01".to_owned(), 1);
        assert_eq!(places.gates, HashMap::from([gate]));
        assert_eq!(
            [17990, 25256].map(|at| places.fortress_at(at)),
            [Some(1), None]
        );
    }
}
