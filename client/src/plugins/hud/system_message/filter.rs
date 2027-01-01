//! The filter board of the system messages (`CIFChatOptionBoard`): five boxes, one for each class
//! of message.
//!
//! Idea: the window's file has the empty board and `resinfo/ifchatoptionboard.txt` what is on it,
//! so the board is filled once that second file has loaded. The choice is the player's and lies in
//! [`GameOptions`]. `ui::show_new_lines` asks it for every new line, and the boxes only show it.
//! A line without a class always shows [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use bevy::ui::{Checked, RelativeCursorPosition};
use bevy::ui_widgets::{Activate, ValueChange};

use super::model::SystemMessageClass;
use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::assets::FontAssets;
use crate::plugins::cursor::TakesWheel;
use crate::plugins::hud::layout::{section_with, spawn_controls, HudLayouts};
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;

pub const LAYOUT_FILE: &str = "ifchatoptionboard.txt";
/// The id of the first box. The others follow in the order of [`SystemMessageClass::ALL`].
const FIRST_BOX_ID: i32 = 10;

#[derive(Component)]
pub struct FilterBoard;

/// On the board until its file has loaded, with the scale of the window it belongs to.
#[derive(Component)]
pub struct BoardPending(f32);

/// The box of a class.
#[derive(Component)]
pub struct FilterBox(SystemMessageClass);

/// What makes the window's control the board. It keeps the clicks and the wheel from the world.
pub fn closed_board(scale: f32) -> impl Bundle {
    (
        FilterBoard,
        BoardPending(scale),
        Visibility::Hidden,
        RelativeCursorPosition::default(),
        Pickable::default(),
        TakesWheel,
    )
}

pub fn fill_board(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    layouts: Res<HudLayouts>,
    files: Res<Assets<InterfaceTextAsset>>,
    pending: Query<(Entity, &BoardPending)>,
) {
    let Ok((board, &BoardPending(scale))) = pending.single() else {
        return;
    };
    let Some(file) = layouts.get(LAYOUT_FILE, &files) else {
        if layouts.failed(LAYOUT_FILE, &asset_server) {
            warn!("system messages: resinfo/{LAYOUT_FILE} did not load; the filter stays empty");
            commands.entity(board).remove::<BoardPending>();
        }
        return;
    };
    commands.entity(board).remove::<BoardPending>();
    let Some(section) = section_with(file, "GDR_COB_CB_GAIN") else {
        warn!("system messages: resinfo/{LAYOUT_FILE} has no boxes; the filter stays empty");
        return;
    };
    let drawn = spawn_controls(
        &mut commands,
        &asset_server,
        &tables.ui_strings,
        &TextFont::from(fonts.nine.clone()),
        section.structs.iter(),
        board,
        scale,
    );
    for (id, class) in (FIRST_BOX_ID..).zip(SystemMessageClass::ALL) {
        if let Some(&tick) = drawn.by_id.get(&id) {
            commands
                .entity(tick)
                .insert(FilterBox(class))
                .observe(on_tick);
        }
    }
}

pub fn show_ticks(
    options: Res<GameOptions>,
    new: Query<(), Added<FilterBox>>,
    boxes: Query<(Entity, &FilterBox)>,
    mut commands: Commands,
) {
    if !options.is_changed() && new.is_empty() {
        return;
    }
    for (entity, class) in &boxes {
        if options.message_filter.0[class.0 as usize] {
            commands.entity(entity).insert(Checked);
        } else {
            commands.entity(entity).remove::<Checked>();
        }
    }
}

fn on_tick(
    tick: On<ValueChange<bool>>,
    boxes: Query<&FilterBox>,
    mut options: ResMut<GameOptions>,
) {
    if let Ok(class) = boxes.get(tick.source) {
        options.message_filter.0[class.0 as usize] = tick.value;
    }
}

/// The filter button.
pub fn toggle_board(_: On<Activate>, mut boards: Query<&mut Visibility, With<FilterBoard>>) {
    for mut board in &mut boards {
        *board = match *board {
            Visibility::Hidden => Visibility::Inherited,
            _ => Visibility::Hidden,
        };
    }
}

#[cfg(test)]
mod tests {
    use bevy::ui::ScrollPosition;

    use super::*;
    use crate::plugins::hud::system_message::model::{SystemMessageLine, SystemMessageLog};
    use crate::plugins::hud::system_message::ui::{show_chrome, Lines, TextBox};
    use crate::plugins::hud::window_smoke::hud_app;

    /// A tick is the player's choice, and the box shows it.
    #[test]
    fn a_tick_lets_the_class_through() {
        let mut app = App::new();
        app.init_resource::<GameOptions>()
            .add_systems(Update, show_ticks);
        let combat = SystemMessageClass::Combat;
        let world = app.world_mut();
        let source = world.spawn(FilterBox(combat)).observe(on_tick).id();
        app.update();
        assert!(!app.world().entity(source).contains::<Checked>());

        app.world_mut().trigger(ValueChange {
            source,
            value: true,
            is_final: true,
        });
        app.update();
        assert!(app.world().entity(source).contains::<Checked>());
        let options = app.world().resource::<GameOptions>();
        assert_eq!(options.message_filter.0, [true; 5]);
    }

    /// Without the file of the player the window has no lines of its own, so the test brings them.
    #[test]
    fn a_hidden_class_gets_no_row_and_the_rows_there_stay() {
        let mut app = hud_app();
        let text_box = (
            TextBox,
            Node::default(),
            ScrollPosition::default(),
            children![(Lines::default(), Node::default())],
        );
        app.world_mut().spawn(text_box);
        app.world_mut().resource_mut::<SystemMessageLog>().clear();
        let tell = |app: &mut App, class, text: &str| {
            let text = text.to_string();
            let mut log = app.world_mut().resource_mut::<SystemMessageLog>();
            log.push(SystemMessageLine { class, text });
            app.update();
        };
        let gain = Some(SystemMessageClass::Acquisition);
        tell(&mut app, gain, "gold before");
        let mut options = app.world_mut().resource_mut::<GameOptions>();
        options.message_filter.0[SystemMessageClass::Acquisition as usize] = false;
        tell(&mut app, gain, "gold after");
        tell(&mut app, None, "of no class");

        let world = app.world_mut();
        let mut columns = world.query_filtered::<&Children, With<Lines>>();
        let rows = columns.single(world).expect("one column");
        let told: Vec<&str> = rows
            .into_iter()
            .map(|&row| world.get::<Text>(row).expect("a line").0.as_str())
            .collect();
        assert_eq!(told, ["gold before", "of no class"]);
    }

    #[test]
    fn the_button_opens_the_board_and_it_closes_when_the_pointer_leaves() {
        let mut app = App::new();
        app.init_resource::<GameOptions>()
            .add_systems(Update, show_chrome);
        let world = app.world_mut();
        let board = world.spawn(closed_board(1.0)).id();
        let entity = world.spawn_empty().observe(toggle_board).id();
        let point = |app: &mut App, cursor_over| {
            app.world_mut()
                .get_mut::<RelativeCursorPosition>(board)
                .expect("a cursor")
                .cursor_over = cursor_over;
            app.update();
            *app.world().get::<Visibility>(board).expect("the board")
        };
        app.world_mut().trigger(Activate { entity });
        assert_eq!(point(&mut app, true), Visibility::Inherited);
        assert_eq!(point(&mut app, false), Visibility::Hidden);
    }
}
