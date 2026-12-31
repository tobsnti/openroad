//! Where monsters come from, how they behave and what they resist: seven tables
//! of the vSRO server's shard database, which the client's `textdata` does not
//! hold. The user exports them from their own database backup into files next
//! to the `textdata` tables; without them a server has only `npcpos.txt`.
//!
//! A [`RefNest`] is a place that keeps up to so many monsters of one kind
//! alive: each row of `npcpos.txt` is the place of one nest (12,367 of 12,367)
//! [V Shard, Tab_RefNest]. Its [`RefHive`] limits nests together, its
//! [`RefTactics`] says which monster it is and how that monster behaves, and
//! [`RefAiSkill`] lists the skills a behaviour casts on a condition. A
//! [`RefObjCharExtraSkill`] has more skills of one monster. A
//! [`RefObjChar`] says how well a monster resists, and [`RefObjCommon`] which
//! one is the monster's. What the server does with each column is
//! [F OpenVSRO, e404152d5] unless marked.

use crate::npcpos::region as unsigned;
use crate::Row;

/// `Tab_RefNest`: one nest.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["refnest.tsv"], columns = 17)]
pub struct RefNest {
    #[row(key)]
    pub id: u32,
    pub hive: u32,
    pub tactics: u32,
    /// Signed in the file, as in `npcpos.txt`.
    #[row(with = unsigned)]
    pub region: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// 65535 is the full circle; signed in the file. Only NPCs and unique
    /// monsters spawn facing it.
    #[row(with = unsigned)]
    pub heading: u16,
    /// How far a monster strays before it runs home.
    pub radius: u32,
    /// How far from the place a monster spawns at most.
    pub spawn_radius: u32,
    /// The chance of a champion or giant instead, if the tactics has one.
    pub champion_percent: u32,
    /// The wait before the next monster, in seconds: a draw between the two.
    pub delay_min: u32,
    pub delay_max: u32,
    /// The most monsters of the nest alive at a time.
    pub count: u32,
    pub flag: u8,
    /// 0: no monster comes back once `count` have spawned.
    pub respawn: u8,
    /// Only a nest of kind 0 spawns by itself.
    pub kind: u8,
}

/// `Tab_RefHive`: nests that count together.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["refhive.tsv"], columns = 10)]
pub struct RefHive {
    #[row(key)]
    pub id: u32,
    /// 1: players near the nests shorten their delays (the next fields).
    pub by_players: u8,
    /// The most monsters of all its nests alive at a time, 0 for no limit.
    /// With 1 a unique monster lives at one of its nests.
    pub count: u32,
    pub monsters_per_player: f32,
    /// By how many percent a step of players shortens the delay, and at most.
    pub speed_step: u32,
    pub speed_most: u32,
    /// The game world the nests belong to; 1 is the open world.
    #[row(skip = 1)]
    pub world: u16,
    /// 1 for monsters, 2 for NPCs [V Shard, against characterdata].
    pub hatches: u16,
}

/// `Tab_RefTactics`: how a monster behaves. The columns skipped here are not
/// read by the server's AI.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["reftactics.tsv"], columns = 43)]
pub struct RefTactics {
    #[row(key)]
    pub id: u32,
    /// The monster's ref id.
    pub monster: u32,
    /// How far it sees, past its own radius.
    #[row(skip = 3)]
    pub sight: u32,
    /// 0 and 3 attack who comes in sight, 1 only defends itself, 2 is drawn
    /// at the spawn: `aggression_percent` attack in sight.
    pub aggression: u8,
    pub aggression_percent: u32,
    /// 0 keeps its target, 1 turns on whoever hit it last, 2 weighs the
    /// threat of two attackers.
    pub change_target: u8,
    /// 2 never calls for help, or never answers a call.
    pub calls_help: u8,
    pub answers_help: u8,
    /// 1: gives up a target further than `pursuit_range`; 0 and 2 never do.
    #[row(skip = 23)]
    pub pursuit: u8,
    pub pursuit_range: u32,
    /// 0 strays up to the nest's radius, 1 half as far again.
    pub homing: u8,
    /// The radius of a monster without a nest.
    pub homing_radius: u32,
    /// 0 never flees.
    #[row(skip = 1)]
    pub flees: u8,
    /// The tactics of its champions and giants, 0 if it has none.
    pub champion: u32,
    pub options: u32,
}

/// `Tab_RefAISkill`: a skill cast on a condition instead of by lot.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["refaiskill.tsv"], columns = 5)]
pub struct RefAiSkill {
    pub tactics: u32,
    /// The skill's code name in skilldata.
    pub skill: String,
    /// 0: once, at `value` percent HP or less. 1: every `value` ms.
    pub condition: u8,
    pub value: u32,
    pub option: u32,
}

