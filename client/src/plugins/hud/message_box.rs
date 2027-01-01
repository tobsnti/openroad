//! The boxes of the original's `CIFMessageBox`: one frame, one ground and a title for all of them,
//! and on it the controls of one section of the player's own `resinfo/ifmessagebox.txt`, which the
//! code fills with its words, its pictures and what the player types.

use bevy::ecs::system::{EntityCommands, SystemParam};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextFilter, LineHeight, TextCursorStyle, TextEdit};
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Button, SelectAllOnFocus, TextInput};
use sro_layout::tree::{LayoutDoc, LayoutNode, LayoutWindow};
use sro_ui::build::spawn_window;
use sro_ui::windows::popup_opens;

use crate::assets::resinfo::interface_text::layout::{MissingRect, WindowResinfo};
use crate::assets::resinfo::interface_text::{Element, Value};
use crate::assets::twodt::TwoDtAsset;
use crate::assets::FontAssets;
use crate::plugins::hud::combo_box::{spawn_combo_box, ComboBox};
use crate::plugins::hud::focus::{HudDialog, HudWindow};
use crate::plugins::hud::game_window::{abs_node, box_ground};
use crate::plugins::hud::layer;
use crate::plugins::hud::layout::{control_by_id, spawn_controls, LayoutEntities};
use crate::plugins::hud::modal_dialog::{
    modal_interior, modal_plate_node, modal_scrim_node, plate_node, spawn_modal_frame, text_size,
};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::textdata::Tables;
use crate::plugins::ui_v2::style::ImageButtonStyle;

pub const MESSAGE_BOX_FILE: &str = "media://resinfo/ifmessagebox.txt";

/// What the boxes are drawn with.
#[derive(SystemParam)]
pub struct MessageBoxes<'w, 's> {
    pub commands: Commands<'w, 's>,
    pub tables: Res<'w, Tables>,
    pub asset_server: Res<'w, AssetServer>,
    fonts: Res<'w, FontAssets>,
    cameras: Query<'w, 's, Entity, With<Camera2d>>,
    resinfo: WindowResinfo<'w, 's>,
}

/// A box that has a `.2dt` of its own, and the controls there that the code works with.
pub struct Form {
    pub file: &'static str,
    pub confirm: i32,
    pub cancel: i32,
    pub others: &'static [i32],
    /// The ground, and what else every box draws itself.
    pub left_out: &'static [i32],
}

impl Form {
    /// The window in the file, if it has all the controls.
    pub fn read(&self, file: &TwoDtAsset) -> Option<LayoutWindow> {
        fn has(parts: &[LayoutNode], id: i32) -> bool {
            let mut parts = parts.iter();
            parts.any(|part| part.id == id || has(&part.children, id))
        }
        let layout = LayoutDoc::from_2dt(self.file, file);
        let layout = layout.inspect_err(|error| error_once!("{}: {error}", self.file));
        let mut window = layout.ok()?.windows.swap_remove(0);
        (window.rect.x, window.rect.y) = (0, 0);
        window.root = window.root.swap_remove(0).children;
        window.root.retain(|part| !self.left_out.contains(&part.id));
        let buttons = [self.confirm, self.cancel];
        let mut needed = buttons.iter().chain(self.others);
        if let Some(id) = needed.find(|id| !has(&window.root, **id)) {
            error_once!("{}: there is no control {id}", self.file);
            return None;
        }
        Some(window)
    }
}

/// A box on the screen.
pub struct MessageBox {
    /// The whole screen, which it dims.
    pub root: Entity,
    /// Its ground. What a window draws into its box itself hangs here.
    pub plate: Entity,
    size: (f32, f32),
}

/// On the root of every box. A box sounds when it is shown and when it goes, as a window does
/// (`audio_events`).
#[derive(Component)]
pub struct MessageBoxRoot;

impl MessageBoxes<'_, '_> {
    /// The controls of a `section` that has those the code works with: `needed`, by their `ID`.
    /// `None` also while the file is loading, so a box that is not drawn yet is tried again.
    pub fn controls(&mut self, section: &str, needed: &[i32]) -> Option<Vec<Element>> {
        self.controls_in(MESSAGE_BOX_FILE, section, needed)
    }

    /// The same for a box with a layout file of its own. A system reads one file only: the first
    /// it asks for is the one it keeps.
    pub fn controls_in(
        &mut self,
        path: &str,
        section: &str,
        needed: &[i32],
    ) -> Option<Vec<Element>> {
        self.resinfo.read(section, path, |file| {
            let found = file.0.iter().find(|found| found.name == section);
            let found = found.ok_or_else(|| MissingRect::Section(section.into()))?;
            let mut needed = needed.iter();
            match needed.find(|id| control_by_id(found, **id).is_none()) {
                Some(id) => Err(MissingRect::Block(section.into(), format!("with ID {id}"))),
                None => Ok(found.structs.clone()),
            }
        })
    }

