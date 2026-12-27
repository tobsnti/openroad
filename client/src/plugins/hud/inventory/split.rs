//! The box that splits a stack: `MsgBoxDivideCount` of `ifmessagebox.txt`.
//!
//! Shift and a click on a stack of the bag ask how many pieces to split off, and OK moves them
//! into the first free slot of the bag `[F OpenVSRO, e404152d5: CIFInventory::OpenSplitStackDialog,
//! CIFInventory::OnSplitStackConfirmed]`. The bag changes with the server's answer (0xB034) only:
//! `Inventory::apply_move` honours its amount for a partial move into an empty slot.

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;

use packets::agent::character_data::ItemTypeData;
use packets::agent::prelude::{InventoryMoveRequest, InventoryOperationRequest};

use crate::assets::resinfo::interface_text::Value;
use crate::net::out::NetOut;
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::message_box::{change, read_number, MessageBoxes};
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT};
use crate::plugins::player::Player;

const SECTION: &str = "MsgBoxDivideCount";
const SIZE: (f32, f32) = (300.0, 183.0);

/// Its controls, by their `ID`.
const PICTURE: i32 = 11;
const NAME: i32 = 12;
const STACK: i32 = 15;
const PART: i32 = 17;
const OK: i32 = 220;
const CANCEL: i32 = 221;
/// With them the frame of the picture and three captions.
const SHOWN: [i32; 10] = [10, PICTURE, NAME, 13, 14, STACK, 16, PART, OK, CANCEL];

/// The stack the box asks about. The box is open while there is one.
#[derive(Resource, Default)]
pub struct SplitPrompt {
    pub prompt: Option<SplitRequest>,
}

/// What the box was opened on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitRequest {
    /// Wire slot of the stack being divided.
    source: u8,
    /// Its stack count at open time.
    stack: u16,
    ref_id: u32,
}

impl SplitRequest {
    /// The stack in a slot of the bag. What is worn, an item without a stack count and a single
    /// piece cannot be split.
    fn of(inventory: &Inventory, slot: u8) -> Option<Self> {
        let item = inventory.get(slot).filter(|_| slot >= BAG_FIRST_SLOT)?;
        match item.data {
            ItemTypeData::Expendable {
                stack_count: stack @ 2..,
                ..
            } => Some(Self {
                source: slot,
                stack,
                ref_id: item.ref_id,
            }),
            _ => None,
        }
    }

    /// One piece stays behind.
    fn most(&self) -> u64 {
        u64::from(self.stack - 1)
    }
}

/// The original's first-free-slot lookup: the first empty slot of the
/// container, `None` when it is full.
///
/// Ours starts at [`BAG_FIRST_SLOT`] because our slot numbers are the server's
/// absolute ones while the original's are bag-relative — the same bias the
/// storage builders carry (`packets/src/agent/inventory.rs`).
pub fn first_free_bag_slot(inventory: &Inventory) -> Option<u8> {
    (BAG_FIRST_SLOT..inventory.size()).find(|slot| inventory.get(*slot).is_none())
}

/// Open the box on a slot of the bag, and say whether there is a stack to split in it.
pub fn open_split_prompt(world: &mut World, slot: u8) -> bool {
    let mut inventories = world.query_filtered::<&Inventory, With<Player>>();
    let inventory = inventories.single(world).ok();
    let asked = inventory.and_then(|inventory| SplitRequest::of(inventory, slot));
    if asked.is_some() {
        world.resource_mut::<SplitPrompt>().prompt = asked;
    }
    asked.is_some()
}

#[derive(Component)]
pub struct SplitModalRoot;

#[derive(Component)]
pub struct SplitField;

/// Despawn marker, the same one-frame pattern the store and storage modals use.
#[derive(Component)]
pub struct SplitClosing;

