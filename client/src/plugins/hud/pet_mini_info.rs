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
use crate::plugins::hud::game_window::{abs_node, text_line};
use crate::plugins::hud::gauge::{gauge_art_node, gauge_crop_node, gauge_fill_width};
use crate::plugins::hud::player_mini_info::PlayerMiniInfoRoot;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::entities::{EntityVitals, NetworkEntities};
use crate::plugins::textdata::Tables;

// --- Layout constants -------------------------------------------------------

/// `GDR_PMI_PET_MINI_INFO` `Rect="53,55,154,40"`, parent-panel-local.
const PANEL_RECT: (f32, f32, f32, f32) = (53.0, 55.0, 154.0, 40.0);
/// The same block's UVs on the 1024x512 `window_all.ddj` atlas, in pixels.
const PANEL_ATLAS_RECT: (f32, f32, f32, f32) = (867.0, 71.0, 154.0, 40.0);
const WINDOW_ATLAS: &str = "media://interface/ifcommon/window_all.ddj";

/// `GDR_PET_MINI_PICTURE:CIFStaticWithPictureClip` `4,4,32,32`.
const PICTURE_RECT: (f32, f32, f32, f32) = (4.0, 4.0, 32.0, 32.0);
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
/// `GDR_PET_MINI_EFFECT_HP:CIFStatic` `42,24,107,32` — the animated low-HP
/// caution overlay. Not spawned: the *trigger* now exists (HP is live), but
/// the animation itself is not transcribed yet.
/// `GDR_PET_MINI_BUFF:CIFBuffViewer` `32,39,0,0` is left out for the original
/// reason — buff data for a COS has no wire.
const _UNBUILT: [&str; 2] = ["GDR_PET_MINI_EFFECT_HP", "GDR_PET_MINI_BUFF"];

/// The level reads as this row of `textuisystem`, `Lv %d` [V PK2], with the pet's level for the
/// number [F OpenVSRO, e404152d5: CIFPetMiniInfo::BindPet].
const LEVEL_FORMAT: &str = "UIIT_STT_LV_LEVEL";

const NAME_COLOR: Color = Color::srgb(0.92, 0.92, 0.92);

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
                    pet.spawn((
                        PetMiniInfoPicture,
                        abs_node(PICTURE_RECT, s),
                        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45)),
                        Pickable::IGNORE,
                    ));
                    pet.spawn((
                        PetMiniInfoName,
                        Text::new(""),
                        TextColor(NAME_COLOR),
                        text_line(&fonts, 0, Justify::Left, NAME_RECT),
                    ));
                    // `GDR_PET_MINI_TXT_LEVEL` — the pet's own level off
                    // 0x30C8's growth block, which only the attack pet carries.
                    pet.spawn((
                        PetMiniInfoLevel,
                        Text::new(""),
                        TextColor(NAME_COLOR),
                        text_line(&fonts, 0, Justify::Right, LEVEL_RECT),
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
                });
        });
    }
}

/// Mirror the summoned pet onto the panel: visibility, name, and both gauges.
///
/// HP runs every frame rather than on `CosState` change, because it tracks the
/// entity's own vitals — which move without any COS packet arriving.
#[allow(clippy::type_complexity)]
pub fn refresh_pet_mini_info(
    cos: Res<CosState>,
    list: Res<ActiveCosList>,
    index: Res<NetworkEntities>,
    vitals: Query<&EntityVitals>,
    tables: Res<Tables>,
    mut roots: Query<&mut Visibility, With<PetMiniInfoRoot>>,
    mut names: Query<&mut Text, (With<PetMiniInfoName>, Without<PetMiniInfoLevel>)>,
    mut levels: Query<&mut Text, (With<PetMiniInfoLevel>, Without<PetMiniInfoName>)>,
    mut hgp_fills: Query<&mut Node, (With<PetMiniInfoHgpFill>, Without<PetMiniInfoHpFill>)>,
    mut hp_fills: Query<&mut Node, (With<PetMiniInfoHpFill>, Without<PetMiniInfoHgpFill>)>,
) {
    let ui_strings = &tables.ui_strings;
    let summoned = attack_pet(&cos);
    let track = GAUGE_SIZE.0 * hud_scale();

    // HP first: it is the half that must not wait for a COS packet.
    let hp_fraction = summoned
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
    for mut node in hp_fills.iter_mut() {
        let width = gauge_fill_width(hp_fraction.clamp(0.0, 1.0), track);
        if node.width != width {
            node.width = width;
        }
    }

    if !cos.is_changed() {
        return;
    }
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
        node.width = gauge_fill_width(fraction, track);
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
    for well in wells.iter() {
        let mut well = commands.entity(well);
        match &icon {
            Some(path) => well.insert(ImageNode::new(asset_server.load(path.clone()))),
            None => well.remove::<ImageNode>(),
        };
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::textdata::ClientUiStrings;
    use packets::agent::pet::{CosBody, CosGrowth};

    /// A summoned pet, shaped like the captured Grey Wolf (`hud::cos::info`'s own fixture); only
    /// a growth pet carries a level.
    fn pet(unique_id: u32, kind: CosKind, level: Option<u8>) -> Cos {
        Cos {
            unique_id,
            ref_obj_id: 6106,
            kind,
            body: CosBody {
                hp: 360,
                unk_b: 0,
                growth: level.map(|level| CosGrowth {
                    exp: 0,
                    level,
                    hgp: 9492,
                }),
                unk_f: Some(0),
                name: Some(String::new()),
                inventory_size: 0,
                items: Vec::new(),
                unk_g: None,
                unk_h: None,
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