/// `_RefObjChar`: what a character keeps off of each state that a hit brings, in percent
/// of its strength, but from the sleep on in percent of its chance. Of the columns skipped
/// here two are for states that no skill brings by chance, and `characterdata` has the others.
#[derive(Debug, Clone, Copy, Default, PartialEq, Row)]
#[row(files = ["refobjchar.tsv"], columns = 81)]
pub struct RefObjChar {
    #[row(key)]
    pub id: u32,
    #[row(skip = 4)]
    pub freezing: u32,
    pub frostbite: u32,
    pub burn: u32,
    pub shock: u32,
    pub poison: u32,
    pub zombie: u32,
    pub sleep: u32,
    pub root: u32,
    pub slow: u32,
    pub fear: u32,
    pub myopia: u32,
    pub bleeding: u32,
    #[row(skip = 1)]
    pub darkness: u32,
    pub stun: u32,
    pub disease: u32,
    pub confusion: u32,
    pub decay: u32,
    pub weaken: u32,
    pub impotent: u32,
    pub division: u32,
    pub panic: u32,
    pub combustion: u32,
    #[row(skip = 1)]
    pub bomb: u32,
}

/// `_RefObjCharExtraSkill`: more skills of a monster than its row in `characterdata` has
/// room for. The table has one row, that of Seth.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["refobjcharextraskill.tsv"], columns = 22)]
pub struct RefObjCharExtraSkill {
    #[row(skip = 1)]
    pub character: u32,
    /// 0 for none.
    pub skills: [u32; 20],
}

/// `_RefObjCommon`: every model and item, exported with these two columns.
/// `characterdata` and `itemdata` have the others.
#[derive(Debug, Clone, Copy, PartialEq, Row)]
#[row(files = ["refobjcommon.tsv"], columns = 2)]
pub struct RefObjCommon {
    /// The ref id.
    #[row(key)]
    pub id: u32,
    /// A character's row in `_RefObjChar`; an item's is in another table.
    pub link: u32,
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::Table;

    /// The row `R` reads from a line whose every column holds its own number,
    /// but for `text`, and the service flag, which is not 0: a field read from
    /// the wrong column shows its number.
    pub(crate) fn numbered<R: Row>(text: Option<usize>) -> Table<R> {
        let column = |at: usize| match text {
            Some(t) if t == at => "SKILL_X".to_owned(),
            _ if at == 0 && R::SERVICE => "255".to_owned(),
            _ => at.to_string(),
        };
        let line: Vec<_> = (0..R::COLUMNS).map(column).collect();
        Table::parse(&line.join("\t")).unwrap()
    }

    #[test]
    fn each_field_reads_its_own_column() {
        let nest = RefNest {
            id: 0,
            hive: 1,
            tactics: 2,
            region: 3,
            x: 4.0,
            y: 5.0,
            z: 6.0,
            heading: 7,
            radius: 8,
            spawn_radius: 9,
            champion_percent: 10,
            delay_min: 11,
            delay_max: 12,
            count: 13,
            flag: 14,
            respawn: 15,
            kind: 16,
        };
        assert_eq!(numbered::<RefNest>(None).rows(), [nest]);
        let hive = RefHive {
            id: 0,
            by_players: 1,
            count: 2,
            monsters_per_player: 3.0,
            speed_step: 4,
            speed_most: 5,
            world: 7,
            hatches: 8,
        };
        assert_eq!(numbered::<RefHive>(None).rows(), [hive]);
        let tactics = RefTactics {
            id: 0,
            monster: 1,
            sight: 5,
            aggression: 6,
            aggression_percent: 7,
            change_target: 8,
            calls_help: 9,
            answers_help: 10,
            pursuit: 34,
            pursuit_range: 35,
            homing: 36,
            homing_radius: 37,
            flees: 39,
            champion: 40,
            options: 41,
        };
        assert_eq!(numbered::<RefTactics>(None).rows(), [tactics]);
        let skill = RefAiSkill {
            tactics: 0,
            skill: "SKILL_X".to_owned(),
            condition: 2,
            value: 3,
            option: 4,
        };
        assert_eq!(numbered::<RefAiSkill>(Some(1)).rows(), [skill]);
        let more = RefObjCharExtraSkill {
            character: 1,
            skills: std::array::from_fn(|at| at as u32 + 2),
        };
        assert_eq!(numbered::<RefObjCharExtraSkill>(None).rows(), [more]);
        let character = RefObjChar {
            id: 0,
            freezing: 5,
            frostbite: 6,
            burn: 7,
            shock: 8,
            poison: 9,
            zombie: 10,
            sleep: 11,
            root: 12,
            slow: 13,
            fear: 14,
            myopia: 15,
            bleeding: 16,
            darkness: 18,
            stun: 19,
            disease: 20,
            confusion: 21,
            decay: 22,
            weaken: 23,
            impotent: 24,
            division: 25,
            panic: 26,
            combustion: 27,
            bomb: 29,
        };
        assert_eq!(numbered::<RefObjChar>(None).rows(), [character]);
    }

    /// The export writes region and heading as the database holds them: a
    /// dungeon region and a heading past the half circle are negative.
    #[test]
    fn a_negative_region_and_heading_are_the_unsigned_ones() {
        let row = "7\t3\t41\t-32766\t1.5\t0.0\t-2.0\t-16384\t400\t300\t10\t8\t12\t5\t0\t1\t0";
        let table = Table::<RefNest>::parse(&format!("// dwNestID\n{row}\n")).unwrap();
        let nest = table.get(7).unwrap();
        assert_eq!((nest.region, nest.heading), (0x8002, 0xC000));
    }
}
