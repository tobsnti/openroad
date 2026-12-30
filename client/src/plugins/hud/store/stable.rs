//! A stable buys a transport from its owner. The original takes it as it takes any other goods:
//! with the store open, the transport is dragged onto it from the stack of summons, or clicked
//! there with the cursor of a sale `[F OpenVSRO, e404152d5]`. Our store has no such cursor, and
//! a click is enough.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::model::StoreState;
use super::ui::{QuantityModal, QuantityPrompt, Trade};
use crate::assets::textdata::shops::ShopCurrency;
use crate::plugins::hud::npc_dialog::model::{NpcDialogState, STABLE};
use crate::plugins::textdata::Tables;

/// The stable whose store is open, if one is.
#[derive(SystemParam)]
pub struct OpenStable<'w> {
    store: Res<'w, StoreState>,
    dialog: Res<'w, NpcDialogState>,
    tables: Res<'w, Tables>,
    modal: ResMut<'w, QuantityModal>,
}

impl OpenStable<'_> {
    /// Asks the player whether to sell a transport of the model `ref_id`. Returns whether there
    /// is a stable for that.
    pub fn asks_for(&mut self, ref_id: u32) -> bool {
        let Some(session) = &self.store.session else {
            return false;
        };
        if !self.dialog.listed_offers().contains(&STABLE) {
            return false;
        }
        self.modal.prompt = prompt(ref_id as i32, session.npc_id, &self.tables);
        true
    }
}

fn prompt(ref_id: i32, npc_id: u32, tables: &Tables) -> Option<QuantityPrompt> {
    let row = tables.character_data.get(&ref_id)?;
    let price = row.sell_price()?;
    let name = row.name_key().and_then(|key| tables.text_names.name(key));
    Some(QuantityPrompt {
        trade: Trade::Transport,
        ref_id,
        name: name.unwrap_or("?").to_string(),
        prices: vec![(ShopCurrency::Gold, price)],
        tax: 0,
        max: 1,
        npc_id,
    })
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::test_row;
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::hud::store::model::StoreSession;
    use crate::plugins::textdata::ClientCharacterData;

    /// COS_T_COW1.
    const COW: u32 = 3915;
    const STORE: u8 = 1;

    #[test]
    fn a_stable_and_no_other_store_asks_for_a_transport() {
        let mut fields = vec![String::from("0"); 105];
        for (column, value) in [(17, "1"), (31, "1080")] {
            fields[column] = value.into();
        }
        let rows = CharacterData([(COW as i32, test_row(fields))].into());
        for (offers, price) in [(vec![STORE, STABLE], Some(1080)), (vec![STORE], None)] {
            let mut world = World::new();
            let npc = world.spawn_empty().id();
            world.insert_resource(Tables {
                character_data: ClientCharacterData::from_table(rows.clone()),
                ..default()
            });
            world.insert_resource(StoreState {
                session: Some(StoreSession {
                    npc,
                    npc_id: 7,
                    title: String::new(),
                    layout: default(),
                    tab: 0,
                    page: 0,
                }),
                ..default()
            });
            world.insert_resource(NpcDialogState::Open {
                npc,
                page: DialogPage::Options,
                offers,
            });
            world.init_resource::<QuantityModal>();
            let click = |mut stable: OpenStable| stable.asks_for(COW);
            let is_asked = world.run_system_once(click).unwrap();
            assert_eq!(is_asked, price.is_some());
            let prompt = world.resource::<QuantityModal>().prompt.as_ref();
            assert_eq!(prompt.map(|prompt| prompt.prices[0].1), price);
        }
    }
}
