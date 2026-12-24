//! What a store pays for an item.

use sro_textdata::itemdata::ItemDataRow;

use crate::refdata::RefData;

/// What a store pays for one piece of item `ref_id`, or `None` when it takes
/// none: the SellPrice of the user's itemdata, which the client shows, or the
/// vSRO server's price if the switch `verkaufspreis` is set to the original.
pub(super) fn paid(refdata: &RefData, ref_id: u32) -> Option<u64> {
    let row = refdata.items().get(&i32::try_from(ref_id).ok()?)?;
    let shown = row.sell_price()?;
    match refdata.switches.original("verkaufspreis") {
        true => Some(vsro_price(ref_id, row, shown)),
        false => Some(shown),
    }
}

/// The price in the vSRO server's database for an item that the itemdata has
/// `shown` for [V Shard, _RefObjCommon.SellPrice: all 11,574 items that both
/// have]. For Chinese equipment and
/// some consumables the itemdata has half of it, rounded down. Equipment
/// brings a share of its Price, by its degree, and the share whose half is
/// `shown` is the one. The consumables follow no rule, so they are named.
fn vsro_price(ref_id: u32, row: &ItemDataRow, shown: u64) -> u64 {
    const PERCENT: [u64; 8] = [35, 36, 38, 40, 42, 44, 46, 48];
    match ref_id {
        6..=9 | 13..=16 | 57 | 59 | 3726..=3735 | 10374..=10377 => return 2 * shown,
        4 | 5 | 11 | 12 | 55 | 56 | 58 | 24423 | 24698 => return 2 * shown + 1,
        _ => {}
    }
    let price = row.price().unwrap_or(0);
    if !row.is_equipment() || row.country() != Some(0) || price == 0 {
        return shown;
    }
    if shown == 0 {
        return 1;
    }
    // Rounded to the nearest, a half down.
    let mut shares = PERCENT.iter().map(|percent| (price * percent + 49) / 100);
    shares.find(|share| share / 2 == shown).unwrap_or(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prices of the vSRO server's database, by the Price and the SellPrice of
    /// the user's itemdata: ref 1118 is the one sale on record, which brought
    /// 525. European equipment (900) and an unnamed consumable (901), both made
    /// up, have one price. The itemdata's is paid unless the switch is set.
    #[test]
    fn original_fehler_verkaufspreis() {
        // Ref, TypeID 2, country, Price, SellPrice, and what the vSRO pays.
        let cases = [
            (1118, 1, 0, 1250, 262, 525),
            (359, 1, 0, 335, 80, 161),
            (395, 1, 0, 520, 125, 250),
            (3632, 1, 0, 1, 0, 1),
            (900, 1, 1, 1250, 525, 525),
            (901, 3, 3, 100, 50, 50),
            (4, 3, 3, 30, 10, 21),
            (6, 3, 3, 100, 35, 70),
        ];
        let mut refdata = RefData::default();
        for (id, group, country, price, shown, _) in cases {
            let mut row = vec![0; 160];
            (row[1], row[9], row[10], row[14], row[17]) = (id, 3, group, country, 1);
            (row[26], row[31]) = (price, shown);
            let row: Vec<String> = row.iter().map(u32::to_string).collect();
            refdata.add_items(&row.join("\t"));
        }
        let paid = |refdata: &RefData| cases.map(|case| paid(refdata, case.0).unwrap());
        assert_eq!(paid(&refdata), cases.map(|case| u64::from(case.4)));
        refdata.switches.choose_original("verkaufspreis").unwrap();
        assert_eq!(paid(&refdata), cases.map(|case| case.5));
        assert!(refdata.switches.choose_original("nothing").is_err());
    }
}
