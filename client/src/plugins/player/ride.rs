//! What a unique comes on: the tiger of Tiger Girl, the dragon of Uruchi, the ice around
//! Ishade, the devil behind Demon Shaitan. It is a model of its own and does what its
//! rider does [F OpenVSRO, e404152d5].
//!
//! The model of who sits in a saddle begins at the hips. Without its ride it stands in the
//! ground up to there.

use bevy::app::AnimationSystems;
use bevy::prelude::*;
use bevy::transform::TransformSystems;

use crate::assets::textdata::skilleffect::RideType;
use crate::commands::{AnimationLibrary, Bone, SkeletonBinding};
use crate::plugins::animation_culling::AnimationCullExempt;
use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::net::entities::{CharacterRef, RemoteEntity};
use crate::plugins::textdata::Tables;
use crate::scenes::in_playable_world;

const SADDLE_BONE: &str = "saddle";

/// The ride of a creature, a child of it that its model hangs on.
#[derive(Component)]
struct Ride(RideType);

/// The body of a ride, which goes with this body of its rider.
#[derive(Component)]
struct RiddenBy(Entity);

/// What the bones and meshes of a rider hang on: it is where this bone of its ride is. The
/// body itself stays on the ground, and with it an effect that is on no bone.
#[derive(Component)]
struct Seat(Entity);

pub(super) fn plugin(app: &mut App) {
    app.add_systems(Update, bring_rides.run_if(in_playable_world));
    ride_along(app);
}

/// The loader hangs a body on in `Update`: the rider is in the saddle in the first picture
/// that shows both.
fn ride_along(app: &mut App) {
    let begin = (mount, follow).chain().before(AnimationSystems);
    let go_along = (sit, keep_from_turning)
        .after(AnimationSystems)
        .before(TransformSystems::Propagate);
    app.add_systems(PostUpdate, (begin, go_along));
}

#[allow(clippy::type_complexity)]
fn bring_rides(
    came: Query<(Entity, &RemoteEntity, &CharacterRef, Has<MirroredResource>), Added<CharacterRef>>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (creature, _, character, mirrored) in came
        .iter()
        .filter(|(_, kind, ..)| **kind == RemoteEntity::Monster)
    {
        let row = tables.character_data.get(&(character.0 as i32));
        let effects = tables.skill_effects.character(row);
        let Some(ride) = effects.and_then(|effects| effects.ride.as_ref()) else {
            continue;
        };
        let mut added = commands.spawn((
            Name::from("ride"),
            Ride(ride.typ),
            UnloadedResource(asset_server.load(ride.model.clone())),
            Transform::default(),
            Visibility::default(),
            ChildOf(creature),
        ));
        if mirrored {
            added.insert(MirroredResource);
        }
    }
}

/// The bodies of both are there.
fn mount(
    rides: Query<(&Ride, &ChildOf, &Children)>,
    children: Query<&Children>,
    bodies: Query<(), (With<AnimationLibrary>, Without<RiddenBy>)>,
    of_a_body: Query<(), Or<(With<Bone>, With<Mesh3d>)>>,
    mut skeletons: Query<&mut SkeletonBinding>,
    mut commands: Commands,
) {
    let body_among = |children: &Children| children.iter().find(|child| bodies.contains(*child));
    for (ride, creature, of_the_ride) in &rides {
        let Some(beast) = body_among(of_the_ride) else {
            continue;
        };
        let of_the_creature = children.get(creature.parent()).ok();
        let Some(rider) = of_the_creature.and_then(body_among) else {
            continue;
        };
        let goes_along = (RiddenBy(rider), AnimationCullExempt);
        commands.entity(beast).try_insert(goes_along);
        let Ok([mut skeleton, of_the_beast]) = skeletons.get_many_mut([rider, beast]) else {
            continue;
        };
        // An effect on a bone that the rider does not have is on that of its ride.
        for (name, bone) in &of_the_beast.bones {
            skeleton.bones.entry(name.clone()).or_insert(*bone);
        }
        let saddle = of_the_beast.bones.get(SADDLE_BONE);
        let Some(saddle) = saddle.filter(|_| ride.0 == RideType::Saddle) else {
            continue;
        };
        let parts = children.get(rider).into_iter().flatten().copied();
        let parts: Vec<Entity> = parts.filter(|part| of_a_body.contains(*part)).collect();
        commands
            .spawn((
                Name::from("seat"),
                Seat(*saddle),
                Transform::default(),
                Visibility::default(),
                ChildOf(rider),
            ))
            .add_children(&parts);
    }
}

