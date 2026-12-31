//! How high over its feet the labels of a character hang: its name, what it says.
//! A wolf is not as tall as a man, and Kerberos is taller. `skilleffect.txt` says how
//! tall each of them is [F OpenVSRO, e404152d5].

use bevy::ecs::entity::EntityHashMap;
use bevy::ecs::query::QueryData;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::plugins::cos::RiderOf;
use crate::plugins::net::entities::CharacterRef;
use crate::plugins::player::sit::Posture;
use crate::plugins::player::KnockedDown;
use crate::plugins::textdata::Tables;

/// The height of a man. A gate has none in the sheet, and its name stays where one can
/// read it.
pub const MAN: f32 = 20.0;
/// How much farther a label hangs over a ride than over who walks [F OpenVSRO, e404152d5].
const RIDER: f32 = 5.0;
/// How long the labels take to sink over who sits down, in seconds [F OpenVSRO, e404152d5].
const SINKS: f32 = 1.0;

/// How tall a character is, before its own scale.
#[derive(Component)]
pub struct ModelHeight(pub f32);

/// How far the labels of a character have sunk, from 0 to 1: to half its height.
#[derive(Component)]
pub struct Sunk(f32);

/// A character that something hangs over.
#[derive(QueryData)]
pub struct Head {
    pub feet: &'static GlobalTransform,
    height: Option<&'static ModelHeight>,
    sunk: Option<&'static Sunk>,
    ride: Option<&'static RiderOf>,
}

impl HeadItem<'_, '_> {
    /// How far its top is over its feet, before the character's own scale.
    pub fn top(&self) -> f32 {
        self.height.map_or(MAN, |height| height.0)
    }

    /// How far its top is over its feet in the world.
    pub fn reach(&self) -> f32 {
        self.feet.scale().y * self.top()
    }

    /// The point `gap` over the top of the character.
    pub fn over(&self, gap: f32) -> Vec3 {
        self.feet.translation() + Vec3::Y * (self.reach() + gap)
    }
}

/// What the characters ride on.
#[derive(SystemParam)]
pub struct Rides<'w, 's> {
    rides: Query<'w, 's, Head>,
}

impl Rides<'_, '_> {
    /// Where a label of this character hangs, `gap` over its top: lower while it sits or lies,
    /// and over its ride if it has one [F OpenVSRO, e404152d5].
    pub fn label(&self, character: &HeadItem, gap: f32) -> Vec3 {
        let ride = character.ride.and_then(|ride| self.rides.get(ride.0).ok());
        if let Some(ride) = ride {
            return ride.over(RIDER + gap);
        }
        let sunk = character.sunk.map_or(0.0, |sunk| sunk.0);
        character.over(gap - character.reach() * sunk / 2.0)
    }
}

/// A character gets its height as it comes.
fn measure(
    characters: Query<(Entity, &CharacterRef), Changed<CharacterRef>>,
    tables: Res<Tables>,
    mut commands: Commands,
) {
    for (who, character) in &characters {
        let row = tables.character_data.get(&(character.0 as i32));
        let looks = tables.skill_effects.character(row);
        if let Some(looks) = looks.filter(|looks| looks.height > 0.0) {
            commands
                .entity(who)
                .try_insert(ModelHeight(looks.height * MAN));
        }
    }
}

/// The labels sink over who sits down or is knocked down, and rise as it gets up.
fn sink(
    time: Res<Time>,
    sitting: Query<(Entity, &Posture)>,
    bodies: Query<(&KnockedDown, &ChildOf)>,
    mut labels: Query<(Entity, &mut Sunk)>,
    mut commands: Commands,
) {
    let sitting = sitting.iter().filter_map(|(who, posture)| match posture {
        Posture::SitsDown { .. } => Some((who, 0.0)),
        // Unless it sat down in view, it came into view so.
        Posture::Sits => Some((who, 1.0)),
        Posture::GetsUp { .. } | Posture::AtStall => None,
    });
    let lying = bodies.iter().filter(|(body, _)| body.lies());
    let low: EntityHashMap<f32> = lying
        .map(|(_, body)| (body.parent(), 0.0))
        .chain(sitting)
        .collect();
    for (&who, &sunk) in &low {
        if !labels.contains(who) {
            commands.entity(who).try_insert(Sunk(sunk));
        }
    }
    let step = time.delta_secs() / SINKS;
    for (who, mut sunk) in &mut labels {
        if low.contains_key(&who) {
            sunk.0 = (sunk.0 + step).min(1.0);
        } else if sunk.0 > step {
            sunk.0 -= step;
        } else {
            commands.entity(who).try_remove::<Sunk>();
        }
    }
}

