//! A field with a list to pick from, the original's `CNIFComboBox`
//! `[F OpenVSRO, e404152d5: CNIFComboBox::OnCreate, ::OpenDropDown]`.
//!
//! The window that has the field fills [`ComboBox::entries`] and reads [`ComboBox::chosen`], or
//! hears of an [`EntryPicked`]. Without entries the list stays closed. A list of more entries than
//! it shows at once scrolls.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::plugins::hud::game_window::spawn_blacksquare;
use crate::plugins::hud::layer;
use crate::plugins::hud::modal_dialog::plate_node;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::scroll_bar::spawn_scroll_list;
use crate::plugins::ui_v2::style::ImageButtonStyle;

const ARROW: f32 = 20.0;
const ARROW_ART: &str = "media://interface/ifcommon/com_qst_downarrow_button.ddj";
/// Between the frame and the words on the left, and between the words and the arrow.
const INDENT: (f32, f32) = (5.0, 10.0);
const ROW: f32 = 16.0;
/// The original shows twelve at once. **Ours** is sixteen: only the lists of days and hours are
/// longer.
const MOST_SHOWN: usize = 16;
const BAR: f32 = 16.0;
/// Between the frame of the list and its entries.
const MARGIN: f32 = 4.0;
const LIST_GROUND: Color = Color::srgba(0.0, 0.0, 0.0, 0.85);
const HOVERED_GROUND: Color = Color::srgba(1.0, 1.0, 1.0, 0.2);

pub struct ComboBoxPlugin;

impl Plugin for ComboBoxPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (show_choices, close_lists, tint_entries).run_if(super::hud_scenes),
        );
    }
}

#[derive(Component, Default)]
pub struct ComboBox {
    pub entries: Vec<String>,
    /// Into `entries`.
    pub chosen: usize,
}

/// The player picked an entry of this box.
#[derive(EntityEvent)]
pub struct EntryPicked {
    pub entity: Entity,
    pub index: usize,
}

/// How the list of a box is drawn.
#[derive(Component)]
struct Look {
    font: TextFont,
    size: (f32, f32),
}

/// The words in the box of this control: what is chosen.
#[derive(Component)]
struct Choice(Entity);

#[derive(Component)]
struct Arrow;

/// The list of this control's box, while it is open.
#[derive(Component)]
struct OpenList(Entity);

#[derive(Component)]
struct Entry {
    of: Entity,
    index: usize,
}

/// Make `control` a box of this size. The `font` is as large as on the screen.
pub fn spawn_combo_box(
    commands: &mut Commands,
    asset_server: &AssetServer,
    font: TextFont,
    control: Entity,
    size: (f32, f32),
) {
    let (width, height) = size;
    let field = width - ARROW;
    let art = asset_server.load(ARROW_ART);
    let faces = ImageButtonStyle::from_base(asset_server, ARROW_ART, art.clone());
    let (left, right) = INDENT;
    commands
        .entity(control)
        .insert(ComboBox::default())
        .with_children(|parent| {
            parent.spawn((
                plate_node((0.0, 0.0, field, height)),
                BackgroundColor(Color::BLACK),
                Pickable::IGNORE,
            ));
            spawn_blacksquare(parent, asset_server, (0.0, 0.0, field, height), hud_scale());
            parent
                .spawn(line((left, 0.0, field - left - right, height)))
                .with_child((
                    Choice(control),
                    Text::default(),
                    font.clone(),
                    TextLayout::no_wrap(),
                    Pickable::IGNORE,
                ));
            let mut arrow = parent.spawn((
                Arrow,
                plate_node((field, 0.0, ARROW, ARROW)),
                ImageNode::new(art),
                Button,
                Hovered::default(),
            ));
            if let Some(faces) = faces {
                arrow.insert(faces);
            }
            arrow.observe(
                move |_: On<Activate>,
                      boxes: Query<(&ComboBox, &Look)>,
                      lists: Query<(Entity, &OpenList)>,
                      asset_server: Res<AssetServer>,
                      mut commands: Commands| {
                    let was_open = lists.iter().any(|(_, list)| list.0 == control);
                    for (list, _) in &lists {
                        commands.entity(list).despawn();
                    }
                    let filled = boxes.get(control).ok();
                    let filled = filled.filter(|(of, _)| !of.entries.is_empty());
                    if let (false, Some((of, look))) = (was_open, filled) {
                        open_list(&mut commands, &asset_server, control, of, look);
                    }
                },
            );
        });
    commands.entity(control).insert(Look { font, size });
}

/// The place of one line of words. They end at its right edge, like the original's.
fn line(rect: (f32, f32, f32, f32)) -> (Node, Pickable) {
    let node = Node {
        align_items: AlignItems::Center,
        justify_content: JustifyContent::FlexEnd,
        ..plate_node(rect)
    };
    (node, Pickable::IGNORE)
}

