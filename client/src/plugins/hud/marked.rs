//! Whom the player has marked with a `'hntp'` skill (Tag Point, Hunting Point) has a red arrow on
//! the minimap and on the world map that points where that one looks [F OpenVSRO, e404152d5].
//!
//! Idea: who is marked stands in the player's buffs, at the other end of their link. One in sight
//! is where its body is, one out of sight where the server told last (0x3028). [`Marks`] keeps
//! that place, and each map gets its arrows from there in every frame, for the world map is built
//! anew with each change of it.

use std::collections::HashMap;
use std::f32::consts::TAU;

use bevy::prelude::*;
use packets::agent::prelude::EntityPositionUpdate;
use sro_ui::windows::WindowLook;

use crate::plugins::hud::minimap::{MinimapMarkerLayer, MinimapState};
use crate::plugins::hud::world_map::model::{arrow_turn, player_global_xz};
use crate::plugins::hud::world_map::ui::{map_sign, on_map, sync_world_map_window, WmCanvas};
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::player::Player;
use crate::plugins::skills::status::{ActiveBuffs, BuffInstance};
use crate::plugins::textdata::Tables;
use crate::plugins::world_origin::WorldOrigin;
use crate::scenes::game_scene::server_position_to_sro;
use crate::scenes::SceneState;

const ARROW: &str = "media://interface/worldmap/wmap_sign_huntingpoint.ddj";
/// How wide and high its picture is.
const SIDE: f32 = 16.0;

/// Where each of the marked was last, by its uid: the place as [`player_global_xz`] has it, and
/// the turn of its arrow.
#[derive(Resource, Default)]
struct Marks(HashMap<u32, (Vec2, Rot2)>);

/// The arrow on a map of the marked one with this uid.
#[derive(Component)]
struct MarkArrow(u32);

pub struct MarkedPlugin;

impl Plugin for MarkedPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Marks>().add_systems(
            Update,
            (follow_the_marked, draw_the_marked)
                .chain()
                .after(sync_world_map_window)
                .run_if(in_state(SceneState::GameWorld)),
        );
    }
}

fn follow_the_marked(
    player: Query<&ActiveBuffs, With<Player>>,
    bodies: Query<&Transform>,
    mut told: MessageReader<EntityPositionUpdate>,
    net: Res<NetworkEntities>,
    tables: Res<Tables>,
    origin: Res<WorldOrigin>,
    mut marks: ResMut<Marks>,
) {
    let marks_whom = |buff: &BuffInstance| {
        let partner = buff.partner.as_ref()?;
        let row = tables.skill_data.get(&(buff.skill_id? as i32))?;
        row.carries("hntp").then_some(partner.uid)
    };
    let buffs = player.iter().flat_map(|buffs| &buffs.0);
    let marked: Vec<u32> = buffs.filter_map(marks_whom).collect();
    marks.0.retain(|uid, _| marked.contains(uid));
    for told in told.read().filter(|told| marked.contains(&told.unique_id)) {
        let place = server_position_to_sro(told.region, told.x, told.y, told.z);
        let turn = Rot2::radians(-f32::from(told.heading) / 65536.0 * TAU);
        let mark = (Vec2::new(-place.x, place.z), turn);
        marks.0.insert(told.unique_id, mark);
    }
    for uid in marked {
        if let Some(body) = net.get(uid).and_then(|body| bodies.get(body).ok()) {
            let mark = (player_global_xz(&origin, body).into(), arrow_turn(body));
            marks.0.insert(uid, mark);
        }
    }
}

