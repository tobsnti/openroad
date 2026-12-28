//! The blue values of equipment. Magic stones give them, and some of it falls with them.
//!
//! Idea: an item keeps which rows of `magicoption.txt` it has and how much of each, and
//! nothing of what comes of them. A value of who wears the item is raised as a buff
//! raises it ([`boosts`]), one of the item itself by a [`percent`] of it.

use std::fmt;

use sro_textdata::magicoption::MagicOptionRow;

use crate::boosts::Boosts;
use crate::refdata::RefData;
use crate::store::Item;

/// The most blue values an item can keep. No equipment of the user's itemdata can have
/// more than nine (column 158).
const MOST: usize = 12;

/// The tags of the rows that raise the hit and the parry of the item itself, in percent.
pub(crate) const HIT: &str = "hr";
pub(crate) const PARRY: &str = "er";

/// One blue value: the id of its row and how much of it there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueValue {
    pub option: u32,
    pub amount: u16,
}

/// The blue values of an item in the order it got them. The option 0 is none, and so is
/// everything behind it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct BlueValues([BlueValue; MOST]);

impl BlueValues {
    pub const NONE: BlueValues = BlueValues(
        [BlueValue {
            option: 0,
            amount: 0,
        }; MOST],
    );

    /// Those that `values` are, `None` if they are too many or one is none.
    pub fn of(values: &[BlueValue]) -> Option<BlueValues> {
        let mut all = BlueValues::NONE;
        all.0.get_mut(..values.len())?.copy_from_slice(values);
        values.iter().all(|value| value.option > 0).then_some(all)
    }

    pub fn iter(&self) -> impl Iterator<Item = &BlueValue> {
        self.0.iter().take_while(|value| value.option > 0)
    }

    /// These and `value` behind them, `None` if there is no room for it.
    pub fn and(&self, value: BlueValue) -> Option<BlueValues> {
        let mut values = Vec::from_iter(self.iter().copied());
        values.push(value);
        BlueValues::of(&values)
    }
}

impl fmt::Debug for BlueValues {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// The rows of the blue values of `item` that the user's data knows, and their amounts.
fn known<'a>(
    item: &'a Item,
    refdata: &'a RefData,
) -> impl Iterator<Item = (&'a MagicOptionRow, u16)> {
    let row = |value: &BlueValue| refdata.magic_options().get(&value.option);
    let values = item.blue.iter();
    values.filter_map(move |value| Some((row(value)?, value.amount)))
}

/// What the blue values of the worn `equipment` add to those of its wearer. They count
/// even if the item is broken [F OpenVSRO, e404152d5].
pub(crate) fn boosts(equipment: &[Item], refdata: &RefData) -> Boosts {
    let values = equipment.iter().flat_map(|item| known(item, refdata));
    values
        .map(|(row, amount)| Boosts::of_blue(row, amount))
        .sum()
}

/// By how many percent the blue values of `item` with this `tag` raise a value of it.
pub(crate) fn percent(item: &Item, tag: &str, refdata: &RefData) -> u32 {
    let values = known(item, refdata).filter(|(row, _)| row.is(tag));
    values.map(|(_, amount)| u32::from(amount)).sum()
}

/// By how many percent the blue values of `item` raise the durability it has at most.
pub(crate) fn durability(item: &Item, refdata: &RefData) -> i64 {
    let values = known(item, refdata);
    values
        .map(|(row, amount)| row.durability(amount.into()))
        .sum()
}

/// Whether `item` has the blue value of the code name `option`.
pub(crate) fn has(item: &Item, option: &str, refdata: &RefData) -> bool {
    known(item, refdata).any(|(row, _)| row.codename == option)
}

/// How many of the places for its blue values `item` has filled. What it lost for good
/// of its durability takes the room of one [F OpenVSRO, e404152d5].
pub(crate) fn places_taken(item: &Item) -> usize {
    item.blue.iter().count() + usize::from(item.max_durability_cut > 0)
}

