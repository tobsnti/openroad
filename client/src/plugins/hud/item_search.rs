//! The search field of the bag and of the storage (`hud.item_search`): what does not match is
//! shaded. The original has none.
//!
//! Idea: there is one search for both windows, so a word typed in either finds the item wherever
//! it lies. The field that is typed in writes [`ItemSearch`], and the other field follows it. The
//! shade is a node of its own on every cell, so the windows draw their items as ever.

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::{EditableText, FontSize, LineHeight, TextCursorStyle, TextEdit};
use bevy::ui_widgets::TextInput;

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::focus::{
    close_focused_window_on_esc, confirm_focused_dialog_on_enter, EnterConsumed, EscConsumed,
    FocusKeys,
};
use crate::plugins::hud::inventory::model::InventoryState;
use crate::plugins::hud::inventory::ui::{InventoryGridCell, InventoryTabCell};
use crate::plugins::hud::inventory::wear::bag_slot;
use crate::plugins::hud::modal_dialog::{plate_node, Area};
use crate::plugins::hud::scale::text_px;
use crate::plugins::hud::storage::model::StorageState;
use crate::plugins::hud::storage::ui::{wire_slot, StorageSlotCell};
use crate::plugins::net::inventory::{Inventory, BAG_FIRST_SLOT, SLOTS_PER_PAGE};
use crate::plugins::player::Player;
use crate::plugins::textdata::{item_name, Tables};

pub struct ItemSearchPlugin;

impl Plugin for ItemSearchPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ItemSearch>()
            .add_systems(
                Update,
                leave_field
                    .before(confirm_focused_dialog_on_enter)
                    .before(close_focused_window_on_esc)
                    .run_if(super::hud_scenes),
            )
            .add_systems(
                Update,
                (follow_fields, shade)
                    .chain()
                    .after(leave_field)
                    .run_if(super::hud_scenes),
            )
            // The storage builds its window anew in `Update`, and a field that is off is never drawn.
            .add_systems(
                PostUpdate,
                show_fields
                    .before(bevy::ui::UiSystems::Layout)
                    .run_if(super::hud_scenes),
            );
    }
}

/// What the player looks for, as typed. Empty while nothing is looked for.
#[derive(Resource, Default)]
pub struct ItemSearch(String);

impl ItemSearch {
    /// The words of it, or `None` if there are none.
    fn words(&self) -> Option<Vec<String>> {
        let words: Vec<String> = self.0.split_whitespace().map(str::to_lowercase).collect();
        (!words.is_empty()).then_some(words)
    }
}

/// Whether every one of `words` is in the name, in any order.
fn matches(name: &str, words: &[String]) -> bool {
    let name = name.to_lowercase();
    words.iter().all(|word| name.contains(word.as_str()))
}

/// The plate of a field.
#[derive(Component)]
pub struct SearchPlate;

#[derive(Component)]
pub struct SearchField;

/// The word that stands in an empty field.
#[derive(Component)]
pub struct SearchHint;

/// The shade over a cell, or over the tab of a page that has nothing that matches: a little
/// darker than over an item that is out of reach.
#[derive(Component)]
#[require(
    Node = all_over(),
    BackgroundColor = BackgroundColor(Color::BLACK.with_alpha(0.65)),
    Visibility = Visibility::Hidden,
    Pickable = Pickable::IGNORE
)]
pub struct SearchVeil;

fn all_over() -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(0),
        top: px(0),
        width: percent(100),
        height: percent(100),
        ..default()
    }
}

const LONGEST: usize = 30;

/// Puts the field on this `area` of a window. It is empty, and [`follow_fields`] fills it.
pub fn spawn_field(parent: &mut ChildSpawnerCommands, fonts: &FontAssets, area: Area, s: f32) {
    let size = text_px(font_index_px(0), s);
    let font = TextFont {
        font: fonts.two.clone().into(),
        font_size: FontSize::Px(size),
        ..default()
    };
    let (_, _, width, height) = area;
    let line = (4.0, 2.0, width - 8.0, height - 4.0);
    parent
        .spawn((
            SearchPlate,
            plate_node(area),
            BackgroundColor(Color::BLACK.with_alpha(0.6)),
            Name::from("Item Search"),
        ))
        .with_children(|plate| {
            plate.spawn((
                SearchHint,
                Text::new("Search"),
                TextColor(Color::srgb(0.6, 0.6, 0.6)),
                font.clone(),
                LineHeight::Px(size),
                plate_node(line),
                Pickable::IGNORE,
            ));
            plate.spawn((
                SearchField,
                TextInput,
                EditableText {
                    visible_lines: Some(1.0),
                    allow_newlines: false,
                    max_characters: Some(LONGEST),
                    ..default()
                },
                plate_node(line),
                font,
                LineHeight::Px(size),
                TextColor(Color::WHITE),
                TextCursorStyle {
                    color: Color::WHITE,
                    ..default()
                },
            ));
        });
}

