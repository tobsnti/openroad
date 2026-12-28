//! What a character holds, worn, in its bag or in its storage, as its client
//! reads it. The character's record and the storage show an item alike.

use std::slice;

use bytes::BytesMut;
use packets::agent::character_data::{
    write_item_section, InventoryItem, ItemClass, ItemClassResolver, ItemTypeData, MagicParam,
    RentInfo,
};

use crate::durability;
use crate::store::Item;
use crate::world::{Event, SessionId, World};

/// The magic option of an item that lost some of its durability for good, by how
/// many percent: the id of the row that the original draws the loss from
/// (MATTR_DEC_MAXDUR, `magicoption.txt:3`) [F OpenVSRO, 3fd41c714].
const LESS_DURABILITY: u32 = 3;

/// An item worn, in the bag or in the storage: no rent, then what a client
/// reads for its class. What the store keeps of it besides its ref and its count
/// is put into the record of a new item of its kind ([`ItemTypeData::new_item`]),
/// and so is what a module keeps of it ([`Registrar::item_look`]).
///
/// `None` for an item the user's itemdata lacks ([`report_unknown`]): the
/// client could not tell where its record ends.
///
/// [`Registrar::item_look`]: crate::registrar::Registrar::item_look
pub(crate) fn held_item(item: &Item, world: &World) -> Option<InventoryItem> {
    let refdata = world.refdata();
    let class = refdata.items().item_class(item.ref_id);
    let mut data = ItemTypeData::new_item(class, item.count, durability::left(item, refdata))?;
    match &mut data {
        ItemTypeData::Equipment(equipment) => {
            equipment.opt_level = item.plus;
            equipment.variance = item.variance;
            let cut = Some(item.max_durability_cut).filter(|cut| *cut > 0);
            let cut = cut.map(|cut| MagicParam {
                kind: LESS_DURABILITY,
                value: cut.into(),
            });
            let blue = item.blue.iter().map(|value| MagicParam {
                kind: value.option,
                value: value.amount.into(),
            });
            equipment.mag_params = cut.into_iter().chain(blue).collect();
        }
        ItemTypeData::Expendable {
            assimilation_prob: Some(chance),
            ..
        } => *chance = item.plus,
        _ => {}
    }
    let mut record = InventoryItem {
        slot: item.slot,
        rent: RentInfo::default(),
        ref_id: item.ref_id,
        data,
    };
    world.complete_item(item, &mut record);
    Some(record)
}

/// Reports the items among `held` that [`held_item`] leaves out, so that none
/// goes unnoticed: they stay where they are stored.
pub(crate) fn report_unknown(
    world: &mut World,
    session: SessionId,
    held: impl Iterator<Item = u32>,
) {
    for ref_id in held {
        if world.refdata().items().item_class(ref_id) == ItemClass::Unknown {
            world.report(Event::UnknownItem { session, ref_id });
        }
    }
}

