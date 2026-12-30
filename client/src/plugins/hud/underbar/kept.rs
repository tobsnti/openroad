//! What lies on the quickslots stays with the server: every change goes out at
//! once (0x7158), and the next record (0x3013) brings all of it back.
//!
//! Idea: a slot here names an item by its model, the wire by where it lies. So
//! whenever the bar or the bag changed, the bar is put in the wire's words
//! ([`wire`]), and what differs from what the server has ([`Kept`]) is sent.
//! Whoever changes the bar need not know of it.

use bevy::prelude::*;

use packets::agent::character_data::{ClientSettingsSave, Hotkey, InventoryItem};

use super::model::{self, QuickSlots, SlotAction};
use crate::net::out::NetOut;
use crate::plugins::hud::cos_command::companion_art;
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;

/// The mark of a record whose quickslots the client takes. With any other the
/// original lays out the bar anew and sends this one first
/// [F OpenVSRO, e404152d5].
pub(super) const MARK: u8 = 7;

/// What a slot holds, on the wire: a skill, what lies in a slot of the bag, what
/// is worn in one, an action, or a command for a summon [F OpenVSRO, e404152d5].
const SKILL: u8 = 73;
const IN_THE_BAG: u8 = 70;
const WORN: u8 = 71;
const ACTION: u8 = 74;
const COMPANION: u8 = 37;

/// The command id in the data of an [`ACTION`]. The byte above is 100 for the
/// first panel of the action window, one more for the next [F OpenVSRO,
/// e404152d5].
const COMMAND: u32 = 0xFF_FFFF;

/// The slot of the right mouse button comes first on the wire, then the pages and
/// the slots of the space bar.
const SLOTS: usize = 1 + model::SLOTS;

/// Kind and data of a slot.
type Held = (u8, u32);
const EMPTY: Held = (0, 0);

/// What the server has of the bar of this player, once the bar is laid out.
#[derive(Resource, Default)]
pub struct Kept(Option<(Entity, [Held; SLOTS])>);

impl Kept {
    /// The server has nothing of the bar of `player`.
    pub(super) fn nothing(player: Entity) -> Kept {
        Kept(Some((player, [EMPTY; SLOTS])))
    }

    /// The server has `hotkeys`. Also gives what they are here, the slot of the
    /// right mouse button first. A slot whose item is gone is empty here, and the
    /// next [`save_quickslots`] says so. So is one with a number that no cell of the
    /// summons has.
    pub(super) fn hotkeys(
        player: Entity,
        hotkeys: &[Hotkey],
        inventory: &[InventoryItem],
        tables: &Tables,
    ) -> (Kept, [Option<SlotAction>; SLOTS]) {
        let mut has = [EMPTY; SLOTS];
        let mut actions = [None; SLOTS];
        for hotkey in hotkeys {
            let (slot, data) = (usize::from(hotkey.slot), hotkey.data);
            let action = match hotkey.kind {
                SKILL => {
                    let known = tables.skill_data.get(&(data as i32));
                    known.map(|_| SlotAction::Skill { ref_id: data })
                }
                ACTION => {
                    let known = tables.action_commands.get(data & COMMAND);
                    known.map(|row| SlotAction::Action {
                        command: row.command_id,
                    })
                }
                IN_THE_BAG | WORN => {
                    let mut items = inventory.iter();
                    let item = items.find(|item| u32::from(item.slot) == data);
                    item.map(|item| SlotAction::Item {
                        ref_id: item.ref_id,
                    })
                }
                COMPANION => {
                    let command = u8::try_from(data).ok();
                    let known = command.filter(|command| companion_art(*command).is_some());
                    known.map(|command| SlotAction::Companion { command })
                }
                _ => continue,
            };
            if slot < SLOTS {
                has[slot] = (hotkey.kind, data);
                actions[slot] = action;
            }
        }
        (Kept(Some((player, has))), actions)
    }
}

