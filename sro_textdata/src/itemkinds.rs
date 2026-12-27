//! The tree of item kinds (`fmncategorytreedata.txt`), by which a player searches the goods that
//! others left with a merchant: kinds, and the parts of each.

use crate::{LoadError, Row, Table};

/// `service \t key \t name key \t parent \t number \t grades`. The parent of a kind is `xxx` and its
/// number 0.
#[derive(Debug, Clone, PartialEq, Row)]
#[row(files = ["fmncategorytreedata.txt"], columns = 6)]
pub struct ItemKindRow {
    #[row(skip = 1)]
    pub key: String,
    /// Its name in `textuisystem.txt`.
    pub name_key: String,
    /// The key of the kind that it is a part of.
    pub parent: String,
    /// What a packet calls it.
    pub number: u32,
    /// How many grades its items have, or 0.
    pub grades: u8,
}

#[derive(Debug, Clone, Default)]
pub struct ItemKinds(Vec<ItemKindRow>);

impl ItemKinds {
    pub fn parse(content: &str) -> Result<Self, LoadError> {
        let mut rows = Table::<ItemKindRow>::parse(content)?.into_rows();
        rows.sort_by(|one, other| one.key.cmp(&other.key));
        Ok(Self(rows))
    }

    /// In the order of their keys, like the original
    /// `[F OpenVSRO, e404152d5: CNIFOpenMarketSearchWnd::OnBindControls]`.
    pub fn kinds(&self) -> impl Iterator<Item = &ItemKindRow> {
        self.0.iter().filter(|row| row.number == 0)
    }

    /// The parts of the kind with this key.
    pub fn parts<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a ItemKindRow> {
        self.0.iter().filter(move |row| row.parent == kind)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn a_kind_has_its_parts_in_the_order_of_their_keys() {
        let content = "1\tWK_COS\tUI_COS\txxx\t0\t0\r\n\
                       1\tWK_ARMOR\tUI_ARMOR\txxx\t0\t0\r\n\
                       1\tWK_ARMOR_LIGHT\tUI_LIGHT\tWK_ARMOR\t8\t11\r\n\
                       1\tWK_ARMOR_HEAVY\tUI_HEAVY\tWK_ARMOR\t7\t11\r\n\
                       1\tWK_COS_COS\tUI_COS_COS\tWK_COS\t40\t0\r\n";
        let kinds = ItemKinds::parse(content).unwrap();
        let names: Vec<_> = kinds.kinds().map(|kind| kind.name_key.as_str()).collect();
        assert_eq!(names, ["UI_ARMOR", "UI_COS"]);
        let parts: Vec<_> = kinds.parts("WK_ARMOR").collect();
        let numbers: Vec<_> = parts
            .iter()
            .map(|part| (part.number, part.grades))
            .collect();
        assert_eq!(numbers, [(7, 11), (8, 11)]);
        assert_eq!(kinds.parts("WK_CH").count(), 0);
    }
}
