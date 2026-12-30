//! magicoption.txt — the definitions of item "blue" (magic) options.
//!
//! An equipment item's magic params (0x3013) reference these rows by id: each
//! `MagicParam`'s `kind` is the
//! option id (col 1) and its `value` is the rolled magnitude. The row supplies
//! the `MATTR_*` code name (col 2) and the display operator (col 3). The table
//! carries no localized `SN_*` key, so [`mattr_display`] maps the codes to
//! English inline.

use std::collections::HashMap;
use std::ops::Deref;

use crate::itemdata::ItemDataRow;
use crate::skilldata::fourcc;
use crate::{LoadError, Row, Table};

/// The name of the option of an item that nobody can repair.
pub const NOT_REPARABLE: &str = "MATTR_NOT_REPARABLE";

/// The name of the option of an honor item: how often it can still be repaired.
pub const REPAIR: &str = "MATTR_REPAIR";

/// The tag of "Immortal": a failure of an elixir does not destroy the item.
pub const IMMORTAL: &str = "atha";
/// The tag of "Steady": a failure costs the item no durability.
pub const STEADY: &str = "soli";
/// The tag of "Astral": a failure leaves some of the plus.
pub const ASTRAL: &str = "astr";
/// The tag of "Lucky": the chance of an elixir is better.
pub const LUCKY: &str = "luck";
/// The tag of "Attribute Assimilation": a stone changes no value but the one it is for.
pub const ASSIMILATION_GUARD: &str = "ape";
/// The tag of "Available Number of Repair", which only an honor item has.
pub const REPAIRS: &str = "rep";

/// The options whose amount counts how often they still help, by their tags, and how often
/// they do at most by the stones that an item got [F OpenVSRO, e404152d5].
const COUNTED: [(&str, u16); 6] = [
    (IMMORTAL, 6),
    (STEADY, 6),
    (ASTRAL, 6),
    (LUCKY, 6),
    (ASSIMILATION_GUARD, 6),
    (REPAIRS, 7),
];

/// One magic option ("blue" stat): what it is on equipment of one degree. Column 0
/// is `1` in every row and not read.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["magicoption.txt"], columns = 49)]
pub struct MagicOptionRow {
    #[row(skip = 1, key)]
    pub id: u32,
    /// `MATTR_*`, the same in the rows of all degrees.
    pub codename: String,
    /// Display operator: `"+"`, `"-"`, `"-@"`.
    pub op: String,
    pub degree: u8,
    /// With which degree an item falls, whatever its own: the first at which the chances
    /// of the degrees so far add up to a draw between 0 and 1 [F OpenVSRO, e404152d5].
    pub chance: f32,
    /// What it does, in up to four letters.
    #[row(skip = 1)]
    tag: i64,
    /// Two amounts in each.
    amounts: [u32; 3],
    /// The kinds of equipment it is for, with a `1` behind each.
    #[row(skip = 18)]
    kinds: [String; 20],
}

/// The kinds of equipment that the table names, by the third type ids and, for a
/// single piece, the fourth [F OpenVSRO, e404152d5].
const KINDS: [(&str, &[u32], Option<u32>); 18] = [
    ("weapon", &[6], None),
    ("shield", &[4], None),
    ("armor", ARMOR, None),
    ("helm", ARMOR, Some(1)),
    ("mail", ARMOR, Some(3)),
    ("pants", ARMOR, Some(4)),
    ("accessory", ACCESSORY, None),
    ("earring", ACCESSORY, Some(1)),
    ("necklace", ACCESSORY, Some(2)),
    ("ring", ACCESSORY, Some(3)),
    ("trader", &[7], Some(1)),
    ("thief", &[7], Some(2)),
    ("hunter", &[7], Some(3)),
    ("avatar_helm", &[13], Some(1)),
    ("avatar_mail", &[13], Some(2)),
    ("avatar_mail_addon", &[13], Some(3)),
    ("avatar_extra", &[13], Some(4)),
    ("avatar_special_armlet", &[14], Some(1)),
];
const ARMOR: &[u32] = &[1, 2, 3, 9, 10, 11];
const ACCESSORY: &[u32] = &[5, 12];

