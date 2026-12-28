//! The name of a part of the world, when the player comes into it
//! (`GDR_REGION_INFO_VIEW:CIFRegionView`): the name, a sentence about the part and
//! the levels of its monsters on a dark band. Fonts and colours are those of
//! `resinfo/ifregionview.txt`; where the lines stand and how the band comes and
//! goes the original has in code [F OpenVSRO, e404152d5]. In a fortress town its
//! third line names the guild that holds the fortress, and its master.

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use sro_ui::node::text_px;

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::FontAssets;
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::layer;
use crate::plugins::hud::minimap::MinimapDungeonContext;
use crate::plugins::hud::modal_dialog::plate_node;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::siege::{FortressHolders, Holder};
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientUiStrings, Tables};
use crate::plugins::world_origin::WorldOrigin;
use crate::util::region::{region_id, REGION_SIZE};

/// It comes and goes in half a second.
const FADE_SECONDS: f32 = 0.5;

/// The band, for as many seconds as it has been there.
#[derive(Component, Default)]
pub struct RegionBanner(f32);

/// The part of the world whose name came up last. Many regions are one part, and
/// the name comes with another part, not with every region. In a fortress town it
/// comes with another holder too, unlike in the original: the server may say who
/// holds the fortress only after the player has come into the town.
#[derive(Resource, Default)]
pub struct RegionBannerState(Option<(String, Option<Holder>)>);

/// Overworld region id for an SRO-space position. The gate is the 256x128
/// sector grid, so this only ever hands [`region_id`] an overworld pair.
pub fn overworld_region_id(sro_x: f32, sro_z: f32) -> Option<u16> {
    let xsec = (sro_x / REGION_SIZE).floor();
    let zsec = (sro_z / REGION_SIZE).floor();
    if !(0.0..=255.0).contains(&xsec) || !(0.0..=127.0).contains(&zsec) {
        return None;
    }
    Some(region_id(xsec as u8, zsec as u8))
}

#[allow(clippy::too_many_arguments)]
pub fn update_region_banner(
    config: Res<ClientConfig>,
    origin: Res<WorldOrigin>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    dungeon: Option<Res<MinimapDungeonContext>>,
    holders: Res<FortressHolders>,
    player: Query<&Transform, With<Player>>,
    cameras: Query<Entity, With<Camera2d>>,
    banners: Query<Entity, With<RegionBanner>>,
    mut state: ResMut<RegionBannerState>,
    mut commands: Commands,
) {
    if config.hud.region_banner_seconds <= 0.0 {
        return;
    }
    let region = match &dungeon {
        Some(ctx) => Some(ctx.region_id),
        None => player.single().ok().and_then(|tf| {
            let sro = origin.to_sro(tf.translation);
            overworld_region_id(-sro.x, sro.z)
        }),
    };
    let (Some(region), Some(camera)) = (region, cameras.iter().next()) else {
        return;
    };
    let title = tables.region_titles.of(region);
    let fortress = title.and_then(|(part, _)| tables.fortress_of_town(part));
    let holder = fortress.and_then(|fortress| holders.of(fortress.id));
    let now = title.map(|(part, _)| (part, holder));
    let last = state.0.as_ref();
    if last.map(|(part, holder)| (part.as_str(), holder.as_ref())) == now {
        return;
    }
    state.0 = now.map(|(part, holder)| (part.to_owned(), holder.cloned()));
    if let Some((_, lines)) = title {
        // WCAG: the band goes away, so the log has the name too.
        info!("entered region {region}: {}", lines[0]);
        for banner in &banners {
            commands.entity(banner).despawn();
        }
        let mut lines = lines.clone();
        if fortress.is_some() {
            lines[2] = holder_line(&tables.ui_strings, holder);
        }
        spawn_banner(&mut commands, camera, &asset_server, &fonts, &lines);
    }
}

/// Without a holder its places are empty, as in the original [F OpenVSRO, e404152d5].
fn holder_line(ui_strings: &ClientUiStrings, holder: Option<&Holder>) -> String {
    let (guild, master) = holder.map_or(("", ""), |held| (&held.guild, &held.master));
    ui_strings
        .get_or(
            "UIIT_MSG_FORTRESS_TOWN_GUILD_NAME",
            "Occupying Guild [%s-%s]",
        )
        .replacen("%s", guild, 1)
        .replacen("%s", master, 1)
}

