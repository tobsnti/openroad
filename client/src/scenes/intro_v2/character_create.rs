//! Character-creation sub-screen of the intro v2 flow.
//!
//! Idea: show a *live* preview of the picked starter body + gear, built like the
//! characters of the lineup and seen by a camera of its own (`char_preview`), and
//! drive the whole screen off a single [`CharCreateSelection`] resource — a
//! change to it re-spawns the preview and re-highlights the toggles, mirroring
//! how the char-select selection UI keys off `SelectedCharacterV2`. On submit it
//! sends the `Create` lobby action (with `CheckName` for a pre-submit
//! availability probe) over the still-open agent connection and, on success,
//! returns to a freshly-listed `CharacterList`.

use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::{InteractionDisabled, Pressed};
use bevy::ui_widgets::Activate;
use sro_ui::bind::WindowSpec;
use sro_ui::windows::Windows;

use packets::agent::prelude::*;

use crate::assets::char_select_scene::{CameraShot, CreationPlace};
use crate::net::out::NetOut;
use crate::plugins::camera::CinematicCamera2;
use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::map::terrain::Terrain;
use crate::plugins::player::body_shape::BodyShape;
use crate::plugins::textdata::{ClientCharacterData, ClientItemIndex, ClientUiStrings, Tables};
use crate::plugins::ui_v2::style::ImageButtonStyle;
use crate::plugins::world_origin::{set_world_origin, WorldOrigin};
use crate::util::mesh::mirrored;

use super::assets::IntroV2Assets;
use super::char_create_confirm_window::{CharCreateConfirmWindow, CreateConfirm};
use super::char_explain_window::CharExplain;
use super::char_preview::{stage, CharCreatePreviewView};
use super::char_rotate_window::CharRotateWindow;
use super::character_select;
use super::chrome::InfoTextV2Update;
use super::error_text::lobby_failure_line;
use super::people::{all_windows, windows_of};
use super::scene_data::ActiveCharSelectSceneV2;
use super::IntroV2State;

/// Marker resource set by the char-select Create button so the char-list exit
/// keeps the agent connection alive for the switch into creation.
#[derive(Resource)]
pub struct EnteringCharacterCreate;

/// The two v1.188 playable races (Islam/Arabia is not a v1.188 body).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Race {
    #[default]
    Chinese,
    European,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Gender {
    #[default]
    Male,
    Female,
}

/// The current creation choice; its change drives the live preview, the
/// toggle highlights and the picker labels. `figure`/`weapon` index into the
/// corpus-enumerated option lists (clamped on resolve).
#[derive(Resource, Default)]
pub struct CharCreateSelection {
    pub race: Race,
    pub gender: Gender,
    pub figure: usize,
    pub weapon: usize,
    pub garment: Garment,
    pub shape: BodyShape,
}

impl CharCreateSelection {
    fn set_row(&mut self, row: SliderRow, index: usize) {
        match row {
            SliderRow::Figure => self.figure = index,
            SliderRow::Height => self.shape.0 = (self.shape.0 & 0xF0) | index as u8,
            SliderRow::Volume => self.shape.0 = ((index as u8) << 4) | (self.shape.0 & 0x0F),
            SliderRow::Protector => self.garment = Garment::ALL[index],
            SliderRow::Weapon => self.weapon = index,
        }
    }
}

/// The 3d body preview reflecting the current selection, with what it was built of.
#[derive(Component)]
pub struct CharCreatePreview(StarterRefs);

/// Marker on the name `EditableText`.
#[derive(Component, Default, Clone)]
pub struct NameInput;

/// Marker on a gender toggle *button*. It sits on the button and not on its
/// caption because the original expresses selection as a texture swap
/// (`man_on` <-> `man_off`), which is a property of the button.
#[derive(Component, Default, Clone)]
pub struct GenderOption(pub Gender);

/// Which option row a `CIFSliderCtrl` instance drives. The original authors
/// `Section = Slider` ONCE and instantiates it per row, so the row identity is
/// a component on the instance rather than five separate widgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Component)]
pub enum SliderRow {
    #[default]
    Figure,
    Height,
    Volume,
    Protector,
    Weapon,
}

/// A slider's prev/next arrow: which row it drives and in which direction.
#[derive(Component, Default, Clone)]
pub struct SliderStep(pub SliderRow, pub i32);

/// A slider's `GDR_BTN_THUMB`; its `left` tracks the row's current index.
/// Its track runs from where the data puts it to where `GDR_BTN_NEXT`
/// begins, in the built window's pixels.
#[derive(Component, Default, Clone)]
pub struct SliderThumb {
    pub row: SliderRow,
    pub start: Val,
    pub travel: Val,
}

/// The row the Explain box is currently describing. The original's Explain
/// panel is context-sensitive per focused slider (24 `UIO_NEWCHAR_EXPLANATION_*`
/// keys ship for exactly that), which is also why the rows carry no value text
/// of their own: the readout IS the Explain box.
#[derive(Resource, Default)]
pub struct CharCreateFocus(pub SliderRow);

/// How far along its track the thumb stands for `index` of `count` steps,
/// from 0 to 1; a row with one step or none parks it at the start.
fn thumb_share(index: usize, count: usize) -> f32 {
    if count <= 1 {
        return 0.0;
    }
    index.min(count - 1) as f32 / (count - 1) as f32
}

/// The height and the volume slider go from 0 to 4 [F OpenVSRO, e404152d5].
const SHAPE_STEPS: usize = 5;