fn open_list(
    commands: &mut Commands,
    asset_server: &AssetServer,
    control: Entity,
    of: &ComboBox,
    look: &Look,
) {
    let (width, below) = look.size;
    let rows = ROW * of.entries.len().min(MOST_SHOWN) as f32;
    let height = rows + 2.0 * MARGIN;
    let list = (
        OpenList(control),
        plate_node((0.0, below, width, height)),
        layer::MENU,
        BackgroundColor(LIST_GROUND),
        Hovered::default(),
        ChildOf(control),
    );
    commands.spawn(list).with_children(|parent| {
        let s = hud_scale();
        spawn_blacksquare(parent, asset_server, (0.0, 0.0, width, height), s);
        let mut wide = width - 2.0 * MARGIN;
        let mut list = if of.entries.len() > MOST_SHOWN {
            wide -= BAR;
            let place = (MARGIN, MARGIN, wide, rows);
            let bar = (MARGIN + wide, MARGIN, BAR, rows);
            spawn_scroll_list(parent, asset_server, place, bar, ROW, s)
        } else {
            parent.spawn(plate_node((MARGIN, MARGIN, wide, rows)))
        };
        list.with_children(|list| {
            for (index, words) in of.entries.iter().enumerate() {
                let (node, _) = line((0.0, ROW * index as f32, wide, ROW));
                list.spawn((
                    Entry { of: control, index },
                    node,
                    BackgroundColor(Color::NONE),
                    Button,
                    Hovered::default(),
                ))
                .observe(choose)
                .with_child((
                    Text::new(words),
                    look.font.clone(),
                    TextLayout::no_wrap(),
                    Pickable::IGNORE,
                ));
            }
        });
    });
}

fn choose(
    activate: On<Activate>,
    entries: Query<&Entry>,
    lists: Query<Entity, With<OpenList>>,
    mut boxes: Query<&mut ComboBox>,
    mut commands: Commands,
) {
    let Ok(entry) = entries.get(activate.entity) else {
        return;
    };
    if let Ok(mut of) = boxes.get_mut(entry.of) {
        of.chosen = entry.index;
        commands.trigger(EntryPicked {
            entity: entry.of,
            index: entry.index,
        });
    }
    for list in &lists {
        commands.entity(list).despawn();
    }
}

/// A press elsewhere closes the list.
fn close_lists(
    mouse: Res<ButtonInput<MouseButton>>,
    arrows: Query<&Hovered, With<Arrow>>,
    lists: Query<(Entity, &Hovered), With<OpenList>>,
    mut commands: Commands,
) {
    if !mouse.just_pressed(MouseButton::Left) || arrows.iter().any(|arrow| arrow.get()) {
        return;
    }
    for (list, hovered) in &lists {
        if !hovered.get() {
            commands.entity(list).despawn();
        }
    }
}

fn show_choices(
    boxes: Query<&ComboBox, Changed<ComboBox>>,
    mut choices: Query<(&Choice, &mut Text)>,
) {
    for (choice, mut text) in &mut choices {
        if let Ok(of) = boxes.get(choice.0) {
            let words = of.entries.get(of.chosen).cloned();
            text.0 = words.unwrap_or_default();
        }
    }
}

fn tint_entries(
    mut entries: Query<(&Hovered, &mut BackgroundColor), (With<Entry>, Changed<Hovered>)>,
) {
    for (hovered, mut ground) in &mut entries {
        ground.0 = match hovered.get() {
            true => HOVERED_GROUND,
            false => Color::NONE,
        };
    }
}

#[cfg(test)]
mod test {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::plugins::hud::message_box::testing::box_app;

    fn open_lists(world: &mut World) -> usize {
        world.query::<&OpenList>().iter(world).count()
    }

    #[test]
    fn the_player_picks_an_entry_of_the_list() {
        let mut app = box_app();
        app.init_resource::<ButtonInput<MouseButton>>()
            .add_systems(Update, (close_lists, show_choices).chain());
        let control = app.world_mut().spawn_empty().id();
        let spawn = move |mut commands: Commands, asset_server: Res<AssetServer>| {
            let size = (120.0, 20.0);
            spawn_combo_box(&mut commands, &asset_server, default(), control, size);
        };
        app.world_mut().run_system_once(spawn).unwrap();
        let mut of = app.world_mut().get_mut::<ComboBox>(control).unwrap();
        of.entries = ["First", "Second"].map(str::to_owned).to_vec();
        app.update();

        let world = app.world_mut();
        let mut words = world.query_filtered::<&Text, With<Choice>>();
        assert_eq!(words.single(world).unwrap().0, "First");
        let mut arrows = world.query_filtered::<Entity, With<Arrow>>();
        let arrow = arrows.single(world).unwrap();
        world.trigger(Activate { entity: arrow });
        world.flush();
        let mut entries = world.query::<(Entity, &Entry)>();
        let mut second = entries.iter(world).filter(|(_, entry)| entry.index == 1);
        let second = second.next().unwrap().0;
        world.trigger(Activate { entity: second });
        world.flush();
        assert_eq!(open_lists(world), 0);
        app.update();
        assert_eq!(words.single(app.world()).unwrap().0, "Second");

        let world = app.world_mut();
        world.trigger(Activate { entity: arrow });
        world.flush();
        assert_eq!(open_lists(world), 1);
        let mut mouse = world.resource_mut::<ButtonInput<MouseButton>>();
        mouse.press(MouseButton::Left);
        app.update();
        assert_eq!(
            open_lists(app.world_mut()),
            0,
            "a press elsewhere closes it"
        );
    }
}
