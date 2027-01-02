//! Where the data puts NPCs and monsters.
//!
//! Each row of the client's `npcpos.txt` is the place of a nest of the
//! original's server (12,367 of 12,367) [V Shard]. The nest's own row says how
//! many monsters it keeps and how soon the next one comes, but a server has
//! that table only if its user exported it from their database
//! (`docs/shard-export.md`). Without it a row is a nest of one monster, and the
//! nests of a unique monster have one together.
//!
//! The nests of the worlds of which there are copies ([`crate::gameworld`]) are in
//! that table alone.

use std::collections::HashMap;

use sro_textdata::nest::{RefAiSkill, RefHive, RefNest, RefTactics};
use sro_textdata::npcpos::NpcPos;
use sro_textdata::{LoadError, Table};

use crate::store::Position;

/// The files that say more of the rows of `npcpos.txt`, in the order
/// [`crate::refdata::RefData::add_nests`] takes them.
pub(crate) const NEST_FILES: [&str; 4] = [
    "refnest.tsv",
    "refhive.tsv",
    "reftactics.tsv",
    "refaiskill.tsv",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nest {
    /// The numbers of its row and of its hive in the tables, 0 without them.
    pub id: u32,
    pub hive_id: u32,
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
    /// Its hive, if players at the nests of that shorten their delays.
    pub crowd: Option<RefHive>,
    /// Whether its monsters come up once, `count` of them, and none for a dead one.
    pub once: bool,
    /// Whether it has no monsters until something wakes it.
    pub asleep: bool,
    pub tactics: Tactics,
    /// How many of 101 new monsters are champions or giants, and how those
    /// behave; `None` where there are none.
    pub champions: Option<(u32, Tactics)>,
}

/// How the monsters of a nest behave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tactics {
    /// The number of its row, by which it has skills of its own ([`OwnCast`]); 0 without one.
    pub id: u32,
    pub calls: Calls,
    /// How far a calm one strays from its place before it runs home.
    pub home_radius: f32,
    /// How far its target gets away before it lets go of it.
    pub chase: f32,
    /// How far past its own body it sees.
    pub sight: f32,
    /// Whether it attacks of itself who comes in sight.
    pub aggressive: bool,
    /// Whether it goes after its target however far that gets, unless its second one is in
    /// its reach.
    pub relentless: bool,
}

impl Tactics {
    /// What `row` says of monsters that have `radius` around their place. Kind 1 of
    /// `btHomingType` strays half as far again; kinds 0 and 3 of `btAggressType` attack who
    /// comes in sight, and Tiger Girl, Uruchi and Isyutaru are relentless
    /// [F OpenVSRO, e404152d5].
    fn of(row: &RefTactics, radius: u32) -> Tactics {
        let homing = if row.homing == 1 { 1.5 } else { 1.0 };
        Tactics {
            id: row.id,
            calls: Calls::of(row.id),
            home_radius: radius as f32 * homing,
            chase: row.pursuit_range as f32,
            sight: row.sight as f32,
            aggressive: matches!(row.aggression, 0 | 3),
            relentless: matches!(row.id, 33 | 63 | 113),
        }
    }

    /// Those of a monster `ref_id` without a nest, by `rows`: an ordinary one, of `rarity` 0,
    /// has those that name others for its champions, if there are any. With a radius of 0 it
    /// goes where it likes [F OpenVSRO, e404152d5].
    pub(crate) fn alone(rows: &Table<RefTactics>, ref_id: u32, rarity: u8) -> Tactics {
        let mut own = rows.rows().iter().filter(|row| row.monster == ref_id);
        let Some(first) = own.clone().next() else {
            return Tactics::default();
        };
        let row = own.find(|row| (row.champion != 0) == (rarity == 0));
        let row = row.unwrap_or(first);
        let mut tactics = Tactics::of(row, row.homing_radius);
        if row.homing_radius == 0 {
            tactics.home_radius = f32::INFINITY;
        }
        tactics
    }
}

/// When a monster casts the skills that call helpers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Calls {
    /// It draws them like its attacks.
    ByLot,
    /// Whenever it lost a tenth of its HP: the one for the fifth of its HP that it is in.
    ByStage,
    /// The same with two rows of them, one of which it draws.
    ByStageOfTwo,
    /// It draws them like its attacks, each that reaches as likely as the others.
    Evenly,
}