/// Client-side name cap mirroring the original's pre-send validation
/// (UIO_MSG_ERROR_CHARACTER_NAME_STRING: "Only 12 English letters are
/// available"). The minimum bound is UNKNOWN — only emptiness is rejected.
const MAX_NAME_LEN: usize = 12;

// --- Creation data model -----------------------------------------------------
//
// Everything below is enumerated from the user's own PK2 tables at runtime,
// mirroring the original creation inputs (resinfo pscharactercreate*:
// GDR_SLI_FIGURE / GDR_SLI_WEAPON / GDR_SLI_PROTECTOR):
//
// - Bodies: the *figure variant* rows (CHAR_{CH,EU}_{MAN,WOMAN}_*, ids
//   1907–1932 for CH on this corpus) — no bare CHAR_XX_YY rows exist, and the
//   live capture in packet_dump/0xb007.log shows an original-made character
//   carrying variant ref 1907. Display names come from the
//   UIO_NEWCHAR_{EU_}{MAN,FEMALE}_<SUFFIX> textuisystem keys ("Ryujoyeong",
//   "Eungyo", …). Races whose prefix yields no rows (European on this corpus)
//   are presented disabled.
// - Weapons: the degree-1 `_DEF` creation weapons per race (corpus ids
//   3632–3636 CH / 10887–10896 EU), resolved by codename; entries missing
//   from the corpus drop out of the picker.
// - Protector: the three `_DEF` garment sets (CLOTHES / LIGHT / HEAVY) per
//   race/gender, again resolved by codename.
//
/// The three `_DEF` starter garment sets (original `GDR_SLI_PROTECTOR`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Garment {
    #[default]
    Clothes,
    Light,
    Heavy,
}

impl Garment {
    pub const ALL: [Garment; 3] = [Garment::Clothes, Garment::Light, Garment::Heavy];

    /// Codename segment in `ITEM_{race}_{gender}_<SEGMENT>_01_<slot>_A_DEF`.
    fn segment(self) -> &'static str {
        match self {
            Garment::Clothes => "CLOTHES",
            Garment::Light => "LIGHT",
            Garment::Heavy => "HEAVY",
        }
    }

    /// Caption key + fallback per race (textuisystem: STT_CLOTHES "Garment",
    /// STT_LIGHT_ARMOR, STT_HEAVY_ARMOR; EU variants incl. ROBE).
    fn label(self, race: Race) -> (&'static str, &'static str) {
        match (race, self) {
            (Race::Chinese, Garment::Clothes) => ("UIO_NEWCHAR_STT_CLOTHES", "Garment"),
            (Race::Chinese, Garment::Light) => ("UIO_NEWCHAR_STT_LIGHT_ARMOR", "Protector"),
            (Race::Chinese, Garment::Heavy) => ("UIO_NEWCHAR_STT_HEAVY_ARMOR", "Armor"),
            (Race::European, Garment::Clothes) => ("UIO_NEWCHAR_STT_EU_ROBE", "Robe"),
            (Race::European, Garment::Light) => ("UIO_NEWCHAR_STT_EU_LIGHT_ARMOR", "Light Armor"),
            (Race::European, Garment::Heavy) => ("UIO_NEWCHAR_STT_EU_HEAVY_ARMOR", "Heavy Armor"),
        }
    }
}

impl Race {
    fn body_prefix(self, gender: Gender) -> &'static str {
        match (self, gender) {
            (Race::Chinese, Gender::Male) => "CHAR_CH_MAN_",
            (Race::Chinese, Gender::Female) => "CHAR_CH_WOMAN_",
            (Race::European, Gender::Male) => "CHAR_EU_MAN_",
            (Race::European, Gender::Female) => "CHAR_EU_WOMAN_",
        }
    }

    fn item_tokens(self, gender: Gender) -> (&'static str, &'static str) {
        (
            match self {
                Race::Chinese => "CH",
                Race::European => "EU",
            },
            match gender {
                Gender::Male => "M",
                Gender::Female => "W",
            },
        )
    }

    /// Degree-1 creation weapons: (codename, caption key, fallback). The CH
    /// five and the EU list mirror the original GDR_SLI_WEAPON options; the
    /// per-weapon caption keys are the vanilla UIO_NEWCHAR_STT_* entries.
    fn weapon_options(self) -> &'static [(&'static str, &'static str, &'static str)] {
        match self {
            Race::Chinese => &[
                ("ITEM_CH_SWORD_01_A_DEF", "UIO_NEWCHAR_STT_SWORD", "Sword"),
                ("ITEM_CH_BLADE_01_A_DEF", "UIO_NEWCHAR_STT_BLADE", "Blade"),
                ("ITEM_CH_SPEAR_01_A_DEF", "UIO_NEWCHAR_STT_SPEAR", "Spear"),
                (
                    "ITEM_CH_TBLADE_01_A_DEF",
                    "UIO_NEWCHAR_STT_TBLADE",
                    "Glaive",
                ),
                ("ITEM_CH_BOW_01_A_DEF", "UIO_NEWCHAR_STT_BOW", "Bow"),
            ],
            Race::European => &[
                (
                    "ITEM_EU_SWORD_01_A_DEF",
                    "UIO_NEWCHAR_STT_EU_ONEHANDSWORD",
                    "One-hand Sword",
                ),
                (
                    "ITEM_EU_TSWORD_01_A_DEF",
                    "UIO_NEWCHAR_STT_EU_TWOHANDSWORD",
                    "Two-hand Sword",
                ),
                (
                    "ITEM_EU_AXE_01_A_DEF",
                    "UIO_NEWCHAR_STT_EU_DUELAXE",
                    "Dual Axe",
                ),
                (
                    "ITEM_EU_DAGGER_01_A_DEF",
                    "UIO_NEWCHAR_STT_EU_DAGGER",
                    "Dagger",
                ),
                (
                    "ITEM_EU_CROSSBOW_01_A_DEF",
                    "UIO_NEWCHAR_STT_EU_CROSSBOW",
                    "Crossbow",
                ),
                (
                    "ITEM_EU_DARKSTAFF_01_A_DEF",
                    "UIO_NEWCHAR_STT_EU_DARKSTAFF",
                    "Warlock Rod",
                ),
                (
                    "ITEM_EU_TSTAFF_01_A_DEF",
                    "UIO_NEWCHAR_STT_EU_TWOHANDSTAFF",
                    "Two-hand Staff",
                ),
                (
                    "ITEM_EU_STAFF_01_A_DEF",
                    "UIO_NEWCHAR_STT_EU_ONEHANDSTAFF",
                    "Cleric Rod",
                ),
                ("ITEM_EU_HARP_01_A_DEF", "UIO_NEWCHAR_STT_EU_HARP", "Harp"),
            ],
        }
    }
}