/// Enter in the field gives the keyboard back to the game, and Escape ends the search too.
fn leave_field(
    keys: FocusKeys,
    fields: Query<(), With<SearchField>>,
    mut focus: ResMut<InputFocus>,
    (mut enter, mut escape): (ResMut<EnterConsumed>, ResMut<EscConsumed>),
    mut search: ResMut<ItemSearch>,
) {
    if !focus.get().is_some_and(|at| fields.contains(at)) {
        return;
    }
    if keys.esc() && escape.claim() {
        search.0.clear();
        focus.clear();
    } else if keys.enter() && enter.claim() {
        focus.clear();
    }
}

/// The fields are there as `hud.item_search` says, which the options may switch at any time.
fn show_fields(config: Option<Res<ClientConfig>>, mut plates: Query<&mut Node, With<SearchPlate>>) {
    let display = match config.is_none_or(|config| config.hud.item_search) {
        true => Display::Flex,
        false => Display::None,
    };
    for mut node in &mut plates {
        if node.display != display {
            node.display = display;
        }
    }
}

/// The field that is typed in says what is looked for, and every other one shows it. With both
/// windows closed, or the search switched off, nothing is looked for.
fn follow_fields(
    config: Option<Res<ClientConfig>>,
    mut focus: ResMut<InputFocus>,
    bag: Res<InventoryState>,
    storage: Res<StorageState>,
    mut fields: Query<(Entity, &mut EditableText), With<SearchField>>,
    mut hints: Query<&mut Visibility, With<SearchHint>>,
    mut search: ResMut<ItemSearch>,
) {
    let mut typed_in = focus.get().filter(|at| fields.contains(*at));
    let is_off = config.is_some_and(|config| !config.hud.item_search);
    if is_off || (!bag.open && storage.session.is_none()) {
        if typed_in.take().is_some() {
            focus.clear();
        }
        if !search.0.is_empty() {
            search.0.clear();
        }
    } else if let Some((_, field)) = typed_in.and_then(|at| fields.get(at).ok()) {
        let typed = field.value().to_string();
        if search.0 != typed {
            search.0 = typed;
        }
    }
    for (at, mut field) in &mut fields {
        let is_behind = Some(at) != typed_in && field.pending_edits.is_empty();
        if is_behind && field.value().to_string() != search.0 {
            field.queue_edit(TextEdit::SelectAll);
            field.queue_edit(match search.0.is_empty() {
                true => TextEdit::Delete,
                false => TextEdit::Insert(search.0.as_str().into()),
            });
        }
    }
    let shown = match search.0.is_empty() && typed_in.is_none() {
        true => Visibility::Inherited,
        false => Visibility::Hidden,
    };
    for mut hint in &mut hints {
        hint.set_if_neq(shown);
    }
}

