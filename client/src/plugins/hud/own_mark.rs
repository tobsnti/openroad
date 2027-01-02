//! A mark of the player's own: a right click on the world map puts a flag there, another one on
//! the flag takes it away. The original has no such thing (`hud.own_mark`).
//!
//! Idea: the mark is a place in the settings, one for each character, so it is there again after
//! a teleport and after a restart. The signs on the maps are made from it in every frame, as in
//! `hud::marked`, for the world map is built anew with each change of it. Others get a place as
//! the two numbers of the readout: `/mark` writes them into the chat input, and a click on such
//! numbers in the chat (`chat::links`) puts the own mark there.

use std::collections::HashMap;

use bevy::ecs::system::SystemParam;
use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::UiGlobalTransform;
use sro_ui::screen::UiScreen;
use sro_ui::tooltip::{Tooltip, TooltipSource};
use sro_ui::windows::WindowLook;

use crate::core::chat::{Case, ChatAppExt, ChatCommand, ChatCommandUsed};
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::chat::input::{handle_chat_enter, prefill_input};
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::hud::chat::ui::ChatInputBox;
use crate::plugins::hud::layer;
use crate::plugins::hud::minimap::{MinimapDungeonContext, MinimapMarkerLayer, MinimapState};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::world_map::model::player_global_xz;
use crate::plugins::hud::world_map::ui::{map_sign, on_map, sync_world_map_window, WmCanvas};
use crate::plugins::player::Player;
use crate::plugins::settings::options::{GameOptions, MapMark};
use crate::plugins::textdata::Tables;
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::SceneState;
use crate::util::region::{displayed_coords, from_displayed, world_to_du, WORLD_UNITS_PER_DU};

/// **Ours**: none of the signs of the maps has this colour.
pub const MARK_COLOR: Color = Color::srgb(0.25, 0.95, 0.9);
/// How wide and high a sign is, in window units. Ours, a little less than the signs of the quests.
const SIDE: f32 = 14.0;
/// Nearer than this the player has arrived, and the minimap shows no sign. In the units of the
/// readout: at the usual zoom the map reaches about 24 of them, so the flag is seen on the last
/// stretch.
const ARRIVED: f32 = 8.0;

const MARK_COMMAND: ChatCommand = ChatCommand {
    words: &["/mark"],
    case: Case::Any,
};

impl MapMark {
    /// The two numbers that the readout of the minimap shows there.
    fn shown(&self) -> (i32, i32) {
        let (x, y) = match self.dungeon {
            Some(_) => world_to_du(self.x, self.z),
            None => displayed_coords(self.x, self.z),
        };
        (x.round() as i32, y.round() as i32)
    }

    /// The place where the readout shows these numbers. They do not say which dungeon is meant:
    /// it is the one the reader is in.
    pub fn from_shown((x, y): (i32, i32), dungeon: Option<u16>) -> Self {
        let (x, y) = (x as f32, y as f32);
        let (x, z) = match dungeon {
            Some(_) => (x * WORLD_UNITS_PER_DU, y * WORLD_UNITS_PER_DU),
            None => from_displayed(x, y),
        };
        Self { x, z, dungeon }
    }

    /// As others read it in the chat.
    fn text(&self) -> String {
        let (x, y) = self.shown();
        format!("({x}, {y})")
    }
}

/// The mark of the character that is played.
#[derive(SystemParam)]
pub struct OwnMark<'w> {
    config: Res<'w, ClientConfig>,
    options: ResMut<'w, GameOptions>,
    vitals: Res<'w, PlayerVitals>,
}

