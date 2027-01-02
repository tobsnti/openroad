//! `siegefortress.txt`: one row per fortress, keyed by the id `0x385F`
//! carries. The client names the fortresses of `0x385F` with it; the server
//! needs its codenames, because the original client looks an NPC's
//! `CharacterDataRow::fortress` up here.
//!
//! Row 1 is `1 \t 1 \t FORTRESS_JANGAN \t … \t SN_FORTRESS_JANGAN \t …`, and
//! `SN_FORTRESS_JANGAN` resolves in `textdata_object.txt:5232` to **"Jangan
//! Fortress"**. The ids the table carries are 1, 3 and 6 — the same three the
//! capture shows in all 117 bodies of `packet_dump/0x385f.log`.
//!
//! The file ships no header, so five of its numeric columns are carried
//! verbatim; the sibling `siegefortressreward.txt` is the only table in this
//! family that names its own columns, and it names different ones.
//!
//! `siegefortressbattlerank.txt` is here too: the client reads the ladder
//! behind the rank byte of `0x385F` from it. So is `force_addobject.txt`, the
//! flags that show whose fortress it is.

use std::collections::BTreeMap;

use crate::{media_path, LoadError, Row, Table};

/// One row of `siegefortress.txt`, a `Table` keyed by the id `0x385F`
/// carries (column 1).
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["siegefortress.txt"], columns = 14, service)]
pub struct Fortress {
    #[row(key)]
    pub id: u32,
    /// `FORTRESS_JANGAN`. The sibling `siegefortressreward.txt` keys its own
    /// rows on this token, and its header calls it the fortress codename.
    pub codename: String,
    /// `SN_FORTRESS_JANGAN` — resolves in `textdata_object.txt`.
    #[row(skip = 1)]
    pub name_key: String,
    /// `GATE_CH` / `GATE_KT`.
    pub gate_codename: String,
    /// 1 for a small fortress, 0 for a large one [F OpenVSRO, e404152d5].
    pub small: u32,
    /// So many characters fit into it in a war [F OpenVSRO, e404152d5].
    pub places: u32,
    /// So many guards can be in it [F OpenVSRO, e404152d5].
    pub guards: u32,
    /// So many barricades can stand in it at a time [F OpenVSRO, e404152d5].
    pub barricades: u32,
    /// The kinds of shops whose taxes go to its holder, a bit for each
    /// [F OpenVSRO, e404152d5].
    pub taxes: u32,
    /// The gold that a guild pays to attack it [F OpenVSRO, e404152d5].
    pub fee: u64,
    /// `etc\fort_jangan.ddj`.
    pub icon: String,
    /// `NPC_CH_FORTRESS_OFFICIAL`.
    pub official_codename: String,
}

/// One row of `siegefortressbattlerank.txt`: six ranks with a rising point
/// threshold (45, 75, 135, 210, 300, 450) and an icon each — the ladder behind
/// the rank byte of `0x385F`.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["siegefortressbattlerank.txt"], columns = 6, service)]
pub struct BattleRank {
    /// 1..=6 in this drop.
    #[row(key)]
    pub rank: u8,
    /// Points at which the rank is reached: 45, 75, 135, 210, 300, 450.
    #[row(skip = 1)]
    pub points: u32,
    /// The skill whose buff the rank brings, and whose name it has: 21234..=21239 are
    /// `SKILL_FORT_ASSAULTING_SOILDER`..`SKILL_FORT_COMBAT_COMMANDER` in `skilldata_25000.txt`
    /// [F OpenVSRO, e404152d5].
    pub skill_id: u32,
    /// `etc\rank_centurion.ddj`.
    pub icon: String,
}

impl BattleRank {
    /// The path of its icon, as the other tables give theirs.
    pub fn icon_path(&self) -> String {
        media_path(&format!("icon\\{}", self.icon))
    }
}

/// Ordered by rank.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BattleRankTable(pub BTreeMap<u8, BattleRank>);

impl BattleRankTable {
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let rows = Table::<BattleRank>::parse(content)?.into_rows();
        Ok(BattleRankTable(
            rows.into_iter().map(|r| (r.rank, r)).collect(),
        ))
    }

    /// The highest rank whose threshold `points` reaches, if any.
    pub fn for_points(&self, points: u32) -> Option<&BattleRank> {
        self.0.values().filter(|r| r.points <= points).next_back()
    }
}

/// One row of `siegefortressitemforge.txt`: what the smith or the trainer of a fortress makes, and
/// what one piece costs the guild that holds it.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["siegefortressitemforge.txt"], columns = 6, service)]
pub struct ForgeWare {
    pub fortress_id: u32,
    pub item: u32,
    pub gold: u32,
    pub guild_points: u32,
    pub minutes: u32,
}

