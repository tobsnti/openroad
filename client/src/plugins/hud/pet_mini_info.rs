//! The pet mini-info panel — `GDR_PMI_PET_MINI_INFO`, id 100.
//!
//! Idea: this is **not a window of its own**. `ifplayerminiinfo.txt` declares
//! it as one control at `53,55,154,40` *inside* the player mini-info panel,
//! with `DDJ="interface\ifcommon\window_all.ddj"` and UVs that resolve to the
//! atlas rect `867,71,154,40` — `0.846679 * 1024 = 867.0`,
//! `0.997070 * 1024 = 1021.0`, `0.138671 * 512 = 71.0`,
//! `0.216796 * 512 = 111.0`, i.e. exactly 154x40, the same UV→pixel identity
//! the parent panel's own frame rect uses. So it is spawned as a **child** of
//! `PlayerMiniInfoRoot` at that local rect (#303), not as a sibling window.
//!
//! Its seven controls come from `resinfo/ifpetminiinfo.txt`, panel-local. It is
//! the attack pet's alone (`TypeID4` 3): a grab pet that is out has no panel.
//! The warning at low HP blinks on the clock of the player's own warning, and the
//! buff viewer under the panel shows what the pet's body in the world wears —
//! the same `ActiveBuffs` and `EntityAilments` the target window's row reads, and
//! the same pictures, which say under the pointer what they are.
//!
//! Where each readout comes from. `CosState` (#656) carries the summoned COS —
//! its name and its HGP (per-10,000, `0x30C9` type 4). **HP does not ride the
//! COS packets at all**, and that used to be read here as "the pet has no HP",
//! leaving the gauge empty. It is not: a pet is an ordinary remote entity, so
//! its current HP arrives on the same `EntityVitals` path every other entity
//! uses, and its maximum is a characterdata `MaxHP` lookup on the resolved ref
//! id — a growth stage is its own row, so the denominator follows the stage.
//! Neither number is invented, which is what the old note was guarding against;
//! only `0x30C8`'s two leading `[U]` u32s remain off-limits as an HP source.

use bevy::prelude::*;

use packets::agent::pet::CosKind;

use crate::assets::FontAssets;
use crate::plugins::cos::ActiveCosList;
use crate::plugins::hud::cos::state::{Cos, CosState};
use crate::plugins::hud::flipbook::Flipbook;
use crate::plugins::hud::game_window::{abs_node, text_line};
use crate::plugins::hud::gauge::{gauge_art_node, gauge_crop_node, gauge_fill_width};
use crate::plugins::hud::magic_state_board::Bearer;
use crate::plugins::hud::modal_dialog::{plate_node, Area};
use crate::plugins::hud::player_mini_info::{caution_frame, PlayerMiniInfoRoot};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::hud::target_window::{
    ailment_pictures, buff_picture, fill_effect_row, EffectIcon, Effects,
};
use crate::plugins::net::entities::{EntityAilments, EntityVitals, NetworkEntities};
use crate::plugins::skills::status::{ActiveBuffs, BuffInstance};
use crate::plugins::textdata::Tables;

// --- Layout constants -------------------------------------------------------

/// `GDR_PMI_PET_MINI_INFO` `Rect="53,55,154,40"`, parent-panel-local.
const PANEL_RECT: (f32, f32, f32, f32) = (53.0, 55.0, 154.0, 40.0);
/// The same block's UVs on the 1024x512 `window_all.ddj` atlas, in pixels.
const PANEL_ATLAS_RECT: (f32, f32, f32, f32) = (867.0, 71.0, 154.0, 40.0);
const WINDOW_ATLAS: &str = "media://interface/ifcommon/window_all.ddj";