/// A ride plays its own clip of each type that its rider plays one of, from when the rider
/// begins, as strong and as fast. How long a clip takes is up to each: the tiger stands
/// twice as long as Tiger Girl before it begins anew. What a ride has no clip for does not
/// stop it.
fn follow(
    riders: Query<(&AnimationPlayer, &AnimationLibrary), Without<RiddenBy>>,
    mut beasts: Query<(Ref<RiddenBy>, &AnimationLibrary, &mut AnimationPlayer)>,
) {
    for (ridden_by, library, mut beast) in &mut beasts {
        let Ok((rider, of_the_rider)) = riders.get(ridden_by.0) else {
            continue;
        };
        let played: Vec<_> = rider
            .playing_animations()
            .filter_map(|(node, clip)| Some((clip_for(library, of_the_rider, *node)?, clip)))
            .collect();
        if played.is_empty() {
            continue;
        }
        for &(node, clip) in &played {
            let runs = beast.animation(node).is_some_and(|own| {
                let begins_anew = !clip.is_finished() && clip.elapsed() < own.elapsed();
                !ridden_by.is_added() && !begins_anew
            });
            let own = beast.play(node);
            if runs {
                own.set_weight(clip.weight()).set_speed(clip.speed());
            } else {
                *own = *clip;
            }
        }
        let is_over = |node: &AnimationNodeIndex| played.iter().all(|(own, _)| own != node);
        let own = beast.playing_animations().map(|(node, _)| *node);
        let over: Vec<_> = own.filter(is_over).collect();
        for node in over {
            beast.stop(node);
        }
    }
}

/// The clip of a ride for the clip `played` of its rider.
fn clip_for(
    library: &AnimationLibrary,
    of_the_rider: &AnimationLibrary,
    played: AnimationNodeIndex,
) -> Option<AnimationNodeIndex> {
    let of = |kind| library.entries.iter().find(|clip| clip.anim_type == kind);
    let mut kinds = of_the_rider.entries.iter().filter(|it| it.node == played);
    kinds.find_map(|it| of(it.anim_type)).map(|clip| clip.node)
}

/// The bones have moved, but Bevy has not placed them in the world yet: the seat is where
/// the saddle is within its own model.
fn sit(
    mut seats: Query<(&Seat, &mut Transform), Without<Bone>>,
    bones: Query<(&Transform, &ChildOf), With<Bone>>,
) {
    for (seat, mut at) in &mut seats {
        let mut place = Transform::default();
        let mut bone = seat.0;
        while let Ok((within, parent)) = bones.get(bone) {
            place = *within * place;
            bone = parent.parent();
        }
        at.set_if_neq(place);
    }
}