/// Draw the box anew when it asks about another stack, and once its file has come.
pub fn sync_split_modal(
    split: Res<SplitPrompt>,
    existing: Query<Entity, With<SplitModalRoot>>,
    mut boxes: MessageBoxes,
    mut focus: ResMut<InputFocus>,
) {
    if split.is_changed() {
        for entity in existing.iter() {
            boxes.commands.entity(entity).insert(SplitClosing);
        }
        if split.prompt.is_none() && !existing.is_empty() {
            focus.clear();
        }
    } else if !existing.is_empty() {
        return;
    }
    let Some(asked) = split.prompt else {
        return;
    };
    let Some(mut controls) = boxes.controls(SECTION, &SHOWN) else {
        return;
    };
    let root = (SplitModalRoot, Name::from("Inventory Split Modal"));
    let title = ("UIIT_STT_INPUT_BOX", "Input window");
    let Some(drawn_on) = boxes.open(root, SIZE, title) else {
        return;
    };

    let item = boxes.tables.item_data.get(&(asked.ref_id as i32));
    let name = item
        .and_then(|row| row.name_key())
        .and_then(|key| boxes.tables.text_names.name(key));
    let name = name.unwrap_or_default().to_string();
    let icon = item.and_then(|row| row.icon_path());
    for (id, text) in [(NAME, name), (STACK, asked.stack.to_string())] {
        change(&mut controls, id, "Text", Value::Str(text));
    }

    let drawn = boxes.draw(&drawn_on, 0.0, &controls, |id| SHOWN.contains(&id));
    let [picture, part, ok, cancel] = [PICTURE, PART, OK, CANCEL].map(|id| drawn.by_id[&id]);
    if let Some(icon) = icon {
        boxes.picture(picture, icon);
    }
    boxes.button(ok, "ifcommon/com_button").observe(on_ok);
    boxes
        .button(cancel, "ifcommon/com_button")
        .observe(on_cancel);
    boxes.answers(&drawn_on, ok, cancel);
    let mut field = boxes.number_field(part, 1, asked.most());
    field.insert((SplitField, TextLayout::justify(Justify::Center)));
    focus.set(field.id(), FocusCause::Navigated);
}

/// The box goes with the bag. A number above what may leave the stack becomes that.
pub fn watch_split_modal(
    bag: Res<InventoryState>,
    mut fields: Query<&mut EditableText, With<SplitField>>,
    mut split: ResMut<SplitPrompt>,
) {
    let Some(asked) = split.prompt else {
        return;
    };
    if !bag.open {
        split.prompt = None;
    } else if let Ok(field) = fields.single_mut() {
        read_number(field, asked.most());
    }
}

/// No number, none at all and a full bag leave the stack as it is.
fn on_ok(
    _: On<Activate>,
    inventories: Query<&Inventory, With<Player>>,
    out: NetOut,
    mut fields: Query<&mut EditableText, With<SplitField>>,
    mut split: ResMut<SplitPrompt>,
) {
    let Some(asked) = split.prompt.take() else {
        return;
    };
    let (Ok(inventory), Ok(field)) = (inventories.single(), fields.single_mut()) else {
        return;
    };
    let amount = read_number(field, asked.most()).and_then(|part| u16::try_from(part).ok());
    let (Some(amount @ 1..), Some(target)) = (amount, first_free_bag_slot(inventory)) else {
        return;
    };
    out.send(InventoryOperationRequest::Move(InventoryMoveRequest {
        source: asked.source,
        target,
        amount,
    }));
}

fn on_cancel(_: On<Activate>, mut split: ResMut<SplitPrompt>) {
    split.prompt = None;
}