fn spawn_banner(
    commands: &mut Commands,
    camera: Entity,
    asset_server: &AssetServer,
    fonts: &FontAssets,
    lines: &[String; 3],
) {
    let s = hud_scale();
    let band = Node {
        left: percent(50),
        margin: UiRect::left(px(-372.0 * s)),
        ..plate_node((0.0, 95.0, 744.0, 104.0))
    };
    let art = ImageNode {
        image: asset_server.load("media://interface/game/area_deco.ddj"),
        image_mode: NodeImageMode::Stretch,
        color: Color::WHITE.with_alpha(0.0),
        ..default()
    };
    // the name is written one and a half times as big as its font
    let looks = [
        ((0.0, 16.0, 744.0, 35.0), 1.5 * font_index_px(4)),
        ((29.0, 61.0, 691.0, 13.0), font_index_px(3)),
        ((158.0, 82.0, 427.0, 11.0), font_index_px(1)),
    ];
    let colors = [
        Color::srgb_u8(61, 253, 255),
        Color::WHITE,
        Color::srgb_u8(255, 255, 92),
    ];
    let weights = [FontWeight::BOLD, FontWeight::NORMAL, FontWeight::NORMAL];
    commands
        .spawn((
            RegionBanner::default(),
            Name::from("Region Banner"),
            band,
            art,
            layer::NOTICE,
            Pickable::IGNORE,
            UiTargetCamera(camera),
        ))
        .with_children(|band| {
            for (line, text) in lines.iter().enumerate() {
                let (rect, size) = looks[line];
                // a sentence longer than its box sticks out on both sides
                let place = Node {
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..plate_node(rect)
                };
                let words = (
                    Text(text.clone()),
                    TextFont {
                        font: fonts.nine.clone().into(),
                        font_size: FontSize::Px(text_px(size, s)),
                        weight: weights[line],
                        ..default()
                    },
                    TextColor(colors[line].with_alpha(0.0)),
                    TextShadow {
                        offset: Vec2::splat(s),
                        color: Color::BLACK.with_alpha(0.0),
                    },
                    TextLayout::no_wrap(),
                    Pickable::IGNORE,
                );
                band.spawn((place, Pickable::IGNORE)).with_child(words);
            }
        });
}

/// How much of the band there is to see `age` seconds after it came, `None` once
/// it is gone. The time it stays counts from its coming.
fn opacity(age: f32, stays: f32) -> Option<f32> {
    if age < stays {
        return Some((age / FADE_SECONDS).min(1.0));
    }
    let left = 1.0 - (age - stays) / FADE_SECONDS;
    (left > 0.0).then_some(left)
}

pub fn fade_region_banner(
    time: Res<Time>,
    config: Res<ClientConfig>,
    mut banners: Query<(Entity, &mut RegionBanner, &mut ImageNode)>,
    children: Query<&Children>,
    mut words: Query<(&mut TextColor, &mut TextShadow)>,
    mut commands: Commands,
) {
    for (banner, mut age, mut art) in &mut banners {
        age.0 += time.delta_secs();
        let Some(opacity) = opacity(age.0, config.hud.region_banner_seconds) else {
            commands.entity(banner).despawn();
            continue;
        };
        art.color.set_alpha(opacity);
        for part in children.iter_descendants(banner) {
            if let Ok((mut color, mut shadow)) = words.get_mut(part) {
                color.0.set_alpha(opacity);
                shadow.color.set_alpha(opacity);
            }
        }
    }
}

pub fn cleanup_region_banner(
    mut commands: Commands,
    banners: Query<Entity, With<RegionBanner>>,
    mut state: ResMut<RegionBannerState>,
) {
    for banner in banners.iter() {
        commands.entity(banner).despawn();
    }
    *state = RegionBannerState::default();
}

#[cfg(test)]
mod test {
    use bevy::ui::UiGlobalTransform;

    use sro_textdata::Table;

    use super::*;
    use crate::assets::textdata::regiontitles::RegionTitles;
    use crate::assets::textdata::siegefortressreward::FortressRewardTable;
    use crate::plugins::config::tests::example_config;
    use crate::plugins::hud::window_smoke::layout_app;

    const REGIONS: &str = "1\t1\tRN_CITY\t\n1\t2\tRN_CITY\t\n1\t3\tRN_WOOD\t\n1\t4\txxx\t\n";

    /// The fortress 6 is that of the town RN_CITY.
    const FORTRESS: &str = "1\t6\tFORTRESS_A\t\tSN_A\tGATE\t0\t0\t0\t0\t0\t0\t\t\n";
    const REWARD: &str = "1\tFORTRESS_A\tRN_CITY\t168\t91\t3\t15\n";

    fn stand_in(app: &mut App, region_id: u16) -> Vec<Entity> {
        app.insert_resource(MinimapDungeonContext {
            region_id,
            floor: String::new(),
            group: None,
            floor_number: None,
        });
        app.update();
        let mut banners = app
            .world_mut()
            .query_filtered::<Entity, With<RegionBanner>>();
        banners.iter(app.world()).collect()
    }

    fn app() -> App {
        let (mut app, _) = layout_app(UVec2::new(1600, 900));
        let row = |key: &str| format!("1\t{key}\t\t\t\t\t\t\t\t{key}\n");
        let texts = ["RN_CITY_01", "RN_CITY_02", "RN_CITY_03", "RN_WOOD_01"].map(row);
        let region_titles = RegionTitles::parse(REGIONS, &texts.concat()).unwrap();
        app.insert_resource(example_config())
            .init_resource::<WorldOrigin>()
            .init_resource::<RegionBannerState>()
            .init_resource::<FortressHolders>()
            .insert_resource(Tables {
                region_titles,
                fortresses: Table::parse(FORTRESS).unwrap(),
                fortress_rewards: FortressRewardTable::parse(REWARD).unwrap(),
                ..default()
            })
            .insert_resource(FontAssets {
                one: default(),
                two: default(),
                three: default(),
                nine: default(),
            })
            .add_systems(Update, update_region_banner);
        app
    }

