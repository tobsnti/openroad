//! Sets of items: who wears all pieces of one is seen in the look of the whole set, and everyone
//! around sees and hears when that begins and when it is over `[F OpenVSRO, e404152d5]`.
//!
//! `itemdata.txt` names a second model for the helmet and the shoulders of some armor, for as long
//! as all of its set is worn. What is worn is noted where it is hung on a character ([`put_on`]),
//! so it looks the same in the world, on the character selection and in the inventory window.
//! What a set gives its wearer is up to the server.
//!
//! The original has two faults that are not here. A weapon is a set of its own, and it gives any
//! armor the look of a whole set too. And it is the item that changes its model there, not the one
//! who wears it: all others who wear it change with them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem;

use bevy::prelude::*;
use sro_textdata::setitem::{SetItem, SetItems};

use crate::assets::textdata::effectsound::SoundAddress;
use crate::assets::textdata::itemdata::{ItemData, ItemDataRow};
use crate::commands::outfit::{MakeRoom, Worn};
use crate::plugins::audio_events;
use crate::plugins::dynamic_resource_loader::PendingItemAttachment;
use crate::plugins::hud::inventory::ui::equip_slots;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::skills::item_use::Bodies;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The sets, by the id that their pieces name.
#[derive(Default)]
pub struct ItemSets {
    /// The ids of the pieces of each, and the slots that they go in.
    pieces: HashMap<u32, BTreeMap<i32, &'static [u8]>>,
    rows: SetItems,
}

impl ItemSets {
    pub fn of(items: &ItemData, rows: SetItems) -> Self {
        let mut pieces: HashMap<u32, BTreeMap<i32, &'static [u8]>> = HashMap::new();
        for (id, item) in &items.0 {
            let slots = item.type_ids().and_then(equip_slots);
            if let (Some(set), Some(slots)) = (item.set_id(), slots) {
                pieces.entry(set).or_default().insert(*id, slots);
            }
        }
        Self { pieces, rows }
    }

    pub fn get(&self, set: u32) -> Option<&SetItem> {
        self.rows.get(set)
    }

    pub fn pieces(&self, set: u32) -> Option<&BTreeMap<i32, &'static [u8]>> {
        self.pieces.get(&set)
    }

    /// How many slots a set has a piece for.
    pub fn slots(&self, set: u32) -> Option<usize> {
        let slots = self.pieces(set)?.values().copied().flatten();
        Some(slots.collect::<HashSet<_>>().len())
    }
}

/// The pieces of sets that a character is seen to wear, so no ring or the like.
#[derive(Component, Default)]
pub struct SetPieces {
    pieces: Vec<Piece>,
    /// A piece of a whole set has gone.
    torn: bool,
}

struct Piece {
    worn: Worn,
    set: u32,
    /// Its own model and that of the whole set, if it has both.
    models: Option<(String, String)>,
    /// The whole set is worn, and the piece looks so.
    whole: bool,
}

/// The `character` has the `item` on now, in the place of what it wore there.
pub fn put_on(commands: &mut Commands, character: Entity, item: &ItemDataRow) {
    let worn = Worn::of(item.type_ids());
    let piece = item.set_id().map(|set| Piece {
        worn,
        set,
        models: item.resource_path().zip(item.full_set_path()),
        whole: false,
    });
    change(commands, character, worn, piece);
}

pub fn take_off(commands: &mut Commands, character: Entity, item: &ItemDataRow) {
    change(commands, character, Worn::of(item.type_ids()), None);
}

fn change(commands: &mut Commands, character: Entity, worn: Worn, new: Option<Piece>) {
    if worn == Worn::Other {
        return;
    }
    let mut character = commands.entity(character);
    let mut wears = character.entry::<SetPieces>();
    wears.or_default().and_modify(move |mut wears| {
        let torn = wears.pieces.iter().any(|old| old.worn == worn && old.whole);
        wears.torn |= torn;
        wears.pieces.retain(|old| old.worn != worn);
        wears.pieces.extend(new);
    });
}

/// `who` has put on a piece of a set that is whole with it, or has none of a whole one left there.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct SetChanged {
    who: Entity,
    whole: bool,
}