/// A row of `siegefortressguard.txt`: a guard or a monster that may stand in the fortress.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["siegefortressguard.txt"], columns = 3, service)]
pub struct FortressGuard {
    pub fortress_id: u32,
    pub model: u32,
}

/// A row of `refsiegedungeon.txt`: the cave that the guild of a fortress may open.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["refsiegedungeon.txt"], columns = 6, service)]
pub struct FortressCave {
    pub fortress_id: u32,
    /// The world that each cave is a copy of.
    pub world: u16,
    /// How often it may be opened in a day, 0 for as often as they like.
    pub openings: u8,
    /// What it costs to go in: gold of the character, and points of its guild.
    pub gold: u64,
    pub guild_points: u32,
}

/// A row of `refsiegeblessbuff.txt`: a buff that the manager of a fortress sells to the guild that
/// holds it and to its union.
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["refsiegeblessbuff.txt"], columns = 6, service)]
pub struct FortressBlessing {
    pub id: u32,
    pub fortress_id: u32,
    pub skill: u32,
    /// What it costs: gold of the character, and points of its guild.
    pub gold: u64,
    pub guild_points: u32,
}

/// A row of `siegefortressreward.txt`; the file's own header names the
/// columns (`FortressCodeName DependentCityRegionCodeName RGx RGy PosX PosY`).
#[derive(Debug, Clone, PartialEq, Eq, Row)]
#[row(files = ["siegefortressreward.txt"], columns = 7, service)]
pub struct FortressRewardRow {
    pub codename: String,
    pub city_region_key: String,
    pub region_x: u8,
    pub region_y: u8,
    pub pos_x: u32,
    pub pos_y: u32,
}

/// A row of `force_addobject.txt`: a flag at a gate of a fortress, or of the town next to it. The
/// file's own header names the columns.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["force_addobject.txt"], columns = 12, service)]
pub struct FortressFlag {
    /// `res\artifact\guild\flag\fortress_flag.bsr`.
    pub model: String,
    pub region_x: u8,
    pub region_z: u8,
    /// In the region; the second is the height.
    pub position: [f32; 3],
    /// Around the vertical axis, in radians.
    pub turn: f32,
    /// Whether it shows the crest of the union that holds the fortress, and not the guild's.
    #[row(skip = 1)]
    pub of_union: bool,
    /// The codename of its [`Fortress`].
    pub fortress: String,
}

