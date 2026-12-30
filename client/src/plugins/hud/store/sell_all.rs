//! The button in the bag of a transport that sells all its goods to the trader whose store is open.
//!
//! It asks before it does so. Then one slot is sold after the other
//! `[F OpenVSRO, e404152d5: CIFCOSInventory]`.

use std::collections::VecDeque;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use super::for_good::ask;
use super::goods::{Counter, Deal, DealPrompt, Trading};
use crate::net::out::NetOut;
use crate::plugins::hud::cos::inventory::{SellAll, ShownBag};
use crate::plugins::hud::message_box::MessageBoxes;
use crate::scenes::SceneState;

const WIDTH: i32 = 400;

/// Whether the player is asked if all the goods are to be sold.
#[derive(Resource, Default, PartialEq)]
pub struct SaleOfAll(bool);

/// The bag that is shown, and the store that may take what is in it.
#[derive(SystemParam)]
pub struct Cargo<'w, 's> {
    bag: ShownBag<'w>,
    counter: Counter<'w, 's>,
}

impl Cargo<'_, '_> {
    fn sales(&self) -> VecDeque<Deal> {
        let owner = self.bag.owner();
        owner.map_or_else(VecDeque::new, |cos| self.counter.sales(cos))
    }
}

/// The button can be pressed while there is something to sell. The question goes with that.
pub fn enable_button(
    cargo: Cargo,
    buttons: Query<(Entity, Has<InteractionDisabled>), With<SellAll>>,
    mut asked: ResMut<SaleOfAll>,
    mut commands: Commands,
) {
    let has_sales = !cargo.sales().is_empty();
    if !has_sales {
        asked.set_if_neq(SaleOfAll(false));
    }
    for (button, is_disabled) in &buttons {
        let mut button = commands.entity(button);
        match (has_sales, is_disabled) {
            (true, true) => button.try_remove::<InteractionDisabled>(),
            (false, false) => button.try_insert(InteractionDisabled),
            _ => continue,
        };
    }
}

pub fn listen_to_button(buttons: Query<Entity, Added<SellAll>>, mut commands: Commands) {
    for button in &buttons {
        commands.entity(button).observe(on_button);
    }
}

/// One trade is asked about at a time, and none while another goes on.
fn on_button(
    _: On<Activate>,
    prompt: Res<DealPrompt>,
    trading: Res<Trading>,
    mut asked: ResMut<SaleOfAll>,
) {
    asked.0 = prompt.0.is_none() && trading.is_over();
}

#[derive(Component)]
pub struct SaleOfAllBox;

pub fn draw_question(
    asked: Res<SaleOfAll>,
    drawn: Query<Entity, With<SaleOfAllBox>>,
    mut boxes: MessageBoxes,
) {
    if !asked.0 {
        for old in &drawn {
            boxes.commands.entity(old).despawn();
        }
        return;
    }
    if !drawn.is_empty() {
        return;
    }
    let gone_with = DespawnOnExit(SceneState::GameWorld);
    let root = (SaleOfAllBox, gone_with, Name::from("Sale Of All"));
    let words = (
        "UIIT_MSG_SPECIALTY_ALLSELL_WINDOW",
        "Sell all special goods in the inventory of transportation?",
    );
    let Some([yes, no]) = ask(&mut boxes, root, WIDTH, &[words]) else {
        return;
    };
    boxes.commands.entity(yes).observe(on_yes);
    boxes.commands.entity(no).observe(on_no);
}

fn on_yes(
    _: On<Activate>,
    cargo: Cargo,
    mut asked: ResMut<SaleOfAll>,
    mut trading: ResMut<Trading>,
    out: NetOut,
) {
    asked.0 = false;
    trading.begin(cargo.sales(), &out);
}