/// The figure-variant body rows for a (race, gender), ordered by ref id (the
/// data's own creation order — 1907.. = ADVENTURER first, matching the
/// capture). Empty when the corpus lacks the race (EU here). `pub(crate)`:
/// the region-select board uses it to grey out data-blocked races.
pub(crate) fn figure_variants(
    char_data: &ClientCharacterData,
    race: Race,
    gender: Gender,
) -> Vec<(i32, String)> {
    let Some(table) = char_data.data() else {
        return Vec::new();
    };
    let prefix = race.body_prefix(gender);
    let mut rows: Vec<(i32, String)> = table
        .iter()
        .filter(|(_, row)| row.code_name().starts_with(prefix))
        .map(|(id, row)| (*id, row.code_name().clone()))
        .collect();
    rows.sort_by_key(|(id, _)| *id);
    rows
}

/// textuisystem key of a figure's display name: codename suffix after the
/// body prefix, keyed as UIO_NEWCHAR_{EU_}{MAN|FEMALE}_<SUFFIX>.
fn figure_label_key(race: Race, gender: Gender, code_name: &str) -> String {
    let suffix = code_name
        .strip_prefix(race.body_prefix(gender))
        .unwrap_or(code_name);
    let race_part = match race {
        Race::Chinese => "",
        Race::European => "EU_",
    };
    let gender_part = match gender {
        Gender::Male => "MAN",
        Gender::Female => "FEMALE",
    };
    format!("UIO_NEWCHAR_{race_part}{gender_part}_{suffix}")
}

/// The weapon options of `race` that actually resolve on this corpus:
/// (ref id, caption key, fallback).
fn weapon_choices(
    race: Race,
    item_index: &ClientItemIndex,
) -> Vec<(i32, &'static str, &'static str)> {
    race.weapon_options()
        .iter()
        .filter_map(|(code, key, fallback)| item_index.id(code).map(|id| (id, *key, *fallback)))
        .collect()
}

fn garment_codename(race: Race, gender: Gender, set: Garment, slot: &str) -> String {
    let (r, g) = race.item_tokens(gender);
    format!("ITEM_{r}_{g}_{}_01_{slot}_A_DEF", set.segment())
}

/// Ref-obj-ids for the create request + preview.
#[derive(PartialEq)]
struct StarterRefs {
    body: u32,
    chest: u32,
    pants: u32,
    boots: u32,
    weapon: u32,
}

/// Resolves the current selection to ref-obj-ids; `None` if the corpus lacks
/// the race's bodies, the picked garment set, or every weapon option. Indices
/// are clamped so a stale figure/weapon index (e.g. after a race switch)
/// still resolves.
fn resolve_starter(
    sel: &CharCreateSelection,
    char_data: &ClientCharacterData,
    item_index: &ClientItemIndex,
) -> Option<StarterRefs> {
    let figures = figure_variants(char_data, sel.race, sel.gender);
    let (body, _) = figures.get(sel.figure.min(figures.len().checked_sub(1)?))?;
    let weapons = weapon_choices(sel.race, item_index);
    let (weapon, _, _) = weapons.get(sel.weapon.min(weapons.len().checked_sub(1)?))?;
    let garment =
        |slot: &str| item_index.id(&garment_codename(sel.race, sel.gender, sel.garment, slot));
    Some(StarterRefs {
        body: *body as u32,
        chest: garment("BA")? as u32,
        pants: garment("LA")? as u32,
        boots: garment("FA")? as u32,
        weapon: *weapon as u32,
    })
}

/// How many steps a row has and where it currently stands.
fn slider_row_state(
    row: SliderRow,
    selection: &CharCreateSelection,
    char_data: &ClientCharacterData,
    item_index: &ClientItemIndex,
) -> (usize, usize) {
    let (index, count) = match row {
        SliderRow::Figure => (
            selection.figure,
            figure_variants(char_data, selection.race, selection.gender).len(),
        ),
        SliderRow::Height => (usize::from(selection.shape.0 & 0x0F), SHAPE_STEPS),
        SliderRow::Volume => (usize::from(selection.shape.0 >> 4), SHAPE_STEPS),
        SliderRow::Protector => (
            Garment::ALL
                .iter()
                .position(|g| *g == selection.garment)
                .unwrap_or(0),
            Garment::ALL.len(),
        ),
        SliderRow::Weapon => (
            selection.weapon,
            weapon_choices(selection.race, item_index).len(),
        ),
    };
    (index.min(count.saturating_sub(1)), count)
}