    /// An empty box of this size in the middle of the screen, over all that is open. It fades in
    /// as a window does, unless it is built hidden.
    pub fn open(
        &mut self,
        root: impl Bundle,
        (width, height): (f32, f32),
        title: (&str, &str),
    ) -> Option<MessageBox> {
        let camera = self.cameras.single().ok()?;
        let s = hud_scale();
        let title = (
            Text::new(self.word(title)),
            self.font(),
            LineHeight::Px(text_size()),
            TextColor(Color::WHITE),
            TextLayout::justify(Justify::Center),
            abs_node((10.0, 11.0, width - 21.0, 12.0), s),
            Pickable::IGNORE,
        );
        let root = self
            .commands
            .spawn((
                root,
                modal_scrim_node(),
                layer::QUESTION,
                MessageBoxRoot,
                UiTargetCamera(camera),
            ))
            .queue(popup_opens)
            .id();
        let asset_server = &self.asset_server;
        let plate = self
            .commands
            .spawn((modal_plate_node(width, height, s), ChildOf(root)))
            .with_children(|plate| {
                spawn_modal_frame(plate, asset_server, width, height, s);
                plate.spawn(box_ground(asset_server, modal_interior(width, height), s));
                plate.spawn(title);
            })
            .id();
        Some(MessageBox {
            root,
            plate,
            size: (width, height),
        })
    }

    /// Draw the `wanted` ones of `controls`, by their `ID`, on the box: `down` units lower than the
    /// file has them.
    pub fn draw(
        &mut self,
        on: &MessageBox,
        down: f32,
        controls: &[Element],
        wanted: impl Fn(i32) -> bool,
    ) -> LayoutEntities {
        let part = self
            .commands
            .spawn((
                plate_node((0.0, down, on.size.0, on.size.1)),
                Pickable::IGNORE,
                ChildOf(on.plate),
            ))
            .id();
        self.draw_on(part, controls, wanted)
    }

    /// Draw them on a node that is no box, where the file has them.
    pub fn draw_on(
        &mut self,
        part: Entity,
        controls: &[Element],
        wanted: impl Fn(i32) -> bool,
    ) -> LayoutEntities {
        let s = hud_scale();
        let shown = controls
            .iter()
            .filter(|control| id_of(control).is_some_and(&wanted));
        let font = self.font();
        let strings = &self.tables.ui_strings;
        let server = &self.asset_server;
        spawn_controls(&mut self.commands, server, strings, &font, shown, part, s)
    }

    /// Draw a window of a `.2dt` on the box.
    pub fn draw_window(&mut self, on: &MessageBox, window: &LayoutWindow) -> LayoutEntities {
        let s = hud_scale();
        let font = self.font();
        let strings = &self.tables.ui_strings;
        let server = &self.asset_server;
        let (part, drawn) = spawn_window(&mut self.commands, server, strings, &font, window, s);
        self.commands.entity(part).insert(ChildOf(on.plate));
        drawn
    }

    /// A key in the player's language, or its English.
    pub fn word(&self, (key, english): (&str, &str)) -> String {
        let name = self.tables.text_names.name(key).unwrap_or(english);
        self.tables.ui_strings.get_or(key, name).to_string()
    }

    /// One line of words for a box, like those that the file itself has.
    pub fn line(&self, words: String) -> (Text, TextFont, LineHeight, TextColor, TextLayout) {
        (
            Text(words),
            self.font(),
            LineHeight::Px(text_size()),
            TextColor(Color::WHITE),
            TextLayout::no_wrap(),
        )
    }

    /// Write into a control. One the file has no text for gets none either.
    pub fn write(&mut self, drawn: &LayoutEntities, id: i32, text: String) {
        if let Some(&entity) = drawn.text_by_id.get(&id) {
            // the data makes an edit of some controls in which nobody types, as the price of a sale
            let mut line = self.commands.entity(entity);
            line.remove::<(TextInput, EditableText)>();
            line.insert((Text(text), Node::default(), Pickable::IGNORE));
        }
    }

    /// Show the picture at `path` in a control.
    pub fn picture(&mut self, control: Entity, path: String) {
        self.commands.entity(control).insert(ImageNode {
            image: self.asset_server.load(path),
            image_mode: NodeImageMode::Stretch,
            ..default()
        });
    }

