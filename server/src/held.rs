//! What a character holds, worn, in its bag or in its storage, as its client
//! reads it. The character's record and the storage show an item alike.

use std::slice;

use bytes::BytesMut;
use packets::agent::character_data::{
    write_item_section, EquipmentData, InventoryItem, ItemClass, ItemClassResolver, ItemTypeData,
    RentInfo, COS_STATE_NEVER_SUMMONED,
};

use crate::refdata::RefData;
use crate::store::Item;
use crate::world::{Event, SessionId, World};

/// An item worn, in the bag or in the storage: no rent, then what a client
/// reads for its class. The store keeps its ref and its count, so the rest is
/// that of a new item of its kind:
/// - Equipment as the vSRO server sends it (2751 worn items in 240 records)
///   [V capture, peer vSRO]: plus 0, variance 0 and no magic options (most),
///   the durability its itemdata starts it with, and the two binding lists
///   empty (all).
/// - A stack has its count [V original handler], a stone assimilation 0 and a
///   card no options [U].
/// - A pet's scroll was never summoned ([`COS_STATE_NEVER_SUMMONED`]).
/// - A transformation scroll has no monster and a magic cube no elixirs [U].
///
/// `None` for an item the user's itemdata lacks ([`report_unknown`]): the
/// client could not tell where its record ends.
pub(crate) fn held_item(item: &Item, refdata: &RefData) -> Option<InventoryItem> {
    let data = match refdata.items().item_class(item.ref_id) {
        ItemClass::Equipment => ItemTypeData::Equipment(EquipmentData {
            opt_level: 0,
            variance: 0,
            durability: refdata.new_durability(item.ref_id),
            mag_params: Vec::new(),
            socket_tag: 1,
            sockets: Vec::new(),
            elixir_tag: 2,
            adv_elixirs: Vec::new(),
        }),
        ItemClass::Container { tid3: 1, .. } => ItemTypeData::CosPet {
            state: COS_STATE_NEVER_SUMMONED,
            cos_ref_id: None,
            name: None,
            rent_seconds: None,
            unk: None,
        },
        ItemClass::Container { tid3: 2, .. } => ItemTypeData::TransformScroll { mask_ref_id: 0 },
        ItemClass::Container { tid3: 3, .. } => ItemTypeData::MagicCube { elixir_count: 0 },
        ItemClass::Container { .. } => ItemTypeData::Unknown,
        ItemClass::Expendable { tid3, tid4 } => ItemTypeData::Expendable {
            stack_count: item.count,
            assimilation_prob: (tid3 == 11 && matches!(tid4, 1 | 2)).then_some(0),
            mag_params: Vec::new(),
        },
        ItemClass::Unknown => return None,
    };
    Some(InventoryItem {
        slot: item.slot,
        rent: RentInfo::default(),
        ref_id: item.ref_id,
        data,
    })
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

    use super::*;
    use crate::store::MemoryStore;

    fn item(ref_id: u32) -> Item {
        Item {
            slot: 13,
            ref_id,
            count: 1,
        }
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
        let potion = held_item(&item(4), &refdata).expect("a known class");
        let flute = InventoryItem {
            ref_id: 7488,
            ..potion.clone()
        };
        let mut world = World::new(Arc::new(MemoryStore::default()), refdata);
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
        let classes = refdata.items();
        assert!(classes.0.len() > 10_000, "{} items", classes.0.len());
        for id in classes.0.keys() {
            let ref_id = u32::try_from(*id).unwrap();
            let written = held_item(&item(ref_id), &refdata)
                .and_then(|item| write_item_section(&mut BytesMut::new(), 109, &[item], classes));
            assert!(
                written.is_some(),
                "{ref_id}: {:?}",
                classes.item_class(ref_id)
            );
        }
    }
}