impl FortressFlag {
    pub fn model_path(&self) -> String {
        format!("data://{}", self.model.replace('\\', "/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Transcribed from the user's `textdata/siegefortress.txt`, tabs and all.
    /// The Korean column is replaced by `?` the way the file itself stores it
    /// in this drop.
    const FORTRESS_ROWS: &str = "1\t1\tFORTRESS_JANGAN\t????\tSN_FORTRESS_JANGAN\tGATE_CH\t0\t300\t30\t25\t63\t1000000\tetc\\fort_jangan.ddj\tNPC_CH_FORTRESS_OFFICIAL\t\n\
         1\t3\tFORTRESS_HOTAN\t????\tSN_FORTRESS_HOTAN\tGATE_KT\t0\t300\t30\t25\t63\t1000000\tetc\\fort_hotan.ddj\tNPC_KT_FORTRESS_OFFICIAL\t\n\
         1\t6\tFORTRESS_BIJEOKDAN\t?????\tSN_FORTRESS_BIJEOKDAN\tGATE_CH\t1\t200\t15\t20\t96\t500000\tetc\\fort_bijeokdan.ddj\tNPC_KT_FORTRESS_OFFICIAL\t";

    /// The ids the table carries are the ids the wire carries: 1, 3 and 6 are
    /// what all 117 captured `0x385F` bodies hold.
    #[test]
    fn the_table_holds_the_three_ids_the_capture_shows() {
        let table = Table::<Fortress>::parse(FORTRESS_ROWS).unwrap();
        assert_eq!(ids(&table), vec![1, 3, 6]);
        let jangan = table.get(1).expect("id 1");
        assert_eq!(jangan.codename, "FORTRESS_JANGAN");
        assert_eq!(jangan.name_key, "SN_FORTRESS_JANGAN");
        assert_eq!(jangan.icon, "etc\\fort_jangan.ddj");
        assert_eq!(jangan.official_codename, "NPC_CH_FORTRESS_OFFICIAL");
    }

    #[test]
    fn a_fortress_says_what_fits_into_it_and_what_it_costs_and_brings() {
        let table = Table::<Fortress>::parse(FORTRESS_ROWS).unwrap();
        let [jangan, bandits] = [1, 6].map(|id| table.get(id).unwrap());
        assert_eq!((jangan.places, jangan.fee), (300, 1_000_000));
        let rest = |row: &Fortress| [row.guards, row.barricades, row.taxes];
        assert_eq!(rest(jangan), [30, 25, 63]);
        assert_eq!((bandits.places, bandits.fee), (200, 500_000));
        assert_eq!(rest(bandits), [15, 20, 96]);
    }

    fn ids(table: &Table<Fortress>) -> Vec<u32> {
        table.rows().iter().map(|f| f.id).collect()
    }

    /// A row from another service and a comment are no rows; a short row is
    /// an error rather than a row parsed into nonsense — the next client
    /// version is the likely source of all three.
    #[test]
    fn foreign_and_comment_rows_are_skipped_and_a_short_row_is_an_error() {
        let mixed =
            format!("//\tcomment\n0\t9\tDISABLED\t\t\t\t0\t0\t0\t0\t0\t0\t\t\n{FORTRESS_ROWS}");
        let table = Table::<Fortress>::parse(&mixed).unwrap();
        assert_eq!(ids(&table), vec![1, 3, 6]);
        let error = Table::<Fortress>::parse("1\t7\tSHORT\n").unwrap_err();
        assert_eq!(
            error.to_string(),
            "siegefortress.txt:1: column 4 is missing"
        );
    }

    /// From `refsiegeblessbuff.txt`: the speed that the bandits' fortress gives.
    #[test]
    fn a_blessing_names_its_fortress_its_skill_and_its_price() {
        let table = Table::<FortressBlessing>::parse("1\t5\t6\t32091\t120000\t800\r\n").unwrap();
        let speed = FortressBlessing {
            id: 5,
            fortress_id: 6,
            skill: 32091,
            gold: 120_000,
            guild_points: 800,
        };
        assert_eq!(table.rows(), [speed]);
    }

    /// Transcribed from `textdata/siegefortressbattlerank.txt`.
    const RANK_ROWS: &str = "1\t1\t???\t45\t21234\tetc\\rank_assault_soilder.ddj\t\n\
         1\t2\t?????\t75\t21235\tetc\\rank_elite_assault_soilder.ddj\t\n\
         1\t3\t????\t135\t21236\tetc\\rank_centurion.ddj\t\n\
         1\t4\t????\t210\t21237\tetc\\rank_assault_leader.ddj\t\n\
         1\t5\t?????\t300\t21238\tetc\\rank_elite_guard.ddj\t\n\
         1\t6\t????\t450\t21239\tetc\\rank_combat_commander.ddj\t";

    #[test]
    fn the_rank_ladder_rises_and_each_rank_has_its_skill() {
        let table = BattleRankTable::parse(RANK_ROWS).unwrap();
        assert_eq!(
            table.0.values().map(|r| r.points).collect::<Vec<_>>(),
            vec![45, 75, 135, 210, 300, 450]
        );
        assert_eq!(
            table.0.values().map(|r| r.skill_id).collect::<Vec<_>>(),
            vec![21234, 21235, 21236, 21237, 21238, 21239]
        );
        let icon = "media://icon/etc/rank_centurion.ddj";
        assert_eq!(table.0[&3].icon_path(), icon);
    }

    /// Two rows of `textdata/force_addobject.txt`, its comments left out.
    const FLAG_ROWS: &str = "1\tres\\artifact\\guild\\flag\\fortress_flag.bsr\t168\t96\t800\t218\t1620\t0\t0\t0\tFORTRESS_JANGAN\t\n\
         1\tres\\artifact\\guild\\flag\\fortress_flag.bsr\t169\t98\t1720\t218\t60\t1.5707959\t0\t1\tFORTRESS_JANGAN\t";

    #[test]
    fn a_flag_has_a_place_and_shows_the_crest_of_the_guild_or_of_the_union() {
        let table = Table::<FortressFlag>::parse(FLAG_ROWS).unwrap();
        let [guild, union] = table.rows() else {
            panic!("two flags");
        };
        assert_eq!((guild.region_x, guild.region_z), (168, 96));
        assert_eq!(guild.position, [800.0, 218.0, 1620.0]);
        assert_eq!(guild.fortress, "FORTRESS_JANGAN");
        assert_eq!([guild.of_union, union.of_union], [false, true]);
        assert!((union.turn - std::f32::consts::FRAC_PI_2).abs() < 0.001);
        let model = "data://res/artifact/guild/flag/fortress_flag.bsr";
        assert_eq!(guild.model_path(), model);
    }

    /// Below the first threshold there is no rank at all — the ladder starts at
    /// 45, so 44 points is not rank 1 by rounding down.
    #[test]
    fn points_below_the_first_threshold_have_no_rank() {
        let table = BattleRankTable::parse(RANK_ROWS).unwrap();
        assert!(table.for_points(44).is_none());
        assert_eq!(table.for_points(45).unwrap().rank, 1);
        assert_eq!(table.for_points(449).unwrap().rank, 5);
        assert_eq!(table.for_points(1_000).unwrap().rank, 6);
    }
}