/// `Activate` observer shared by every slider arrow: steps its row, which stops at
/// both ends like the original's, and focuses it, so the Explain box follows the
/// control the user just touched.
pub fn on_slider_step(
    activate: On<Activate>,
    steps: Query<&SliderStep>,
    tables: Res<Tables>,
    mut focus: ResMut<CharCreateFocus>,
    mut selection: ResMut<CharCreateSelection>,
) {
    let item_index = &tables.item_index;
    let char_data = &tables.character_data;
    let Ok(SliderStep(row, step)) = steps.get(activate.entity) else {
        return;
    };
    let (index, count) = slider_row_state(*row, &selection, &char_data, &item_index);
    let index = index.saturating_add_signed(*step as isize);
    selection.set_row(*row, index.min(count.saturating_sub(1)));
    if focus.0 != *row {
        focus.0 = *row;
    } else {
        // The row did not change, but its VALUE did — nudge the resource so the
        // Explain box re-reads it.
        focus.set_changed();
    }
}

/// Moves each thumb to its row's current index, and a new one at once: the
/// panel is built after the selection exists.
pub fn update_slider_thumbs(
    selection: Res<CharCreateSelection>,
    tables: Res<Tables>,
    mut thumbs: Query<(Ref<SliderThumb>, &mut Node)>,
) {
    let item_index = &tables.item_index;
    let char_data = &tables.character_data;
    for (thumb, mut node) in thumbs.iter_mut() {
        if !selection.is_changed() && !thumb.is_added() {
            continue;
        }
        let (index, count) = slider_row_state(thumb.row, &selection, &char_data, &item_index);
        if let Ok(left) = thumb
            .start
            .try_add(thumb.travel * thumb_share(index, count))
        {
            node.left = left;
        }
    }
}

/// `GDR_BTN_MALE` / `GDR_BTN_FEMALE`: the original expresses the *selected*
/// state as a texture swap — `man_on.ddj` when male is picked, `man_off.ddj`
/// when it is not — and gives both captions the identical `255,249,212`, so
/// there is no colour cue to read.
fn gender_button_style(assets: &IntroV2Assets, gender: Gender, selected: bool) -> ImageButtonStyle {
    match (gender, selected) {
        (Gender::Male, true) => ImageButtonStyle {
            normal: assets.man_on.clone(),
            hover: assets.man_on_focus.clone(),
            press: assets.man_on_press.clone(),
            ..Default::default()
        },
        (Gender::Male, false) => ImageButtonStyle {
            normal: assets.man_off.clone(),
            hover: assets.man_off_focus.clone(),
            press: assets.man_off_press.clone(),
            ..Default::default()
        },
        (Gender::Female, true) => ImageButtonStyle {
            normal: assets.woman_on.clone(),
            hover: assets.woman_on_focus.clone(),
            press: assets.woman_on_press.clone(),
            ..Default::default()
        },
        (Gender::Female, false) => ImageButtonStyle {
            normal: assets.woman_off.clone(),
            hover: assets.woman_off_focus.clone(),
            press: assets.woman_off_press.clone(),
            ..Default::default()
        },
    }
}

/// `OnEnter(CharacterCreate)`: clears the keep-alive marker and opens the
/// creation's windows; the preview is spawned by [`update_preview`] on the
/// change of the [`CharCreateSelection`] that is told here.
pub fn enter_character_create(
    mut commands: Commands,
    selection: Option<ResMut<CharCreateSelection>>,
    mut windows: Windows,
) {
    commands.remove_resource::<EnteringCharacterCreate>();
    // The race is picked on the region-select board, a flight of the camera
    // before this state: nobody here saw that change, so it is told again. The
    // default is for a screen that is entered some other way.
    let race = if let Some(mut picked) = selection {
        picked.set_changed();
        picked.race
    } else {
        commands.init_resource::<CharCreateSelection>();
        Race::default()
    };
    commands.init_resource::<CharCreatePreviewView>();
    commands.init_resource::<CharCreateFocus>();
    windows.open(CharRotateWindow::ID);
    for id in windows_of(race) {
        windows.open(id);
    }
}

/// How the camera of the world stands during the creation: where it looks at
/// first, in radians, and how long it takes for each more
/// [F OpenVSRO, e404152d5].
const WORLD_YAW: f32 = 0.390955;
const WORLD_SECS_PER_RADIAN: f32 = 30.0;
/// How far it stands off the point it turns around [F OpenVSRO, e404152d5].
const WORLD_DISTANCE: f32 = 0.1;

/// Where the world is seen from while a character of `race` is made.
pub fn creation_place(scene: &ActiveCharSelectSceneV2, race: Race) -> &CreationPlace {
    match race {
        Race::Chinese => &scene.0.creation_china,
        Race::European => &scene.0.creation_europe,
    }
}

/// `OnEnter(CharacterCreate)`, first: moves the origin of the world to the place of
/// the picked people.
pub fn set_origin_to_creation(
    selection: Option<Res<CharCreateSelection>>,
    scene: Res<ActiveCharSelectSceneV2>,
    mut origin: ResMut<WorldOrigin>,
    mut terrain: Query<&mut Transform, With<Terrain>>,
) {
    let race = selection.map_or_else(Race::default, |picked| picked.race);
    let anchor = creation_place(&scene, race).sro();
    set_world_origin(anchor, &mut origin, &mut terrain);
}