/// Takes off the bar what the character has no more of [F OpenVSRO, e404152d5:
/// CNIFUnderMenuBar::RefreshItemShortcuts], and sends the slots that differ from what the
/// server has of them.
pub fn save_quickslots(
    mut quickslots: ResMut<QuickSlots>,
    players: Query<(Entity, Ref<Inventory>), With<Player>>,
    tables: Res<Tables>,
    mut kept: ResMut<Kept>,
    out: NetOut,
) {
    let Ok((player, inventory)) = players.single() else {
        return;
    };
    if !quickslots.is_changed() && !inventory.is_changed() {
        return;
    }
    let Some((_, has)) = kept.0.as_mut().filter(|(of, _)| *of == player) else {
        return;
    };
    let gone = |held: &Option<SlotAction>| match held {
        Some(SlotAction::Item { ref_id }) => inventory.slot_of(*ref_id).is_none(),
        _ => false,
    };
    let one_is = quickslots
        .slots
        .iter()
        .chain([&quickslots.special])
        .any(gone);
    if one_is {
        let bar = &mut *quickslots;
        let bar = bar.slots.iter_mut().chain([&mut bar.special]);
        bar.filter(|held| gone(held)).for_each(|held| *held = None);
    }
    let now = wire(&quickslots, &inventory, &tables);
    for (slot, (now, has)) in (0..).zip(now.into_iter().zip(has)) {
        if now != *has {
            let (content_kind, data) = now;
            out.send(ClientSettingsSave::Hotkey {
                slot,
                content_kind,
                data,
            });
            *has = now;
        }
    }
}

/// The bar in the wire's words. A slot whose item the character has no more of is
/// empty there.
fn wire(quickslots: &QuickSlots, inventory: &Inventory, tables: &Tables) -> [Held; SLOTS] {
    let lies = |ref_id: u32| -> Option<Held> {
        let slot = inventory.slot_of(ref_id)?;
        let kind = if slot < BAG_FIRST_SLOT {
            WORN
        } else {
            IN_THE_BAG
        };
        Some((kind, slot.into()))
    };
    let held = |action: Option<SlotAction>| -> Option<Held> {
        match action? {
            SlotAction::Skill { ref_id } => Some((SKILL, ref_id)),
            SlotAction::Item { ref_id } => lies(ref_id),
            SlotAction::Action { command } => {
                let panel = tables.action_commands.get(command)?.group;
                Some((ACTION, ((99 + u32::from(panel)) << 24) | command))
            }
            SlotAction::Companion { command } => Some((COMPANION, command.into())),
        }
    };
    let mut slots = [EMPTY; SLOTS];
    slots[0] = held(quickslots.special).unwrap_or(EMPTY);
    for (slot, action) in slots[1..].iter_mut().zip(quickslots.slots) {
        *slot = held(action).unwrap_or(EMPTY);
    }
    slots
}

#[cfg(test)]
mod tests {
    use packets::agent::character_data::{ItemTypeData, PlayerExtras, RentInfo};
    use sro_textdata::actionwnddata::ActionWndData;

    use super::super::model::seed_quickslots_from_character_info;
    use super::*;
    use crate::assets::textdata::skilldata::SkillDataRow;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::net::character_info::CharacterInfo;
    use crate::plugins::textdata::{ClientActionCommands, ClientSkillData};

    const HERB: u32 = 5;
    const SMASH: u32 = 1374;
    const SKILL_ON_IT: SlotAction = SlotAction::Skill { ref_id: SMASH };
    const HERB_ON_IT: SlotAction = SlotAction::Item { ref_id: HERB };

    fn herb(slot: u8) -> InventoryItem {
        InventoryItem {
            slot,
            rent: RentInfo::default(),
            ref_id: HERB,
            data: ItemTypeData::TransformScroll { mask_ref_id: 0 },
        }
    }

    /// The client of a character that knows [`SMASH`] and has a herb in slot 13,
    /// connected, with a record of this mark and these slots.
    fn entered(settings_mark: u8, hotkeys: Vec<Hotkey>) -> App {
        let mut columns = vec![String::from("0"); 119];
        columns[1] = SMASH.to_string();
        let row = sro_textdata::Table::<SkillDataRow>::parse(&columns.join("\t")).unwrap();
        let rows = row.into_rows().into_iter();
        let actions = [1002, 1006, 1008, 1016].map(|id| format!("{id}\t1\t\t\t\t1\t0"));
        let actions = ActionWndData::parse(&actions.join("\r\n")).unwrap();
        let tables = Tables {
            skill_data: ClientSkillData::from_rows(rows.map(|row| (SMASH as i32, row))),
            action_commands: ClientActionCommands::from_table(actions),
            ..default()
        };
        let extras = PlayerExtras {
            settings_mark,
            hotkeys,
            ..default()
        };
        let info = CharacterInfo {
            inventory: vec![herb(13)],
            extras: Some(extras),
            ..default()
        };
        let mut inventory = Inventory {
            slots: vec![None; 45],
            ..default()
        };
        inventory.slots[13] = Some(herb(13));
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.insert_resource(tables)
            .init_resource::<QuickSlots>()
            .init_resource::<Kept>()
            .add_systems(
                Update,
                (seed_quickslots_from_character_info, save_quickslots).chain(),
            );
        app.world_mut().spawn((connection, AgentConnection));
        app.world_mut().spawn((Player, info, inventory));
        app.update();
        app
    }

