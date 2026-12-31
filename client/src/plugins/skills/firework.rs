//! A firework that a player lit: it stands where the player stood and goes off there, some of
//! them again and again, wherever the player goes [F OpenVSRO, e404152d5: CIParticleObj]. The
//! show over the towns at New Year (`environment::fireworks`) lights its rockets the same way,
//! without the item's model.

use bevy::prelude::*;

use super::cast::SRO_MIRROR;
use super::status::spawn_buff_auras;
use crate::assets::textdata::itemdata::ItemDataRow;
use crate::assets::textdata::skilleffect::SkillEntry;
use crate::commands::SkeletonBinding;
use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// Seconds from one time that it goes off to the next [F OpenVSRO, e404152d5].
const INTERVAL: f32 = 2.0;

/// How high over the ground it goes off, in world units [F OpenVSRO, e404152d5].
const HEIGHT: f32 = 8.0;

/// The place where a firework goes off, a child of what it stands on ([`light`]). What burns
/// there and the sounds of it are children of this.
#[derive(Component)]
pub(super) struct Firework {
    /// The item's code name, which its rows in `skilleffect.txt` have.
    codename: String,
    age: f32,
    /// How many times it went off.
    bursts: u32,
}

/// Puts up the firework `codename` where `who` is, turned like that one, and gives back what it
/// stands on.
pub(crate) fn light(codename: &str, who: &GlobalTransform, commands: &mut Commands) -> Entity {
    let place = Transform {
        scale: SRO_MIRROR,
        ..who.compute_transform()
    };
    let mut carrier = commands.spawn((
        Name::new(format!("firework: {codename}")),
        place,
        Visibility::default(),
        DespawnOnExit(SceneState::GameWorld),
    ));
    carrier.with_child((
        Firework {
            codename: codename.to_owned(),
            age: 0.0,
            bursts: 0,
        },
        Transform::from_xyz(0.0, HEIGHT, 0.0),
        Visibility::default(),
    ));
    carrier.id()
}

/// Stands the model of the firework `item` on `carrier`, what [`light`] gave back for it.
pub(super) fn show_model(
    item: &ItemDataRow,
    carrier: Entity,
    asset_server: &AssetServer,
    commands: &mut Commands,
) {
    if let Some(path) = item.drop_resource_path() {
        let model = (UnloadedResource(asset_server.load(path)), MirroredResource);
        commands.entity(carrier).insert(model);
    }
}

/// Lets each firework go off when it is time, and takes it away once the last of it is out.
pub(super) fn go_off(
    time: Res<Time>,
    mut fireworks: Query<(Entity, &mut Firework, Option<&Children>, &ChildOf)>,
    skeletons: Query<&SkeletonBinding>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (entity, mut firework, burning, carrier) in &mut fireworks {
        firework.age += time.delta_secs();
        let has_more = |rows: &&SkillEntry| {
            let first = rows.emissions.first();
            first.is_some_and(|first| firework.bursts < first.times)
        };
        let rows = tables.skill_effects.get(&firework.codename);
        if let Some(rows) = rows.filter(has_more) {
            if firework.age >= firework.bursts as f32 * INTERVAL {
                firework.bursts += 1;
                spawn_buff_auras(rows, entity, &skeletons, &asset_server, &mut commands);
            }
        } else if burning.is_none_or(|burning| burning.is_empty()) {
            commands.entity(carrier.parent()).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::app::TaskPoolPlugin;
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::assets::efp::JMXVEFF;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::ClientSkillEffects;

    const TADPOLE: &str = "ITEM_ETC_FIREWORK_TADPOLE";

    /// `width` columns with these `cells`, and 0 in the others.
    fn columns(width: usize, cells: &[(usize, &str)]) -> Vec<String> {
        let mut columns = vec![String::from("0"); width];
        for &(at, cell) in cells {
            columns[at] = cell.to_string();
        }
        columns
    }

    /// Goes off three times, the one in the user's data eight times.
    fn tables() -> Tables {
        let animation = columns(27, &[(0, "1"), (2, TADPOLE)]).join("\t");
        let cells = [
            (1, TADPOLE),
            (2, "ACT_S"),
            (11, "3"),
            (13, "AT_STOP"),
            (18, "firework_tadpole.efp"),
            (26, "none"),
        ];
        let effect = columns(28, &cells).join("\t");
        let sheet =
            format!("#section\tskillaniset2\n{animation}\n#section\tskilleffectset\n{effect}");
        Tables {
            skill_effects: ClientSkillEffects::from_table(parse_skilleffect(&sheet).unwrap()),
            ..default()
        }
    }

    #[test]
    fn it_goes_off_every_two_seconds_where_it_was_lit() {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<JMXVEFF>()
            .init_asset::<SroResource>()
            .init_resource::<Time>()
            .insert_resource(tables())
            .add_systems(Update, go_off);
        let model = "item\\etc\\firework_tadpole.bsr";
        let item: ItemDataRow = test_row(columns(161, &[(2, TADPOLE), (53, model)]));
        let who =
            GlobalTransform::from(Transform::from_xyz(30.0, 5.0, -40.0).with_scale(SRO_MIRROR));
        let lit = move |assets: Res<AssetServer>, mut commands: Commands| {
            let carrier = light(item.code_name(), &who, &mut commands);
            show_model(&item, carrier, &assets, &mut commands);
        };
        app.world_mut().run_system_once(lit).unwrap();

        let mut burning = Vec::new();
        for _ in 0..7 {
            app.update();
            let mut fireworks = app.world_mut().query::<(&Firework, &Children)>();
            burning.extend(
                fireworks
                    .iter(app.world())
                    .map(|(_, children)| children.len()),
            );
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs(1));
        }
        assert_eq!(burning, [1, 1, 2, 2, 3, 3, 3]);

        let mut models = app
            .world_mut()
            .query_filtered::<&Transform, With<UnloadedResource>>();
        let place = models.single(app.world()).unwrap().translation;
        assert_eq!(place, Vec3::new(30.0, 5.0, -40.0));

        let mut fireworks = app.world_mut().query_filtered::<Entity, With<Firework>>();
        let firework = fireworks.single(app.world()).unwrap();
        app.world_mut().entity_mut(firework).despawn_children();
        app.update();
        assert!(models.single(app.world()).is_err(), "nothing of it is left");
    }
}