/// Lets the camera of the world look slowly around the place of the people.
pub fn turn_world_camera(
    time: Res<Time>,
    selection: Res<CharCreateSelection>,
    scene: Res<ActiveCharSelectSceneV2>,
    origin: Res<WorldOrigin>,
    mut camera: Query<&mut Transform, With<CinematicCamera2>>,
) {
    let Ok(mut transform) = camera.single_mut() else {
        return;
    };
    let shot = CameraShot {
        point: origin.to_render(creation_place(&scene, selection.race).sro()),
        pitch: 0.0,
        yaw: WORLD_YAW + time.elapsed_secs() / WORLD_SECS_PER_RADIAN,
        distance: WORLD_DISTANCE,
    };
    *transform = shot.pose();
}

/// Re-spawns the 3d preview whenever another model or other gear is picked (and
/// once on enter, via the resource-added change); a new shape goes on the one that
/// stands there. Mirroring and equipment are those of the lineup.
pub fn update_preview(
    selection: Res<CharCreateSelection>,
    view: Res<CharCreatePreviewView>,
    scene: Res<ActiveCharSelectSceneV2>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    origin: Res<WorldOrigin>,
    mut existing: Query<(Entity, &CharCreatePreview, &mut BodyShape)>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    mut commands: Commands,
) {
    let item_index = &tables.item_index;
    let char_data = &tables.character_data;
    // Resolve before despawning: an unresolvable selection (e.g. European on
    // a corpus without EU rows) keeps the previous preview on stage and
    // reports the gap in-UI instead of silently emptying the podium.
    let Some(refs) = resolve_starter(&selection, &char_data, &item_index) else {
        warn!(
            "starter data unavailable for {:?}/{:?}",
            selection.race, selection.gender
        );
        info_text_writer.write(InfoTextV2Update(
            "Starter data unavailable for this selection.".to_string(),
        ));
        return;
    };

    for (entity, preview, mut shape) in &mut existing {
        if preview.0 == refs {
            shape.set_if_neq(selection.shape);
            return;
        }
        commands.entity(entity).despawn();
    }
    let Some(path) = char_data
        .get(&(refs.body as i32))
        .and_then(|row| char_data.model_path(row))
    else {
        return;
    };

    let Some(stage) = stage(&scene, &origin, selection.race) else {
        return;
    };
    // The re-spawn keeps whatever the rotate buttons have set, so changing
    // gender or gear does not turn the body back.
    let transform = view.figure(&stage);

    let gear = [refs.chest, refs.pants, refs.boots, refs.weapon];
    let char_entity = commands
        .spawn((
            mirrored(transform),
            MirroredResource,
            selection.shape,
            Visibility::default(),
            CharCreatePreview(refs),
            UnloadedResource(asset_server.load(path)),
            Name::from("Character Create Preview"),
        ))
        .id();
    character_select::attach_equipment(
        &mut commands,
        &asset_server,
        &tables,
        char_entity,
        gear.into_iter().map(|id| (id, None)),
    );
}

/// Swaps the gender toggles' textures so the picked one reads `*_on` — the
/// original's own selection cue (both captions carry the same `255,249,212`,
/// so a colour change would be our invention). Race is fixed by the
/// region-select board and has no toggle here.
pub fn highlight_selection_buttons(
    selection: Res<CharCreateSelection>,
    assets: Res<IntroV2Assets>,
    mut genders: Query<(&GenderOption, &mut ImageNode, &mut ImageButtonStyle)>,
) {
    for (option, mut image, mut style) in genders.iter_mut() {
        *style = gender_button_style(&assets, option.0, option.0 == selection.gender);
        image.image = style.normal.clone();
    }
}

/// Fills the `Section = Explain` panel from the focused row.
///
/// Idea: the original's rows carry no value text — `GDR_TEXT_EXPLAIN` is the
/// readout, and it is context-sensitive per focused slider, which is why 24
/// `UIO_NEWCHAR_EXPLANATION_*` keys ship for the armour types, the weapon types
/// and Height/Volume. The key scheme is mechanical: a row's caption key
/// `UIO_NEWCHAR_STT_<X>` has the description `UIO_NEWCHAR_EXPLANATION_<X>`
/// (textuisystem:322-341, 394-417); only the figure rows use the older
/// `<key>_EXPLANATION` suffix form.
pub fn update_explain_panel(
    selection: Res<CharCreateSelection>,
    focus: Res<CharCreateFocus>,
    tables: Res<Tables>,
    mut explain: ResMut<CharExplain>,
) {
    let ui_strings = &tables.ui_strings;
    let item_index = &tables.item_index;
    let char_data = &tables.character_data;
    // Two inputs, so the change check is in the body rather than a run
    // condition: either a new value or a new focused row re-reads the box.
    if !selection.is_changed() && !focus.is_changed() {
        return;
    }
    let described = |key: &str, fallback: &str| {
        (
            ui_strings.get_or(key, fallback).to_string(),
            explanation(&ui_strings, key).to_string(),
        )
    };
    let (name, body) = match focus.0 {
        SliderRow::Figure => {
            let figures = figure_variants(&char_data, selection.race, selection.gender);
            let index = selection.figure.min(figures.len().saturating_sub(1));
            match figures.get(index) {
                Some((_, code_name)) => {
                    let key = figure_label_key(selection.race, selection.gender, code_name);
                    let name = ui_strings
                        .get_or(&key, &humanize_codename(code_name))
                        .to_string();
                    let body = ui_strings
                        .get_or(&format!("{key}_EXPLANATION"), "")
                        .to_string();
                    (name, body)
                }
                None => ("—".to_string(), String::new()),
            }
        }
        SliderRow::Height => described("UIO_NEWCHAR_STT_HEIGHT", "Height"),
        SliderRow::Volume => described("UIO_NEWCHAR_STT_VOLUME", "Volume"),
        SliderRow::Protector => {
            let (key, fallback) = selection.garment.label(selection.race);
            described(key, fallback)
        }
        SliderRow::Weapon => {
            let weapons = weapon_choices(selection.race, &item_index);
            match weapons.get(selection.weapon.min(weapons.len().saturating_sub(1))) {
                Some((_, key, fallback)) => described(key, fallback),
                None => ("—".to_string(), String::new()),
            }
        }
    };
    explain.name = name;
    explain.text = super::unescape_newlines(&body);
}