fn on_no(_: On<Activate>, mut asked: ResMut<SaleOfAll>) {
    asked.0 = false;
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;

    use packets::agent::character_data::InventoryItem;
    use packets::agent::inventory::{
        InventoryOperationResponse, InventoryOperationResult, BUYBACK_SLOT_NONE,
    };
    use packets::agent::pet::CosKind;

    use super::super::closing::BargainSale;
    use super::super::for_good::{NO, SECTION, SHOWN, WORDS, YES};
    use super::super::goods::tests::{answered, bag, fill, press, sent, GOOD, PET, TRADER};
    use super::super::goods::{draw_progress, on_goods_traded, GoodsPrices};
    use super::super::ui::testing::stack;
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::cos::{ActiveCosList, RiderState};
    use crate::plugins::hud::cos::state::CosState;
    use crate::plugins::hud::cos_command::CosBarSubject;
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes, text_on};
    use crate::plugins::hud::npc_dialog::model::{DialogPage, NpcDialogState, ROBBED_GOODS, TRADE};

    /// The slots with goods in the bag of the COS, and how many there are.
    const LOAD: [(u8, u16); 3] = [(31, 1), (2, 20), (5, 7)];

    /// The player stands at the store of an NPC who offers this, and has a COS with these goods.
    fn at_store(kind: CosKind, offers: &[u8], load: &[(u8, u16)]) -> (App, Entity, TcpStream) {
        let mut app = box_app();
        let (connection, peer) = SilkroadConnection::loopback();
        let world = app.world_mut();
        world.spawn((connection, AgentConnection));
        let button = world.spawn(SellAll).id();
        fill(world, kind);
        let good = |&(slot, count): &(u8, u16)| InventoryItem {
            slot,
            ..stack(GOOD, count)
        };
        let mut summons = world.resource_mut::<CosState>();
        let cos = summons.get_mut(PET).expect("the COS");
        cos.body.items = load.iter().map(good).collect();
        app.insert_resource(NpcDialogState::Open {
            npc: Entity::PLACEHOLDER,
            page: DialogPage::Options,
            offers: offers.to_vec(),
        })
        .init_resource::<GoodsPrices>()
        .init_resource::<CosBarSubject>()
        .init_resource::<ActiveCosList>()
        .init_resource::<RiderState>()
        .init_resource::<DealPrompt>()
        .init_resource::<Trading>()
        .init_resource::<BargainSale>()
        .init_resource::<SaleOfAll>()
        .add_message::<InventoryOperationResponse>()
        .add_systems(
            Update,
            (
                on_goods_traded,
                draw_progress,
                listen_to_button,
                enable_button,
                draw_question,
            )
                .chain(),
        );
        app.update();
        (app, button, peer)
    }

    #[test]
    fn the_button_waits_for_goods_and_for_a_trader() {
        use CosKind::{GrabPet, Transport};
        for (kind, offers, load, sells) in [
            (Transport, vec![TRADE], &LOAD[..], true),
            (Transport, vec![TRADE, ROBBED_GOODS], &LOAD[..], true),
            (Transport, vec![TRADE], &[], false),
            (Transport, vec![], &LOAD[..], false),
            (GrabPet, vec![TRADE], &LOAD[..], false),
        ] {
            let (app, button, _peer) = at_store(kind, &offers, load);
            let is_disabled = app.world().get::<InteractionDisabled>(button).is_some();
            let case = format!("{kind:?}, offers {offers:?}, {} slots", load.len());
            assert_eq!(is_disabled, !sells, "{case}");
        }
    }

    /// One slot is sold after the other, the next with the answer to the last. What was asked for
    /// is also sold when the player stops the sale then. The button to stop has the `ID` of the no.
    #[test]
    fn all_goods_are_sold_after_a_yes() {
        for (answers, sold) in [
            (vec![NO], vec![]),
            (vec![YES, NO], vec![(2, 20)]),
            (vec![YES], vec![(2, 20), (5, 7), (31, 1)]),
        ] {
            let (mut app, entity, _peer) = at_store(CosKind::Transport, &[TRADE], &LOAD);
            app.world_mut().trigger(Activate { entity });
            app.update();
            file_comes(&mut app, SECTION, SHOWN);
            let words = text_on(app.world_mut(), WORDS).expect("the question");
            assert!(words.starts_with("Sell all special goods"));
            for &answer in &answers {
                press(&mut app, answer);
            }

            for &(slot, count) in &sold {
                let request = vec![20, 11, 0, 0, 0, slot, count as u8, 0, 3, 0, 0, 0];
                assert_eq!(sent(&mut app), [(0x7034, request)], "answers {answers:?}");
                let done = InventoryOperationResult::SellFromPet {
                    cos_unique_id: PET,
                    slot,
                    quantity: count,
                    npc_unique_id: TRADER,
                    number: BUYBACK_SLOT_NONE,
                };
                answered(&mut app, Some(done));
            }
            assert!(sent(&mut app).is_empty(), "answers {answers:?}");
            let mut left = LOAD.to_vec();
            left.retain(|stack| !sold.contains(stack));
            assert_eq!(bag(&app), left, "answers {answers:?}");
            for id in [YES, NO] {
                assert_eq!(control(app.world_mut(), id), None, "no box is left");
            }
        }
    }

    #[test]
    fn a_refusal_ends_the_sale() {
        let (mut app, entity, _peer) = at_store(CosKind::Transport, &[TRADE], &LOAD);
        app.world_mut().trigger(Activate { entity });
        app.update();
        file_comes(&mut app, SECTION, SHOWN);
        press(&mut app, YES);
        assert_eq!(sent(&mut app).len(), 1);
        answered(&mut app, None);
        assert!(sent(&mut app).is_empty());
        assert_eq!(bag(&app), LOAD);
    }
}