/// Reports that `section` cannot be written, and which of its `items` have data
/// that does not fit their class.
pub(crate) fn report_unwritable<'a>(
    world: &mut World,
    session: SessionId,
    section: &'static str,
    items: impl Iterator<Item = &'a InventoryItem>,
) {
    let classes = world.refdata().items();
    let fits = |item| write_item_section(&mut BytesMut::new(), 0, slice::from_ref(item), classes);
    let unfit = items.filter(|item| fits(*item).is_none());
    let items = unfit
        .map(|item| (item.ref_id, classes.item_class(item.ref_id)))
        .collect();
    world.report(Event::Unwritable {
        session,
        section,
        items,
    });
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use packets::agent::character_data::{COS_STATE_NEVER_SUMMONED, COS_STATE_SUMMONED};

    use super::*;
    use crate::blue::tests::blue;
    use crate::refdata::RefData;
    use crate::registrar::Registrar;
    use crate::store::MemoryStore;

    fn item(ref_id: u32) -> Item {
        Item::new(13, ref_id, 1)
    }

    /// What a module keeps of one flute is not in the record of another.
    #[test]
    fn a_module_fills_in_what_it_keeps_of_an_item() {
        let mut row = vec!["0"; 161];
        (row[1], row[9], row[10], row[11], row[12]) = ("7488", "3", "2", "1", "1");
        let mut refdata = RefData::default();
        refdata.add_items(&row.join("\t")).unwrap();
        let mut registrar = Registrar::default();
        registrar.item_look(|_, item, record| {
            if let (7, ItemTypeData::CosPet { state, .. }) = (item.serial, &mut record.data) {
                *state = COS_STATE_SUMMONED;
            }
        });
        let world = World::with(registrar, Arc::new(MemoryStore::default()), refdata, 1);
        let state = |serial| {
            let flute = Item {
                serial,
                ..item(7488)
            };
            held_item(&flute, &world).unwrap().data.cos_state()
        };
        let states = [COS_STATE_SUMMONED, COS_STATE_NEVER_SUMMONED].map(Some);
        assert_eq!([7, 8].map(state), states);
    }

    /// What it lost for good stands before the blue values, which keep their order.
    #[test]
    fn the_record_of_equipment_has_its_blue_values() {
        let mut row = vec!["0"; 161];
        (row[1], row[9], row[10], row[11], row[12]) = ("107", "3", "1", "6", "3");
        let mut refdata = RefData::default();
        refdata.add_items(&row.join("\t")).unwrap();
        let world = World::new(Arc::new(MemoryStore::default()), refdata);
        let blade = Item {
            max_durability_cut: 40,
            ..blue(13, 107, &[(11, 3), (5, 2)])
        };
        let ItemTypeData::Equipment(shown) = held_item(&blade, &world).unwrap().data else {
            panic!("a blade is equipment")
        };
        let shown: Vec<_> = shown.mag_params.iter().map(|p| (p.kind, p.value)).collect();
        assert_eq!(shown, [(3, 40), (11, 3), (5, 2)]);
    }

    #[test]
    fn the_record_of_a_stone_has_its_chance() {
        let mut row = vec!["0"; 161];
        (row[1], row[9], row[10], row[11], row[12]) = ("6679", "3", "3", "11", "1");
        let mut refdata = RefData::default();
        refdata.add_items(&row.join("\t")).unwrap();
        let world = World::new(Arc::new(MemoryStore::default()), refdata);
        let stone = Item {
            plus: 30,
            ..item(6679)
        };
        let ItemTypeData::Expendable {
            assimilation_prob, ..
        } = held_item(&stone, &world).unwrap().data
        else {
            panic!("a stone is used up")
        };
        assert_eq!(assimilation_prob, Some(30));
    }

    /// A flute written as a stack, as it once was, is named with its class.
    #[test]
    fn the_report_names_the_items_that_do_not_fit() {
        let mut refdata = RefData::default();
        for (ref_id, tid2) in [("4", "3"), ("7488", "2")] {
            let mut row = vec!["0"; 161];
            (row[1], row[9], row[10], row[11], row[12]) = (ref_id, "3", tid2, "1", "1");
            refdata.add_items(&row.join("\t")).unwrap();
        }
        let mut world = World::new(Arc::new(MemoryStore::default()), refdata);
        let potion = held_item(&item(4), &world).expect("a known class");
        let flute = InventoryItem {
            ref_id: 7488,
            ..potion.clone()
        };
        let s = world.connect();
        report_unwritable(&mut world, s, "storage", [potion, flute].iter());
        let unwritable = Event::Unwritable {
            session: s,
            section: "storage",
            items: vec![(7488, ItemClass::Container { tid3: 1, tid4: 1 })],
        };
        assert_eq!(world.take_events(), [unwritable]);
    }

    /// Whatever an NPC sells or a monster will drop can be carried into the
    /// game: every item of the user's itemdata has a record.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn every_item_of_the_user_has_a_record() {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
        let refdata = RefData::load(Path::new(&dir)).unwrap();
        let world = World::new(Arc::new(MemoryStore::default()), refdata);
        let classes = world.refdata().items();
        assert!(classes.0.len() > 10_000, "{} items", classes.0.len());
        for id in classes.0.keys() {
            let ref_id = u32::try_from(*id).unwrap();
            let written = held_item(&item(ref_id), &world)
                .and_then(|item| write_item_section(&mut BytesMut::new(), 109, &[item], classes));
            assert!(
                written.is_some(),
                "{ref_id}: {:?}",
                classes.item_class(ref_id)
            );
        }
    }
}