/// `UIO_NEWCHAR_STT_<X>` -> `UIO_NEWCHAR_EXPLANATION_<X>`; a key that does not
/// follow the scheme is returned unchanged and simply resolves to nothing.
fn explanation_key(caption_key: &str) -> String {
    caption_key.replace("_STT_", "_EXPLANATION_")
}

/// A row's description as the user's textuisystem spells it. The data breaks
/// the scheme once: the European weapons' captions say `STT_EU_<W>`, their
/// descriptions `EXPLANATION_<W>` (all nine; the armour keeps its `EU_`), so
/// the plain form is looked up when the `EU_` one does not exist.
fn explanation<'a>(ui: &'a ClientUiStrings, caption_key: &str) -> &'a str {
    let key = explanation_key(caption_key);
    ui.get(&key)
        .or_else(|| ui.get(&key.replacen("_EU_", "_", 1)))
        .unwrap_or("")
}

/// `CHAR_CH_MAN_ADVENTURER` -> "Adventurer", for corpora without the
/// textuisystem rows.
fn humanize_codename(code_name: &str) -> String {
    code_name
        .rsplit('_')
        .next()
        .map(|s| {
            let mut chars = s.chars();
            chars
                .next()
                .map(|f| f.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase())
                .unwrap_or_default()
        })
        .unwrap_or_default()
}

/// `Activate` observer of the Check button: sends a `CheckName` probe for the
/// current name; [`on_check_name_response`] shows the outcome.
pub fn on_check_name_activate(
    _activate: On<Activate>,
    name_query: Query<&EditableText, With<NameInput>>,
    out: NetOut,
    tables: Res<Tables>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
) {
    let name = current_name(&name_query);
    if let Err(msg) = validate_name(&name, &tables.ui_strings) {
        info_text_writer.write(InfoTextV2Update(msg));
        return;
    }
    out.send(CharacterSelectionActionRequest {
        action: CharacterSelectionAction::CheckName,
        name: Some(name),
        create: None,
    });
}

/// Tells whether the name is free, in the original's words and in its place, the
/// line of notices [F OpenVSRO, e404152d5].
pub fn on_check_name_response(
    mut reader: MessageReader<CharacterSelectionActionResponse>,
    tables: Res<Tables>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
) {
    let ui_strings = &tables.ui_strings;
    for res in reader.read() {
        if res.action != CharacterSelectionAction::CheckName {
            continue;
        }
        let line = if res.result == 1 {
            Some(ui_strings.get_plain_or("UIO_MSG_ERROR_ADMISSON", "Valid ID"))
        } else {
            lobby_failure_line(ui_strings, res.error_code.unwrap_or_default())
        };
        if let Some(line) = line {
            info_text_writer.write(InfoTextV2Update(line));
        }
    }
}

/// `Activate` observer of the screen's Confirm button. It sends nothing:
/// the original asks `UIO_NEWCHAR_MSG_CREATE` first, so this validates the
/// name, proves the starter set resolves, and opens the question
/// ([`CharCreateConfirmWindow`]). The request leaves from
/// [`on_create_confirm_activate`].
pub fn on_create_activate(
    _activate: On<Activate>,
    selection: Res<CharCreateSelection>,
    name_query: Query<&EditableText, With<NameInput>>,
    tables: Res<Tables>,
    mut question: ResMut<CreateConfirm>,
    mut windows: Windows,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
) {
    let ui_strings = &tables.ui_strings;
    let item_index = &tables.item_index;
    let char_data = &tables.character_data;
    if windows.is_open(CharCreateConfirmWindow::ID) {
        return;
    }
    let name = current_name(&name_query);
    if let Err(msg) = validate_name(&name, &ui_strings) {
        info_text_writer.write(InfoTextV2Update(msg));
        return;
    }
    if resolve_starter(&selection, &char_data, &item_index).is_none() {
        info_text_writer.write(InfoTextV2Update(
            "Starter data unavailable for this selection.".to_string(),
        ));
        return;
    }
    question.name = name;
    windows.open(CharCreateConfirmWindow::ID);
}