pub struct HeadPlugin;

impl Plugin for HeadPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, (measure, sink).run_if(super::hud_scenes));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::time::TimeUpdateStrategy;

    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::skilleffect::parse_skilleffect;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::{ClientCharacterData, ClientSkillEffects};

    /// Over a snake that is four times as tall as a man, over a champion of them, and over a
    /// gate.
    #[test]
    fn a_label_hangs_over_the_height_that_the_sheet_has() {
        let named = |name: &str| {
            let mut row = vec![String::from("0"); 105];
            row[2] = name.to_string();
            test_row(row)
        };
        let rest = "\tnone".repeat(13);
        let sheet = format!("#section\tcharacterInfo\nSNAKE\tSNAKE\t8{rest}\nGATE\tGATE\t-5{rest}");
        let mut world = World::new();
        world.insert_resource(Tables {
            character_data: ClientCharacterData::from_table(CharacterData(
                [(4, named("SNAKE")), (5, named("GATE"))].into(),
            )),
            skill_effects: ClientSkillEffects::from_table(parse_skilleffect(&sheet).unwrap()),
            ..default()
        });
        let who = [(4, 1.0), (4, 1.5), (5, 1.0)].map(|(id, scale)| {
            let place = Transform::from_xyz(10.0, 0.0, 0.0).with_scale(Vec3::splat(scale));
            world
                .spawn((CharacterRef(id), GlobalTransform::from(place)))
                .id()
        });
        world.run_system_once(measure).unwrap();
        let mut heads = world.query::<Head>();
        let labels = who.map(|who| heads.get(&world, who).unwrap().over(3.0));
        assert_eq!(labels, [83.0, 123.0, 23.0].map(|y| Vec3::new(10.0, y, 0.0)));
    }

    #[test]
    fn the_labels_of_a_rider_hang_over_his_ride() {
        let mut world = World::new();
        let at = |height: f32| GlobalTransform::from(Transform::from_xyz(5.0, height, 0.0));
        let horse = world.spawn((ModelHeight(25.0), at(0.0))).id();
        let rider = world.spawn((RiderOf(horse), at(17.0))).id();
        let label =
            move |heads: Query<Head>, rides: Rides| rides.label(&heads.get(rider).unwrap(), 2.0);
        let label = world.run_system_once(label).unwrap();
        assert_eq!(label, Vec3::new(5.0, 32.0, 0.0));
    }

    /// One sits down and one sat already as it came into view. Then both get up.
    #[test]
    fn the_labels_sink_over_who_sits() {
        let quarter = TimeUpdateStrategy::ManualDuration(Duration::from_millis(250));
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).insert_resource(quarter);
        app.add_systems(Update, sink);
        let who = [Posture::SitsDown { left: 1.5 }, Posture::Sits].map(|posture| {
            app.world_mut()
                .spawn((posture, GlobalTransform::default()))
                .id()
        });
        app.update();
        let heights = |app: &mut App| {
            app.update();
            let label = move |heads: Query<Head>, rides: Rides| {
                who.map(|who| rides.label(&heads.get(who).unwrap(), 2.0).y)
            };
            app.world_mut().run_system_once(label).unwrap()
        };
        assert_eq!(heights(&mut app), [19.5, 12.0]);
        assert_eq!(heights(&mut app), [17.0, 12.0]);
        for who in who {
            app.world_mut().entity_mut(who).remove::<Posture>();
        }
        assert_eq!(heights(&mut app), [19.5, 14.5]);
        assert_eq!(heights(&mut app), [22.0, 17.0]);
    }
}