/// Whether the blue value `row` changes a value of its item or of who wears it.
pub(crate) fn counts(row: &MagicOptionRow) -> bool {
    let of_the_item = row.is(HIT) || row.is(PARRY) || row.durability(1) != 0;
    of_the_item || Boosts::of_blue(row, 1) != Boosts::default()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeSet;

    use packets::agent::ingame::Ailment;

    use super::*;
    use crate::boosts::Value;

    /// Rows of the user's `magicoption.txt`: the id, the name, the degree, how often it
    /// falls, what it does, the amounts and the kinds of equipment it is for.
    const ROWS: &str = "
        5   MATTR_INT              1  1   int   65538   196608  0       weapon armor shield accessory
        11  MATTR_STR              1  1   str   65538   196608  0       weapon armor shield accessory
        12  MATTR_STR              2  1   str   65538   196612  0       weapon armor shield accessory
        17  MATTR_RESIST_FROSTBITE 1  1   fz    65539   327680  0       accessory
        23  MATTR_RESIST_ESHOCK    1  1   es    65539   327680  0       accessory
        29  MATTR_RESIST_BURN      1  1   bu    65539   327680  0       accessory
        35  MATTR_RESIST_POISON    1  1   ps    65539   327680  0       accessory
        41  MATTR_RESIST_ZOMBIE    1  1   zb    65539   327680  0       accessory
        47  MATTR_ATHANASIA        1  0,3 atha  65538   196612  327686  weapon armor shield accessory
        65  MATTR_NOT_REPARABLE    1  1   nrep  6       400     0       weapon armor shield
        80  MATTR_DUR              1  1   duru  655380  1966140 0       weapon armor shield
        92  MATTR_HR               1  1   hr    327690  1310720 0       weapon
        104 MATTR_EVADE_BLOCK      1  1   evbl  196614  1179683 0       weapon
        116 MATTR_EVADE_CRITICAL   1  1   evcr  196617  1179683 0       shield
        128 MATTR_ER               1  1   er    327690  1310720 0       armor
        140 MATTR_HP               1  1   hp    327690  1310750 0       helm mail pants
        152 MATTR_MP               1  1   mp    327690  1310750 0       helm mail pants
        257 MATTR_CRITICAL         1  1   cri   65537   65536   0       weapon
        269 MATTR_BLOCKRATE        1  1   bri   65537   65536   0       shield
        281 MATTR_RESIST_STUN      1  1   rsti  65537   65536   0       necklace
        293 MATTR_REGENHPMP        1  1   hpmp  5898340 7208960 0       mail
    ";

    /// All that a costume can have, but for further ones of STR, INT and those of 1, as
    /// [`ROWS`].
    pub(crate) const OF_COSTUMES: &str = "
        246 MATTR_AVATAR_STR   1 1 stra 1 1   1   avatar_helm avatar_mail
        247 MATTR_AVATAR_INT   1 1 inta 1 1   1   avatar_helm avatar_mail
        248 MATTR_AVATAR_HR    1 1 hra  6 5   5   avatar_mail avatar_mail_addon
        249 MATTR_AVATAR_ER    1 1 era  6 5   5   avatar_helm
        250 MATTR_AVATAR_HP    1 1 hpa  1 150 150 avatar_mail
        251 MATTR_AVATAR_MP    1 1 mpa  1 150 150 avatar_helm
        252 MATTR_AVATAR_DRUA  1 1 drua 6 5   5   avatar_mail
        253 MATTR_AVATAR_DARA  1 1 dara 6 5   5   avatar_helm
        254 MATTR_AVATAR_MDIA  1 1 mdia 1 1   1   avatar_mail
        255 MATTR_AVATAR_HPRG  1 1 hprg 6 25  25  avatar_mail avatar_mail_addon
        256 MATTR_AVATAR_MPRG  1 1 mprg 6 25  25  avatar_helm
        364 MATTR_AVATAR_STR_2 1 1 stra 1 1   1   avatar_mail
        373 MATTR_AVATAR_LUCK  1 1 luca 1 1   1   avatar_mail
    ";

    /// `refdata` with [`ROWS`].
    pub(crate) fn with_rows(refdata: RefData) -> RefData {
        with_more_rows(refdata, ROWS)
    }

    /// `refdata` with `rows` like those of [`ROWS`].
    pub(crate) fn with_more_rows(mut refdata: RefData, rows: &str) -> RefData {
        for line in rows.trim().lines() {
            let mut cells = line.split_whitespace();
            let mut row = vec![String::from("0"); 49];
            (row[0], row[3]) = (String::from("1"), String::from("+"));
            for at in [1, 2, 4, 5, 7, 8, 9, 10] {
                row[at] = cells.next().unwrap().to_owned();
            }
            let tag = row[7]
                .bytes()
                .fold(0, |tag, letter| tag << 8 | u32::from(letter));
            row[7] = tag.to_string();
            for (at, kind) in (29..).step_by(2).zip(cells) {
                (row[at], row[at + 1]) = (kind.to_owned(), String::from("1"));
            }
            refdata.add_magic_options(&row.join("\t")).unwrap();
        }
        refdata
    }

    /// An item of `ref_id` in `slot` with these blue values, by the ids of their rows.
    pub(crate) fn blue(slot: u8, ref_id: u32, values: &[(u32, u16)]) -> Item {
        let values = values.iter();
        let values = values.map(|&(option, amount)| BlueValue { option, amount });
        Item {
            blue: BlueValues::of(&values.collect::<Vec<_>>()).unwrap(),
            ..Item::one(slot, ref_id)
        }
    }

    /// Those of all items add up. One that this server does not know, as one of an item
    /// that is older than the user's data, adds nothing.
    #[test]
    fn what_is_worn_adds_to_the_values_of_its_wearer() {
        let refdata = with_rows(RefData::default());
        let worn = [
            blue(1, 1, &[(11, 3), (5, 1), (140, 30), (293, 100)]),
            blue(2, 1, &[(152, 20), (12, 4), (140, 10), (9999, 5)]),
            blue(6, 1, &[(257, 2), (104, 35)]),
            blue(7, 1, &[(269, 3), (116, 17), (80, 50)]),
        ];
        let boosts = boosts(&worn, &refdata);
        let ten = |value| boosts.on(value, 10.0);
        assert_eq!([Value::Strength, Value::Intellect].map(ten), [17.0, 11.0]);
        assert_eq!([Value::MaxHp, Value::MaxMp].map(ten), [50.0, 30.0]);
        assert_eq!([Value::HpRegen, Value::MpRegen].map(ten), [20.0; 2]);
        assert_eq!([Value::PhyBlock, Value::MagBlock].map(ten), [13.0; 2]);
        let against = [Value::Critical, Value::IgnoreBlock, Value::IgnoreCritical];
        assert_eq!(against.map(ten), [12.0, 45.0, 27.0]);
        assert_eq!(boosts.on(Value::Parry, 10.0), 10.0);
    }

    /// So do those that only a costume has, two for STR among them.
    #[test]
    fn a_costume_adds_to_the_values_of_its_wearer() {
        let refdata = with_more_rows(RefData::default(), OF_COSTUMES);
        let rows = refdata.magic_options().values();
        let worn: Vec<_> = rows
            .map(|row| blue(0, 1, &[(row.id, row.of_a_costume())]))
            .collect();
        let boosts = boosts(&worn, &refdata);
        let hundred = |value| boosts.on(value, 100.0);
        assert_eq!(
            [Value::Strength, Value::Intellect].map(hundred),
            [102.0, 101.0]
        );
        assert_eq!([Value::MaxHp, Value::MaxMp].map(hundred), [250.0; 2]);
        assert_eq!([Value::HpRegen, Value::MpRegen].map(hundred), [125.0; 2]);
        let of_a_fight = [Value::Hit, Value::Parry, Value::PhyDamage, Value::MagDamage];
        assert_eq!(of_a_fight.map(hundred), [105.0; 4]);
        assert_eq!([Value::Luck, Value::Pierce].map(hundred), [101.0; 2]);
        assert_eq!(
            [false, true].map(|magical| boosts.taken(magical)),
            [0.95; 2]
        );
    }

    /// What is against frostbite is against a freeze too.
    #[test]
    fn what_is_worn_is_against_states() {
        let refdata = with_rows(RefData::default());
        let worn = [
            blue(10, 1, &[(17, 5), (23, 10), (29, 15), (281, 1)]),
            blue(11, 1, &[(17, 5), (35, 20), (41, 25)]),
        ];
        let boosts = boosts(&worn, &refdata);
        let left = |state| boosts.weakened(100, state);
        assert_eq!(Ailment::ALL.map(left)[..6], [90, 90, 90, 85, 80, 100]);
        assert_eq!(left(Ailment::Stun), 99);
    }

    /// What helps in alchemy, as "Immortal" does, is none of these.
    #[test]
    fn what_changes_no_value_does_not_count() {
        let refdata = with_rows(RefData::default());
        let rows = refdata.magic_options().values();
        let nothing = rows.filter(|row| !counts(row)).map(|row| row.id);
        assert_eq!(nothing.collect::<BTreeSet<_>>(), BTreeSet::from([41, 47]));
    }

    #[test]
    fn an_item_keeps_twelve_values() {
        let some = |n| {
            vec![
                BlueValue {
                    option: 5,
                    amount: 1
                };
                n
            ]
        };
        let twelve = BlueValues::of(&some(12)).unwrap();
        assert_eq!(twelve.iter().count(), 12);
        assert_eq!(BlueValues::of(&some(13)), None);
        assert_eq!(BlueValues::of(&[]), Some(BlueValues::NONE));
        let none = BlueValue {
            option: 0,
            amount: 1,
        };
        assert_eq!(BlueValues::of(&[some(1)[0], none]), None);
    }
}
