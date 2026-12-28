//! The small knight beside the minimap. It appears when a worn piece is nearly
//! worn out, and shows that piece in yellow, or in red once it is broken
//! [F OpenVSRO, e404152d5: `CEquipStateImg`].

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;

use crate::plugins::hud::game_window::art_piece;
use crate::plugins::hud::layer;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::net::inventory::{wear, Inventory, Wear};
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The knight beside the minimap: `GDR_EQUIP_STATE_WND`, `Rect="824,74,68,96"`
/// (`ginterface.txt`), kept 132 from the right edge.
const RIGHT: f32 = 132.0;
const TOP: f32 = 74.0;
const SIZE: (f32, f32) = (68.0, 96.0);

/// The pictures of the pieces, in the order of the slots 0 to 7. Each is as
/// large as the knight.
const PIECES: [&str; 8] = [
    "avatar01", "avatar04", "avatar03", "avatar02", "avatar05", "avatar06", "sword", "shield",
];

type State = [Option<Wear>; PIECES.len()];

#[derive(Component)]
struct Knight;

fn state(inventory: &Inventory, tables: &Tables) -> State {
    std::array::from_fn(|slot| {
        let item = inventory.get(slot as u8)?;
        let row = tables.item_data.get(&(item.ref_id as i32))?;
        wear(row, item, &tables.magic_options)
    })
}

/// The files of the pictures that lie on one another, the knight first. None if
/// nothing is worn down.
fn pictures(state: &State) -> Vec<String> {
    let pieces = PIECES.iter().zip(state).filter_map(|(piece, wear)| {
        let colour = match (*wear)? {
            Wear::Low => 'y',
            Wear::Broken => 'r',
        };
        Some(format!("com_re_{piece}_{colour}"))
    });
    let mut pictures: Vec<_> = pieces.collect();
    if !pictures.is_empty() {
        pictures.insert(0, String::from("com_re_avatar"));
    }
    pictures
}

fn show(
    inventories: Query<&Inventory, With<Player>>,
    tables: Res<Tables>,
    knights: Query<Entity, With<Knight>>,
    camera: Single<Entity, With<Camera2d>>,
    asset_server: Res<AssetServer>,
    mut shown: Local<State>,
    mut commands: Commands,
) {
    let state = inventories
        .single()
        .map_or_else(|_| State::default(), |inventory| state(inventory, &tables));
    let pictures = pictures(&state);
    if *shown == state && knights.is_empty() == pictures.is_empty() {
        return;
    }
    *shown = state;
    for knight in &knights {
        commands.entity(knight).despawn();
    }
    if pictures.is_empty() {
        return;
    }
    let s = hud_scale();
    let knight = Node {
        position_type: PositionType::Absolute,
        right: px(RIGHT * s),
        top: px(TOP * s),
        width: px(SIZE.0 * s),
        height: px(SIZE.1 * s),
        ..default()
    };
    commands
        .spawn((
            Knight,
            Name::from("Worn Gear"),
            knight,
            layer::STANDING,
            Pickable::IGNORE,
            UiTargetCamera(*camera),
        ))
        .with_children(|knight| {
            for picture in pictures {
                let art = asset_server.load(format!("media://interface/ifcommon/{picture}.ddj"));
                let whole = (0.0, 0.0, SIZE.0, SIZE.1);
                knight.spawn(art_piece(art, NodeImageMode::Stretch, whole, s));
            }
        });
}

fn clean_up(knights: Query<Entity, With<Knight>>, mut commands: Commands) {
    for knight in &knights {
        commands.entity(knight).despawn();
    }
}

pub struct WornGearPlugin;

impl Plugin for WornGearPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, show.run_if(in_state(SceneState::GameWorld)))
            .add_systems(OnExit(SceneState::GameWorld), clean_up);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_knight_shows_only_what_is_worn_down() {
        let mut state = State::default();
        assert!(pictures(&state).is_empty());
        state[1] = Some(Wear::Low);
        state[6] = Some(Wear::Broken);
        let shown = ["com_re_avatar", "com_re_avatar04_y", "com_re_sword_r"];
        assert_eq!(pictures(&state), shown);
    }
}