fn draw_the_marked(
    marks: Res<Marks>,
    player: Query<&Transform, With<Player>>,
    origin: Res<WorldOrigin>,
    tables: Res<Tables>,
    look: Res<WindowLook>,
    minimap: Res<MinimapState>,
    minimaps: Query<Entity, With<MinimapMarkerLayer>>,
    world_maps: Query<(Entity, &WmCanvas)>,
    mut arrows: Query<(Entity, &MarkArrow, &ChildOf, &mut Node, &mut UiTransform)>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let Ok(player) = player.single() else {
        return;
    };
    let here = Vec2::from(player_global_xz(&origin, player));
    let mut wanted = HashMap::new();
    for (&uid, &(there, turn)) in &marks.0 {
        let near = minimaps
            .iter()
            .map(|map| (map, minimap.sign_place(there - here, SIDE)));
        let far = world_maps.iter().filter_map(|(map, canvas)| {
            let (is_on_map, at) = canvas.share(tables.world_map.table()?, there.into())?;
            is_on_map.then(|| (map, on_map(at, Vec2::ONE)))
        });
        for (map, at) in near.chain(far) {
            let node = map_sign(at, SIDE * look.scale);
            wanted.insert((map, uid), (node, UiTransform::from_rotation(turn)));
        }
    }
    for (arrow, of, map, mut node, mut transform) in &mut arrows {
        let Some(now) = wanted.remove(&(map.parent(), of.0)) else {
            commands.entity(arrow).despawn();
            continue;
        };
        node.set_if_neq(now.0);
        transform.set_if_neq(now.1);
    }
    for ((map, uid), now) in wanted {
        let image = ImageNode {
            image: asset_server.load(ARROW),
            image_mode: NodeImageMode::Stretch,
            ..default()
        };
        let arrow = (MarkArrow(uid), now, image, ZIndex(2), Pickable::IGNORE);
        commands.spawn((ChildOf(map), arrow));
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;

    use super::*;
    use crate::assets::textdata::test_skill;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::skills::status::Partner;
    use crate::plugins::textdata::ClientSkillData;

    /// Zoe stands 60 to the east, which are 8 pixels, and looks to the south. Then she is out of
    /// sight, far to the east, and looks there.
    #[test]
    fn an_arrow_on_the_minimap_follows_the_marked() {
        let tag_point = test_skill(9394, "dura 900000 lnks 13 10000 1 1 hntp");
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<Image>()
            .init_resource::<NetworkEntities>()
            .init_resource::<WorldOrigin>()
            .init_resource::<MinimapState>()
            .init_resource::<WindowLook>()
            .init_resource::<Marks>()
            .insert_resource(Tables {
                skill_data: ClientSkillData::from_rows([(9394, tag_point)]),
                ..default()
            })
            .add_message::<EntityPositionUpdate>()
            .add_systems(Update, (follow_the_marked, draw_the_marked).chain());
        let world = app.world_mut();
        world.spawn(MinimapMarkerLayer);
        let mark = BuffInstance {
            codename: "TAG 7".to_string(),
            timer: Timer::from_seconds(900.0, TimerMode::Once),
            loop_effects: vec![],
            icon: None,
            instance_id: Some(7),
            skill_id: Some(9394),
            partner: Some(Partner {
                uid: 2,
                name: "Zoe".to_string(),
            }),
        };
        let player = (Player, Transform::default(), ActiveBuffs(vec![mark]));
        let player = world.spawn(player).id();
        let zoe = world.spawn((NetworkId(2), Transform::from_xyz(-60.0, 0.0, 0.0)));
        let zoe = zoe.id();

        let arrows = |app: &mut App| -> Vec<(Val, Val, Rot2)> {
            app.update();
            let world = app.world_mut();
            let mut arrows = world.query_filtered::<(&Node, &UiTransform), With<MarkArrow>>();
            let arrows = arrows.iter(world);
            arrows
                .map(|(node, turned)| (node.left, node.top, turned.rotation))
                .collect()
        };
        let share = |at: f32, of: f32| percent(at / of * 100.0);
        let middle = share(52.5, 102.0);
        let south = Rot2::radians(FRAC_PI_2);
        assert_eq!(arrows(&mut app), [(share(60.5, 105.0), middle, south)]);

        app.world_mut().despawn(zoe);
        assert_eq!(arrows(&mut app), [(share(60.5, 105.0), middle, south)]);
        app.world_mut().write_message(EntityPositionUpdate {
            region: 1,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            heading: 0,
            unique_id: 2,
        });
        let east = Rot2::IDENTITY;
        assert_eq!(arrows(&mut app), [(share(97.0, 105.0), middle, east)]);

        let mut buffs = app.world_mut().get_mut::<ActiveBuffs>(player).unwrap();
        buffs.0.clear();
        assert_eq!(arrows(&mut app), []);
    }
}