    /// Make a control a button with the three faces of `art`.
    pub fn button(&mut self, control: Entity, art: &str) -> EntityCommands<'_> {
        let face = |state: &str| {
            let path = format!("media://interface/{art}{state}.ddj");
            self.asset_server.load(path)
        };
        let faces = ImageButtonStyle {
            normal: face(""),
            hover: face("_focus"),
            press: face("_press"),
            ..default()
        };
        let mut button = self.commands.entity(control);
        button.insert((Button, Hovered::default(), Pickable::default(), faces));
        button
    }

    /// The cross in the upper right corner of a box that is a window in the original
    /// `[F OpenVSRO, e404152d5: CIFMainFrame::OnCreate]`.
    pub fn cross(&mut self, on: &MessageBox) -> EntityCommands<'_> {
        let node = plate_node((on.size.0 - 26.0, 10.0, 16.0, 16.0));
        let cross = self.commands.spawn((node, ChildOf(on.plate))).id();
        let art = "ifcommon/com_windowclose";
        self.picture(cross, format!("media://interface/{art}.ddj"));
        self.button(cross, art)
    }

    /// Enter gives the one answer, if any, and Escape the other.
    pub fn answers(
        &mut self,
        to: &MessageBox,
        confirm_button: impl Into<Option<Entity>>,
        close_button: Entity,
    ) {
        let mut root = self.commands.entity(to.root);
        root.insert(HudWindow { close_button });
        if let Some(confirm_button) = confirm_button.into() {
            root.insert(HudDialog { confirm_button });
        }
    }

    /// A field in a control for a number up to `most`, with `number` to type over.
    pub fn number_field(&mut self, control: Entity, number: u64, most: u64) -> EntityCommands<'_> {
        // one digit more than `most`, so that a number above it can be typed at all
        let longest = most.to_string().len() + 1;
        let mut field = self.field(control, &number.to_string(), longest, Justify::Right);
        let digits = EditableTextFilter::new(|c: char| c.is_ascii_digit());
        field.insert((SelectAllOnFocus, digits));
        field
    }

    /// A list to pick from in a control of this size, on its first entry.
    pub fn combo_box(
        &mut self,
        control: Entity,
        size: (f32, f32),
        entries: Vec<String>,
    ) -> EntityCommands<'_> {
        let font = self.font();
        spawn_combo_box(&mut self.commands, &self.asset_server, font, control, size);
        let mut combo = self.commands.entity(control);
        combo.insert(ComboBox { entries, chosen: 0 });
        combo
    }

    /// A field in a control for one line of up to `longest` characters, with `text` in it. The
    /// control's own alignment says how high the line lies. Most of these controls are edits in the
    /// file and come with a field that knows no length: it would take half the place.
    pub fn field(
        &mut self,
        control: Entity,
        text: &str,
        longest: usize,
        justify: Justify,
    ) -> EntityCommands<'_> {
        let font = self.font();
        self.commands.entity(control).despawn_children();
        self.commands.spawn((
            TextInput,
            EditableText {
                visible_lines: Some(1.0),
                allow_newlines: false,
                max_characters: Some(longest),
                ..EditableText::new(text)
            },
            Node {
                width: Val::Percent(100.0),
                ..default()
            },
            (
                font,
                LineHeight::Px(text_size()),
                TextColor(Color::WHITE),
                TextLayout::justify(justify),
            ),
            TextCursorStyle {
                color: Color::WHITE,
                ..default()
            },
            ChildOf(control),
        ))
    }

    fn font(&self) -> TextFont {
        TextFont {
            font: self.fonts.nine.clone().into(),
            font_size: FontSize::Px(text_size()),
            ..default()
        }
    }
}

fn id_of(control: &Element) -> Option<i32> {
    match control.entries.get("ID") {
        Some(Value::Integer(id)) => Some(*id),
        _ => None,
    }
}

/// Say something else about a control than the file does, before it is drawn.
pub fn change(controls: &mut [Element], id: i32, entry: &str, value: Value) {
    let mut controls = controls.iter_mut();
    if let Some(control) = controls.find(|control| id_of(control) == Some(id)) {
        control.entries.insert(entry.into(), value);
    }
}

/// Put a control elsewhere than the file does, before it is drawn.
pub fn place(controls: &mut [Element], id: i32, [x, y, width, height]: [i32; 4]) {
    let rect = Value::Rect {
        x,
        y,
        width,
        height,
    };
    change(controls, id, "Rect", rect);
}

/// Put `number` into the field. Selected and inserted, not cleared and inserted: `clear()` empties
/// the buffer but leaves parley's selection at its old byte index, and an insert queued in the
/// same frame then panics on it inside `apply_text_edits`.
pub fn write_number(field: &mut EditableText, number: u64) {
    field.queue_edit(TextEdit::SelectAll);
    field.queue_edit(TextEdit::Insert(number.to_string().into()));
}