/// The ice stands as it stands, whichever way Ishade turns in it.
fn keep_from_turning(
    creatures: Query<&Transform, Without<Ride>>,
    mut rides: Query<(&Ride, &ChildOf, &mut Transform)>,
) {
    for (_, creature, mut at) in rides
        .iter_mut()
        .filter(|(ride, ..)| ride.0 == RideType::Fixed)
    {
        // A creature is mirrored: its turn a second time takes back the first.
        if let Ok(creature) = creatures.get(creature.parent()) {
            at.rotation = creature.rotation;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;
    use std::time::Duration;

    use bevy::time::TimeUpdateStrategy;

    use super::*;
    use crate::assets::bsr::resource::{ANIM_TYPE_DIE, ANIM_TYPE_RUN, ANIM_TYPE_STAND};
    use crate::commands::AnimationLibraryEntry;
    use crate::util::mesh::mirrored;

    /// An eighth of a second goes by with each update.
    fn stage() -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::asset::AssetPlugin::default(),
            bevy::transform::TransformPlugin,
            bevy::animation::AnimationPlugin,
        ))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            125,
        )));
        ride_along(&mut app);
        app.update();
        app
    }

    /// A creature that has turned in the world, and its ride.
    fn creature(app: &mut App, typ: RideType) -> (Entity, Entity) {
        let place = Transform::from_xyz(100.0, 7.0, -40.0);
        let turned = place.with_rotation(Quat::from_rotation_y(1.0));
        let creature = app.world_mut().spawn(mirrored(turned)).id();
        let ride = (Ride(typ), Transform::default(), ChildOf(creature));
        (creature, app.world_mut().spawn(ride).id())
    }

    /// A body on `parent`: a clip of each of these types and lengths in seconds, of which it
    /// plays the first, and bones, each on the one before.
    fn body(
        app: &mut App,
        parent: Entity,
        clips: &[(u32, f32)],
        bones: &[(&str, Transform)],
    ) -> Entity {
        let world = app.world_mut();
        let mut graph = AnimationGraph::new();
        let mut entries = Vec::new();
        for &(anim_type, secs) in clips {
            let mut clip = AnimationClip::default();
            clip.set_duration(secs);
            let clip = world.resource_mut::<Assets<AnimationClip>>().add(clip);
            let root = graph.root;
            entries.push(AnimationLibraryEntry {
                group: "default".to_string(),
                anim_type,
                label: String::new(),
                node: graph.add_clip(clip, 1.0, root),
                events: Vec::new(),
            });
        }
        let graph = world.resource_mut::<Assets<AnimationGraph>>().add(graph);
        let mut player = AnimationPlayer::default();
        player.play(entries[0].node).repeat();
        let body = (
            Transform::default(),
            player,
            AnimationGraphHandle(graph),
            AnimationLibrary { entries },
            ChildOf(parent),
        );
        let body = world.spawn(body).id();

        let mut skeleton = SkeletonBinding {
            bones: Default::default(),
            bind_poses: Default::default(),
        };
        let mut parent = body;
        for &(name, at) in bones {
            parent = world.spawn((Bone, at, ChildOf(parent))).id();
            skeleton.bones.insert(name.to_string(), parent);
        }
        world.entity_mut(body).insert(skeleton);
        body
    }

    fn bone(app: &App, body: Entity, name: &str) -> Entity {
        app.world().get::<SkeletonBinding>(body).unwrap().bones[name]
    }

    fn place(app: &App, entity: Entity) -> GlobalTransform {
        *app.world().get::<GlobalTransform>(entity).unwrap()
    }

    /// She leans as the tiger does, and what is around her feet stays on the ground.
    #[test]
    fn who_sits_in_a_saddle_goes_with_it() {
        let mut app = stage();
        let (creature, ride) = creature(&mut app, RideType::Saddle);
        let stand = [(ANIM_TYPE_STAND, 1.0)];
        let hips = Transform::from_xyz(0.0, 1.0, 0.0);
        let rider = body(&mut app, creature, &stand, &[("Bip03", hips)]);
        let mesh = (Mesh3d::default(), Transform::default(), ChildOf(rider));
        let mesh = app.world_mut().spawn(mesh).id();
        let aura = (Transform::default(), ChildOf(rider));
        let aura = app.world_mut().spawn(aura).id();
        app.update();

        let back = Transform::from_xyz(0.0, 20.0, 3.0);
        let saddle = Transform::from_xyz(0.0, 6.0, 0.0);
        let bones = [("Bip02 Spine1", back), (SADDLE_BONE, saddle)];
        let tiger = body(&mut app, ride, &stand, &bones);
        app.update();
        let back = bone(&app, tiger, "Bip02 Spine1");
        assert_eq!(bone(&app, rider, "Bip02 Spine1"), back);
        for lean in [0.0, 0.5, FRAC_PI_2] {
            let mut back = app.world_mut().get_mut::<Transform>(back).unwrap();
            back.rotation = Quat::from_rotation_z(lean);
            app.update();

            let saddle = place(&app, bone(&app, tiger, SADDLE_BONE));
            let sits = |part: Entity, on: Transform| {
                let there = (saddle * on).affine();
                place(&app, part).affine().abs_diff_eq(there, 1e-3)
            };
            assert!(sits(bone(&app, rider, "Bip03"), hips), "at {lean}");
            assert!(sits(mesh, Transform::default()), "at {lean}");
            assert_eq!(place(&app, aura), place(&app, creature));
        }
    }

    /// The tiger comes after its rider, stands for longer than she does and has no clip to
    /// run.
    #[test]
    fn a_ride_does_what_its_rider_does() {
        let mut app = stage();
        let (creature, ride) = creature(&mut app, RideType::Dummy);
        let clips = [
            (ANIM_TYPE_STAND, 0.5),
            (ANIM_TYPE_DIE, 1.0),
            (ANIM_TYPE_RUN, 1.0),
        ];
        let rider = body(&mut app, creature, &clips, &[]);
        app.update();
        app.update();
        let clips = [(ANIM_TYPE_STAND, 1.0), (ANIM_TYPE_DIE, 1.0)];
        let tiger = body(&mut app, ride, &clips, &[]);

        // What a body plays, and where in the clip it is.
        let plays = |app: &App, body: Entity| -> Vec<(u32, f32)> {
            let body = app.world().entity(body);
            let player = body.get::<AnimationPlayer>().unwrap();
            let library = body.get::<AnimationLibrary>().unwrap();
            let clips = library.entries.iter().filter_map(|clip| {
                let played = player.animation(clip.node)?;
                Some((clip.anim_type, played.seek_time()))
            });
            clips.collect()
        };
        let begin = |app: &mut App, kind: usize| {
            let mut rider = app.world_mut().entity_mut(rider);
            let clip = rider.get::<AnimationLibrary>().unwrap().entries[kind].node;
            let mut player = rider.get_mut::<AnimationPlayer>().unwrap();
            player.stop_all().start(clip);
        };

        for _ in 0..3 {
            app.update();
        }
        assert_eq!(plays(&app, rider), [(ANIM_TYPE_STAND, 0.125)]);
        assert_eq!(plays(&app, tiger), [(ANIM_TYPE_STAND, 0.625)]);

        begin(&mut app, 1);
        app.update();
        app.update();
        assert_eq!(plays(&app, tiger), [(ANIM_TYPE_DIE, 0.25)]);

        begin(&mut app, 1);
        app.update();
        assert_eq!(plays(&app, tiger), [(ANIM_TYPE_DIE, 0.125)]);

        let mut slowed = app.world_mut().get_mut::<AnimationPlayer>(rider).unwrap();
        slowed.adjust_speeds(0.5);
        app.update();
        assert_eq!(plays(&app, tiger), [(ANIM_TYPE_DIE, 0.1875)]);

        begin(&mut app, 2);
        app.update();
        assert_eq!(plays(&app, tiger), [(ANIM_TYPE_DIE, 0.25)]);
    }

    #[test]
    fn ice_does_not_turn_with_who_is_in_it() {
        let mut app = stage();
        let (creature, ice) = creature(&mut app, RideType::Fixed);
        app.update();
        let at = place(&app, creature).translation();
        let unturned = mirrored(Transform::from_translation(at)).compute_affine();
        assert!(place(&app, ice).affine().abs_diff_eq(unturned, 1e-3));
    }
}