/// Each piece gets the model that goes with what else is worn. Of who has only just come into
/// sight it is not told: they wore it before.
fn dress(
    mut wearers: Query<(Entity, &mut SetPieces, Has<NetworkId>), Changed<SetPieces>>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut changes: MessageWriter<SetChanged>,
    mut commands: Commands,
) {
    for (who, mut wears, in_the_world) in &mut wearers {
        let is_told = in_the_world && !wears.is_added();
        let wears = wears.bypass_change_detection();
        let sets: Vec<u32> = wears.pieces.iter().map(|piece| piece.set).collect();
        let mut completed = false;
        for piece in &mut wears.pieces {
            let worn = sets.iter().filter(|set| **set == piece.set).count();
            let whole = tables.item_sets.slots(piece.set) == Some(worn);
            if whole == piece.whole {
                continue;
            }
            piece.whole = whole;
            completed |= whole;
            if let Some((own, of_the_set)) = &piece.models {
                let model = if whole { of_the_set } else { own };
                commands.queue(MakeRoom {
                    character: who,
                    worn: piece.worn,
                });
                let model = PendingItemAttachment(asset_server.load(model.clone()));
                commands.spawn((model, piece.worn, ChildOf(who)));
            }
        }
        let torn = mem::take(&mut wears.torn);
        if is_told && (completed || torn) {
            changes.write(SetChanged {
                who,
                whole: completed,
            });
        }
    }
}

fn show_changes(
    mut changes: MessageReader<SetChanged>,
    tables: Res<Tables>,
    options: Res<GameOptions>,
    asset_server: Res<AssetServer>,
    mut bodies: Bodies,
    mut commands: Commands,
) {
    for change in changes.read() {
        let (effect, sound) = if change.whole {
            ("ITEM_SETITEM_ACTIVE", "SND_SETITEM_ACTIVE")
        } else {
            ("ITEM_SETITEM_DEACTIVE", "SND_SETITEM_DEACTIVE")
        };
        if let Some(effect) = tables.skill_effects.get(effect) {
            bodies.show(effect, change.who);
        }
        audio_events::play(
            &mut commands,
            &asset_server,
            &tables.effect_sounds,
            &options.audio,
            &SoundAddress::new("UI", sound),
        );
    }
}

#[derive(Default)]
pub struct ItemSetsPlugin;