/// The number in the field, `None` while it is empty. One above `most` becomes `most`, in the field
/// too `[F OpenVSRO, e404152d5: CIFEdit::SetClampToMax]`.
pub fn read_number(mut field: Mut<EditableText>, most: u64) -> Option<u64> {
    let typed: u64 = field.value().to_string().parse().ok()?;
    if typed > most {
        write_number(&mut field, most);
    }
    Some(typed.min(most))
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::testing::box_app;
    use super::*;

    #[test]
    fn what_is_written_into_an_edit_is_shown() {
        const PRICE: i32 = 85;
        let mut app = box_app();
        let world = app.world_mut();
        let edit = world.spawn((TextInput, EditableText::new(""))).id();
        let mut drawn = LayoutEntities::default();
        drawn.text_by_id.insert(PRICE, edit);
        let write = move |mut boxes: MessageBoxes| boxes.write(&drawn, PRICE, "30".into());
        world.run_system_once(write).unwrap();
        assert_eq!(world.get::<Text>(edit).unwrap().0, "30");
        assert!(world.get::<EditableText>(edit).is_none());
    }

    #[test]
    fn a_field_is_the_only_one_in_its_control() {
        let mut app = box_app();
        let world = app.world_mut();
        let of_the_file = (TextInput, EditableText::new(""));
        let control = world.spawn(Node::default()).with_child(of_the_file).id();
        let ask = move |mut boxes: MessageBoxes| {
            boxes.field(control, "30", 3, Justify::Left);
        };
        world.run_system_once(ask).unwrap();
        let fields = world.get::<Children>(control).unwrap();
        assert_eq!(fields.len(), 1);
        let field = world.get::<EditableText>(fields[0]).unwrap();
        assert_eq!(field.value().to_string(), "30");
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use bevy::input_focus::InputFocus;

    use super::*;
    use crate::assets::resinfo::interface_text::InterfaceTextAsset;

    /// An app that can draw a box, on whose file it still waits.
    pub(crate) fn box_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_asset::<InterfaceTextAsset>()
        .init_resource::<Tables>()
        .init_resource::<InputFocus>()
        .insert_resource(FontAssets {
            one: default(),
            two: default(),
            three: default(),
            nine: default(),
        });
        app.world_mut().spawn(Camera2d);
        app
    }

    /// The file has come that a box asked for in its first frame: one section with these
    /// controls, and nothing about them but their `ID`.
    pub(crate) fn file_comes(app: &mut App, section: &str, ids: impl IntoIterator<Item = i32>) {
        file_comes_in(app, MESSAGE_BOX_FILE, section, ids);
    }

    /// The same for a box with a layout file of its own.
    pub(crate) fn file_comes_in(
        app: &mut App,
        path: &str,
        section: &str,
        ids: impl IntoIterator<Item = i32>,
    ) {
        sections_come_in(app, path, [(section, ids.into_iter().collect())]);
    }

    /// The same with more than one section.
    pub(crate) fn sections_come_in<'a>(
        app: &mut App,
        path: &str,
        sections: impl IntoIterator<Item = (&'a str, Vec<i32>)>,
    ) {
        let mut file = Vec::new();
        for (section, ids) in sections {
            file.push(format!("Section = {section},\"0,0,0,0\",\"0\""));
            file.push(String::from("{"));
            for id in ids {
                let control = [
                    format!("CONTROL_{id}:CIFStatic"),
                    String::from("{"),
                    format!("ID=INTEGER,\"{id}\""),
                    String::from("}"),
                ];
                file.extend(control);
            }
            file.push(String::from("}"));
        }
        let handle = app
            .world()
            .resource::<AssetServer>()
            .get_handle::<InterfaceTextAsset>(path.to_owned())
            .expect("the box asks for its file");
        app.world_mut()
            .resource_mut::<Assets<InterfaceTextAsset>>()
            .insert(&handle, InterfaceTextAsset(file.into()))
            .expect("the file is there");
        app.update();
    }

    /// A control that is drawn on the box, by its `ID`.
    pub(crate) fn control(world: &mut World, id: i32) -> Option<Entity> {
        let name = Name::from(format!("CONTROL_{id}"));
        let mut controls = world.query::<(Entity, &Name)>();
        let found = controls.iter(world).find(|(_, found)| **found == name);
        found.map(|(entity, _)| entity)
    }

    /// What stands on the control with this `ID`.
    pub(crate) fn text_on(world: &mut World, id: i32) -> Option<String> {
        let control = control(world, id)?;
        let on_it = world.get::<Children>(control)?.iter();
        let mut texts = on_it.filter_map(|child| world.get::<Text>(child));
        texts.next().map(|text| text.0.clone())
    }

    /// The player has typed this into the one field that carries `F`.
    pub(crate) fn type_into<F: Component>(app: &mut App, typed: &str) {
        let world = app.world_mut();
        let mut fields = world.query_filtered::<&mut EditableText, With<F>>();
        *fields.single_mut(world).expect("one field") = EditableText::new(typed);
    }
}
