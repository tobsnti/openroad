//! What a page takes when an item is dropped on it.
//!
//! Idea: the original refuses an item that does not fit already here, with a line that
//! says why, and not only when it is fused `[F OpenVSRO, 3fd41c714]`. The server asks
//! the same again, so where it has a code for a reason this has the same line.

use crate::assets::textdata::itemdata::ItemDataRow;
use crate::plugins::hud::alchemy::material::is_material;
use crate::plugins::hud::alchemy::model::{AlchemyPage, EQUIP_SLOT};
use crate::plugins::hud::alchemy::outcome::{refusal, Row};
use crate::plugins::hud::alchemy::probability::{
    is_attribute_stone, is_elixir, is_for, is_lucky_powder, is_magic_stone, type_gate,
};
use crate::plugins::hud::alchemy::tablet::{is_element, is_tablet, NO_ELEMENTS};
use crate::plugins::textdata::ClientMagicOptions;

const EQUIPMENT_FIRST: Row = (
    "UIIT_MSG_REINFORCERR_LOAD_EQUIP_FIRST",
    "Put in the equipment item first before putting other materials.",
);
const ELIXIR_FIRST: Row = (
    "UIIT_MSG_REINFORCE_NOT_LOAD_INGREDIENT",
    "You have to put Stones or elixir, which you want to apply.",
);
const NO_STONE: Row = (
    "UIIT_MSG_ENCHANT_SLOT_MISMATCH_MAGICSTONE",
    "Item is not for attribute grant.",
);
const OTHER_KIND: Row = (
    "UIIT_STRGERR_CANNOT_BE_USED_TO_TARGET",
    "The type does not suit the corresponding item.",
);
const NOT_TAKEN_APART: Row = (
    "UIIT_MSG_ENCHANTERR_RONDO2_DISSOLVE_EQUIPITEM",
    "Destroyer rondo is used to disjoint equipment items.",
);
const TABLET_FIRST: Row = (
    "UIIT_MSG_ENCHANT_LOAD_TABLET_FIRST",
    "You have to put tablet first.",
);

/// Why `item` cannot lie in slot `index` of `page`, or `None` if it can. `equip` lies
/// in the slot for the equipment and `stuff` in the others.
pub fn refused(
    page: AlchemyPage,
    index: usize,
    item: &ItemDataRow,
    equip: Option<&ItemDataRow>,
    stuff: &[&ItemDataRow],
    magic_options: &ClientMagicOptions,
) -> Option<Row> {
    if page == AlchemyPage::Elementation {
        if is_element(item) {
            let tablet = stuff.iter().any(|row| is_tablet(row));
            return Some(if tablet { NO_ELEMENTS } else { TABLET_FIRST });
        }
        // No suit of a job, no avatar and no Devil's Spirit.
        let taken_apart = is_material(item)
            || matches!(item.type_ids(), Some((3, 1, kind, _)) if !matches!(kind, 7 | 13 | 14));
        return (!taken_apart && !is_tablet(item)).then_some(NOT_TAKEN_APART);
    }
    if index == EQUIP_SLOT {
        // The suits of the jobs and the avatars cannot be made better.
        return item.white_values().is_empty().then_some(EQUIPMENT_FIRST);
    }
    let Some(equip) = equip else {
        return Some(EQUIPMENT_FIRST);
    };
    let of_its_degree = item.param(1) == equip.degree().map(i64::from);
    match page {
        AlchemyPage::EquipEnhance if is_elixir(item) => {
            let (_, _, kind, _) = equip.type_ids()?;
            let fits = type_gate(item).contains(&kind);
            (!fits).then(|| refusal(0x5409)).flatten()
        }
        AlchemyPage::EquipEnhance if is_lucky_powder(item) => {
            if !stuff.iter().any(|row| is_elixir(row)) {
                return Some(ELIXIR_FIRST);
            }
            (!of_its_degree).then(|| refusal(0x540A)).flatten()
        }
        AlchemyPage::EquipEnhance => refusal(0x5410),
        AlchemyPage::AttGrant if is_attribute_stone(item) || is_magic_stone(item) => {
            if !of_its_degree {
                return refusal(0x5421);
            }
            let fits = is_for(item, equip, magic_options);
            (!fits).then_some(OTHER_KIND)
        }
        AlchemyPage::AttGrant | AlchemyPage::Elementation => Some(NO_STONE),
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::alchemy::ui::test::fixture;

    /// Equipment lies first, then what its kind and its degree take, a powder after
    /// its elixir. Whatever else is dropped is refused with the reason.
    #[test]
    fn a_page_takes_what_fits_its_equipment() {
        let blade = fixture::equipment(6, 1);
        let shield = fixture::equipment(4, 1);
        let old_blade = fixture::equipment(6, 4);
        let elixir = fixture::elixir_weapon_a();
        let powder = fixture::powder_degree_1();
        let options = fixture::magic_options();
        let (enhance, grant) = (AlchemyPage::EquipEnhance, AlchemyPage::AttGrant);

        let on = |page, equip: &ItemDataRow, item: &ItemDataRow| {
            refused(page, 1, item, Some(equip), &[], &options)
        };
        assert_eq!(on(enhance, &blade, &elixir), None);
        assert_eq!(on(enhance, &shield, &elixir), refusal(0x5409));
        assert_eq!(on(enhance, &blade, &powder), Some(ELIXIR_FIRST));
        assert_eq!(on(grant, &blade, &elixir), Some(NO_STONE));
        for stone in [fixture::attack_stone(), fixture::magic_stone()] {
            assert_eq!(on(enhance, &blade, &stone), refusal(0x5410));
            assert_eq!(on(grant, &blade, &stone), None);
            assert_eq!(on(grant, &old_blade, &stone), refusal(0x5421));
            assert_eq!(on(grant, &shield, &stone), Some(OTHER_KIND));
        }

        let stone = fixture::attack_stone();
        let first = |index, item: &ItemDataRow| refused(grant, index, item, None, &[], &options);
        assert_eq!(first(EQUIP_SLOT, &blade), None);
        assert_eq!(first(EQUIP_SLOT, &stone), Some(EQUIPMENT_FIRST));
        assert_eq!(first(1, &stone), Some(EQUIPMENT_FIRST));

        let after_elixir =
            |equip: &ItemDataRow| refused(enhance, 2, &powder, Some(equip), &[&elixir], &options);
        assert_eq!(after_elixir(&blade), None);
        assert_eq!(after_elixir(&old_blade), refusal(0x540A));

        let apart =
            |item: &ItemDataRow| refused(AlchemyPage::Elementation, 1, item, None, &[], &options);
        assert_eq!(apart(&blade), None);
        let suits_and_spirits = [7, 13, 14].map(|kind| fixture::equipment(kind, 1));
        for item in suits_and_spirits.iter().chain([&stone]) {
            assert_eq!(apart(item), Some(NOT_TAKEN_APART));
        }

        let [tablet, material, element] = [3, 4, 5].map(fixture::stuff);
        assert_eq!(apart(&tablet), None);
        assert_eq!(apart(&material), None);
        assert_eq!(apart(&element), Some(TABLET_FIRST));
        let page = AlchemyPage::Elementation;
        let beside = refused(page, 1, &element, None, &[&tablet], &options);
        assert_eq!(beside, Some(NO_ELEMENTS));
    }
}