    /// The name comes with another part of the world, and again on the way back
    /// from a region that is in none.
    #[test]
    fn the_name_comes_with_the_part_not_with_the_region() {
        let mut app = app();
        let city = stand_in(&mut app, 1);
        assert_eq!(city.len(), 1);
        assert_eq!(stand_in(&mut app, 2), city, "the same part");
        let wood = stand_in(&mut app, 3);
        assert!(wood.len() == 1 && wood != city, "another part");
        assert_eq!(stand_in(&mut app, 4), wood, "no part has no name");
        assert_ne!(stand_in(&mut app, 3), wood, "back in the wood");
    }

    /// Who holds it may be heard after the name of the town came up.
    #[test]
    fn in_a_fortress_town_the_third_line_names_who_holds_the_fortress() {
        let mut app = app();
        let third_line = |app: &App, banner: Entity| {
            let child = |of, place: usize| app.world().get::<Children>(of).unwrap()[place];
            let words = child(child(banner, 2), 0);
            app.world().get::<Text>(words).unwrap().0.clone()
        };
        let nobodys = stand_in(&mut app, 1);
        assert_eq!(third_line(&app, nobodys[0]), "Occupying Guild [-]");
        app.insert_resource(FortressHolders::with(6, "Reds", "Hero"));
        let reds = stand_in(&mut app, 1);
        assert_eq!(reds.len(), 1);
        assert_eq!(third_line(&app, reds[0]), "Occupying Guild [Reds-Hero]");
        assert_eq!(stand_in(&mut app, 2), reds, "the same town and guild");
        let wood = stand_in(&mut app, 3);
        assert_eq!(third_line(&app, wood[0]), "", "no fortress");
    }

    #[test]
    fn the_lines_stand_where_the_original_has_them() {
        let mut app = app();
        let banner = stand_in(&mut app, 1)[0];
        let world = app.world();
        let middle = |entity| world.get::<UiGlobalTransform>(entity).unwrap().translation;
        let s = hud_scale();
        assert!(middle(banner).distance(Vec2::new(800.0, 147.0 * s)) < 1.0);
        let lines = world.get::<Children>(banner).unwrap();
        for (line, (x, y)) in lines
            .iter()
            .zip([(0.0, 128.5), (2.5, 162.5), (-0.5, 182.5)])
        {
            let words = world.get::<Children>(line).unwrap()[0];
            let want = Vec2::new(800.0 + x * s, y * s);
            assert!(middle(words).distance(want) < 1.5, "{:?}", middle(words));
        }
    }

    #[test]
    fn it_comes_and_goes_in_half_a_second() {
        let seen = [0.0, 0.25, 0.5, 2.9, 3.25, 3.5].map(|age| opacity(age, 3.0));
        let want = [Some(0.0), Some(0.5), Some(1.0), Some(1.0), Some(0.5), None];
        assert_eq!(seen, want);
    }

    /// Region-change detection: the id must pack the way `util::region`
    /// decodes it, or the banner would look up the wrong zone name.
    #[test]
    fn region_id_packs_the_sector_grid() {
        use crate::util::region::RegionIdExt;

        // Jangan is region 25000 = sector (168, 97) — the doc's worked example.
        let id = overworld_region_id(168.0 * REGION_SIZE + 1.0, 97.0 * REGION_SIZE + 1.0);
        assert_eq!(id, Some(25000));
        assert_eq!(25000u16.to_x_z(), (168, 97));
        // Crossing a border changes the id; staying inside one does not.
        assert_eq!(
            overworld_region_id(168.0 * REGION_SIZE, 97.0 * REGION_SIZE),
            overworld_region_id(169.0 * REGION_SIZE - 1.0, 97.0 * REGION_SIZE)
        );
        assert_ne!(
            overworld_region_id(168.0 * REGION_SIZE, 97.0 * REGION_SIZE),
            overworld_region_id(169.0 * REGION_SIZE, 97.0 * REGION_SIZE)
        );
        // Off-grid positions announce nothing; bit 15 is the dungeon flag and
        // must never be produced by overworld math.
        assert_eq!(overworld_region_id(-1.0, 0.0), None);
        assert_eq!(overworld_region_id(0.0, 128.0 * REGION_SIZE), None);
    }
}

/// Self-registration for the zone-entry region banner (#347) (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct RegionBannerPlugin;

impl Plugin for RegionBannerPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.init_resource::<RegionBannerState>()
            .add_systems(OnExit(SceneState::GameWorld), cleanup_region_banner)
            // live game world only — it announces a region change, which the
            // offline scenes never make (#347)
            .add_systems(
                Update,
                (update_region_banner, fade_region_banner).run_if(in_state(SceneState::GameWorld)),
            );
    }
}
