//! Free-PvP panel — `res_ui/frpvp.2dt`, root `CNIFFreeBattlePvp` id 187.
//! Doc: `docs/re/ui/frpvp-window.md`.
//!
//! It only shows and is clicked: the cape the player wears is its [`WornCape`],
//! and `plugins/capes.rs` carries out a [`CapeOrder`]. The action "Free PvP"
//! opens and closes it, and who comes into the world with a cape finds it open.
//! Closing it takes no cape off [F OpenVSRO, e404152d5].
//!
//! Idea: this is the tree's **first real `JMXV2DT` consumer**. Every other
//! 4th-generation window we ship transcribes its descriptor into Rust constants;
//! this one loads `res_ui/frpvp.2dt` through the asset server and builds the
//! panel out of the entries it finds, so the layout stays the data's. That is
//! the reusable half of this change — the arena, open-market and reputation
//! windows then cost only their own semantics.
//!
//! Two things the descriptor does not say in its record order, and which this
//! module therefore takes from the data rather than from the file layout:
//!
//! * **Rows are ordered by `y`, never by record index or `Id`.** The five cape
//!   icons are records 11, 13, 12, 14, 15 but run red(111) / gray(141) /
//!   blue(172) / white(202) / yellow(232) down the panel — sorting by index puts
//!   blue above gray (doc §3a, the `targetmenu.2dt` trap).
//! * **A row's cape comes from its art**, `frpvp_{red,gray,blue,white,yellow}`,
//!   not from its position in the file.
//!
//! The authored origin `817,76` is a point of the original's 1024x768 canvas. The
//! original does not leave the panel there, it puts it beside the minimap,
//! measured from the right edge of the screen ([`RIGHT_MARGIN`]). Everything
//! inside stays as authored, panel-local.
//!
//! Stated deviations (ADR 0009):
//!
//! * **Button state art (`_focus/_press/_disable`) is resolved by suffix**, not
//!   by four hardcoded paths — the descriptor names only the base art, and the
//!   original resolves the states by the same convention (doc §3c).
//! * **The rows and the button have no tooltip.** The original explains each cape
//!   in one; this HUD has none for plain text yet.

