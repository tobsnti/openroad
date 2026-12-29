//! The flags at the gates of the fortresses, and of the towns next to them [F OpenVSRO, e404152d5:
//! `CGlobalDataManager::CreateRegisteredWorldObjects`, `BindControl`, `NotifyBoundControls`].
//! They are in no file of the map: `force_addobject.txt` lists them. A flag shows the crest of
//! the guild that holds the fortress, or that of its union, and the picture of its model where
//! there is no such crest.

use bevy::prelude::*;

use super::terrain::Terrain;
use crate::commands::MeshIndexMap;
use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::net::guild::crest::CrestPictures;
use crate::plugins::net::siege::FortressHolders;
use crate::plugins::textdata::Tables;
use crate::util::mesh::mirrored;
use crate::GameState;

/// The cloth, among the meshes of the model.
const CLOTH: u32 = 1;

#[derive(Component)]
struct Flag {
    fortress_id: u32,
    of_union: bool,
    /// `None` until its model is there.
    cloth: Option<Cloth>,
}

struct Cloth {
    /// That of no other flag.
    material: Handle<StandardMaterial>,
    /// What it shows without a crest.
    plain: Option<Handle<Image>>,
}

pub(super) fn plugin(app: &mut App) {
    let systems = (raise_flags, show_crests).chain();
    app.add_systems(Update, systems.run_if(in_state(GameState::Game)));
}

/// They come and go with their region, like the objects of its own file.
fn raise_flags(
    regions: Query<(Entity, &Terrain), Added<Terrain>>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (region, terrain) in &regions {
        let flags = tables.fortress_flags.rows().iter();
        for flag in flags.filter(|flag| (flag.region_x, flag.region_z) == terrain.to_x_z()) {
            let Some(fortress) = tables.fortress(&flag.fortress) else {
                continue;
            };
            let [x, height, z] = flag.position;
            let turn = Quat::from_rotation_y(flag.turn);
            commands.spawn((
                Name::new("Fortress flag"),
                Flag {
                    fortress_id: fortress.id,
                    of_union: flag.of_union,
                    cloth: None,
                },
                mirrored(Transform::from_xyz(-x, height, z).with_rotation(turn)),
                Visibility::default(),
                UnloadedResource(asset_server.load(flag.model_path())),
                MirroredResource,
                ChildOf(region),
            ));
        }
    }
}

fn show_crests(
    mut flags: Query<(&mut Flag, &Children)>,
    models: Query<&MeshIndexMap>,
    mut worn: Query<&mut MeshMaterial3d<StandardMaterial>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    holders: Res<FortressHolders>,
    pictures: Res<CrestPictures>,
) {
    let has_new_crests = holders.is_changed() || pictures.is_changed();
    for (mut flag, children) in &mut flags {
        if flag.cloth.is_none() {
            let mut models = children.iter().filter_map(|child| models.get(child).ok());
            let cloth = models.next().and_then(|meshes| meshes.0.get(&CLOTH));
            let Some(mut worn) = cloth.and_then(|mesh| worn.get_mut(*mesh).ok()) else {
                continue;
            };
            let Some(own) = materials.get(&worn.0).cloned() else {
                continue;
            };
            let plain = own.base_color_texture.clone();
            let material = materials.add(own);
            worn.0 = material.clone();
            flag.cloth = Some(Cloth { material, plain });
        } else if !has_new_crests {
            continue;
        }
        let crests = holders.of(flag.fortress_id).map(|holder| holder.crests);
        let [guild, union] = pictures.of(crests.unwrap_or_default());
        let crest = if flag.of_union { union } else { guild };
        let Some(cloth) = &flag.cloth else {
            continue;
        };
        if let Some(mut material) = materials.get_mut(&cloth.material) {
            material.base_color_texture = crest.or(cloth.plain.as_ref()).cloned();
        }
    }
}

#[cfg(test)]
mod tests {
    use sro_textdata::Table;

    use super::super::terrain::TerrainId;
    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::plugins::net::guild::crest::tests::pictures_of;
    use crate::plugins::net::guild::crest::Crests;

    const FORTRESS: &str = "1\t1\tFORTRESS_JANGAN\t\tSN_A\tGATE\t0\t0\t0\t0\t0\t0\t\t\n";
    const FLAGS: &str = "1\tflag.bsr\t168\t96\t800\t218\t1620\t0\t0\t0\tFORTRESS_JANGAN\t\n\
        1\tflag.bsr\t168\t96\t1140\t218\t1620\t0\t0\t1\tFORTRESS_JANGAN\t\n";

    /// The first flag of the region shows the crest of the guild and the second that of the
    /// union. The Reds take the fortress and lose it again.
    #[test]
    fn the_flags_of_a_region_show_the_crests_of_who_holds_the_fortress() {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<SroResource>()
            .init_asset::<StandardMaterial>()
            .init_resource::<FortressHolders>()
            .insert_resource(Tables {
                fortresses: Table::parse(FORTRESS).unwrap(),
                fortress_flags: Table::parse(FLAGS).unwrap(),
                ..default()
            })
            .add_systems(Update, (raise_flags, show_crests).chain());
        let image = |app: &mut App| {
            let mut images = app.world_mut().resource_mut::<Assets<Image>>();
            images.add(Image::default())
        };
        let [guild, union, plain] = std::array::from_fn(|_| image(&mut app));
        app.insert_resource(pictures_of((2, guild.clone()), (3, union.clone())));

        let region = |x, z| Terrain(TerrainId::from_x_z(x, z));
        app.world_mut().spawn(region(168, 95));
        let here = app.world_mut().spawn(region(168, 96)).id();
        app.update();
        let flags = app
            .world()
            .get::<Children>(here)
            .expect("its flags")
            .to_vec();
        let places = [&flags[0], &flags[1]].map(|flag| {
            let place = app.world().get::<Transform>(*flag).unwrap();
            place.translation
        });
        let own = [-800.0, -1140.0].map(|x| Vec3::new(x, 218.0, 1620.0));
        assert_eq!(places, own);

        let mut materials = app.world_mut().resource_mut::<Assets<StandardMaterial>>();
        let material = materials.add(StandardMaterial {
            base_color_texture: Some(plain.clone()),
            ..default()
        });
        let cloths = [flags[0], flags[1]].map(|flag| {
            let world = app.world_mut();
            let cloth = world.spawn(MeshMaterial3d(material.clone())).id();
            let meshes = MeshIndexMap([(CLOTH, cloth)].into_iter().collect());
            world.spawn((meshes, ChildOf(flag)));
            cloth
        });
        let shown = |app: &mut App| {
            app.update();
            let materials = app.world().resource::<Assets<StandardMaterial>>();
            cloths.map(|cloth| {
                let worn = app.world().get::<MeshMaterial3d<StandardMaterial>>(cloth);
                let material = materials.get(&worn.unwrap().0).unwrap();
                material.base_color_texture.clone().expect("a picture")
            })
        };
        assert_eq!(shown(&mut app), [plain.clone(), plain.clone()]);

        let crests = Crests {
            guild: Some(2),
            union: Some(3),
        };
        app.insert_resource(FortressHolders::with(1, "Reds", "Hero").wearing(1, crests));
        assert_eq!(shown(&mut app), [guild, union]);
        app.insert_resource(FortressHolders::default());
        assert_eq!(shown(&mut app), [plain.clone(), plain]);
    }
}