impl Plugin for ItemSetsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SetChanged>().add_systems(
            Update,
            (
                dress.run_if(resource_exists::<Tables>),
                show_changes.run_if(in_state(SceneState::GameWorld)),
            )
                .chain(),
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;
    use bevy::ecs::system::RunSystemOnce;
    use packets::agent::prelude::{EntityEquip, EntityUnequip};

    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::assets::textdata::test_row;
    use crate::plugins::dynamic_resource_loader::hang_item;
    use crate::plugins::hud::inventory::model::{on_entity_equip, on_entity_unequip};
    use crate::plugins::net::entities::RemoteEntity;
    use crate::plugins::textdata::ClientItemData;

    const PLAYER: u32 = 7;

    const HELMET: u32 = 1;
    const RARE_HELMET: u32 = 2;
    const BODY: u32 = 3;
    const PLAIN_BODY: u32 = 4;
    const SWORD: u32 = 5;
    const BOW: u32 = 6;

    /// A player who wears nothing. There is a set of a helmet and a body armor, and one of weapons.
    fn app() -> App {
        let rows = [
            (HELMET, [3, 1], "helmet,whole", 13),
            (RARE_HELMET, [3, 1], "helmet,whole", 13),
            (BODY, [3, 3], "body", 13),
            (PLAIN_BODY, [3, 3], "plain", 0),
            (SWORD, [6, 2], "sword", 39),
            (BOW, [6, 6], "bow", 39),
        ];
        let rows = rows.map(|(id, [kind, part], models, set)| {
            let mut fields = vec![String::from("0"); 161];
            let numbers = [(1, id), (9, 3), (10, 1), (11, kind), (12, part), (62, set)];
            for (field, number) in numbers {
                fields[field] = number.to_string();
            }
            fields[52] = models.to_string();
            (id as i32, test_row(fields))
        });
        let items = ItemData(rows.into());
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<SroResource>()
            .insert_resource(Tables {
                item_sets: ItemSets::of(&items, SetItems::default()),
                item_data: ClientItemData::from_data(items),
                ..default()
            })
            .add_message::<EntityEquip>()
            .add_message::<EntityUnequip>()
            .add_message::<SetChanged>()
            .add_systems(
                Update,
                ((on_entity_equip, on_entity_unequip), dress).chain(),
            );
        let player = (
            NetworkId(PLAYER),
            RemoteEntity::Player,
            SetPieces::default(),
        );
        app.world_mut().spawn(player);
        app.update();
        app
    }

    fn equip(app: &mut App, ref_id: u32) {
        app.world_mut().write_message(EntityEquip {
            unique_id: PLAYER,
            slot: 0,
            ref_id,
            opt_level: None,
        });
        app.update();
    }

    fn unequip(app: &mut App, ref_id: u32) {
        app.world_mut().write_message(EntityUnequip {
            unique_id: PLAYER,
            slot: 0,
            ref_id,
        });
        app.update();
    }

    /// The models that are to hang on somebody. In a test none of them is ever loaded.
    fn looks(app: &mut App) -> Vec<String> {
        let mut models = app.world_mut().query::<&PendingItemAttachment>();
        let models = models.iter(app.world());
        let paths = models.filter_map(|model| model.0.path());
        let mut paths: Vec<_> = paths
            .map(|path| path.path().display().to_string())
            .collect();
        paths.sort();
        paths
    }

    fn told(app: &mut App) -> Vec<bool> {
        let changes = app.world_mut().resource_mut::<Messages<SetChanged>>();
        let changes = changes.into_inner().drain();
        changes.map(|change| change.whole).collect()
    }

    #[test]
    fn who_wears_a_whole_set_looks_so() {
        let mut app = app();
        equip(&mut app, HELMET);
        assert_eq!(looks(&mut app), ["res/helmet"]);
        assert!(told(&mut app).is_empty());
        equip(&mut app, BODY);
        assert_eq!(looks(&mut app), ["res/body", "res/whole"]);
        assert_eq!(told(&mut app), [true]);

        // One piece of the set for another.
        equip(&mut app, RARE_HELMET);
        assert_eq!(looks(&mut app), ["res/body", "res/whole"]);
        assert_eq!(told(&mut app), [true]);

        equip(&mut app, PLAIN_BODY);
        assert_eq!(looks(&mut app), ["res/helmet", "res/plain"]);
        assert_eq!(told(&mut app), [false]);
        unequip(&mut app, RARE_HELMET);
        assert_eq!(looks(&mut app), ["res/plain"]);
        assert!(told(&mut app).is_empty());
    }

    #[test]
    fn a_weapon_is_a_whole_set_and_changes_no_armor() {
        let mut app = app();
        equip(&mut app, HELMET);
        equip(&mut app, SWORD);
        assert_eq!(looks(&mut app), ["res/helmet", "res/sword"]);
        assert_eq!(told(&mut app), [true]);
        equip(&mut app, BOW);
        assert_eq!(told(&mut app), [true]);
        unequip(&mut app, BOW);
        assert_eq!(told(&mut app), [false]);
    }

    #[test]
    fn of_who_comes_into_sight_in_a_whole_set_nothing_is_told() {
        let mut app = app();
        let come = |mut commands: Commands, tables: Res<Tables>, assets: Res<AssetServer>| {
            let who = (NetworkId(8), RemoteEntity::Player, SetPieces::default());
            let who = commands.spawn(who).id();
            for ref_id in [HELMET, BODY] {
                let item = tables.item_data.get(&(ref_id as i32)).unwrap();
                hang_item(&mut commands, &assets, &tables, who, item);
            }
        };
        app.world_mut().run_system_once(come).unwrap();
        app.update();
        assert_eq!(looks(&mut app), ["res/body", "res/whole"]);
        assert!(told(&mut app).is_empty());
    }
}