impl OwnMark<'_> {
    fn get(&self) -> Option<MapMark> {
        let mark = self.options.marks.get(&self.vitals.name).copied();
        mark.filter(|_| self.config.hud.own_mark)
    }

    pub fn set(&mut self, mark: Option<MapMark>) {
        if !self.config.hud.own_mark || self.vitals.name.is_empty() {
            return;
        }
        let name = self.vitals.name.clone();
        match mark {
            Some(mark) => self.options.marks.insert(name, mark),
            None => self.options.marks.remove(&name),
        };
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MarkSign {
    Flag,
    /// At the rim of the minimap, pointing there.
    Arrow,
}

pub struct OwnMarkPlugin;

impl Plugin for OwnMarkPlugin {
    fn build(&self, app: &mut App) {
        app.add_chat_command(MARK_COMMAND).add_systems(
            Update,
            (
                draw_own_mark.after(sync_world_map_window),
                // The frame after the command: that of the command empties the input.
                write_the_place.before(handle_chat_enter),
            )
                .run_if(in_state(SceneState::GameWorld)),
        );
    }
}

/// A right click on the world map.
pub fn plant(
    mut click: On<PointerClick>,
    canvases: Query<(&WmCanvas, &ComputedNode, &UiGlobalTransform)>,
    tables: Res<Tables>,
    screen: UiScreen,
    mut mark: OwnMark,
) {
    if click.button != PointerButton::Secondary {
        return;
    }
    click.propagate(false);
    let (Ok((canvas, node, place)), Some(pointer), Some(maps)) =
        (canvases.single(), screen.cursor(), tables.world_map.table())
    else {
        return;
    };
    let scale = node.inverse_scale_factor();
    let corner = (place.translation - node.size() / 2.0) * scale;
    let share = (pointer - corner) / (node.size() * scale);
    if let Some((x, z)) = canvas.place(maps, share) {
        let dungeon = canvas.dungeon();
        mark.set(Some(MapMark { x, z, dungeon }));
    }
}

/// A right click on a sign of the mark.
fn take_away(mut click: On<PointerClick>, mut mark: OwnMark) {
    if click.button == PointerButton::Secondary {
        click.propagate(false);
        mark.set(None);
    }
}

fn draw_own_mark(
    mark: OwnMark,
    player: Query<&Transform, With<Player>>,
    origin: Res<WorldOrigin>,
    dungeon: Option<Res<MinimapDungeonContext>>,
    tables: Res<Tables>,
    look: Res<WindowLook>,
    minimap: Res<MinimapState>,
    minimaps: Query<Entity, With<MinimapMarkerLayer>>,
    world_maps: Query<(Entity, &WmCanvas)>,
    mut signs: Query<(
        Entity,
        &MarkSign,
        &ChildOf,
        &mut Node,
        &mut UiTransform,
        &mut TooltipSource,
    )>,
    mut commands: Commands,
) {
    let side = SIDE * look.scale;
    let mut wanted = HashMap::new();
    if let (Some(mark), Ok(player)) = (mark.get(), player.single()) {
        let away = Vec2::new(mark.x, mark.z) - Vec2::from(player_global_xz(&origin, player));
        let is_here = mark.dungeon == dungeon.map(|dungeon| dungeon.region_id);
        let distance = is_here.then(|| away.length() / WORLD_UNITS_PER_DU);
        let says = match distance {
            Some(distance) => format!("Your mark {}\n{distance:.0} away", mark.text()),
            None => format!("Your mark {}", mark.text()),
        };
        let tip = TooltipSource(Tooltip::plain(says));
        if distance.is_some_and(|distance| distance >= ARRIVED) {
            for map in &minimaps {
                // The flag stands above its place and must not reach over the ring.
                let (sign, at, turn) = if minimap.reaches(away, SIDE * 1.5) {
                    let at = minimap.sign_place(away, SIDE);
                    (MarkSign::Flag, flag(at, side), Rot2::IDENTITY)
                } else {
                    // from far beyond the rim, so that it is always at the rim
                    let at = minimap.sign_place(away * 1000.0, SIDE);
                    let turn = Rot2::radians(away.x.atan2(away.y));
                    (MarkSign::Arrow, map_sign(at, side), turn)
                };
                let now = (at, UiTransform::from_rotation(turn), tip.clone());
                wanted.insert((map, sign), now);
            }
        }
        for (map, canvas) in world_maps
            .iter()
            .filter(|it| it.1.dungeon() == mark.dungeon)
        {
            let maps = tables.world_map.table();
            let share = maps.and_then(|maps| canvas.share(maps, (mark.x, mark.z)));
            if let Some((true, at)) = share {
                let at = flag(on_map(at, Vec2::ONE), side);
                let now = (at, UiTransform::default(), tip.clone());
                wanted.insert((map, MarkSign::Flag), now);
            }
        }
    }
    for (entity, sign, map, mut node, mut turn, mut tip) in &mut signs {
        let Some(now) = wanted.remove(&(map.parent(), *sign)) else {
            commands.entity(entity).despawn();
            continue;
        };
        node.set_if_neq(now.0);
        turn.set_if_neq(now.1);
        tip.set_if_neq(now.2);
    }
    for ((map, sign), now) in wanted {
        let mut drawn = commands.spawn((sign, now, ZIndex(3), ChildOf(map)));
        drawn.observe(take_away).with_children(|drawn| match sign {
            MarkSign::Flag => draw_flag(drawn),
            MarkSign::Arrow => draw_arrow(drawn),
        });
        if minimaps.contains(map) {
            // The ring lies over the whole map and would keep the pointer from the sign.
            drawn.insert(layer::STANDING);
        }
    }
}

/// The node of a flag whose pole stands on a place of a map.
fn flag(at: (Val, Val), side: f32) -> Node {
    let mut node = map_sign(at, side);
    node.margin.left = px(0);
    node.margin.top = px(-side);
    node
}

/// A white pole with a cloth at its right.
fn draw_flag(sign: &mut ChildSpawnerCommands) {
    let part = |left: f32, width: f32, height: f32, color: Color| {
        let node = Node {
            position_type: PositionType::Absolute,
            left: percent(left),
            width: percent(width),
            height: percent(height),
            border: UiRect::all(px(1)),
            ..default()
        };
        let edge = BorderColor::all(Color::BLACK);
        (node, BackgroundColor(color), edge, Pickable::IGNORE)
    };
    sign.spawn(part(15.0, 85.0, 60.0, MARK_COLOR));
    sign.spawn(part(0.0, 25.0, 100.0, Color::WHITE));
}

/// An open corner that points up. Two sides of a square are one once it is turned by an eighth.
fn draw_arrow(sign: &mut ChildSpawnerCommands) {
    sign.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: percent(20),
            top: percent(20),
            width: percent(60),
            height: percent(60),
            border: UiRect {
                left: px(3),
                top: px(3),
                ..default()
            },
            ..default()
        },
        BorderColor::all(MARK_COLOR),
        UiTransform::from_rotation(Rot2::degrees(45.0)),
        Pickable::IGNORE,
    ));
}

