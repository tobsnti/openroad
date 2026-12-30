//! The settings of a grab pet: whether it picks up, whose things and which `[F OpenVSRO,
//! e404152d5: CIFCOSSetup]`. The player's file `ifcossetup.txt` lays the page out but for the two
//! options of either choice, which the original places in its code as well.
//!
//! The pet keeps to its own settings until those picked here are applied and the server has
//! confirmed them. The strings of the game name three more kinds of things, among them
//! `UIIT_STT_COSNEWUI_PICKUP_MATERIAL`: no file places them, so there is no box for them.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{Checked, InteractionDisabled};
use bevy::ui_widgets::{Activate, Button, ValueChange};
use packets::agent::pet::{
    CosKind, PetSettingsChangeRequest, PickPetSettings, PET_SETTINGS_TYPE_CASH,
};
use sro_ui::skin::CheckedImage;

use super::inventory::section;
use super::model::{CosPage, CosWindowState};
use super::state::{Cos, CosState};
use super::ui::CosPageRoot;
use crate::assets::resinfo::interface_text::layout::WindowResinfo;
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::hud::game_window::{abs_node, text_line};
use crate::plugins::hud::layout::spawn_controls;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::textdata::Tables;
use crate::plugins::ui_v2::style::ImageButtonStyle;

const FILE: &str = "media://resinfo/ifcossetup.txt";
const SECTION: &str = "Create";

// The numbers of the controls in the file.
const BOXES: [(i32, u32); 3] = [
    (25, PickPetSettings::GOLD),
    (26, PickPetSettings::EQUIPMENT),
    (27, PickPetSettings::OTHER_ITEMS),
];
const APPLY: i32 = 40;
const RESET: i32 = 41;

/// A choice between two options, side by side on their control of the file.
struct Choice {
    id: i32,
    bit: u32,
    /// From one option to the next, and how wide its words are.
    pitch: f32,
    words: f32,
    /// What each says, and whether the bit is set with it.
    options: [((&'static str, &'static str), bool); 2],
}

/// `[F OpenVSRO, e404152d5: CIFCOSSetup::OnCreate]`
const CHOICES: [Choice; 2] = [
    Choice {
        id: 20,
        bit: PickPetSettings::ENABLED,
        pitch: 71.0,
        words: 49.0,
        options: [
            (("UIIT_STT_COSNEWUI_PICKUP_SWITCH_ON", "ON"), true),
            (("UIIT_STT_COSNEWUI_PICKUP_SWITCH_OFF", "OFF"), false),
        ],
    },
    Choice {
        id: 22,
        bit: PickPetSettings::GRAB_ALL_ITEMS,
        pitch: 168.0,
        words: 102.0,
        options: [
            (
                (
                    "UIIT_STT_COSNEWUI_PICKUPITEM_ASSORTMENT_SELF",
                    "Grab only my items",
                ),
                false,
            ),
            (
                (
                    "UIIT_STT_COSNEWUI_PICKUPITEM_ASSORTMENT_ALL",
                    "Grab all items",
                ),
                true,
            ),
        ],
    },
];

/// Beside the mark of an option, whose side is 16, stand its words
/// `[F OpenVSRO, e404152d5: CIFRadioButton::CreateButtons]`.
const MARK: f32 = 16.0;
const WORDS: (f32, f32, f32) = (20.0, 3.0, 12.0);

/// What is picked on the page.
#[derive(Resource, Default)]
pub struct PickedSettings(u32);

impl PickedSettings {
    fn set(&mut self, bit: u32, is_set: bool) {
        self.0 = if is_set { self.0 | bit } else { self.0 & !bit };
    }
}

/// An option or a box: it is lit while the bit is set, or while it is not.
#[derive(Component, Clone, Copy)]
pub struct Mark {
    bit: u32,
    lit_when: bool,
}

#[derive(Component)]
pub struct ApplyButton;

