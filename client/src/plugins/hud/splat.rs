//! What covers the screen for a moment.
//!
//! A Halloween bomb leaves an egg, paint, dust or a cobweb on the screen of whoever it hits. Its row
//! has the picture and the sound, and three times in milliseconds: 100, 1500 and 500 [V PK2]. The
//! original's client has no use for them [F OpenVSRO, e404152d5]. That the picture covers the
//! screen, and takes those times to come, stay and go, is our own reading [S].
//!
//! It lights up white when the player's own body gets into another state: berserk, untouchable, or
//! a game master's [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use packets::agent::prelude::{EntityStateUpdate, ItemUseEffect, BODY_STATE_NONE};
use sro_textdata::media_path;

use crate::plugins::audio_events::{spawn_sound, Channel, Sound};
use crate::plugins::hud::layer;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::player::Player;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// A picture all over the screen, for as many seconds as it has been there.
#[derive(Component)]
struct Splat {
    age: f32,
    /// How many seconds it comes, stays and goes.
    times: [f32; 3],
    /// How much of it there is to see at most.
    opacity: f32,
}

/// The white light of the own body [F OpenVSRO, e404152d5].
const LIGHT: Splat = Splat {
    age: 0.0,
    times: [0.2, 0.0, 0.5],
    opacity: 128.0 / 255.0,
};

/// The TypeIDs of the bombs. The tools of quests have the same, but no picture and sound.
const BOMB: (u32, u32, u32, u32) = (3, 3, 9, 0);

/// 0x305C names whom a bomb hit.
fn splat(
    mut used: MessageReader<ItemUseEffect>,
    own: Query<&NetworkId, With<Player>>,
    cameras: Query<Entity, With<Camera2d>>,
    tables: Res<Tables>,
    options: Res<GameOptions>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let own = own.single().ok().map(|own| own.0);
    for hit in used.read().filter(|used| Some(used.unique_id) == own) {
        let item = tables.item_data.get(&(hit.ref_id as i32));
        let bomb = item.filter(|item| item.type_ids() == Some(BOMB));
        let looks = bomb.and_then(|bomb| bomb.param_desc(1).zip(bomb.param_desc(2)));
        let Some((bomb, (picture, sound))) = bomb.zip(looks) else {
            continue;
        };
        let milliseconds = [1, 2, 3].map(|n| bomb.param(n).unwrap_or_default());
        let left = Splat {
            age: 0.0,
            times: milliseconds.map(|time| time as f32 / 1000.0),
            opacity: 1.0,
        };
        let picture = ImageNode {
            image: asset_server.load(media_path(picture)),
            image_mode: NodeImageMode::Stretch,
            color: Color::WHITE.with_alpha(0.0),
            ..default()
        };
        cover((left, picture, layer::SPLAT), &cameras, &mut commands);
        let sound = format!("data://{}", sound.replace('\\', "/").to_ascii_lowercase());
        let sound = Sound::new(asset_server.load(sound), Channel::Effect);
        spawn_sound(&mut commands, &options.audio, sound);
    }
}

/// 0x30BF tells of the state of a body.
fn light_up(
    mut states: MessageReader<EntityStateUpdate>,
    own: Query<&NetworkId, With<Player>>,
    cameras: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    let own = own.single().ok().map(|own| own.0);
    let of_own = states.read().filter(|state| Some(state.unique_id) == own);
    let bodies = of_own.filter_map(EntityStateUpdate::body_state_value);
    if bodies.filter(|state| *state != BODY_STATE_NONE).count() > 0 {
        let white = ImageNode::solid_color(Color::WHITE.with_alpha(0.0));
        cover((LIGHT, white, layer::LIGHTNING), &cameras, &mut commands);
    }
}

/// Spawns `picture` over the whole screen, not in the way of the mouse.
fn cover(picture: impl Bundle, cameras: &Query<Entity, With<Camera2d>>, commands: &mut Commands) {
    let mut screen = commands.spawn((
        Name::from("Splat"),
        picture,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        Pickable::IGNORE,
        DespawnOnExit(SceneState::GameWorld),
    ));
    if let Some(camera) = cameras.iter().next() {
        screen.insert(UiTargetCamera(camera));
    }
}

