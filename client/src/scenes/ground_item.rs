//! What is written over an item on the ground.

use sro_textdata::itemdata::ItemDataRow;

use crate::plugins::textdata::ClientTextNames;

/// How much gold it is, or the name of the item, with whom the server names behind it: with
/// a good that goes from town to town, who bought it, marked by a star
/// [F OpenVSRO, e404152d5: CIItem].
pub fn label(
    row: &ItemDataRow,
    amount: Option<u32>,
    whose: Option<&str>,
    names: &ClientTextNames,
) -> String {
    if row.is_gold() {
        return format!("{} Gold", amount.unwrap_or(0));
    }
    let name = row.name_key().and_then(|key| names.name(key));
    let name = name.unwrap_or(row.code_name());
    let is_trade_good = matches!(row.type_ids(), Some((3, 3, 8, _)));
    match whose.filter(|whose| !whose.is_empty()) {
        Some(whose) if is_trade_good => format!("{name}(*{whose})"),
        Some(whose) => format!("{name}({whose})"),
        None => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use sro_textdata::names::TextdataNames;

    use super::*;
    use crate::assets::textdata::test_row;

    #[test]
    fn a_good_on_the_ground_says_who_bought_it() {
        let names = [("SN_SILK".to_owned(), "Silk".to_owned())];
        let names = ClientTextNames::from_table(TextdataNames(names.into()));
        let of_kind = |code: &str, tid3: &str| -> ItemDataRow {
            let mut columns = vec![String::from("0"); 161];
            columns[2] = code.to_owned();
            columns[5] = String::from("SN_SILK");
            for (column, tid) in [(9, "3"), (10, "3"), (11, tid3), (12, "1")] {
                columns[column] = tid.to_owned();
            }
            test_row(columns)
        };
        let good = of_kind("ITEM_TRADE_SILK", "8");
        let label = |row: &ItemDataRow, whose: Option<&str>| label(row, Some(5), whose, &names);
        assert_eq!(label(&good, Some("Fox")), "Silk(*Fox)");
        assert_eq!(label(&good, Some("")), "Silk");
        assert_eq!(label(&of_kind("ITEM_EVENT", "9"), Some("Fox")), "Silk(Fox)");
        assert_eq!(label(&of_kind("ITEM_ETC_GOLD_01", "5"), None), "5 Gold");
    }
}