impl Calls {
    /// The original has these uniques in its code [F OpenVSRO, e404152d5]: Tiger Girl,
    /// Uruchi, Cerberus, Captain Ivy and the six of the Temple; Isyutaru, Lord Yarkan and
    /// Demon Shaitan; Haroeris and Seth.
    fn of(tactics: u32) -> Calls {
        match tactics {
            33 | 63 | 229 | 26_600 | 32_900 | 33_000 | 33_100 | 33_200 | 33_300 | 33_500 => {
                Calls::ByStage
            }
            113 | 154 | 185 => Calls::ByStageOfTwo,
            38_670 | 38_690 => Calls::Evenly,
            _ => Calls::ByLot,
        }
    }

    /// Whether what it lost of its HP brings it to call.
    pub fn is_by_stage(self) -> bool {
        matches!(self, Calls::ByStage | Calls::ByStageOfTwo)
    }
}

/// A skill that the monsters of a tactics do not draw, but cast when its time has come.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnCast {
    pub skill: u32,
    pub when: When,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum When {
    /// Once, as soon as it has at most so many percent of its HP.
    Below(u32),
    /// Every so many ms of its fights.
    Every(u32),
}

impl Default for Tactics {
    /// Those of a monster whose nest's row is not known. A quarter of the
    /// captured calm moves end within 252 units of the nearest row of their
    /// model (studio note 2026-11-20-monster-wander-messung) [V capture, peer
    /// vSRO]; 500 is the chase of 11,557 of the 12,110 nests [V Shard].
    fn default() -> Self {
        Tactics {
            id: 0,
            calls: Calls::ByLot,
            home_radius: 250.0,
            chase: 500.0,
            sight: 0.0,
            aggressive: false,
            relentless: false,
        }
    }
}

impl Nest {
    /// One at `position` of which nothing more is known: one monster, which comes back
    /// after the delay of most nests (4,282 of 12,110) [V Shard].
    fn new(ref_id: u32, position: Position) -> Nest {
        Nest {
            id: 0,
            hive_id: 0,
            ref_id,
            position,
            count: 1,
            spread: 0.0,
            delay: (8, 12),
            hive: None,
            crowd: None,
            once: false,
            asleep: false,
            tactics: Tactics::default(),
            champions: None,
        }
    }

    /// The nest of `row`; `None` for a row without a model.
    pub(crate) fn plain(row: &NpcPos) -> Option<Nest> {
        let position = Position::at(row.region, row.x, row.y, row.z);
        Some(Nest::new(u32::try_from(row.ref_id).ok()?, position))
    }
}

/// What the texts of [`NEST_FILES`] say.
pub(crate) struct Tables {
    casts: Vec<RefAiSkill>,
    nests: Vec<RefNest>,
    hives: Table<RefHive>,
    tactics: Table<RefTactics>,
}

impl Tables {
    pub(crate) fn parse([nests, hives, tactics, casts]: [&str; 4]) -> Result<Tables, LoadError> {
        Ok(Tables {
            casts: Table::parse(casts)?.into_rows(),
            nests: Table::parse(nests)?.into_rows(),
            hives: Table::parse(hives)?,
            tactics: Table::parse(tactics)?,
        })
    }

    /// The rows of the nests with their tactics. The original leaves out a nest without
    /// them (2,407 of 16,563); none of those is in `npcpos.txt` [V Shard].
    fn rows(&self) -> impl Iterator<Item = (&RefNest, &RefTactics)> {
        let rows = self.nests.iter();
        rows.filter_map(|row| Some((row, self.tactics.get(row.tactics)?)))
    }