use crate::plugins::hud::art::art_path;
use crate::plugins::hud::layer;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, UiTargetCamera};
use bevy::ui_widgets::{Activate, Button};
use packets::agent::cape::Cape;

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::twodt::{EntryExt, Jmxv2dtType, TwoDtAsset, TwoDtExt, JMXV2DT};
use crate::assets::FontAssets;
use crate::plugins::capes::{CapeOrder, CapeWish, WornCape};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::net::entities::NetworkId;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The descriptor, as the exe spells it (`FUN_00786f30`'s
/// `res_ui\<file>.2dt` literal).
const DESCRIPTOR: &str = "media://res_ui/frpvp.2dt";
/// A descriptor cannot name a font (`docs/formats/newinterface-2dt.md`, "No font field").
const CAPTION_FONT: f32 = font_index_px(0);

/// From the right edge of the screen to the left side of the panel, and from the
/// top of the screen to its top [F OpenVSRO, e404152d5].
const RIGHT_MARGIN: f32 = 207.0;
const TOP: f32 = 77.0;

/// The cape of a row, by its icon's `Background` whatever its record index:
/// `interface\frpvp\frpvp_gray.ddj` is gray even if it is record 13.
fn cape_of(background: &str) -> Option<Cape> {
    let lowered = background.to_ascii_lowercase().replace('\\', "/");
    match lowered.rsplit('/').next()?.trim_end_matches(".ddj") {
        "frpvp_red" => Some(Cape::Red),
        "frpvp_gray" => Some(Cape::Gray),
        "frpvp_blue" => Some(Cape::Blue),
        "frpvp_white" => Some(Cape::White),
        "frpvp_yellow" => Some(Cape::Yellow),
        _ => None,
    }
}

#[derive(Resource, Default)]
pub struct FreePvpState {
    pub open: bool,
    /// The button in the header has folded the rows and the lower button away.
    folded: bool,
}

#[derive(Resource)]
struct FreePvpDescriptor(Handle<TwoDtAsset>);

#[derive(Component)]
pub struct FreePvpPanel;

#[derive(Component)]
struct FreePvpBody;

#[derive(Component, Clone, Copy)]
struct FreePvpRow(Cape);

#[derive(Component)]
struct FreePvpCollapse;

/// The rows of a `frpvp.2dt`-shaped descriptor, top to bottom.
///
/// Sorted by `y` and keyed by art, because the record order is neither
/// (doc §3a). Returns the cape, its icon rect and the icon's art path.
fn rows(descriptor: &JMXV2DT) -> Vec<(Cape, Rect, String)> {
    let mut rows: Vec<(Cape, Rect, String)> = descriptor
        .entries()
        .iter()
        .filter_map(|entry| {
            let cape = cape_of(entry.background())?;
            Some((
                cape,
                descriptor.local_rect(entry),
                art_path(entry.background()),
            ))
        })
        .collect();
    rows.sort_by(|a, b| a.1.min.y.total_cmp(&b.1.min.y));
    rows
}

/// The check boxes (`CNIFCheckBox`), top to bottom — one per row.
fn check_boxes(descriptor: &JMXV2DT) -> Vec<Rect> {
    let mut boxes: Vec<Rect> = descriptor
        .entries()
        .iter()
        .filter(|entry| entry.ni_type() == Some(Jmxv2dtType::CNIFCheckBox))
        .map(|entry| descriptor.local_rect(entry))
        .collect();
    boxes.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    boxes
}

fn load_descriptor(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.insert_resource(FreePvpDescriptor(asset_server.load(DESCRIPTOR)));
}

/// Who comes into the world with a cape finds the panel open.
fn open_for_a_cape(
    arrived: Query<(), (With<Player>, With<WornCape>, Changed<NetworkId>)>,
    mut state: ResMut<FreePvpState>,
) {
    if !arrived.is_empty() {
        state.open = true;
    }
}

/// Build (or rebuild) the panel from the descriptor whenever what it shows or
/// the asset changes. Without the descriptor there is no panel — the layout is the
/// data's, and we do not carry a transcribed fallback of it.
#[allow(clippy::too_many_arguments)]
fn rebuild_free_pvp_panel(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    fonts: Res<FontAssets>,
    tables: Res<Tables>,
    descriptors: Res<Assets<TwoDtAsset>>,
    handle: Option<Res<FreePvpDescriptor>>,
    state: Res<FreePvpState>,
    wish: Res<CapeWish>,
    player: Query<&WornCape, With<Player>>,
    mut ticked: Local<Option<Cape>>,
    panels: Query<Entity, With<FreePvpPanel>>,
    cameras: Query<Entity, With<Camera2d>>,
) {
    let ui_strings = &tables.ui_strings;
    let worn = player.single().ok().map(|worn| worn.0);
    let tick = worn.filter(|_| !wish.locked);
    let changed = state.is_changed() || wish.is_changed() || descriptors.is_changed();
    if !changed && *ticked == tick {
        return;
    }
    *ticked = tick;
    for panel in panels.iter() {
        commands.entity(panel).despawn();
    }
    if !state.open {
        return;
    }
    let (Some(handle), Ok(camera)) = (handle, cameras.single()) else {
        return;
    };
    let Some(descriptor) = descriptors.get(&handle.0) else {
        return;
    };
    let Some(root) = descriptor.root() else {
        return;
    };
    let s = hud_scale();
    let size = root.rect().size();

    let node = |rect: Rect| Node {
        position_type: PositionType::Absolute,
        left: Val::Px(rect.min.x * s),
        top: Val::Px(rect.min.y * s),
        width: Val::Px(rect.width() * s),
        height: Val::Px(rect.height() * s),
        ..default()
    };
    let image = |path: &str| ImageNode {
        image: asset_server.load(path.to_string()),
        image_mode: NodeImageMode::Stretch,
        ..default()
    };

    let panel = commands
        .spawn((
            FreePvpPanel,
            Name::from("Free PvP Panel"),
            Node {
                left: Val::Auto,
                right: Val::Px((RIGHT_MARGIN - size.x) * s),
                ..node(Rect::new(0.0, TOP, size.x, TOP + size.y))
            },
            layer::STANDING,
            UiTargetCamera(camera),
        ))
        .id();

    // Header: the frame art and the collapse button, both direct children of
    // the root in the descriptor.
    for entry in descriptor.children_of(root.id()) {
        if entry.background().is_empty() {
            continue;
        }
        let rect = descriptor.local_rect(entry);
        let art = image(&art_path(entry.background()));
        if entry.ni_type() == Some(Jmxv2dtType::CNIFButton) {
            commands
                .spawn((FreePvpCollapse, Button, node(rect), art, ChildOf(panel)))
                .observe(|_: On<Activate>, mut state: ResMut<FreePvpState>| {
                    state.folded = !state.folded;
                });
        } else {
            commands
                .entity(panel)
                .with_child((node(rect), art, Pickable::IGNORE));
        }
    }

    if state.folded {
        return;
    }

    // Body: the slot subtree — the bottom frame, the five rows and the cancel
    // button. Its entries are absolute like every other rect, so they need no
    // second origin.
    let body = commands
        .spawn((
            FreePvpBody,
            Node {
                position_type: PositionType::Absolute,
                ..default()
            },
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(panel).add_child(body);

    let Some(slot) = descriptor.entry_by_name("CNIFFreeBattlePvpSlot") else {
        return;
    };
    for entry in descriptor.children_of(slot.id()) {
        let rect = descriptor.local_rect(entry);
        match entry.ni_type() {
            Some(Jmxv2dtType::CNIFStatic) if !entry.background().is_empty() => {
                commands.entity(body).with_child((
                    node(rect),
                    image(&art_path(entry.background())),
                    Pickable::IGNORE,
                ));
            }
            Some(Jmxv2dtType::CNIFButton) => {
                let caption = ui_strings.get_or(entry.text(), "Cancel").to_string();
                commands
                    .spawn((
                        Button,
                        node(rect),
                        image(&art_path(entry.background())),
                        ChildOf(body),
                        children![(
                            Node {
                                width: Val::Percent(100.0),
                                height: Val::Percent(100.0),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                ..default()
                            },
                            Pickable::IGNORE,
                            children![(
                                Text::new(caption),
                                TextFont {
                                    font: fonts.nine.clone().into(),
                                    font_size: FontSize::Px(text_px(CAPTION_FONT, s)),
                                    ..default()
                                },
                                TextColor(entry.color()),
                            )],
                        )],
                    ))
                    .observe(|_: On<Activate>, mut orders: MessageWriter<CapeOrder>| {
                        orders.write(CapeOrder(None));
                    });
            }
            _ => {}
        }
    }

    // The rows: a check box per row (sorted by y, like the icons) and the icon
    // it belongs to.
    let boxes = check_boxes(descriptor);
    for (index, (cape, icon_rect, icon_art)) in rows(descriptor).into_iter().enumerate() {
        if let Some(box_rect) = boxes.get(index) {
            // The descriptor names only `com_radiobutton_on.ddj`; there is no
            // authored "off" art, so an unpicked row draws no glyph rather than
            // a guessed one. The hit rect is there either way.
            let mut row = commands.spawn((FreePvpRow(cape), Button, node(*box_rect)));
            if wish.locked {
                row.insert(InteractionDisabled);
            }
            if tick == Some(cape) {
                row.insert(image("media://interface/ifcommon/com_radiobutton_on.ddj"));
            }
            row.observe(
                |activate: On<Activate>,
                 rows: Query<&FreePvpRow>,
                 mut orders: MessageWriter<CapeOrder>| {
                    if let Ok(row) = rows.get(activate.entity) {
                        orders.write(CapeOrder(Some(row.0)));
                    }
                },
            );
            let row = row.id();
            commands.entity(body).add_child(row);
        }
        commands
            .entity(body)
            .with_child((node(icon_rect), image(&icon_art), Pickable::IGNORE));
    }
}

fn cleanup_free_pvp_panel(
    mut commands: Commands,
    panels: Query<Entity, With<FreePvpPanel>>,
    mut state: ResMut<FreePvpState>,
) {
    for panel in panels.iter() {
        commands.entity(panel).despawn();
    }
    *state = FreePvpState::default();
}

pub struct FreePvpPlugin;

impl Plugin for FreePvpPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FreePvpState>()
            .add_systems(OnEnter(SceneState::GameWorld), load_descriptor)
            .add_systems(OnExit(SceneState::GameWorld), cleanup_free_pvp_panel)
            .add_systems(
                Update,
                (open_for_a_cape, rebuild_free_pvp_panel)
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::twodt::testing::{record, window};
    use crate::plugins::hud::window_smoke::hud_app;

    /// A row's cape is read from its art, which is what makes the record order
    /// (11, 13, 12, 14, 15) harmless.
    #[test]
    fn a_row_takes_its_cape_from_its_art() {
        for (art, cape) in [
            ("frpvp\\frpvp_gray.ddj", Some(Cape::Gray)),
            // the descriptor's own casing and separators vary; both are accepted
            ("FRPVP\\FRPVP_BLUE.DDJ", Some(Cape::Blue)),
            ("interface/frpvp/frpvp_yellow.ddj", Some(Cape::Yellow)),
            // the panel's other arts are not rows
            ("frpvp\\frpvp_frame01.ddj", None),
            ("", None),
        ] {
            assert_eq!(cape_of(art), cape, "{art}");
        }
    }

    /// The panel, open, as a file of these records lays it out.
    fn app_with(records: &[[u8; 976]]) -> App {
        let mut app = hud_app();
        let handle = app.world().resource::<FreePvpDescriptor>().0.clone();
        app.world_mut()
            .resource_mut::<Assets<TwoDtAsset>>()
            .insert(&handle, window(records))
            .expect("the handle is alive");
        app.world_mut().resource_mut::<FreePvpState>().open = true;
        app.update();
        app
    }

    /// The button in the header folds the panel and unfolds it again.
    #[test]
    fn the_header_button_folds_the_panel() {
        let mut app = app_with(&[
            record(Jmxv2dtType::CNIFWnd, 1, 0, [0, 0, 80, 32], ""),
            record(Jmxv2dtType::CNIFButton, 2, 1, [2, 14, 76, 16], "button.ddj"),
        ]);
        let mut buttons = app
            .world_mut()
            .query_filtered::<Entity, With<FreePvpCollapse>>();
        for folded in [true, false] {
            let entity = buttons.single(app.world()).expect("one button");
            app.world_mut().trigger(Activate { entity });
            assert_eq!(app.world().resource::<FreePvpState>().folded, folded);
            app.update();
        }
    }

    /// A click on a row orders its cape, and no row takes one until the server
    /// has answered.
    #[test]
    fn a_row_orders_its_cape() {
        let mut slot = record(Jmxv2dtType::CNIFWnd, 2, 1, [0, 32, 80, 200], "");
        let name = b"CNIFFreeBattlePvpSlot";
        slot[..name.len()].copy_from_slice(name);
        let icon = "frpvp\\frpvp_blue.ddj";
        let mut app = app_with(&[
            record(Jmxv2dtType::CNIFWnd, 1, 0, [0, 0, 80, 232], ""),
            slot,
            record(Jmxv2dtType::CNIFStatic, 3, 2, [30, 40, 32, 32], icon),
            record(Jmxv2dtType::CNIFCheckBox, 4, 2, [2, 48, 16, 16], ""),
        ]);
        let mut rows = app
            .world_mut()
            .query_filtered::<(Entity, Has<InteractionDisabled>), With<FreePvpRow>>();
        let (entity, locked) = rows.single(app.world()).expect("one row");
        assert!(!locked);
        app.world_mut().trigger(Activate { entity });
        let mut orders = app.world_mut().resource_mut::<Messages<CapeOrder>>();
        let orders: Vec<_> = orders.drain().collect();
        assert_eq!(orders, [CapeOrder(Some(Cape::Blue))]);

        app.world_mut().resource_mut::<CapeWish>().locked = true;
        app.update();
        let (_, locked) = rows.single(app.world()).expect("one row");
        assert!(locked);
    }
}