/// `GDR_PET_MINI_PICTURE:CIFStaticWithPictureClip` `4,4,32,32`: the icon of the pet, 32 pixels
/// wide as the control is, with the opacity of the control's own art, `pmi_pet_face.ddj`
/// [F OpenVSRO, e404152d5: CIFStaticWithPictureClip::DispatchEnabledPhases].
const PICTURE_RECT: (f32, f32, f32, f32) = (4.0, 4.0, 32.0, 32.0);
/// That art is a disc 24 wide in the middle of 28 pixels [V PK2], stretched over the control: so
/// much of the icon is not seen at each side.
const PICTURE_RIM: f32 = PICTURE_RECT.2 * 2.0 / 28.0;
/// `GDR_PET_MINI_TXT_NAME:CIFStatic` `44,7,73,13`.
const NAME_RECT: (f32, f32, f32, f32) = (44.0, 7.0, 73.0, 13.0);
/// `GDR_PET_MINI_TXT_LEVEL:CIFStatic` `118,7,34,13`.
const LEVEL_RECT: (f32, f32, f32, f32) = (118.0, 7.0, 34.0, 13.0);
/// `GDR_PET_MINI_GAUGE_HP:CIFGauge` `41,23,0,0` and `_HGP` `41,29,0,0` — the
/// blocks carry `Rect` w,h `0,0`, so the extent is the art's: both
/// `pmi_pet_hp.ddj` and `pmi_pet_hgp.ddj` are **112x8** (DDS headers).
const GAUGE_SIZE: (f32, f32) = (112.0, 8.0);
const HP_GAUGE_POS: (f32, f32) = (41.0, 23.0);
const HGP_GAUGE_POS: (f32, f32) = (41.0, 29.0);
const HP_DDJ: &str = "media://interface/playerminiinfo/pmi_pet_hp.ddj";
const HGP_DDJ: &str = "media://interface/playerminiinfo/pmi_pet_hgp.ddj";
/// `GDR_PET_MINI_EFFECT_HP:CIFStatic` `42,24,107,32` — the low-HP warning, `Style=512`: a flipbook
/// on `pet_hp_effect_caution.ddj`.
const CAUTION_AREA: Area = (42.0, 24.0, 107.0, 32.0);
const CAUTION_DDJ: &str = "media://interface/playerminiinfo/pet_hp_effect_caution.ddj";
/// Its keys: `FrameCount` 8 on a 4x2 grid, `Speed` 100. The frames are cut at the size of the
/// control, not at a quarter of the 512-wide sheet
/// [F OpenVSRO, e404152d5: CIFWnd::SetAnimationFrames]: the art's cells are 107x32 and end at
/// column 428 [V PK2], so that is the area `sheet` names.
const CAUTION: Flipbook = Flipbook {
    frame_count: 8,
    cols: 4,
    rows: 2,
    frame_ms: 100.0,
    sheet: (4.0 * CAUTION_AREA.2, 2.0 * CAUTION_AREA.3),
};
/// The share of HP the pet warns at, and under, unless it has none
/// [F OpenVSRO, e404152d5: CIFPetMiniInfo::UpdateChildrenAndOrder].
const LOW_HP: f32 = 0.3;
/// `GDR_PET_MINI_BUFF:CIFBuffViewer` `32,39,0,0` — the buff viewer. A `0,0` size says that it
/// takes the size of its rows: one of skill buffs, and under it one of curses and ailments,
/// `AILMENT_ROW_GAP` further down. Each row holds seven pictures of 14 on a pitch of 17
/// [F OpenVSRO, e404152d5: CIFPetMiniInfo::UpdateStatusEffects, CIFBuffViewer::ArrangeBuffSlots].
const EFFECTS_AREA: Area = (32.0, 39.0, 0.0, 0.0);
const EFFECT_COLUMNS: usize = 7;
const EFFECT_PITCH: f32 = 17.0;
const EFFECT_ICON: f32 = 14.0;
const AILMENT_ROW_GAP: f32 = 2.0;

/// The level reads as this row of `textuisystem`, `Lv %d` [V PK2], with the pet's level for the
/// number [F OpenVSRO, e404152d5: CIFPetMiniInfo::BindPet].
const LEVEL_FORMAT: &str = "UIIT_STT_LV_LEVEL";

/// `FontColor="255,255,217,83"` of the level; the name is white [V PK2].
const LEVEL_COLOR: Color = Color::srgb_u8(255, 217, 83);

// --- Markers ----------------------------------------------------------------

/// Root of the pet panel; its `Visibility` is "the player has an attack pet out".
#[derive(Component)]
pub struct PetMiniInfoRoot;