/// The durability that an item has at most if its kind gives it `whole` and its options
/// `percent` more ([`MagicOptionRow::durability`]). The change is reckoned in double as in
/// the original, which cuts off what is behind its comma [F OpenVSRO, e404152d5].
pub fn most_durability(whole: f32, percent: i64) -> u32 {
    let whole = f64::from(whole).trunc();
    let change = percent as f64 / 100.0 * whole;
    (whole + change.trunc()) as u32
}

/// magicoption.txt keyed by option id (col 1).
#[derive(Debug, Clone, Default)]
pub struct MagicOptionData(pub HashMap<u32, MagicOptionRow>);

impl MagicOptionData {
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let rows = Table::<MagicOptionRow>::parse(content)?.into_rows();
        let rows = rows.into_iter().map(|row| (row.id, row));
        Ok(MagicOptionData(rows.collect()))
    }

    /// What `stone`, a magic stone, gives to equipment of its own degree. There is none
    /// for that of another.
    pub fn given_by(&self, stone: &ItemDataRow) -> Option<&MagicOptionRow> {
        let (name, degree) = (stone.param_desc(1)?, stone.param(1)?);
        let mut rows = self.0.values();
        rows.find(|row| row.codename == name && i64::from(row.degree) == degree)
    }

    /// The rows of the option `name`, from the first degree on.
    pub fn degrees(&self, name: &str) -> Vec<&MagicOptionRow> {
        let rows = self.0.values().filter(|row| row.codename == name);
        let mut rows = Vec::from_iter(rows);
        rows.sort_by_key(|row| row.degree);
        rows
    }
}