/// `Activate` observer of the question's Create button: the only place the
/// `Create` request leaves the client. [`on_character_create_response`] handles
/// the outcome and closes the question.
pub fn on_create_confirm_activate(
    activate: On<Activate>,
    selection: Res<CharCreateSelection>,
    name_query: Query<&EditableText, With<NameInput>>,
    tables: Res<Tables>,
    out: NetOut,
    mut commands: Commands,
) {
    let item_index = &tables.item_index;
    let char_data = &tables.character_data;
    let name = current_name(&name_query);
    let Some(refs) = resolve_starter(&selection, &char_data, &item_index) else {
        return;
    };
    let create = CharacterSelectionActionRequest {
        action: CharacterSelectionAction::Create,
        name: None,
        create: Some(CharacterCreate {
            name,
            ref_obj_id: refs.body,
            scale: selection.shape.0,
            chest: refs.chest,
            pants: refs.pants,
            boots: refs.boots,
            weapon: refs.weapon,
        }),
    };
    if !out.send(create) {
        return;
    }

    // double-activation guard (same pattern as the Start button); the response
    // re-enables it on rejection
    commands
        .entity(activate.entity)
        .insert(InteractionDisabled)
        .remove::<Pressed>();
}

/// Handles the create response: success returns to a refreshed `CharacterList`;
/// a server rejection (e.g. the same server gap seen on item-use) shows the
/// notice and keeps the screen so no panic/disconnect occurs.
pub fn on_character_create_response(
    mut reader: MessageReader<CharacterSelectionActionResponse>,
    mut info_text_writer: MessageWriter<InfoTextV2Update>,
    mut next_state: ResMut<NextState<IntroV2State>>,
    tables: Res<Tables>,
    mut windows: Windows,
) {
    let ui_strings = &tables.ui_strings;
    for res in reader.read() {
        if res.action != CharacterSelectionAction::Create {
            continue;
        }
        if res.result == 1 {
            next_state.set(IntroV2State::CharacterList);
        } else {
            let code = res.error_code.unwrap_or_default();
            warn!("character create rejected (error {code})");
            // The original's own row for the code. Two of these are in our
            // captures (0x0403, 0x0410); the generic sentence used to answer
            // every one of them.
            if let Some(line) = lobby_failure_line(&ui_strings, code) {
                info_text_writer.write(InfoTextV2Update(line));
            }
            // The request left from the question, so the question is what has
            // to go: a disabled Create button behind a scrim would strand the
            // screen. Closing it puts the user back on the panel to fix the
            // name or the selection and ask again.
            windows.close(CharCreateConfirmWindow::ID);
        }
    }
}

/// `OnExit(CharacterCreate)`: closes the windows, tears the preview down and
/// drops the selection (the camera is despawned by the shared
/// `despawn_cinematic_camera`).
pub fn despawn_character_create(
    preview: Query<Entity, With<CharCreatePreview>>,
    mut windows: Windows,
    mut commands: Commands,
) {
    for entity in preview.iter() {
        commands.entity(entity).despawn();
    }
    windows.close(CharCreateConfirmWindow::ID);
    windows.close(CharRotateWindow::ID);
    for id in all_windows() {
        windows.close(id);
    }
    commands.remove_resource::<CharCreateSelection>();
    commands.remove_resource::<CharCreatePreviewView>();
    commands.remove_resource::<CharCreateFocus>();
}

fn current_name(name_query: &Query<&EditableText, With<NameInput>>) -> String {
    name_query
        .single()
        .map(|input| input.value().to_string().trim().to_string())
        .unwrap_or_default()
}