pub fn draw_setup_page(
    pages: Query<(Entity, &CosPageRoot), Without<Children>>,
    mut resinfo: WindowResinfo,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let mut pages = pages.iter();
    let Some((page, _)) = pages.find(|(_, root)| root.0 == CosPage::Setup) else {
        return;
    };
    let Some(controls) = resinfo.read("cos settings", FILE, |file| section(file, SECTION)) else {
        return;
    };
    let s = hud_scale();
    let drawn = spawn_controls(
        &mut commands,
        &asset_server,
        &tables.ui_strings,
        &TextFont::from(fonts.nine.clone()),
        controls.iter(),
        page,
        s,
    );
    for (id, bit) in BOXES {
        if let Some(&tick) = drawn.by_id.get(&id) {
            let mark = Mark {
                bit,
                lit_when: true,
            };
            commands.entity(tick).insert(mark).observe(on_tick);
        }
    }
    if let Some(&button) = drawn.by_id.get(&APPLY) {
        commands
            .entity(button)
            .insert(ApplyButton)
            .observe(on_apply);
    }
    if let Some(&button) = drawn.by_id.get(&RESET) {
        commands.entity(button).observe(on_reset);
    }

    let [off, on] = ["off", "on"].map(|state| {
        let art = format!("media://interface/ifcommon/com_radiobutton_{state}.ddj");
        asset_server.load(art)
    });
    let faces = ImageButtonStyle {
        normal: off.clone(),
        press: on.clone(),
        ..default()
    };
    for choice in CHOICES {
        let Some(&group) = drawn.by_id.get(&choice.id) else {
            continue;
        };
        for (at, ((key, fallback), lit_when)) in [0.0, choice.pitch].into_iter().zip(choice.options)
        {
            let mark = Mark {
                bit: choice.bit,
                lit_when,
            };
            let image = ImageNode {
                image: off.clone(),
                image_mode: NodeImageMode::Stretch,
                ..default()
            };
            let face = (image, faces.clone(), CheckedImage(on.clone()));
            let node = abs_node((at, 0.0, MARK, MARK), s);
            let mut button = commands.spawn((mark, Button, Hovered::default(), node, face));
            button.insert(ChildOf(group)).observe(on_pick);
            let (right, down, height) = WORDS;
            let line = (at + right, down, choice.words, height);
            commands.spawn((
                Text::new(tables.ui_strings.get_or(key, fallback)),
                TextColor(Color::WHITE),
                text_line(&fonts, 0, Justify::Left, line),
                ChildOf(group),
            ));
        }
    }
}

fn settings_of_pet(cos: &CosState) -> Option<u32> {
    cos.first_of_kind(CosKind::GrabPet).map(Cos::settings)
}

/// The page starts from the settings of the pet, whenever it is turned to and when they change
/// `[F OpenVSRO, e404152d5: CIFCOS::ShowSetupWindow, CNetProcessIn::OnPetStateUpdate]`.
pub fn follow_pet(
    cos: Res<CosState>,
    window: Res<CosWindowState>,
    mut last: Local<Option<u32>>,
    mut picked: ResMut<PickedSettings>,
) {
    let now = settings_of_pet(&cos);
    if window.is_changed() || now != *last {
        picked.0 = now.unwrap_or(0);
        *last = now;
    }
}

/// Lights what is picked. There is nothing to apply while the pet has these settings already
/// `[F OpenVSRO, e404152d5: CIFCOSSetup::UpdateApplyButton]`.
pub fn show_picked(
    picked: Res<PickedSettings>,
    cos: Res<CosState>,
    new: Query<(), Added<Mark>>,
    marks: Query<(Entity, &Mark)>,
    apply: Query<Entity, With<ApplyButton>>,
    mut commands: Commands,
) {
    if !picked.is_changed() && new.is_empty() {
        return;
    }
    let settings = picked.0;
    for (entity, mark) in &marks {
        let is_set = settings & mark.bit != 0;
        if is_set == mark.lit_when {
            commands.entity(entity).insert(Checked);
        } else {
            commands.entity(entity).remove::<Checked>();
        }
    }
    let is_new = settings_of_pet(&cos).is_some_and(|now| now != settings);
    for button in &apply {
        if is_new {
            commands.entity(button).remove::<InteractionDisabled>();
        } else {
            commands.entity(button).insert(InteractionDisabled);
        }
    }
}

fn on_pick(click: On<Activate>, marks: Query<&Mark>, mut picked: ResMut<PickedSettings>) {
    if let Ok(mark) = marks.get(click.entity) {
        picked.set(mark.bit, mark.lit_when);
    }
}

fn on_tick(tick: On<ValueChange<bool>>, marks: Query<&Mark>, mut picked: ResMut<PickedSettings>) {
    if let Ok(mark) = marks.get(tick.source) {
        picked.set(mark.bit, tick.value);
    }
}