impl Deref for MagicOptionData {
    type Target = HashMap<u32, MagicOptionRow>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl MagicOptionRow {
    /// Whether it does what `tag` stands for.
    pub fn is(&self, tag: &str) -> bool {
        fourcc(tag) == Some(self.tag)
    }

    /// Its tag and how often it helps at most, if its amount counts how often it still
    /// does.
    pub fn counted(&self) -> Option<(&'static str, u16)> {
        COUNTED.into_iter().find(|(tag, _)| self.is(tag))
    }

    /// Whether it does what `other` does. An item has only one of the two by its stones.
    pub fn does_as(&self, other: &MagicOptionRow) -> bool {
        self.tag == other.tag
    }

    /// Whether `item` can have it.
    pub fn fits(&self, item: &ItemDataRow) -> bool {
        let Some((3, 1, tid3, tid4)) = item.type_ids() else {
            return false;
        };
        KINDS.iter().any(|(name, tid3s, piece)| {
            let is_one = tid3s.contains(&tid3) && piece.is_none_or(|piece| piece == tid4);
            is_one && self.kinds.iter().any(|kind| kind == name)
        })
    }

    /// How much of it a stone may give: each of these as often as the others. Of
    /// the options that no stone gives, some keep other numbers there.
    pub fn amounts(&self) -> Vec<u16> {
        let halves = self
            .amounts
            .iter()
            .flat_map(|two| [two >> 16, two & 0xFFFF]);
        let amounts = halves.filter(|amount| *amount > 0);
        amounts.map(|amount| amount as u16).collect()
    }

    /// How much of it a smith gives a costume: from the second of the amounts to the third
    /// [F OpenVSRO, e404152d5], and the two are the same for all that a costume can have.
    pub fn of_a_costume(&self) -> u16 {
        self.amounts[1] as u16
    }

    /// By how many percent an `amount` of it raises or lowers the durability its item has
    /// at most. An item that nobody can repair has much more, whatever its amount
    /// [F OpenVSRO, e404152d5].
    pub fn durability(&self, amount: u32) -> i64 {
        match &self.codename[..] {
            "MATTR_DUR" | "MATTR_DUR_SET" => amount.into(),
            "MATTR_DEC_MAXDUR" => -i64::from(amount),
            NOT_REPARABLE => self.amounts[1].into(),
            _ => 0,
        }
    }

    /// Whether the option is an effect that has no magnitude: [`NOT_REPARABLE`] and what
    /// only counts how often it helps.
    fn is_flag(&self) -> bool {
        self.counted().is_some() || self.codename == NOT_REPARABLE
    }

    /// Whether the option is a **drawback** rather than a bonus — a blue line
    /// that costs the player something.
    ///
    /// Only `MATTR_NOT_REPARABLE` qualifies today, and it is the one the
    /// tooltip has to shout about: it rides along with a large
    /// `MATTR_DUR` ("Durability 400% increased") on the same item, so the two
    /// read as one uniformly-good block unless the drawback is coloured apart
    /// from it. `MATTR_DEC_MAXDUR` is *not* included — it is a percentage
    /// option whose own text already says "decreased", so the number carries
    /// the sign. Add codes here only when the text alone cannot.
    pub fn is_penalty(&self) -> bool {
        self.codename == NOT_REPARABLE
    }

    /// Whether the option's magnitude is a percentage ("rate"-type blues:
    /// durability, attack/parry/block rate) rather than a flat point bonus
    /// (STR/INT/HP/MP/critical/resistances). The magicoption table has no
    /// unit column, so this is classified by code name.
    pub fn is_percent(&self) -> bool {
        let c = self.codename.as_str();
        if let Some(of_a_costume) = c.strip_prefix("MATTR_AVATAR_") {
            let nth = ['_', '2', '3', '4'];
            let points = ["STR", "INT", "HP", "MP"];
            return !points.contains(&of_a_costume.trim_end_matches(nth));
        }
        matches!(
            c,
            "MATTR_DUR"
                | "MATTR_DUR_SET"
                | "MATTR_DEC_MAXDUR"
                | "MATTR_HR"
                | "MATTR_NASRUN_HPNA"
                | "MATTR_NASRUN_MPNA"
        ) || c.contains("_ER")
            || c.contains("BLOCKRATE")
    }

    /// The tooltip line for this option given the item's rolled `value`. How often it still
    /// helps ([`counted`](Self::counted)) is not in it.
    pub fn format(&self, value: u32) -> String {
        let name = mattr_display(&self.codename);
        if self.is_flag() {
            name
        } else if self.is_percent() {
            let verb = if self.op.starts_with('-') {
                "decreased"
            } else if name == IGNORES_DEFENSE {
                "probability"
            } else {
                "increased"
            };
            format!("{name} {value}% {verb}")
        } else {
            let sign = if self.op.starts_with('-') { "-" } else { "+" };
            format!("{name} {sign}{value}")
        }
    }
}

/// The one whose percentage is a chance.
const IGNORES_DEFENSE: &str = "Ignore Monster Defense";

/// English display name for a `MATTR_*` magic-option code. Set/avatar/3-job
/// variants fold onto their base stat; unknown codes fall back to a title-cased
/// version of the stripped code so nothing renders as a raw `MATTR_*` token.
///
/// The two primary stats are abbreviated **STR** / **INT** rather than spelled
/// out. They are the only entries here that name a stat the rest of the client
/// already abbreviates — the character window's own rows are `PARAM_STR` /
/// `PARAM_INT` — and a blue line reading "Strength +3" next to a white one
/// reading "STR" was the same stat under two names in one tooltip.
pub fn mattr_display(codename: &str) -> String {
    let known = match codename {
        "MATTR_STR" | "MATTR_STR_SET" | "MATTR_STR_3JOB" | "MATTR_STR_AVATAR"
        | "MATTR_AVATAR_STR" | "MATTR_AVATAR_STR_2" | "MATTR_AVATAR_STR_3"
        | "MATTR_AVATAR_STR_4" => "STR",
        "MATTR_INT" | "MATTR_INT_SET" | "MATTR_INT_3JOB" | "MATTR_INT_AVATAR"
        | "MATTR_AVATAR_INT" | "MATTR_AVATAR_INT_2" | "MATTR_AVATAR_INT_3"
        | "MATTR_AVATAR_INT_4" => "INT",
        "MATTR_DUR" | "MATTR_DUR_SET" => "Durability",
        "MATTR_DEC_MAXDUR" => "Max Durability",
        "MATTR_HR" | "MATTR_AVATAR_HR" => "Attack Rate",
        "MATTR_ER" | "MATTR_ER_SET" | "MATTR_AVATAR_ER" => "Parry Rate",
        "MATTR_HP" | "MATTR_HP_SET" | "MATTR_AVATAR_HP" => "HP",
        "MATTR_MP" | "MATTR_MP_SET" | "MATTR_AVATAR_MP" => "MP",
        "MATTR_NASRUN_HPNA" => "Max HP",
        "MATTR_NASRUN_MPNA" => "Max MP",
        "MATTR_AVATAR_DRUA" => "Damage",
        "MATTR_AVATAR_DARA" => "Damage Absorption",
        "MATTR_AVATAR_MDIA"
        | "MATTR_AVATAR_MDIA_2"
        | "MATTR_AVATAR_MDIA_3"
        | "MATTR_AVATAR_MDIA_4" => IGNORES_DEFENSE,
        "MATTR_AVATAR_HPRG" => "HP Recovery",
        "MATTR_AVATAR_MPRG" => "MP Recovery",
        "MATTR_REGENHPMP" => "HP/MP Recovery",
        "MATTR_CRITICAL" => "Critical",
        "MATTR_BLOCKRATE" | "MATTR_NASRUN_BLOCKRATE" => "Blocking Rate",
        "MATTR_EVADE_BLOCK" => "Ignore Block",
        "MATTR_EVADE_CRITICAL" => "Ignore Critical",
        "MATTR_ATHANASIA" => "Immortal",
        "MATTR_SOLID" => "Steady",
        "MATTR_LUCK"
        | "MATTR_LUCK_SET"
        | "MATTR_AVATAR_LUCK"
        | "MATTR_AVATAR_LUCK_2"
        | "MATTR_AVATAR_LUCK_3"
        | "MATTR_AVATAR_LUCK_4" => "Lucky",
        "MATTR_ASTRAL" => "Astral",
        "MATTR_APE" => "Attribute Assimilation",
        REPAIR => "Available Number of Repair",
        "MATTR_REINFORCE_ITEM" | "MATTR_REINFORCE_ITEM_SET" => "Reinforcement",
        NOT_REPARABLE => "Not Repairable",
        "MATTR_RESIST_FROSTBITE" => "Frostbite Resistance",
        "MATTR_RESIST_ESHOCK" => "Electric Shock Resistance",
        "MATTR_RESIST_BURN" => "Burn Resistance",
        "MATTR_RESIST_POISON" => "Poison Resistance",
        "MATTR_RESIST_ZOMBIE" => "Zombie Resistance",
        "MATTR_RESIST_STUN" => "Stun Resistance",
        "MATTR_RESIST_DISEASE" => "Disease Resistance",
        "MATTR_RESIST_SLEEP" => "Sleep Resistance",
        "MATTR_RESIST_FEAR" => "Fear Resistance",
        "MATTR_RESIST_CSMP" => "Bleeding Resistance",
        "MATTR_RESIST_ALL_SET" => "All Resistance",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    // Fallback: "MATTR_SOME_STAT" -> "Some Stat".
    codename
        .strip_prefix("MATTR_")
        .unwrap_or(codename)
        .split('_')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(first) => first
                    .to_uppercase()
                    .chain(c.flat_map(char::to_lowercase))
                    .collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<String>>()
        .join(" ")
}

#[cfg(test)]
mod test {
    use super::*;

    fn opt(codename: &str, op: &str) -> MagicOptionRow {
        row(&["1", "1", codename, op, "1"], &[])
    }

    /// A row that begins with `front` and is for `kinds`.
    fn row(front: &[&str], kinds: &[&str]) -> MagicOptionRow {
        let mut fields = front.to_vec();
        fields.resize(49, "0");
        for (at, kind) in kinds.iter().enumerate() {
            fields[29 + 2 * at] = kind;
        }
        let rows = Table::<MagicOptionRow>::parse(&fields.join("\t"));
        rows.unwrap().into_rows().remove(0)
    }

    /// A piece of equipment with these last two type ids.
    fn equipment(tid3: &str, tid4: &str) -> ItemDataRow {
        let mut fields = ["0"; 161];
        for (at, value) in [(1, "1"), (9, "3"), (10, "1"), (11, tid3), (12, tid4)] {
            fields[at] = value;
        }
        let rows = Table::<ItemDataRow>::parse(&fields.join("\t"));
        rows.unwrap().into_rows().remove(0)
    }

    /// The durability of the twelfth degree (`magicoption.txt`, id 91).
    #[test]
    fn a_row_tells_what_it_does_how_much_and_to_what() {
        let front = "1 91 MATTR_DUR + 12 0,3 0 1685418613 655390 3932240 7864520";
        let front: Vec<&str> = front.split(' ').collect();
        let durability = row(&front, &["weapon", "armor", "shield"]);
        assert!(durability.is("duru") && !durability.is("dura"));
        assert_eq!((durability.id, durability.degree), (91, 12));
        assert_eq!(durability.chance, 0.3);
        assert_eq!(durability.amounts(), [10, 30, 60, 80, 120, 200]);
        let fits = |tid3, tid4| durability.fits(&equipment(tid3, tid4));
        assert!(fits("6", "3") && fits("9", "2") && fits("4", "1"));
        assert!(!fits("5", "1") && !fits("12", "1") && !fits("7", "1"));
        let front = ["1", "1", "", "", "1", "1", "0", "0", "65538", "196608"];
        assert_eq!(row(&front, &[]).amounts(), [1, 2, 3]);
    }

    #[test]
    fn the_degrees_of_an_option_are_in_order() {
        let rows = [
            ["1", "3", "MATTR_STR", "+", "2"],
            ["1", "2", "MATTR_INT", "+", "1"],
            ["1", "1", "MATTR_STR", "+", "1"],
        ];
        let rows = rows.map(|front| row(&front, &[]));
        let data = MagicOptionData(rows.into_iter().map(|row| (row.id, row)).collect());
        let ids = |name| Vec::from_iter(data.degrees(name).iter().map(|row| row.id));
        assert_eq!(ids("MATTR_STR"), [1, 3]);
        assert!(ids("MATTR_HP").is_empty());
    }

    /// The last is row 65 of the user's `magicoption.txt`. 410 percent of 100 are a little
    /// less in double than on paper.
    #[test]
    fn options_change_how_long_an_item_lasts() {
        assert_eq!(opt("MATTR_DUR", "+").durability(30), 30);
        assert_eq!(opt("MATTR_DEC_MAXDUR", "-@").durability(20), -20);
        assert_eq!(opt("MATTR_HR", "+").durability(5), 0);
        let front = "1 65 MATTR_NOT_REPARABLE - 1 1 0 1852990832 6 400 1949133172";
        let row = row(&Vec::from_iter(front.split(' ')), &[]);
        assert_eq!(row.durability(0), 400);

        assert_eq!(most_durability(45.9, 10), 49);
        assert_eq!(most_durability(45.9, -10), 41);
        assert_eq!(most_durability(100.0, 410), 509);
    }

    /// Some options are for one piece of armour or of jewellery only.
    #[test]
    fn a_row_can_name_a_single_piece() {
        let health = opt_for(&["helm", "mail", "pants"]);
        let pieces = ["1", "2", "3", "4", "5", "6"].map(|tid4| health.fits(&equipment("2", tid4)));
        assert_eq!(pieces, [true, false, true, true, false, false]);
        assert!(!health.fits(&equipment("6", "3")) && !health.fits(&equipment("5", "3")));
        let sleep = opt_for(&["earring"]);
        let pieces = ["1", "2", "3"].map(|tid4| sleep.fits(&equipment("12", tid4)));
        assert_eq!(pieces, [true, false, false]);
    }

    fn opt_for(kinds: &[&str]) -> MagicOptionRow {
        row(&["1", "1", "", "", "1"], kinds)
    }

    #[test]
    fn flat_option_formats_with_signed_value() {
        assert_eq!(opt("MATTR_STR", "+").format(3), "STR +3");
        assert_eq!(opt("MATTR_HP", "+").format(120), "HP +120");
    }

    /// The two primary stats are abbreviated the way the rest of the client
    /// names them (`PARAM_STR`/`PARAM_INT`), and every set/avatar/3-job variant
    /// folds onto the same abbreviation — one stat, one name.
    #[test]
    fn the_primary_stats_are_abbreviated_everywhere_they_appear() {
        for code in [
            "MATTR_STR",
            "MATTR_STR_SET",
            "MATTR_STR_3JOB",
            "MATTR_STR_AVATAR",
            "MATTR_AVATAR_STR",
            "MATTR_AVATAR_STR_4",
        ] {
            assert_eq!(mattr_display(code), "STR", "{code}");
        }
        for code in [
            "MATTR_INT",
            "MATTR_INT_SET",
            "MATTR_INT_3JOB",
            "MATTR_INT_AVATAR",
            "MATTR_AVATAR_INT",
            "MATTR_AVATAR_INT_4",
        ] {
            assert_eq!(mattr_display(code), "INT", "{code}");
        }
    }

    #[test]
    fn percent_options_read_as_rate() {
        assert_eq!(opt("MATTR_DUR", "+").format(60), "Durability 60% increased");
        assert_eq!(opt("MATTR_ER", "+").format(5), "Parry Rate 5% increased");
        assert_eq!(
            opt("MATTR_DEC_MAXDUR", "-@").format(50),
            "Max Durability 50% decreased"
        );
    }

    /// Of what a costume can have, only STR, INT, HP and MP are points
    /// [F OpenVSRO, e404152d5].
    #[test]
    fn what_a_costume_has_reads_as_a_rate_or_as_points() {
        for (codename, amount, line) in [
            ("MATTR_AVATAR_STR_3", 1, "STR +1"),
            ("MATTR_AVATAR_HP", 150, "HP +150"),
            ("MATTR_AVATAR_HPRG", 25, "HP Recovery 25% increased"),
            ("MATTR_AVATAR_DARA", 5, "Damage Absorption 5% increased"),
            ("MATTR_AVATAR_LUCK_2", 1, "Lucky 1% increased"),
            (
                "MATTR_AVATAR_MDIA_4",
                1,
                "Ignore Monster Defense 1% probability",
            ),
        ] {
            assert_eq!(opt(codename, "+").format(amount), line);
        }
    }

    /// What helps in alchemy counts how often, and its line leaves that to who shows it.
    #[test]
    fn flag_options_omit_value() {
        let counted = |codename, tag| {
            let tag = fourcc(tag).unwrap().to_string();
            row(&["1", "1", codename, "+", "1", "1", "1", &tag], &[])
        };
        let immortal = counted("MATTR_ATHANASIA", "atha");
        assert_eq!(immortal.counted(), Some((IMMORTAL, 6)));
        assert_eq!(immortal.format(5), "Immortal");
        let repairs = counted(REPAIR, "rep");
        assert_eq!(repairs.counted(), Some((REPAIRS, 7)));
        assert_eq!(repairs.format(3), "Available Number of Repair");
        assert_eq!(opt(NOT_REPARABLE, "+").format(1), "Not Repairable");
    }

    /// The drawback is exactly one code, and none of the bonuses it ships
    /// alongside may be swept into it — a "Durability 400% increased" line
    /// coloured as a penalty would invert the item's own selling point.
    #[test]
    fn only_the_unrepairable_flag_reads_as_a_drawback() {
        assert!(opt("MATTR_NOT_REPARABLE", "+").is_penalty());
        for code in [
            "MATTR_DUR",
            "MATTR_DEC_MAXDUR",
            "MATTR_ATHANASIA",
            "MATTR_STR",
        ] {
            assert!(!opt(code, "+").is_penalty(), "{code}");
        }
    }

    #[test]
    fn unknown_code_falls_back_to_title_case() {
        assert_eq!(mattr_display("MATTR_NASRUN_UMDU"), "Nasrun Umdu");
    }
}