/// Pre-send validation mirroring the original client: non-empty, at most
/// [`MAX_NAME_LEN`] characters, no inner whitespace. Returns the original
/// error message on violation.
fn validate_name(name: &str, ui_strings: &ClientUiStrings) -> Result<(), String> {
    if name.is_empty() {
        return Err(ui_strings.get_plain_or(
            "UIO_MSG_ERROR_CHARACTER_NAME",
            "Enter the name of character.",
        ));
    }
    if name.chars().count() > MAX_NAME_LEN || name.contains(char::is_whitespace) {
        return Err(ui_strings.get_plain_or(
            "UIO_MSG_ERROR_CHARACTER_NAME_STRING",
            "Exceeded the letter limit. Only 12 English letters are available.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use bevy::ecs::message::Messages;

    use super::*;

    /// The thumb runs the whole track and never leaves it: first step at the
    /// start, last at the end, every step further on.
    #[test]
    fn the_thumb_spans_its_track_and_never_leaves_it() {
        for count in [2usize, 3, 5, 26] {
            assert_eq!(thumb_share(0, count), 0.0, "count {count}");
            assert_eq!(thumb_share(count - 1, count), 1.0, "count {count}");
            for index in 1..count {
                assert!(thumb_share(index, count) > thumb_share(index - 1, count));
            }
        }
        // a row with nothing (or one thing) to choose parks at the start
        assert_eq!(thumb_share(0, 0), 0.0);
        assert_eq!(thumb_share(0, 1), 0.0);
        // an out-of-range index is clamped, never drawn past the track
        assert_eq!(thumb_share(99, 3), 1.0);
    }

    /// The Explain box is the rows' readout, and its key scheme is mechanical:
    /// the caption key's `_STT_` becomes `_EXPLANATION_` (textuisystem:322-341,
    /// 394-417). Pinned against the real keys of both race trees.
    #[test]
    fn the_explanation_key_is_the_caption_key_with_one_segment_swapped() {
        assert_eq!(
            explanation_key("UIO_NEWCHAR_STT_LIGHT_ARMOR"),
            "UIO_NEWCHAR_EXPLANATION_LIGHT_ARMOR"
        );
        assert_eq!(
            explanation_key("UIO_NEWCHAR_STT_EU_ROBE"),
            "UIO_NEWCHAR_EXPLANATION_EU_ROBE"
        );
        assert_eq!(
            explanation_key("UIO_NEWCHAR_STT_TWOHANDSTAFF"),
            "UIO_NEWCHAR_EXPLANATION_TWOHANDSTAFF"
        );
        // every garment caption of both races maps onto a shipped key name
        for race in [Race::Chinese, Race::European] {
            for set in Garment::ALL {
                let (key, _) = set.label(race);
                assert!(explanation_key(key).starts_with("UIO_NEWCHAR_EXPLANATION_"));
            }
        }
        // a key outside the scheme is left alone rather than mangled
        assert_eq!(
            explanation_key("UIO_COMMON_CTL_CANCEL"),
            "UIO_COMMON_CTL_CANCEL"
        );
    }

    /// The European weapons break the key scheme in the user's data: caption
    /// `STT_EU_<W>`, description `EXPLANATION_<W>` for all nine, while
    /// `EU_ROBE` keeps its segment. Their Explain box stayed empty.
    #[test]
    fn a_european_weapon_finds_its_description_without_the_eu_segment() {
        let ui = ClientUiStrings::from_rows(&[
            ("UIO_NEWCHAR_EXPLANATION_HARP", "A harp."),
            ("UIO_NEWCHAR_EXPLANATION_EU_ROBE", "A robe."),
        ]);
        assert_eq!(explanation(&ui, "UIO_NEWCHAR_STT_EU_HARP"), "A harp.");
        assert_eq!(explanation(&ui, "UIO_NEWCHAR_STT_EU_ROBE"), "A robe.");
        assert_eq!(explanation(&ui, "UIO_NEWCHAR_STT_EU_DAGGER"), "");
    }

    /// Both sliders of the body are in one byte, and each leaves the other alone.
    #[test]
    fn the_height_and_the_volume_go_into_one_byte() {
        let mut selection = CharCreateSelection::default();
        assert_eq!(selection.shape, BodyShape(0x22));
        selection.set_row(SliderRow::Height, 4);
        assert_eq!(selection.shape, BodyShape(0x24));
        selection.set_row(SliderRow::Volume, 1);
        assert_eq!(selection.shape, BodyShape(0x14));
    }

    /// The CH garment captions are `Protector` and `Armor` in the data, not the
    /// "Light Armor"/"Heavy Armor" we invented. The EU keys genuinely DO read
    /// "Light Armor"/"Heavy Armor", so only the CH pair was wrong (#304).
    #[test]
    fn chinese_garment_fallbacks_match_the_textdata() {
        let (ch_light_key, ch_light) = Garment::Light.label(Race::Chinese);
        assert_eq!(ch_light_key, "UIO_NEWCHAR_STT_LIGHT_ARMOR");
        assert_eq!(ch_light, "Protector");

        let (ch_heavy_key, ch_heavy) = Garment::Heavy.label(Race::Chinese);
        assert_eq!(ch_heavy_key, "UIO_NEWCHAR_STT_HEAVY_ARMOR");
        assert_eq!(ch_heavy, "Armor");

        // unchanged on purpose — these two are correct against the data
        assert_eq!(Garment::Light.label(Race::European).1, "Light Armor");
        assert_eq!(Garment::Heavy.label(Race::European).1, "Heavy Armor");
    }

    /// The race is picked on the board, and the camera flies to its idol before the
    /// creation begins. What is drawn on a change of the choice is drawn then.
    #[test]
    fn a_race_picked_before_the_flight_is_news_to_the_creation() {
        use sro_ui::windows::{WindowRegister, WindowStack};

        #[derive(Resource, Default)]
        struct Drawn(u32);

        let mut app = App::new();
        app.init_resource::<WindowRegister>()
            .init_resource::<WindowStack>()
            .init_resource::<Drawn>()
            .init_resource::<CharCreateSelection>()
            .add_systems(
                Update,
                (|mut drawn: ResMut<Drawn>| drawn.0 += 1)
                    .run_if(resource_exists_and_changed::<CharCreateSelection>),
            );
        app.update();
        app.update();
        assert_eq!(app.world().resource::<Drawn>().0, 1);
        let entered = app.world_mut().run_system_cached(enter_character_create);
        entered.expect("the creation begins");
        app.update();
        assert_eq!(app.world().resource::<Drawn>().0, 2);
    }

    #[test]
    fn the_name_check_is_answered_in_the_line_of_notices() {
        let mut app = App::new();
        app.add_message::<CharacterSelectionActionResponse>()
            .add_message::<InfoTextV2Update>()
            .init_resource::<Tables>()
            .add_systems(Update, on_check_name_response);
        let mut told = |error_code: Option<u16>| {
            app.world_mut()
                .write_message(CharacterSelectionActionResponse {
                    action: CharacterSelectionAction::CheckName,
                    result: if error_code.is_some() { 2 } else { 1 },
                    characters: None,
                    action6_string: None,
                    error_code,
                });
            app.update();
            let notices = app.world().resource::<Messages<InfoTextV2Update>>();
            let mut lines = notices.iter_current_update_messages();
            lines.next().map(|line| line.0.clone())
        };

        assert_eq!(told(None).as_deref(), Some("Valid ID"));
        let taken = "This ID already exists.";
        assert_eq!(told(Some(0x0410)).as_deref(), Some(taken));
        // The original does nothing for this one.
        assert_eq!(told(Some(0x0401)), None);
    }
}