/// The well of the picture. The icon of the pet that is out stands in it.
#[derive(Component)]
pub struct PetMiniInfoPicture;

#[derive(Component)]
pub struct PetMiniInfoName;

/// The level static — the pet's own level, as the `UIIT_STT_LV_LEVEL` row words it.
#[derive(Component)]
pub struct PetMiniInfoLevel;

#[derive(Component)]
pub struct PetMiniInfoHgpFill;

/// The HP gauge's crop node. Filled from the pet entity's live
/// [`EntityVitals`], falling back to the summon-time seed in
/// [`ActiveCosList`] — the same two sources the status stack uses.
#[derive(Component, Clone, Copy)]
pub struct PetMiniInfoHpFill;

/// The low-HP warning over the HP gauge.
#[derive(Component)]
pub struct PetMiniInfoCaution;

/// A row of the buff viewer: the skill buffs of the pet, or under them what ails it.
#[derive(Component)]
pub struct PetMiniInfoEffects {
    ailments: bool,
    shown: Option<Effects>,
}

/// The pet the panel is about. The original binds it to the attack pet alone — `TypeID4` 3, the
/// growth pet — so a grab pet that is out has no panel there
/// [F OpenVSRO, e404152d5: CIFCOSManager::AddCOS].
fn attack_pet(cos: &CosState) -> Option<&Cos> {
    cos.first_of_kind(CosKind::GrowthPet)
}

// --- Spawning ---------------------------------------------------------------