    /// Tells `nests`, which are rows of `npcpos.txt`, what these tables say of them.
    ///
    /// Of which they say nothing, those of a monster that is `unique` have one
    /// together, and the next comes after 3 to 6 hours. That is what the tables say
    /// of all 70 in the open world [V Shard].
    pub(crate) fn describe(&self, nests: &mut [Nest], unique: impl Fn(u32) -> bool) {
        let mut rows_of = HashMap::<(u32, u16), Vec<_>>::new();
        for (row, tactics) in self.rows() {
            let of = rows_of.entry((tactics.monster, row.region)).or_default();
            of.push((row, tactics));
        }
        for nest in nests {
            let place = nest.position;
            let same = |a: f32, b: f32| (a - b).abs() < 0.1;
            let rows = rows_of.get(&(nest.ref_id, place.region));
            let mut rows = rows.into_iter().flatten();
            let here = |(row, _): &&(&RefNest, _)| same(row.x, place.x) && same(row.z, place.z);
            if let Some((row, tactics)) = rows.find(here) {
                self.tell(nest, row, tactics);
            } else if unique(nest.ref_id) {
                nest.delay = (10_800, 21_600);
                nest.hive = Some((nest.ref_id, 1));
            }
        }
    }

    /// The skills that the monsters of each tactics cast when their time has come, in the
    /// order of the rows; `number` finds a skill by its code name.
    pub(crate) fn own_casts(
        &self,
        number: impl Fn(&str) -> Option<u32>,
    ) -> HashMap<u32, Vec<OwnCast>> {
        let mut casts = HashMap::<u32, Vec<OwnCast>>::new();
        for row in &self.casts {
            let when = match row.condition {
                0 => When::Below(row.value),
                1 => When::Every(row.value),
                _ => continue,
            };
            if let Some(skill) = number(&row.skill) {
                let of = casts.entry(row.tactics).or_default();
                of.push(OwnCast { skill, when });
            }
        }
        casts
    }

    /// The nests of every world by its id.
    pub(crate) fn of_worlds(&self) -> HashMap<u16, Vec<Nest>> {
        let mut worlds = HashMap::<u16, Vec<Nest>>::new();
        for (row, tactics) in self.rows() {
            if let Some(hive) = self.hives.get(row.hive) {
                let position = Position::at(row.region, row.x, row.y, row.z);
                let mut nest = Nest::new(tactics.monster, position);
                self.tell(&mut nest, row, tactics);
                worlds.entry(hive.world).or_default().push(nest);
            }
        }
        worlds
    }