    fn sent(app: &mut App) -> Vec<(u16, Vec<u8>)> {
        let mut connections = app.world_mut().query::<&SilkroadConnection>();
        connections.single(app.world()).unwrap().queued()
    }

    /// 0x7158 with what slot `slot` holds.
    fn told(slot: u8, kind: u8, data: u32) -> (u16, Vec<u8>) {
        (0x7158, [&[1, slot, kind][..], &data.to_le_bytes()].concat())
    }

    fn on(slot: u8, kind: u8, data: u32) -> Hotkey {
        Hotkey { slot, kind, data }
    }

    /// The first slot of the wire is that of the right mouse button. The slot
    /// whose item is gone is emptied, the one with a command for a summon is not.
    #[test]
    fn what_the_server_kept_lies_on_the_bar_again() {
        let kept = vec![
            on(0, SKILL, SMASH),
            on(1, IN_THE_BAG, 13),
            on(2, IN_THE_BAG, 20),
            on(3, ACTION, 0x6400_03EA),
            on(4, COMPANION, 1),
            on(50, SKILL, SMASH),
        ];
        let mut app = entered(MARK, kept);
        let bar = app.world().resource::<QuickSlots>();
        assert_eq!(bar.special, Some(SKILL_ON_IT));
        let attack = Some(SlotAction::Action { command: 1002 });
        let ride = Some(SlotAction::Companion { command: 1 });
        assert_eq!(bar.slots[..4], [Some(HERB_ON_IT), None, attack, ride]);
        assert_eq!(bar.slots[49], Some(SKILL_ON_IT));
        assert_eq!(sent(&mut app), [told(2, 0, 0)]);
        app.update();
        assert!(sent(&mut app).is_empty());
    }

    /// Each change is sent once, also one of the bag alone.
    #[test]
    fn a_change_of_the_bar_or_the_bag_is_kept() {
        let mut app = entered(MARK, vec![]);
        app.world_mut().resource_mut::<QuickSlots>().slots[4] = Some(HERB_ON_IT);
        app.update();
        assert_eq!(sent(&mut app), [told(5, IN_THE_BAG, 13)]);

        let mut inventories = app.world_mut().query::<&mut Inventory>();
        let mut inventory = inventories.single_mut(app.world_mut()).unwrap();
        inventory.slots.swap(13, 20);
        app.update();
        assert_eq!(sent(&mut app), [told(5, IN_THE_BAG, 20)]);

        let mut inventory = inventories.single_mut(app.world_mut()).unwrap();
        inventory.slots[20] = None;
        app.update();
        assert_eq!(sent(&mut app), [told(5, 0, 0)]);
        let bar = app.world().resource::<QuickSlots>();
        assert_eq!(bar.slots[4], None, "the last herb leaves the bar");
    }

    /// A command for a summon is kept by its number, and a number no cell has is emptied.
    #[test]
    fn a_command_for_a_summon_is_kept_by_its_number() {
        let mut app = entered(MARK, vec![on(1, COMPANION, 7)]);
        assert_eq!(sent(&mut app), [told(1, 0, 0)]);
        app.world_mut().resource_mut::<QuickSlots>().slots[5] =
            Some(SlotAction::Companion { command: 3 });
        app.update();
        assert_eq!(sent(&mut app), [told(6, COMPANION, 3)]);
    }

    /// Without the mark there is nothing to take, and the client says so first.
    /// Then it lays out the four actions a new character has.
    #[test]
    fn a_bar_without_the_mark_is_laid_out_anew() {
        let mut app = entered(0, vec![on(1, SKILL, SMASH)]);
        let anew = [
            (0x7158, vec![0, MARK]),
            told(1, ACTION, 0x6400_03EA),
            told(2, ACTION, 0x6400_03F0),
            told(3, ACTION, 0x6400_03EE),
            told(4, ACTION, 0x6400_03F8),
        ];
        assert_eq!(sent(&mut app), anew);
    }
}