/// `/mark` writes the place of the mark into the chat input, or without one where the player
/// stands. The player sends it to whom they like.
fn write_the_place(
    mut used: MessageReader<ChatCommandUsed>,
    mark: OwnMark,
    player: Query<&Transform, With<Player>>,
    origin: Res<WorldOrigin>,
    dungeon: Option<Res<MinimapDungeonContext>>,
    mut focus: ResMut<InputFocus>,
    mut chat: ResMut<ChatState>,
    mut input: Query<(Entity, &mut EditableText), With<ChatInputBox>>,
) {
    if used.read().filter(|used| MARK_COMMAND.owns(used)).count() == 0 {
        return;
    }
    let here = || {
        let (x, z) = player_global_xz(&origin, player.single().ok()?);
        let dungeon = dungeon.map(|dungeon| dungeon.region_id);
        Some(MapMark { x, z, dungeon })
    };
    if let Some(place) = mark.get().or_else(here) {
        let text = format!("{} ", place.text());
        prefill_input(text, &mut focus, &mut chat, &mut input);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::hud::window_smoke::{click_with, hud_app};

    /// The place of a captured position in Jangan (`util::region`), and back.
    #[test]
    fn a_place_goes_through_the_chat_as_the_numbers_of_the_readout() {
        let mark = MapMark {
            x: 168.0 * 1920.0 + 867.0,
            z: 97.0 * 1920.0 + 925.0,
            dungeon: None,
        };
        assert_eq!(mark.shown().0, 6423);
        let read = MapMark::from_shown(mark.shown(), None);
        assert_eq!(read.shown(), mark.shown());
        assert!((read.x - mark.x).abs() <= 5.0 && (read.z - mark.z).abs() <= 5.0);
        let cave = MapMark::from_shown((12, -30), Some(0x8001));
        assert_eq!((cave.x, cave.z), (120.0, -300.0));
        assert_eq!(cave.text(), "(12, -30)");
    }

    /// 60 to the east is beyond the rim at the usual zoom and on the map at the farthest. Who is
    /// nearer than 8 sees no sign, in another dungeon neither. The right button takes it away.
    #[test]
    fn the_minimap_shows_the_way_until_the_player_is_there() {
        let config = hud_app().world_mut().remove_resource::<ClientConfig>();
        let mark = |x: f32, dungeon| MapMark { x, z: 0.0, dungeon };
        let mut app = App::new();
        app.insert_resource(config.expect("the HUD has the config"))
            .init_resource::<GameOptions>()
            .init_resource::<WorldOrigin>()
            .init_resource::<MinimapState>()
            .init_resource::<WindowLook>()
            .init_resource::<Tables>()
            .insert_resource(PlayerVitals {
                name: "Ann".into(),
                ..default()
            })
            .add_systems(Update, draw_own_mark);
        app.world_mut().spawn(MinimapMarkerLayer);
        app.world_mut().spawn((Player, Transform::default()));
        let mut signs = |zoom: usize, place: MapMark| {
            let world = app.world_mut();
            world.resource_mut::<MinimapState>().zoom_idx = zoom;
            let mut options = world.resource_mut::<GameOptions>();
            options.marks.insert("Ann".into(), place);
            app.update();
            let world = app.world_mut();
            let mut signs = world.query::<(&MarkSign, &TooltipSource)>();
            let signs = signs.iter(world);
            signs
                .map(|(sign, tip)| (*sign, tip.0.clone()))
                .collect::<Vec<_>>()
        };
        let says = |place: MapMark| {
            let says = format!("Your mark {}\n60 away", place.text());
            Tooltip::plain(says)
        };
        let east = mark(600.0, None);
        assert_eq!(signs(2, east), [(MarkSign::Arrow, says(east))]);
        assert_eq!(signs(0, east), [(MarkSign::Flag, says(east))]);
        assert_eq!(signs(2, mark(150.0, None))[0].0, MarkSign::Flag);
        assert!(signs(0, mark(70.0, None)).is_empty());
        assert!(signs(0, mark(600.0, Some(0x8001))).is_empty());

        assert_eq!(signs(2, east).len(), 1);
        let mut drawn = app.world_mut().query_filtered::<Entity, With<MarkSign>>();
        let sign = drawn.single(app.world()).unwrap();
        click_with(&mut app, sign, PointerButton::Primary);
        assert_eq!(app.world().resource::<GameOptions>().marks.len(), 1);
        click_with(&mut app, sign, PointerButton::Secondary);
        assert!(app.world().resource::<GameOptions>().marks.is_empty());
        assert!(app.world().get_entity(sign).is_err());
    }
}