    /// Tells `nest` what `row` and `tactics` say of it. A limited hive lets neither a
    /// nest sleep nor its monsters come up only once [F OpenVSRO, e404152d5].
    fn tell(&self, nest: &mut Nest, row: &RefNest, tactics: &RefTactics) {
        let crowd = self.hives.get(row.hive).filter(|hive| hive.by_players == 1);
        let hive = self.hives.get(row.hive).filter(|hive| hive.count > 0);
        let champions = self.tactics.get(tactics.champion);
        (nest.id, nest.hive_id) = (row.id, row.hive);
        nest.position.heading = row.heading;
        nest.count = row.count;
        nest.spread = row.spawn_radius as f32;
        nest.delay = (row.delay_min, row.delay_max);
        nest.hive = hive.map(|hive| (hive.id, hive.count));
        nest.crowd = crowd.copied();
        nest.once = hive.is_none() && row.respawn == 0;
        nest.asleep = hive.is_none() && row.kind != 0;
        nest.tactics = Tactics::of(tactics, row.radius);
        let champions = champions.map(|theirs| Tactics::of(theirs, row.radius));
        nest.champions = champions.map(|theirs| (row.champion_percent, theirs));
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::features::testing::fight::arena;
    use crate::gameworld::{Entry, GameWorld};
    use crate::layer::Layer;
    use crate::refdata::RefData;

    /// A row of `reftactics.tsv` for the Mangnyang.
    fn tactics(id: &str, sight: &str, homing: &str, champion: &str) -> String {
        let mut row = vec!["0"; 43];
        row[..2].copy_from_slice(&[id, "1933"]);
        (row[5], row[35]) = (sight, "300");
        (row[36], row[40]) = (homing, champion);
        row.join("\t") + "\n"
    }

    /// A tactics casts what its rows say, in their order, but for what skilldata does not name.
    #[test]
    fn a_tactics_casts_what_its_rows_say() {
        let mut data = arena("");
        let casts = "1\tSKILL_CH_SWORD_BASE_01\t0\t70\t0\n1\tMSKILL_NONE\t0\t40\t0\n\
                     1\tSKILL_CH_SWORD_BASE_01\t1\t120000\t0\n";
        data.add_nests(["", "", "", casts]).unwrap();
        let both = [When::Below(70), When::Every(120_000)];
        assert_eq!(
            data.own_casts(1),
            both.map(|when| OwnCast { skill: 2, when })
        );
        assert!(data.own_casts(2).is_empty());
    }

    /// Two rows of `npcpos.txt` and the nest of the first: 15 monsters within
    /// 500 units, the next one after 8 to 12 s, at most 130 with those of its
    /// hive, which is for crowds. They stray 400 units, see 100, follow for 300 and attack of
    /// themselves. Of 101 of them 10 are champions or giants, which see 150 and
    /// stray half as far again. The second row's nest names a tactics that is
    /// missing.
    #[test]
    fn a_row_gets_what_its_nest_says() {
        let mut data = RefData::default();
        let rows = "1933\t25000\t979.0\t0.0\t1419.0\r\n1933\t25000\t100.0\t0.0\t100.0\r\n";
        data.add_npcs(rows).unwrap();
        let plain = data.nests.clone();
        let nests = "36\t2\t1\t25000\t979\t0\t1419\t-16385\t400\t500\t10\t8\t12\t15\t0\t1\t0\n\
                     37\t2\t9\t25000\t100\t0\t100\t0\t400\t500\t10\t8\t12\t15\t0\t1\t0\n";
        let hives = "2\t1\t130\t20\t30\t80\t0\t1\t1\tname\n";
        let tactics = tactics("1", "100", "0", "3") + &tactics("3", "150", "1", "0");
        data.add_nests([nests, hives, &tactics, ""]).unwrap();
        let own = Tactics {
            id: 1,
            home_radius: 400.0,
            chase: 300.0,
            sight: 100.0,
            aggressive: true,
            ..Tactics::default()
        };
        let theirs = Tactics {
            id: 3,
            home_radius: 600.0,
            sight: 150.0,
            ..own
        };
        let told = Nest {
            id: 36,
            hive_id: 2,
            position: Position {
                heading: 49_151,
                ..plain[0].position
            },
            count: 15,
            spread: 500.0,
            delay: (8, 12),
            hive: Some((2, 130)),
            crowd: Some(RefHive {
                id: 2,
                by_players: 1,
                count: 130,
                monsters_per_player: 20.0,
                speed_step: 30,
                speed_most: 80,
                world: 1,
                hatches: 1,
            }),
            tactics: own,
            champions: Some((10, theirs)),
            ..plain[0]
        };
        assert_eq!(data.nests, [told, plain[1]]);
    }

    /// The Mangnyang's first row names the second for its champions. Neither says how far one
    /// strays that has no nest. Of another monster there is no row.
    #[test]
    fn a_monster_without_a_nest_has_a_row_of_its_own() {
        let rows = tactics("1", "100", "0", "3") + &tactics("3", "150", "0", "0");
        let rows = Table::<RefTactics>::parse(&rows).unwrap();
        let of = |id, sight| Tactics {
            id,
            calls: Calls::ByLot,
            home_radius: f32::INFINITY,
            chase: 300.0,
            sight,
            aggressive: true,
            relentless: false,
        };
        assert_eq!(Tactics::alone(&rows, 1933, 0), of(1, 100.0));
        assert_eq!(Tactics::alone(&rows, 1933, 4), of(3, 150.0));
        assert_eq!(Tactics::alone(&rows, 1934, 0), Tactics::default());
    }

    /// The first nest of world 63 sleeps, and the monsters of the second come up once. The
    /// limited hive of the third lets it do neither. The fourth is of another world.
    #[test]
    fn a_world_with_copies_has_the_nests_of_its_hives() {
        let mut data = RefData::default();
        data.worlds.insert(63, GameWorld::default());
        let nest = |id, hive, respawn, kind| {
            let place = "32484\t979\t0\t1419\t0\t400\t0\t0\t0\t0\t3\t0";
            format!("{id}\t{hive}\t1\t{place}\t{respawn}\t{kind}\n")
        };
        let nests = [
            nest(1, 5, 1, 1),
            nest(2, 5, 0, 0),
            nest(3, 6, 0, 1),
            nest(4, 7, 1, 0),
        ];
        let hive = |id, count, world| format!("{id}\t0\t{count}\t0\t0\t0\t0\t{world}\t1\tname\n");
        let hives = hive(5, 0, 63) + &hive(6, 10, 63) + &hive(7, 0, 64);
        let tactics = tactics("1", "100", "0", "0");
        data.add_nests([&nests.concat(), &hives, &tactics, ""])
            .unwrap();
        let here = data.nests_in(Layer::copy(63, 1)).iter();
        let here: Vec<_> = here.map(|n| (n.asleep, n.once, n.hive)).collect();
        let limited = (false, false, Some((6, 10)));
        assert_eq!(here, [(true, false, None), (false, true, None), limited]);
        assert_eq!(data.nests, []);
    }

    /// Two rows of `npcpos.txt`, of which the second is in a world that each party has for
    /// itself.
    #[test]
    fn the_nests_of_a_world_of_parties_sleep_in_the_world_that_all_share() {
        let mut data = RefData::default();
        let rows = "1933\t25000\t979.0\t0.0\t1419.0\r\n1933\t25000\t100.0\t0.0\t100.0\r\n";
        data.add_npcs(rows).unwrap();
        let entry = Entry {
            in_party: true,
            ..Entry::default()
        };
        let world = GameWorld {
            entry,
            ..GameWorld::default()
        };
        data.worlds.insert(57, world);
        let nests = "1\t5\t1\t25000\t979\t0\t1419\t0\t400\t0\t0\t0\t0\t3\t0\t1\t0\n\
                     2\t6\t1\t25000\t100\t0\t100\t0\t400\t0\t0\t0\t0\t3\t0\t1\t0\n";
        let hives = "5\t0\t0\t0\t0\t0\t0\t1\t1\tname\n6\t0\t0\t0\t0\t0\t0\t57\t1\tname\n";
        let tactics = tactics("1", "100", "0", "0");
        data.add_nests([nests, hives, &tactics, ""]).unwrap();
        let asleep = |nests: &[Nest]| -> Vec<(u32, bool)> {
            nests.iter().map(|nest| (nest.id, nest.asleep)).collect()
        };
        assert_eq!(asleep(&data.nests), [(1, false), (2, true)]);
        let inside = data.nests_in(Layer::copy(57, 1));
        assert_eq!(asleep(inside), [(2, false)]);
    }

    /// Without the tables the Tiger Woman lives in one of her nests at a time and
    /// is gone for hours after her death; a Mangnyang is back in seconds.
    #[test]
    fn the_nests_of_a_unique_monster_have_one_together() {
        let at = |id| format!("{id}\t25000\t979.0\t0.0\t1419.0\r\n");
        let mut data = arena(&[1954, 1954, 1933].map(at).concat());
        data.add_nests([""; 4]).unwrap();
        let nests = data.nests.iter().map(|nest| (nest.delay, nest.hive));
        let unique = ((10_800, 21_600), Some((1954, 1)));
        assert!(nests.eq([unique, unique, ((8, 12), None)]));
    }

    /// The user's 12,110 nests of monsters have one each at most, or 53,895
    /// together with the tables of `docs/shard-export.md`. Of the nests 9,752 have
    /// champions and giants then, and 15,853 of the monsters come sooner for a crowd.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn the_users_nests() {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
        let dir = Path::new(&dir);
        let data = RefData::load(dir).unwrap();
        let nests = data.nests.iter();
        let nests = nests.filter(|nest| data.monster(nest.ref_id).is_some());
        let most: u32 = nests.clone().map(|nest| nest.count).sum();
        let crowded = nests.clone().filter(|nest| nest.crowd.is_some());
        let crowded: u32 = crowded.map(|nest| nest.count).sum();
        let special = nests.filter(|nest| nest.champions.is_some_and(|(share, _)| share > 0));
        let exported = dir.join(NEST_FILES[0]).exists();
        let expected = if exported {
            (53_895, 9_752, 15_853)
        } else {
            (12_110, 0, 0)
        };
        assert_eq!((most, special.count(), crowded), expected);
    }
}