/// Reap the box one frame after it was marked. Registered **ungated**: the box is a root of its
/// own, so a scene change that stops the gated systems must not leave its scrim on the screen.
pub fn despawn_closing_split(closing: Query<Entity, With<SplitClosing>>, mut commands: Commands) {
    for entity in closing.iter() {
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::character_data::{InventoryItem, RentInfo};

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::sent_by;
    use crate::plugins::hud::message_box::testing::{
        box_app, control, file_comes, text_on, type_into,
    };

    fn item(slot: u8, data: ItemTypeData) -> InventoryItem {
        InventoryItem {
            slot,
            rent: RentInfo::default(),
            ref_id: 4,
            data,
        }
    }

    fn stack_item(slot: u8, stack_count: u16) -> InventoryItem {
        let data = ItemTypeData::Expendable {
            stack_count,
            assimilation_prob: None,
            mag_params: vec![],
        };
        item(slot, data)
    }

    fn inventory(size: u8, items: Vec<InventoryItem>) -> Inventory {
        let mut slots = vec![None; usize::from(size)];
        for item in items {
            let slot = usize::from(item.slot);
            slots[slot] = Some(item);
        }
        Inventory { slots, ..default() }
    }

    /// Arrows are worn with a stack count of their own, and stay whole.
    #[test]
    fn only_a_bag_stack_of_more_than_one_can_be_split() {
        let inventory = inventory(
            BAG_FIRST_SLOT + 4,
            vec![
                stack_item(BAG_FIRST_SLOT - 1, 20),
                stack_item(BAG_FIRST_SLOT, 20),
                stack_item(BAG_FIRST_SLOT + 1, 1),
                item(BAG_FIRST_SLOT + 2, ItemTypeData::Unknown),
            ],
        );
        let stacks: Vec<u8> = (0..inventory.size())
            .filter(|slot| SplitRequest::of(&inventory, *slot).is_some())
            .collect();
        assert_eq!(stacks, [BAG_FIRST_SLOT]);
    }

    /// The original's first-free-slot lookup: first empty slot, `None` when
    /// the bag is full.
    #[test]
    fn the_split_target_is_the_first_free_bag_slot() {
        let mut items: Vec<InventoryItem> = (BAG_FIRST_SLOT..BAG_FIRST_SLOT + 3)
            .map(|slot| stack_item(slot, 5))
            .collect();
        items.push(stack_item(BAG_FIRST_SLOT + 4, 5));
        let inv = inventory(BAG_FIRST_SLOT + 5, items);
        assert_eq!(first_free_bag_slot(&inv), Some(BAG_FIRST_SLOT + 3));

        let full = inventory(
            BAG_FIRST_SLOT + 2,
            (BAG_FIRST_SLOT..BAG_FIRST_SLOT + 2)
                .map(|slot| stack_item(slot, 5))
                .collect(),
        );
        assert_eq!(first_free_bag_slot(&full), None, "a full bag sends nothing");
    }

    /// The box asks about the first stack of a bag: 20 pieces, and `free` slots behind it.
    fn asked(free: u8) -> App {
        let mut app = box_app();
        let bag = inventory(
            BAG_FIRST_SLOT + 1 + free,
            vec![stack_item(BAG_FIRST_SLOT, 20)],
        );
        app.world_mut().spawn((Player, bag));
        app.init_resource::<SplitPrompt>()
            .insert_resource(InventoryState {
                open: true,
                ..default()
            })
            .add_systems(Update, (sync_split_modal, watch_split_modal).chain())
            .add_systems(PostUpdate, despawn_closing_split);
        assert!(open_split_prompt(app.world_mut(), BAG_FIRST_SLOT));
        app.update();
        file_comes(&mut app, SECTION, SHOWN);
        app
    }

    fn is_open(app: &mut App) -> bool {
        let world = app.world_mut();
        let mut boxes = world.query::<&SplitModalRoot>();
        boxes.iter(world).next().is_some()
    }

    /// `[F OpenVSRO, e404152d5: CIFMessageBox::AcceptSecondNumericMessage,
    /// CIFInventory::OnSplitStackConfirmed]`
    #[test]
    fn a_part_of_the_stack_goes_into_a_free_slot() {
        for (free, typed, want) in [
            (1, "5", Some(5)),
            (1, "20", Some(19)),
            (1, "0", None),
            (1, "", None),
            (0, "5", None),
        ] {
            let case = format!("{typed:?} pieces, {free} free slots");
            let mut app = asked(free);
            assert_eq!(text_on(app.world_mut(), STACK).as_deref(), Some("20"));
            type_into::<SplitField>(&mut app, typed);
            let (connection, _peer) = SilkroadConnection::loopback();
            let world = app.world_mut();
            world.spawn((connection, AgentConnection));
            let entity = control(world, OK).expect("the box is drawn");
            world.trigger(Activate { entity });

            let mut servers = world.query::<&SilkroadConnection>();
            let sent = servers.single(world).expect("one server").queued();
            let want = want.map_or_else(Vec::new, |amount| {
                sent_by(move |out: NetOut| {
                    out.send(InventoryOperationRequest::Move(InventoryMoveRequest {
                        source: BAG_FIRST_SLOT,
                        target: BAG_FIRST_SLOT + 1,
                        amount,
                    }));
                })
            });
            assert_eq!(sent, want, "{case}");
            app.update();
            assert!(!is_open(&mut app), "{case}");
        }
    }

    #[test]
    fn the_box_goes_with_the_bag() {
        let mut app = asked(1);
        assert!(is_open(&mut app));
        app.world_mut().resource_mut::<InventoryState>().open = false;
        app.update();
        app.update();
        assert!(!is_open(&mut app));
    }

    /// The start-trap guard (`hud/mod.rs` `hud_scenes`): every system this
    /// module adds is registered inside the inventory plugin's scene-gated
    /// tuple, and the window is cleaned up when the world ends. `cargo test`
    /// cannot see a missing `run_if`, so it is asserted as text — the same
    /// gate shape `hud/context_menu.rs` uses for its consumer.
    #[test]
    fn the_split_systems_are_registered_behind_the_scene_gate() {
        let registration = include_str!("mod.rs");
        for system in ["split::sync_split_modal", "split::watch_split_modal"] {
            assert!(
                registration.contains(system),
                "{system} is not registered at all"
            );
        }
        assert!(
            registration.contains(".run_if(super::hud_scenes"),
            "the inventory plugin registers Update systems without the scene gate"
        );
        assert!(
            registration.contains("OnExit(SceneState::GameWorld)"),
            "the inventory window is not cleaned up when the world scene ends"
        );
        // The reaper is the one system registered OUTSIDE the gated tuple,
        // because the box is a root of its own — asserted so a move back
        // inside the gate cannot leave the scrim on screen.
        assert!(
            registration.contains("PostUpdate, split::despawn_closing_split"),
            "the split modal's despawn is gated or missing"
        );
    }
}