/// Attach the panel to the mini-info root the frame it appears.
pub fn spawn_pet_mini_info(
    roots: Query<Entity, Added<PlayerMiniInfoRoot>>,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    mut commands: Commands,
) {
    let s = hud_scale();
    for root in roots.iter() {
        let (ax, ay, aw, ah) = PANEL_ATLAS_RECT;
        commands.entity(root).with_children(|panel| {
            panel
                .spawn((
                    PetMiniInfoRoot,
                    abs_node(PANEL_RECT, s),
                    ImageNode {
                        image: asset_server.load(WINDOW_ATLAS),
                        rect: Some(Rect::new(ax, ay, ax + aw, ay + ah)),
                        ..default()
                    },
                    // hidden until a COS is summoned
                    Visibility::Hidden,
                ))
                // A click on the pet is none on the panel of its owner.
                .observe(|mut click: On<PointerClick>| click.propagate(false))
                .with_children(|pet| {
                    let (x, y, width, height) = PICTURE_RECT;
                    let (rim, rims) = (PICTURE_RIM, 2.0 * PICTURE_RIM);
                    pet.spawn((
                        PetMiniInfoPicture,
                        Node {
                            border_radius: BorderRadius::MAX,
                            ..plate_node((x + rim, y + rim, width - rims, height - rims))
                        },
                        Pickable::IGNORE,
                    ));
                    pet.spawn((
                        PetMiniInfoName,
                        Text::new(""),
                        TextColor(Color::WHITE),
                        text_line(&fonts, 0, Justify::Left, NAME_RECT),
                    ));
                    // `GDR_PET_MINI_TXT_LEVEL` — the pet's own level off
                    // 0x30C8's growth block, which only the attack pet carries.
                    pet.spawn((
                        PetMiniInfoLevel,
                        Text::new(""),
                        TextColor(LEVEL_COLOR),
                        text_line(&fonts, 0, Justify::Left, LEVEL_RECT),
                    ));
                    // Both gauges are the shared three-node CIFGauge recipe
                    // (`hud/gauge.rs`, #630): the art is never resized, the
                    // crop node is the only thing a fill drives.
                    for (pos, art, hgp) in [
                        (HP_GAUGE_POS, HP_DDJ, false),
                        (HGP_GAUGE_POS, HGP_DDJ, true),
                    ] {
                        let track = (pos.0, pos.1, GAUGE_SIZE.0, GAUGE_SIZE.1);
                        pet.spawn((abs_node(track, s), Pickable::IGNORE))
                            .with_children(|track| {
                                let mut crop = track.spawn((
                                    gauge_crop_node(Val::Px(0.0), GAUGE_SIZE.1 * s),
                                    Pickable::IGNORE,
                                ));
                                if hgp {
                                    crop.insert(PetMiniInfoHgpFill);
                                } else {
                                    crop.insert(PetMiniInfoHpFill);
                                }
                                crop.with_children(|crop| {
                                    crop.spawn((
                                        gauge_art_node(GAUGE_SIZE.0 * s, GAUGE_SIZE.1 * s),
                                        ImageNode {
                                            image: asset_server.load(art),
                                            ..default()
                                        },
                                        Pickable::IGNORE,
                                    ));
                                });
                            });
                    }
                    // The warning lies over the HP gauge, and takes a click as the panel does.
                    pet.spawn((
                        PetMiniInfoCaution,
                        plate_node(CAUTION_AREA),
                        ImageNode {
                            image: asset_server.load(CAUTION_DDJ),
                            image_mode: NodeImageMode::Stretch,
                            rect: Some(CAUTION.frame_rect(0)),
                            ..default()
                        },
                        Visibility::Hidden,
                    ));
                    // The viewer is as big as its rows; they take the pictures the pet's body
                    // wears (`refresh_pet_mini_effects`). Only the pictures take a click.
                    let gap = px((EFFECT_PITCH - EFFECT_ICON) * s);
                    pet.spawn((
                        Node {
                            width: Val::Auto,
                            height: Val::Auto,
                            flex_direction: FlexDirection::Column,
                            row_gap: gap,
                            ..plate_node(EFFECTS_AREA)
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|viewer| {
                        for ailments in [false, true] {
                            let down = if ailments { AILMENT_ROW_GAP } else { 0.0 };
                            viewer.spawn((
                                PetMiniInfoEffects {
                                    ailments,
                                    shown: None,
                                },
                                Node {
                                    display: Display::None,
                                    height: px(EFFECT_ICON * s),
                                    column_gap: gap,
                                    margin: UiRect::top(px(down * s)),
                                    ..default()
                                },
                                Pickable::IGNORE,
                            ));
                        }
                    });
                });
        });
    }
}

/// The width of the track of both gauges, at the scale of the HUD.
fn gauge_track() -> f32 {
    GAUGE_SIZE.0 * hud_scale()
}

/// Mirror the summoned pet onto the panel: visibility, name, level and the hunger gauge.
#[allow(clippy::type_complexity)]
pub fn refresh_pet_mini_info(
    cos: Res<CosState>,
    tables: Res<Tables>,
    mut roots: Query<&mut Visibility, With<PetMiniInfoRoot>>,
    mut names: Query<&mut Text, (With<PetMiniInfoName>, Without<PetMiniInfoLevel>)>,
    mut levels: Query<&mut Text, (With<PetMiniInfoLevel>, Without<PetMiniInfoName>)>,
    mut hgp_fills: Query<&mut Node, With<PetMiniInfoHgpFill>>,
) {
    if !cos.is_changed() {
        return;
    }
    let ui_strings = &tables.ui_strings;
    let summoned = attack_pet(&cos);
    for mut visibility in roots.iter_mut() {
        *visibility = if summoned.is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
    for mut text in names.iter_mut() {
        // "No name" rather than a blank plate — same rule as the info page.
        text.0 = match summoned {
            Some(cos) => crate::plugins::cos::spawn::pet_display_name(cos.name(), &ui_strings),
            None => String::new(),
        };
    }
    for mut text in levels.iter_mut() {
        text.0 = summoned
            .and_then(|cos| cos.level)
            .map(|level| {
                let format = ui_strings.get_or(LEVEL_FORMAT, "Lv %d");
                format_template(format, &[&level.to_string()])
            })
            .unwrap_or_default();
    }
    let fraction = summoned.and_then(|cos| cos.hgp_fraction()).unwrap_or(0.0);
    for mut node in hgp_fills.iter_mut() {
        node.width = gauge_fill_width(fraction, gauge_track());
    }
}

/// The HP gauge and the warning over it. They run every frame rather than on `CosState` change,
/// because they track the entity's own vitals — which move without any COS packet arriving.
///
/// The warning blinks while HP is at [`LOW_HP`] or under and not none. Its frame is that of the
/// player's own warning ([`caution_frame`]), so the two are lit in step
/// [F OpenVSRO, e404152d5: CIFPetMiniInfo::UpdateChildrenAndOrder].
pub fn refresh_pet_vitals(
    time: Res<Time>,
    cos: Res<CosState>,
    list: Res<ActiveCosList>,
    index: Res<NetworkEntities>,
    vitals: Query<&EntityVitals>,
    mut hp_fills: Query<&mut Node, With<PetMiniInfoHpFill>>,
    mut cautions: Query<(&mut Visibility, &mut ImageNode), With<PetMiniInfoCaution>>,
) {
    let hp_fraction = attack_pet(&cos)
        .map(|pet| pet.unique_id)
        .map(|uid| {
            index
                .get(uid)
                .and_then(|entity| vitals.get(entity).ok())
                .map(EntityVitals::fill)
                .or_else(|| {
                    list.get(uid)
                        .map(|status| status.hp as f32 / status.hp_max.max(1) as f32)
                })
                .unwrap_or(1.0)
        })
        .unwrap_or(0.0);
    let width = gauge_fill_width(hp_fraction.clamp(0.0, 1.0), gauge_track());
    for mut node in hp_fills.iter_mut() {
        if node.width != width {
            node.width = width;
        }
    }

    let low = hp_fraction <= LOW_HP && hp_fraction != 0.0;
    let frame = CAUTION.frame_rect(caution_frame(time.elapsed_secs()));
    for (mut visibility, mut image) in cautions.iter_mut() {
        visibility.set_if_neq(if low {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        if low && image.rect != Some(frame) {
            image.rect = Some(frame);
        }
    }
}

/// What the body of a pet wears, as the two rows of the original's viewer: its skill buffs in the
/// order it holds them, and the curses among them before the ailments the server reports, lowest
/// bit first. A buff without an icon is left out, and a row stops at [`EFFECT_COLUMNS`]: nothing is
/// added to a full one
/// [F OpenVSRO, e404152d5: CIFBuffViewer::AddSkillBuff, CIFBuffViewer::AddAbnormalState].
fn worn_effects(
    buffs: Option<&ActiveBuffs>,
    ailments: Option<&EntityAilments>,
    is_curse: impl Fn(&BuffInstance) -> bool,
) -> [Vec<EffectIcon>; 2] {
    let held = buffs.into_iter().flat_map(|buffs| &buffs.0);
    let (curses, buffs): (Vec<_>, Vec<_>) = held.partition(|buff| is_curse(buff));
    let ailments = ailments.map(|ailing| ailing.0).unwrap_or_default();
    let curses = curses.into_iter().filter_map(buff_picture);
    let ailing = curses.chain(ailment_pictures(ailments));
    let buffs = buffs.into_iter().filter_map(buff_picture);
    [
        buffs.take(EFFECT_COLUMNS).collect(),
        ailing.take(EFFECT_COLUMNS).collect(),
    ]
}

/// The viewer of the pet: what its body in the world wears, as the rows of pictures. The original
/// asks the body every second, and clears the viewer when it is not in sight
/// [F OpenVSRO, e404152d5: CIFPetMiniInfo::OnTimer]; the plugin runs this once a second as well.
pub fn refresh_pet_mini_effects(
    cos: Res<CosState>,
    index: Res<NetworkEntities>,
    tables: Res<Tables>,
    bodies: Query<(Entity, Option<&ActiveBuffs>, Option<&EntityAilments>)>,
    mut rows: Query<(Entity, &mut PetMiniInfoEffects, &mut Node)>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let body = attack_pet(&cos)
        .and_then(|pet| index.get(pet.unique_id))
        .and_then(|body| bodies.get(body).ok());
    let is_curse = |buff: &BuffInstance| {
        let row = buff
            .skill_id
            .and_then(|id| tables.skill_data.get(&(id as i32)));
        row.is_some_and(|row| row.carries("bbuf"))
    };
    let worn = body.map(|(body, buffs, ailments)| {
        let bearer = Bearer {
            body,
            is_own_pet: true,
        };
        worn_effects(buffs, ailments, is_curse).map(|icons| Effects { bearer, icons })
    });
    for (row, mut effects, mut node) in rows.iter_mut() {
        let wanted = worn
            .as_ref()
            .map(|rows| &rows[usize::from(effects.ailments)]);
        let wanted = wanted.filter(|effects| !effects.icons.is_empty());
        if effects.shown.as_ref() == wanted {
            continue;
        }
        // A row with nothing to show takes no room: without skill buffs the ailments stand where
        // they would, 2 below the origin of the viewer.
        node.display = if wanted.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        fill_effect_row(&mut commands, &asset_server, row, wanted, node.height);
        effects.shown = wanted.cloned();
    }
}

/// Puts the icon of the pet that is out into the well.
pub fn show_pet_picture(
    cos: Res<CosState>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    wells: Query<Entity, With<PetMiniInfoPicture>>,
    mut commands: Commands,
) {
    if !cos.is_changed() {
        return;
    }
    let row = attack_pet(&cos);
    let row = row.and_then(|pet| tables.character_data.get(&(pet.ref_obj_id as i32)));
    let icon = row.and_then(|row| row.icon_path());
    let (rim, end) = (PICTURE_RIM, PICTURE_RECT.2 - PICTURE_RIM);
    for well in wells.iter() {
        let mut well = commands.entity(well);
        match &icon {
            Some(path) => well.insert(ImageNode {
                image: asset_server.load(path.clone()),
                rect: Some(Rect::new(rim, rim, end, end)),
                ..default()
            }),
            None => well.remove::<ImageNode>(),
        };
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::cos::CosStatus;
    use crate::plugins::hud::magic_state_board::ailment_icon;
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::textdata::ClientUiStrings;
    use bevy::time::TimeUpdateStrategy;
    use packets::agent::pet::{CosBody, CosGrowth};
    use packets::agent::prelude::{Ailment, BadStatus};
    use std::time::Duration;

    /// A summoned pet, shaped like the captured Grey Wolf (`hud::cos::info`'s own fixture); only
    /// a growth pet carries a level.
    fn pet(unique_id: u32, kind: CosKind, level: Option<u8>) -> Cos {
        Cos {
            unique_id,
            ref_obj_id: 6106,
            kind,
            body: CosBody {
                hp: 360,
                mp: 0,
                growth: level.map(|level| CosGrowth {
                    exp: 0,
                    level,
                    hgp: 9492,
                }),
                settings: Some(0),
                name: Some(String::new()),
                inventory_size: 0,
                items: Vec::new(),
                owner: None,
                summon_slot: None,
            },
            hgp: level.map(|_| 9492),
            exp: 0,
            level,
        }
    }

    /// The panel as the player sees it: whether it stands, and what its level static says.
    fn panel(app: &mut App) -> (Visibility, String) {
        let world = app.world_mut();
        let mut roots = world.query_filtered::<&Visibility, With<PetMiniInfoRoot>>();
        let mut levels = world.query_filtered::<&Text, With<PetMiniInfoLevel>>();
        let root = *roots
            .single(world)
            .expect("the panel hangs from the player's");
        let level = levels.single(world).expect("it has a level").0.clone();
        (root, level)
    }

    /// The frame the warning shows, or none while it is dark.
    fn warning(app: &mut App) -> Option<Rect> {
        let world = app.world_mut();
        let mut warnings =
            world.query_filtered::<(&Visibility, &ImageNode), With<PetMiniInfoCaution>>();
        let (visibility, image) = warnings
            .single(world)
            .expect("the panel carries its warning");
        (*visibility == Visibility::Inherited)
            .then_some(image.rect)
            .flatten()
    }

    fn a_buff(icon: &str) -> BuffInstance {
        BuffInstance {
            codename: String::new(),
            timer: Timer::default(),
            loop_effects: Vec::new(),
            icon: Some(icon.to_string()),
            instance_id: None,
            skill_id: None,
            partner: None,
        }
    }

    /// The pictures of the two rows of the viewer, left to right.
    fn worn(app: &mut App) -> (Vec<String>, Vec<String>) {
        let world = app.world_mut();
        let mut rows = world.query::<(Entity, &PetMiniInfoEffects)>();
        let rows: Vec<_> = rows
            .iter(world)
            .map(|(row, effects)| (row, effects.ailments))
            .collect();
        let mut worn = (Vec::new(), Vec::new());
        for (row, ailments) in rows {
            let pictures = world.get::<Children>(row).map(|row| row.to_vec());
            let icons = pictures.unwrap_or_default().into_iter().map(|picture| {
                let image = world.get::<ImageNode>(picture).expect("a picture");
                image.image.path().expect("it has a path").to_string()
            });
            if ailments {
                worn.1 = icons.collect();
            } else {
                worn.0 = icons.collect();
            }
        }
        worn
    }

    /// A grab pet that is out has no panel, the attack pet has one, and its level reads as the
    /// row of the data words it.
    #[test]
    fn only_the_attack_pet_has_a_panel_and_its_level_reads_as_the_data_words_it() {
        let mut app = hud_app();
        app.world_mut().resource_mut::<Tables>().ui_strings =
            ClientUiStrings::from_rows(&[(LEVEL_FORMAT, "Stufe %d")]);
        app.update();
        let summon = |app: &mut App, pets: Vec<Cos>| {
            app.world_mut().resource_mut::<CosState>().cos = pets;
            app.update();
            panel(app)
        };

        let grab = pet(1, CosKind::GrabPet, None);
        let unshown = (Visibility::Hidden, String::new());
        assert_eq!(summon(&mut app, vec![grab.clone()]), unshown);
        let attack = pet(2, CosKind::GrowthPet, Some(7));
        let shown = (Visibility::Inherited, "Stufe 7".to_string());
        assert_eq!(summon(&mut app, vec![grab, attack]), shown);
    }

    /// The warning over the pet's HP is lit at three tenths of it or less but not with none left,
    /// and it blinks on the clock of the player's own warning.
    #[test]
    fn the_pet_warns_at_three_tenths_of_its_hp_or_less_but_not_with_none_left() {
        let mut app = hud_app();
        app.update();
        app.world_mut().resource_mut::<CosState>().cos = vec![pet(1, CosKind::GrowthPet, Some(7))];
        let hurt = |app: &mut App, hp: u32| {
            let status = CosStatus {
                unique_id: 1,
                ref_id: 6106,
                kind: CosKind::GrowthPet,
                name: None,
                hp,
                hp_max: 100,
                local_only: false,
            };
            app.world_mut().resource_mut::<ActiveCosList>().0 = vec![status];
            app.update();
            warning(app)
        };

        for (hp, lit) in [(100, false), (31, false), (30, true), (1, true), (0, false)] {
            assert_eq!(hurt(&mut app, hp).is_some(), lit, "{hp} of 100 HP");
        }

        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )));
        hurt(&mut app, 30);
        let mut seen = Vec::new();
        for _ in 0..8 {
            app.update();
            let clock = app.world().resource::<Time>().elapsed_secs();
            let frame = warning(&mut app).expect("it stays lit");
            assert_eq!(frame, CAUTION.frame_rect(caution_frame(clock)));
            if !seen.contains(&frame) {
                seen.push(frame);
            }
        }
        assert!(seen.len() > 1, "it blinks");
    }

    /// The viewer shows what the body of the attack pet wears: its skill buffs in a row, and the
    /// ailments under them, seven in a row at most. With no attack pet out it shows nothing.
    #[test]
    fn the_viewer_shows_what_the_body_of_the_pet_wears_in_two_rows_of_seven_at_most() {
        let mut app = hud_app();
        app.update();
        app.world_mut().resource_mut::<CosState>().cos = vec![pet(1, CosKind::GrowthPet, Some(7))];
        let held = (0..9).map(|n| a_buff(&format!("media://icon/buff{n}.ddj")));
        let ailing = EntityAilments(BadStatus(Ailment::Stun.bit() | Ailment::Burn.bit()));
        let body = app
            .world_mut()
            .spawn((NetworkId(1), ActiveBuffs(held.collect()), ailing))
            .id();
        let look = |app: &mut App| {
            let run = app.world_mut().run_system_cached(refresh_pet_mini_effects);
            run.expect("the viewer is refreshed");
            worn(app)
        };
        let displays = |app: &mut App| {
            let world = app.world_mut();
            let mut rows = world.query::<(&PetMiniInfoEffects, &Node)>();
            let mut shown: Vec<_> = rows
                .iter(world)
                .map(|(row, node)| (row.ailments, node.display))
                .collect();
            shown.sort_by_key(|(ailments, _)| *ailments);
            shown
        };

        let (buffs, ailments) = look(&mut app);
        let seven: Vec<String> = (0..7)
            .map(|n| format!("media://icon/buff{n}.ddj"))
            .collect();
        assert_eq!(buffs, seven);
        let burn_and_stun = [ailment_icon(Ailment::Burn), ailment_icon(Ailment::Stun)];
        assert_eq!(ailments, burn_and_stun);
        assert_eq!(
            displays(&mut app),
            [(false, Display::Flex), (true, Display::Flex)]
        );

        // without a skill buff the ailments stand in its place
        app.world_mut()
            .entity_mut(body)
            .insert(ActiveBuffs(Vec::new()));
        assert_eq!(look(&mut app), (vec![], burn_and_stun.to_vec()));
        assert_eq!(
            displays(&mut app),
            [(false, Display::None), (true, Display::Flex)]
        );

        app.world_mut().resource_mut::<CosState>().cos = vec![pet(1, CosKind::GrabPet, None)];
        assert_eq!(look(&mut app), (vec![], vec![]));
    }

    /// A curse among the buffs stands with the ailments, and before them.
    #[test]
    fn a_curse_stands_before_the_ailments_and_not_among_the_buffs() {
        let buffs = ActiveBuffs(vec![a_buff("curse"), a_buff("song")]);
        let burning = EntityAilments(BadStatus(Ailment::Burn.bit()));
        let is_curse = |buff: &BuffInstance| buff.icon.as_deref() == Some("curse");
        let [buffs, ailing] = worn_effects(Some(&buffs), Some(&burning), is_curse)
            .map(|row| row.into_iter().map(|(icon, _)| icon).collect::<Vec<_>>());
        assert_eq!(buffs, ["song"]);
        assert_eq!(ailing, ["curse", ailment_icon(Ailment::Burn).as_str()]);
    }

    /// The atlas rect is the block's own UVs on the 1024x512 atlas, and it
    /// resolves to exactly the authored 154x40 — the same UV→pixel identity
    /// the parent panel's frame uses.
    #[test]
    fn the_atlas_rect_is_the_authored_uvs() {
        assert_eq!(PANEL_ATLAS_RECT.0, (0.846_679_f32 * 1024.0).round());
        assert_eq!(PANEL_ATLAS_RECT.1, (0.138_671_f32 * 512.0).round());
        assert_eq!((PANEL_ATLAS_RECT.2, PANEL_ATLAS_RECT.3), (154.0, 40.0));
        assert_eq!(
            (PANEL_ATLAS_RECT.2, PANEL_ATLAS_RECT.3),
            (PANEL_RECT.2, PANEL_RECT.3),
            "the atlas subrect and the control rect are the same extent"
        );
    }

    /// Every child rect stays inside the 154x40 host.
    #[test]
    fn every_child_fits_the_host_rect() {
        let mut boxes = vec![PICTURE_RECT, NAME_RECT, LEVEL_RECT];
        for pos in [HP_GAUGE_POS, HGP_GAUGE_POS] {
            boxes.push((pos.0, pos.1, GAUGE_SIZE.0, GAUGE_SIZE.1));
        }
        for (x, y, w, h) in boxes {
            assert!(
                x + w <= PANEL_RECT.2,
                "rect {x},{y},{w},{h} overflows width"
            );
            assert!(
                y + h <= PANEL_RECT.3,
                "rect {x},{y},{w},{h} overflows height"
            );
        }
    }

    /// The two gauges are the same 112x8 art, and vanilla's own numbers put
    /// HGP only 6 units below HP — so the bars overlap by 2. Kept verbatim
    /// rather than "corrected" to a 8-unit pitch.
    #[test]
    fn the_two_gauges_keep_the_authored_overlap() {
        assert_eq!(HGP_GAUGE_POS.1 - HP_GAUGE_POS.1, 6.0);
        assert_eq!(GAUGE_SIZE, (112.0, 8.0));
        assert!(HGP_GAUGE_POS.1 - HP_GAUGE_POS.1 < GAUGE_SIZE.1);
    }
}