/// How much there is to see of a picture after `age` seconds, `None` once it is gone.
fn opacity(age: f32, [comes, stays, goes]: [f32; 3]) -> Option<f32> {
    let left = comes + stays + goes - age;
    (left > 0.0).then(|| (age / comes).min(left / goes).min(1.0))
}

fn fade(
    time: Res<Time>,
    mut splats: Query<(Entity, &mut Splat, &mut ImageNode)>,
    mut commands: Commands,
) {
    for (screen, mut splat, mut picture) in &mut splats {
        splat.age += time.delta_secs();
        match opacity(splat.age, splat.times) {
            Some(opacity) => picture.color.set_alpha(splat.opacity * opacity),
            None => commands.entity(screen).despawn(),
        }
    }
}

pub struct SplatPlugin;

impl Plugin for SplatPlugin {
    fn build(&self, app: &mut App) {
        let systems = (splat, light_up, fade).run_if(in_state(SceneState::GameWorld));
        app.add_systems(Update, systems);
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::prelude::{
        BODY_STATE_BERSERK, BODY_STATE_UNTOUCHABLE, STATE_KIND_BODY, STATE_KIND_MOTION,
    };

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::plugins::hud::window_smoke::layout_app;
    use crate::plugins::textdata::ClientItemData;

    const OWN: u32 = 9;
    const EGG: u32 = 26657;

    /// The sizes of the pictures after an egg has hit the character `unique_id`.
    fn hit(app: &mut App, unique_id: u32) -> Vec<Vec2> {
        let ref_id = EGG;
        app.world_mut()
            .write_message(ItemUseEffect { unique_id, ref_id });
        app.update();
        let mut pictures = app
            .world_mut()
            .query_filtered::<&ComputedNode, With<Splat>>();
        pictures.iter(app.world()).map(ComputedNode::size).collect()
    }

    #[test]
    fn only_whom_it_hits_has_it_all_over_the_screen() {
        let mut egg = vec![String::from("0"); 161];
        for (column, value) in [
            (9, "3"),
            (10, "3"),
            (11, "9"),
            (118, "100"),
            (119, r"interface\event\halloween_bomb_egg.ddj"),
            (120, "1500"),
            (121, r"prim\snd\common\event_halloween_bomb.wav"),
            (122, "500"),
        ] {
            egg[column] = value.into();
        }
        let items = ItemData([(EGG as i32, test_row(egg))].into());
        let (mut app, _) = layout_app(UVec2::new(1600, 900));
        app.init_asset::<AudioSource>()
            .init_resource::<GameOptions>()
            .insert_resource(Tables {
                item_data: ClientItemData::from_data(items),
                ..default()
            })
            .add_message::<ItemUseEffect>()
            .add_systems(Update, splat);
        app.world_mut().spawn((Player, NetworkId(OWN)));
        assert!(hit(&mut app, OWN + 1).is_empty());
        assert_eq!(hit(&mut app, OWN), [Vec2::new(1600.0, 900.0)]);
    }

    #[test]
    fn the_screen_lights_up_when_the_own_body_gets_into_a_state() {
        let mut app = App::new();
        app.add_message::<EntityStateUpdate>()
            .add_systems(Update, light_up);
        app.world_mut().spawn((Player, NetworkId(OWN)));
        let mut lights = |unique_id, kind, value| {
            app.world_mut().write_message(EntityStateUpdate {
                unique_id,
                kind,
                value,
                unk_u8_00: None,
            });
            app.update();
            let mut lights = app.world_mut().query::<&Splat>();
            lights.iter(app.world()).count()
        };
        assert_eq!(lights(OWN + 1, STATE_KIND_BODY, BODY_STATE_BERSERK), 0);
        assert_eq!(lights(OWN, STATE_KIND_MOTION, 3), 0);
        assert_eq!(lights(OWN, STATE_KIND_BODY, BODY_STATE_NONE), 0);
        assert_eq!(lights(OWN, STATE_KIND_BODY, BODY_STATE_UNTOUCHABLE), 1);
    }

    #[test]
    fn it_comes_stays_and_goes() {
        let seen = [0.0, 0.25, 0.5, 1.5, 1.75, 2.0].map(|age| opacity(age, [0.5, 1.0, 0.5]));
        let want = [Some(0.0), Some(0.5), Some(1.0), Some(1.0), Some(0.5), None];
        assert_eq!(seen, want);
    }
}
