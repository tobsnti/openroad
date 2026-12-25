//! Where the data puts NPCs and monsters.
//!
//! Each row of the client's `npcpos.txt` is the place of a nest of the
//! original's server (12,367 of 12,367) [V Shard]. The nest's own row says how
//! many monsters it keeps and how soon the next one comes, but a server has
//! that table only if its user exported it from their database
//! (`docs/shard-export.md`). Without it a row is a nest of one monster.

use std::collections::HashMap;

use sro_textdata::nest::{RefHive, RefNest, RefTactics};
use sro_textdata::npcpos::NpcPos;
use sro_textdata::{LoadError, Table};

use crate::store::Position;

/// The files that say more of the rows of `npcpos.txt`, in the order
/// [`crate::refdata::RefData::add_nests`] takes them.
pub(crate) const NEST_FILES: [&str; 3] = ["refnest.tsv", "refhive.tsv", "reftactics.tsv"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nest {
    /// The model of its NPC or of its monsters.
    pub ref_id: u32,
    pub position: Position,
    /// The most monsters it has at a time.
    pub count: u32,
    /// How far from its place a monster comes up at most.
    pub spread: f32,
    /// The least and the most seconds until its next monster.
    pub delay: (u32, u32),
    /// The hive whose nests together have at most so many monsters.
    pub hive: Option<(u32, u32)>,
    pub tactics: Tactics,
}

/// How the monsters of a nest behave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tactics {
    /// How far a calm one strays from its place before it runs home.
    pub home_radius: f32,
    /// How far its target gets away before it lets go of it.
    pub chase: f32,
    /// How far past its own body it sees.
    pub sight: f32,
    /// Whether it attacks of itself who comes in sight.
    pub aggressive: bool,
}

impl Default for Tactics {
    /// Those of a monster whose nest's row is not known. A quarter of the
    /// captured calm moves end within 252 units of the nearest row of their
    /// model (studio note 2026-11-20-monster-wander-messung) [V capture, peer
    /// vSRO]; 500 is the chase of 11,557 of the 12,110 nests [V Shard].
    fn default() -> Self {
        Tactics {
            home_radius: 250.0,
            chase: 500.0,
            sight: 0.0,
            aggressive: false,
        }
    }
}

impl Nest {
    /// What `row` is when nothing more is known of it: one monster, which comes
    /// back after the delay of most nests (4,282 of 12,110) [V Shard]. `None`
    /// for a row without a model.
    pub(crate) fn plain(row: &NpcPos) -> Option<Nest> {
        Some(Nest {
            ref_id: u32::try_from(row.ref_id).ok()?,
            position: Position {
                region: row.region,
                x: row.x,
                y: row.y,
                z: row.z,
                heading: 0,
            },
            count: 1,
            spread: 0.0,
            delay: (8, 12),
            hive: None,
            tactics: Tactics::default(),
        })
    }
}

/// Tells `nests` what the texts of [`NEST_FILES`] say of them. The original
/// leaves out a nest without its tactics (2,407 of 16,563); none of those is in
/// `npcpos.txt` [V Shard].
pub(crate) fn describe(nests: &mut [Nest], tables: [&str; 3]) -> Result<(), LoadError> {
    let [rows, hives, tactics] = tables;
    let hives = Table::<RefHive>::parse(hives)?;
    let tactics = Table::<RefTactics>::parse(tactics)?;
    let mut rows_of = HashMap::<(u32, u16), Vec<(RefNest, &RefTactics)>>::new();
    for row in Table::<RefNest>::parse(rows)?.into_rows() {
        if let Some(tactics) = tactics.get(row.tactics) {
            let of = rows_of.entry((tactics.monster, row.region)).or_default();
            of.push((row, tactics));
        }
    }
    for nest in nests {
        let place = nest.position;
        let same = |a: f32, b: f32| (a - b).abs() < 0.1;
        let rows = rows_of.get(&(nest.ref_id, place.region));
        let mut rows = rows.into_iter().flatten();
        let here = |(row, _): &&(RefNest, _)| same(row.x, place.x) && same(row.z, place.z);
        let Some((row, tactics)) = rows.find(here) else {
            continue;
        };
        nest.position.heading = row.heading;
        nest.count = row.count;
        nest.spread = row.spawn_radius as f32;
        nest.delay = (row.delay_min, row.delay_max);
        let hive = hives.get(row.hive).filter(|hive| hive.count > 0);
        nest.hive = hive.map(|hive| (hive.id, hive.count));
        // Kind 1 of `btHomingType` strays half as far again; kinds 0 and 3 of
        // `btAggressType` attack who comes in sight [F OpenVSRO, e404152d5].
        let homing = if tactics.homing == 1 { 1.5 } else { 1.0 };
        nest.tactics = Tactics {
            home_radius: row.radius as f32 * homing,
            chase: tactics.pursuit_range as f32,
            sight: tactics.sight as f32,
            aggressive: matches!(tactics.aggression, 0 | 3),
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::refdata::RefData;

    /// Two rows of `npcpos.txt` and the nest of the first: 15 monsters within
    /// 500 units, the next one after 8 to 12 s, at most 130 with those of its
    /// hive. They stray 400 units, see 100, follow for 300 and attack of
    /// themselves. The second row's nest names a tactics that is missing.
    #[test]
    fn a_row_gets_what_its_nest_says() {
        let mut data = RefData::default();
        let rows = "1933\t25000\t979.0\t0.0\t1419.0\r\n1933\t25000\t100.0\t0.0\t100.0\r\n";
        data.add_npcs(rows).unwrap();
        let plain = data.nests.clone();
        let nests = "36\t2\t1\t25000\t979\t0\t1419\t-16385\t400\t500\t10\t8\t12\t15\t0\t1\t0\n\
                     37\t2\t9\t25000\t100\t0\t100\t0\t400\t500\t10\t8\t12\t15\t0\t1\t0\n";
        let hives = "2\t0\t130\t0\t0\t0\t0\t1\t1\tname\n";
        let mut tactics = vec!["0"; 43];
        tactics[..2].copy_from_slice(&["1", "1933"]);
        (tactics[5], tactics[35]) = ("100", "300");
        data.add_nests([nests, hives, &tactics.join("\t")]).unwrap();
        let told = Nest {
            position: Position {
                heading: 49_151,
                ..plain[0].position
            },
            count: 15,
            spread: 500.0,
            delay: (8, 12),
            hive: Some((2, 130)),
            tactics: Tactics {
                home_radius: 400.0,
                chase: 300.0,
                sight: 100.0,
                aggressive: true,
            },
            ..plain[0]
        };
        assert_eq!(data.nests, [told, plain[1]]);
    }

    /// The user's 12,110 nests of monsters have one each at most, or 53,895
    /// together with the tables of `docs/shard-export.md`.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn the_users_nests() {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
        let dir = Path::new(&dir);
        let data = RefData::load(dir).unwrap();
        let nests = data.nests.iter();
        let nests = nests.filter(|nest| data.monster(nest.ref_id).is_some());
        let most: u32 = nests.map(|nest| nest.count).sum();
        let exported = dir.join(NEST_FILES[0]).exists();
        assert_eq!(most, if exported { 53_895 } else { 12_110 });
    }
}