/// Shades what does not match on the open page of either window, and the tabs of the
/// bag's pages without a match.
fn shade(
    search: Res<ItemSearch>,
    tables: Res<Tables>,
    inventories: Query<&Inventory, With<Player>>,
    (bag, storage): (Res<InventoryState>, Res<StorageState>),
    bag_cells: Query<(&InventoryGridCell, &Children)>,
    tabs: Query<(&InventoryTabCell, &Children)>,
    storage_cells: Query<(&StorageSlotCell, &Children)>,
    mut veils: Query<&mut Visibility, With<SearchVeil>>,
) {
    let words = search.words();
    let misses = |items: Option<&Inventory>, slot: u8| {
        let item = items.and_then(|items| items.get(slot));
        words.as_ref().zip(item).is_some_and(|(words, item)| {
            let name = item_name(&tables.item_data, &tables.text_names, item.ref_id);
            !matches(&name, words)
        })
    };
    let mut lay = |children: &Children, is_shaded: bool| {
        let shown = match is_shaded {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        };
        for child in children {
            if let Ok(mut veil) = veils.get_mut(*child) {
                veil.set_if_neq(shown);
            }
        }
    };
    let held = inventories.single().ok();
    for (cell, children) in &bag_cells {
        lay(children, misses(held, bag_slot(cell, bag.active_page)));
    }
    let has = |slot: u8| held.is_some_and(|held| held.get(slot).is_some());
    for (tab, children) in &tabs {
        let first = BAG_FIRST_SLOT + tab.page * SLOTS_PER_PAGE;
        let mut page = first..first + SLOTS_PER_PAGE;
        let finds = page.any(|slot| has(slot) && !misses(held, slot));
        lay(children, words.is_some() && !finds);
    }
    for (cell, children) in &storage_cells {
        let slot = wire_slot(&storage, cell.cell);
        lay(children, misses(Some(&storage.items), slot));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::config::tests::example_config;
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::textdata::items_named;

    fn search(text: &str) -> ItemSearch {
        ItemSearch(text.into())
    }

    #[test]
    fn every_word_has_to_be_in_the_name() {
        let finds = |text: &str| matches("Iron Blade of Luck", &search(text).words().unwrap());
        assert!(finds("blade"));
        assert!(finds(" LUCK iro "));
        assert!(!finds("iron shield"));
        assert!(search("  ").words().is_none());
    }

    /// A bag with a blade in its first place and a potion in the second, and a storage with a
    /// potion. Each field and cell stands for itself.
    fn app() -> App {
        let none = [0; 4];
        let (item_data, text_names) = items_named([(1, "Iron Blade", none), (2, "Potion", none)]);
        let mut app = App::new();
        app.init_resource::<ItemSearch>()
            .init_resource::<InputFocus>()
            .insert_resource(InventoryState {
                open: true,
                ..default()
            })
            .insert_resource(StorageState {
                items: Inventory {
                    slots: vec![Some(stack(2, 1))],
                    ..default()
                },
                ..default()
            })
            .insert_resource(Tables {
                item_data,
                text_names,
                ..default()
            })
            .add_systems(Update, (follow_fields, shade).chain());
        let mut slots = vec![None; 77];
        slots[13] = Some(stack(1, 1));
        slots[14] = Some(stack(2, 1));
        let world = app.world_mut();
        world.spawn((Player, Inventory { slots, ..default() }));
        for index in 0..3 {
            let cell = (InventoryGridCell { index }, children![SearchVeil]);
            world.spawn(cell);
        }
        for page in 0..2 {
            world.spawn((InventoryTabCell { page }, children![SearchVeil]));
        }
        world.spawn((StorageSlotCell { cell: 0 }, children![SearchVeil]));
        app
    }

    /// The veils that show: of the cells of the bag, its tabs and the cell of the storage.
    fn shaded(app: &mut App) -> (Vec<u8>, Vec<u8>, bool) {
        let world = app.world_mut();
        let mut veils = world.query_filtered::<(&Visibility, &ChildOf), With<SearchVeil>>();
        let (mut cells, mut tabs, mut storage) = (vec![], vec![], false);
        for (shown, on) in veils.iter(world) {
            if *shown == Visibility::Hidden {
                continue;
            }
            let on = world.entity(on.parent());
            cells.extend(on.get::<InventoryGridCell>().map(|cell| cell.index));
            tabs.extend(on.get::<InventoryTabCell>().map(|tab| tab.page));
            storage |= on.contains::<StorageSlotCell>();
        }
        (cells, tabs, storage)
    }

    #[test]
    fn what_does_not_match_is_shaded() {
        for (text, cells, tabs, storage) in [
            ("", vec![], vec![], false),
            ("blade", vec![1], vec![1], true),
            ("pot", vec![0], vec![1], false),
            ("helmet", vec![0, 1], vec![0, 1], true),
        ] {
            let mut app = app();
            app.insert_resource(search(text));
            app.update();
            let (mut dark, mut dark_tabs, dark_storage) = shaded(&mut app);
            dark.sort_unstable();
            dark_tabs.sort_unstable();
            assert_eq!(
                (dark, dark_tabs, dark_storage),
                (cells, tabs, storage),
                "{text}"
            );
        }
    }

    /// The field with the keyboard says what is looked for, the other one follows, and with both
    /// windows closed the search is over.
    #[test]
    fn one_search_for_both_fields() {
        let mut app = app();
        let world = app.world_mut();
        // a new field still has to put its cursor at the end, which the first frame does
        let field = |text: &str| {
            let mut field = EditableText::new(text);
            field.pending_edits.clear();
            (SearchField, field)
        };
        let typed = world.spawn(field("pot")).id();
        let other = world.spawn(field("")).id();
        world.insert_resource(InputFocus::from_entity(typed));
        app.update();
        assert_eq!(app.world().resource::<ItemSearch>().0, "pot");
        let edits = |app: &App, at| {
            app.world()
                .get::<EditableText>(at)
                .unwrap()
                .pending_edits
                .clone()
        };
        assert!(edits(&app, typed).is_empty());
        let follows = [TextEdit::SelectAll, TextEdit::Insert("pot".into())];
        assert_eq!(edits(&app, other), follows);

        app.world_mut().resource_mut::<InventoryState>().open = false;
        app.update();
        assert_eq!(app.world().resource::<ItemSearch>().0, "");
        assert_eq!(app.world().resource::<InputFocus>().get(), None);
    }

    /// Switched off in the options, the fields and the shades go at once.
    #[test]
    fn the_switch_takes_the_search_away() {
        let mut app = app();
        app.insert_resource(example_config())
            .insert_resource(search("blade"))
            .add_systems(PostUpdate, show_fields);
        let plate = app.world_mut().spawn((SearchPlate, Node::default())).id();
        for (on, display) in [(true, Display::Flex), (false, Display::None)] {
            app.world_mut()
                .resource_mut::<ClientConfig>()
                .hud
                .item_search = on;
            app.update();
            assert_eq!(app.world().get::<Node>(plate).unwrap().display, display);
            assert_eq!(shaded(&mut app).0.is_empty(), !on);
        }
    }
}