fn on_apply(_: On<Activate>, picked: Res<PickedSettings>, cos: Res<CosState>, out: NetOut) {
    if let Some(pet) = cos.first_of_kind(CosKind::GrabPet) {
        out.send(PetSettingsChangeRequest {
            unique_id: pet.unique_id,
            settings_type: PET_SETTINGS_TYPE_CASH,
            settings: picked.0,
        });
    }
}

fn on_reset(_: On<Activate>, cos: Res<CosState>, mut picked: ResMut<PickedSettings>) {
    picked.0 = settings_of_pet(&cos).unwrap_or(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::hud::cos::info::test::wolf;
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes_in};

    const ENABLED: u32 = PickPetSettings::ENABLED;
    const ALL: u32 = PickPetSettings::GRAB_ALL_ITEMS;
    const GOLD: u32 = PickPetSettings::GOLD;
    const OTHER: u32 = PickPetSettings::OTHER_ITEMS;

    /// The page of a pet that brings its owner the gold.
    fn page() -> App {
        let mut rabbit = wolf(0, None, None);
        rabbit.kind = CosKind::GrabPet;
        rabbit.body.settings = Some(ENABLED | GOLD);
        let mut app = box_app();
        app.insert_resource(CosState { cos: vec![rabbit] })
            .init_resource::<CosWindowState>()
            .init_resource::<PickedSettings>()
            .add_systems(Update, (draw_setup_page, follow_pet, show_picked).chain());
        app.world_mut()
            .spawn((CosPageRoot(CosPage::Setup), Node::default()));
        app.update();
        let ids = CHOICES.map(|choice| choice.id).into_iter();
        let ids = ids.chain(BOXES.map(|(id, _)| id)).chain([APPLY, RESET]);
        file_comes_in(&mut app, FILE, SECTION, ids);
        app
    }

    /// The marks that are lit, and whether there is something to apply.
    fn shown(app: &mut App) -> (Vec<(u32, bool)>, bool) {
        app.update();
        let world = app.world_mut();
        let mut lit = world.query_filtered::<&Mark, With<Checked>>();
        let lit = lit.iter(world).map(|mark| (mark.bit, mark.lit_when));
        let mut lit: Vec<_> = lit.collect();
        lit.sort_unstable();
        let button = control(world, APPLY).expect("the button");
        (lit, !world.entity(button).contains::<InteractionDisabled>())
    }

    fn pick(app: &mut App, bit: u32, lit_when: bool) {
        let world = app.world_mut();
        let mut marks = world.query::<(Entity, &Mark)>();
        let mut marks = marks.iter(world);
        let mark = marks.find(|(_, mark)| (mark.bit, mark.lit_when) == (bit, lit_when));
        let (entity, _) = mark.expect("the option");
        world.trigger(Activate { entity });
    }

    fn tick(app: &mut App, bit: u32, value: bool) {
        let (id, _) = BOXES.into_iter().find(|(_, of)| *of == bit).unwrap();
        let source = control(app.world_mut(), id).expect("the box");
        let is_final = true;
        app.world_mut().trigger(ValueChange {
            source,
            value,
            is_final,
        });
    }

    #[test]
    fn what_is_picked_stands_until_it_is_applied_or_taken_back() {
        let mut app = page();
        let of_pet = vec![(GOLD, true), (ALL, false), (ENABLED, true)];
        assert_eq!(shown(&mut app), (of_pet.clone(), false));

        let picked = vec![(OTHER, true), (ALL, true), (ENABLED, true)];
        pick(&mut app, ALL, true);
        pick(&mut app, ALL, true);
        tick(&mut app, OTHER, true);
        tick(&mut app, GOLD, false);
        assert_eq!(shown(&mut app), (picked.clone(), true));

        // the pet has brought something meanwhile
        app.world_mut().resource_mut::<CosState>().cos[0].body.hp += 1;
        assert_eq!(shown(&mut app), (picked.clone(), true));

        // the server has confirmed it
        app.world_mut().resource_mut::<CosState>().cos[0]
            .body
            .settings = Some(ENABLED | ALL | OTHER);
        assert_eq!(shown(&mut app), (picked.clone(), false));

        pick(&mut app, ENABLED, false);
        assert!(shown(&mut app).1);
        let entity = control(app.world_mut(), RESET).expect("the button");
        app.world_mut().trigger(Activate { entity });
        assert_eq!(shown(&mut app), (picked.clone(), false));

        pick(&mut app, ENABLED, false);
        app.world_mut().resource_mut::<CosWindowState>().page = CosPage::Setup;
        assert_eq!(shown(&mut app), (picked, false));
    }
}
