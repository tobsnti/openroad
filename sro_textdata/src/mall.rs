//! The item mall as a buy names it (0x7034 op 24), and its packages.
//!
//! Idea: what the mall sells stands with the goods of all shops
//! ([`crate::shops::ShopTable::store`]), and which tabs its window has in its
//! menu ([`crate::mallmenu`]). Here is what only the mall needs: the number of
//! its shop group and the order of its shops, by which a buy names them, and of
//! each package the id, the tags, the texts and when it is sold.

use std::collections::HashMap;

use crate::shops::{ShopGroupRow, ShopGroupStoreRow};
use crate::{LoadError, Row, Table};

/// The mall's row in `refshopgroup.txt`.
const GROUP: &str = "GROUP_MALL";

/// `refpackageitem.txt`: what a shop sells as one good.
#[derive(Debug, Clone, Row)]
#[row(files = ["refpackageitem.txt"], columns = 18, service)]
pub struct Package {
    #[row(skip = 1)]
    pub id: u32,
    code: String,
    /// The lists of the mall that show it, a bit for each: those of
    /// [`crate::mallmenu::MallDivision::bit`].
    pub tags: u32,
    /// Its name, and the text about it, in the texts of the objects.
    #[row(skip = 1)]
    pub name_key: String,
    pub about_key: String,
    icon: String,
}

impl Package {
    /// Media-relative, with `/` between the folders.
    pub fn icon(&self) -> String {
        self.icon.trim().replace('\\', "/")
    }
}

/// A date with its time: year, month, day, hour, minute and second.
pub type DateTime = [u32; 6];

/// `refshopitemstockperiod.txt`: a package that a shop group sells for a while.
#[derive(Debug, Clone, Row)]
#[row(files = ["refshopitemstockperiod.txt"], columns = 7, service)]
pub struct SalePeriod {
    #[row(skip = 1)]
    group: String,
    package: String,
    #[row(with = date_time)]
    begin: DateTime,
    #[row(with = date_time)]
    end: DateTime,
    /// The same days of every year.
    yearly: bool,
}

/// Reads `2010-12-26 10:00:00`.
fn date_time(raw: &str) -> Option<DateTime> {
    let numbers = raw.split(['-', ' ', ':']).map(|number| number.parse().ok());
    let numbers: Option<Vec<u32>> = numbers.collect();
    numbers?.try_into().ok()
}

impl SalePeriod {
    /// [F OpenVSRO, e404152d5]: a period of every year that goes over new year
    /// never comes.
    fn covers(&self, now: DateTime) -> bool {
        let (mut begin, mut end) = (self.begin, self.end);
        if self.yearly {
            (begin[0], end[0]) = (now[0], now[0]);
        }
        begin <= now && now < end
    }
}

#[derive(Debug, Clone, Default)]
pub struct MallTable {
    /// The id of the mall's shop group.
    pub group: u16,
    /// The code names of its shops. A buy names a shop by its place here.
    pub shops: Vec<String>,
    packages: HashMap<String, Package>,
    periods: HashMap<String, SalePeriod>,
}

impl MallTable {
    /// From `refshopgroup.txt`, `refmappingshopgroup.txt`, `refpackageitem.txt`
    /// and `refshopitemstockperiod.txt`.
    pub fn parse(tables: [&str; 4]) -> Result<Self, LoadError> {
        let [groups, shops, packages, periods] = tables;
        let groups = Table::<ShopGroupRow>::parse(groups)?.into_rows();
        let shops = Table::<ShopGroupStoreRow>::parse(shops)?.into_rows();
        let packages = Table::<Package>::parse(packages)?.into_rows();
        let periods = Table::<SalePeriod>::parse(periods)?.into_rows();
        let of_mall = |group: &str| group == GROUP;
        Ok(Self {
            group: groups
                .iter()
                .find(|row| of_mall(&row.group))
                .map_or(0, |row| row.id),
            shops: shops
                .into_iter()
                .filter(|row| of_mall(&row.group))
                .map(|row| row.store)
                .collect(),
            packages: packages
                .into_iter()
                .map(|package| (package.code.clone(), package))
                .collect(),
            periods: periods
                .into_iter()
                .filter(|period| of_mall(&period.group))
                .map(|period| (period.package.clone(), period))
                .collect(),
        })
    }

    /// The code name of the shop that a buy names.
    pub fn shop(&self, group: u16, place: u8) -> Option<&str> {
        let shop = self.shops.get(usize::from(place))?;
        (group == self.group).then_some(shop)
    }

    pub fn package(&self, code: &str) -> Option<&Package> {
        self.packages.get(code)
    }

    /// Whether the mall sells the package `code` at the time `now`.
    pub fn sells(&self, code: &str, now: DateTime) -> bool {
        let period = self.periods.get(code);
        period.is_none_or(|period| period.covers(now))
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// Rows of the player's own files, the two shops out of five.
    fn mall() -> MallTable {
        MallTable::parse([
            "1\t15\t978\tGROUP_STORE_CH_SMITH\tNPC_CH_SMITH\t-1\txxx\n\
             1\t15\t1051\tGROUP_MALL\txxx\t-1\txxx\n",
            "1\t15\tGROUP_STORE_CH_SMITH\tSTORE_CH_SMITH\n\
             1\t15\tGROUP_MALL\tMALL_ARCHEMY\n\
             1\t15\tGROUP_MALL\tMALL_CONSUME\n",
            "1\t15\t77062\tPACKAGE_ITEM_ETC_E091216_PINE\t32\tEXPAND_TERM_ALL\t\
             SN_ITEM_ETC_E091216_PINE\tSN_ITEM_ETC_E091216_PINE_TT_DESC\t\
             item\\etc\\e091216_pine.ddj\n",
            "1\t15\tGROUP_MALL\tPACKAGE_ITEM_ETC_E091216_PINE\t2010-12-26 10:00:00\t\
             2011-01-30 10:00:00\t0\n\
             1\t15\tGROUP_MALL\tSUMMER\t2010-07-01 00:00:00\t2010-10-30 00:00:00\t1\n",
        ])
        .unwrap()
    }

    #[test]
    fn a_shop_is_named_by_its_group_and_place() {
        let mall = mall();
        assert_eq!(mall.shop(1051, 1), Some("MALL_CONSUME"));
        assert_eq!(mall.shop(1051, 2), None);
        assert_eq!(mall.shop(978, 0), None);
        let pine = mall.package("PACKAGE_ITEM_ETC_E091216_PINE").unwrap();
        assert_eq!((pine.id, pine.tags), (77062, 32));
        assert_eq!(pine.icon(), "item/etc/e091216_pine.ddj");
    }

    #[test]
    fn a_package_with_a_period_is_sold_in_it_alone() {
        let mall = mall();
        let sells = |code, now| mall.sells(code, now);
        let pine = "PACKAGE_ITEM_ETC_E091216_PINE";
        assert!(!sells(pine, [2010, 12, 26, 9, 59, 59]));
        assert!(sells(pine, [2010, 12, 26, 10, 0, 0]));
        assert!(!sells(pine, [2011, 1, 30, 10, 0, 0]));
        assert!(sells("SUMMER", [2026, 8, 1, 0, 0, 0]));
        assert!(!sells("SUMMER", [2026, 11, 1, 0, 0, 0]));
        assert!(sells("ALWAYS", [2026, 11, 1, 0, 0, 0]));
    }
}
