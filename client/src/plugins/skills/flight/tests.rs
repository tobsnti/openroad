//! A skill whose rows let go of things in every way there is, cast at the first of two victims.

use std::time::Duration;

use bevy::app::TaskPoolPlugin;

use super::*;
use crate::assets::bsr::resource::SroResource;
use crate::assets::textdata::skilleffect::parse_skilleffect;
use crate::assets::textdata::test_row;
use crate::commands::attach::WornBy;
use crate::plugins::combat::{DamagePopup, HitcountSet};
use crate::plugins::dynamic_resource_loader::UnloadedResource;
use crate::plugins::skills::cast::{CancelSwing, SkillSwingStarted};
use crate::plugins::skills::status::Stunned;
use crate::plugins::skills::{hold, show};
use crate::plugins::textdata::{ClientSkillData, ClientSkillEffects, Tables};

const SKILL: u32 = 7;

/// The type of the weapon it is of.
const SWORD: u8 = 2;

type Row = &'static [(usize, &'static str)];

/// An arrow that is in the hand from the start, and leaves it with the blow.
const ARROW: [Row; 2] = [
    &[
        (2, "READY"),
        (3, "0"),
        (7, "1"),
        (13, "AT_LOOP"),
        (18, "arrow.bsr"),
        (19, "Hand"),
        (25, "SCT_ARROW"),
    ],
    &[
        (9, "1"),
        (13, "AT_MOV_1TAR"),
        (14, "MOV_STRAIGHT,0,500,500"),
        (18, "arrow.bsr"),
        (19, "Hand"),
        (22, "0,10,0"),
    ],
];

struct Stage {
    app: App,
    caster: Entity,
    hand: Entity,
    /// One 50 units in front of the caster, who looks to its side, and one 50 units to his
    /// right.
    victims: [Entity; 2],
}

impl Stage {
    /// The rows of the skill are of its blow, half a second after it began, unless they say
    /// otherwise.
    fn new(rows: &[Row]) -> Self {
        let rows = rows.iter().map(|cells| {
            let mut row = [""; 28];
            let common = [(1, "SKILL_A"), (2, "SHOT"), (3, "1"), (11, "1")];
            for &(at, cell) in common.iter().chain(*cells) {
                row[at] = cell;
            }
            row.join("\t")
        });
        let rows: Vec<_> = rows.collect();
        let mut aniset = [""; 27];
        for (at, cell) in [
            (0, "1"),
            (2, "SKILL_A"),
            (20, "tail.efp"),
            (21, "force.efp"),
        ] {
            aniset[at] = cell;
        }
        let sheet = format!(
            "#section\tskillaniset2\n{}\n#section\tskilleffectset\n{}",
            aniset.join("\t"),
            rows.join("\n"),
        );
        let mut skill = vec!["0".to_string(); 119];
        (skill[1], skill[50]) = (SKILL.to_string(), SWORD.to_string());
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<SroResource>()
            .init_asset::<JMXVEFF>()
            .init_resource::<Time>()
            .add_message::<SkillSwingStarted>()
            .add_message::<DamagePopup>()
            .add_message::<CancelSwing>()
            .insert_resource(Tables {
                skill_data: ClientSkillData::from_rows([(SKILL as i32, test_row(skill))]),
                skill_effects: ClientSkillEffects::from_table(parse_skilleffect(&sheet).unwrap()),
                ..default()
            })
            .add_systems(
                Update,
                (
                    show::spawn_cast_effects,
                    show::share_out,
                    fly,
                    hold::take,
                    launch,
                    hold::drop_held,
                    hold::let_go,
                    dress_arrows,
                )
                    .chain(),
            );

        let world = app.world_mut();
        let caster = world.spawn(GlobalTransform::IDENTITY).id();
        let body = (GlobalTransform::from_scale(SRO_MIRROR), ChildOf(caster));
        let body = world.spawn(body).id();
        let hand = (GlobalTransform::from_xyz(-2.0, 10.0, 0.0), ChildOf(body));
        let hand = world.spawn(hand).id();
        world.entity_mut(body).insert(SkeletonBinding {
            bones: [("Hand".to_string(), hand)].into_iter().collect(),
            bind_poses: default(),
        });
        let aside = Quat::from_rotation_y(FRAC_PI_2);
        let ahead = Transform::from_xyz(0.0, 0.0, -50.0).with_rotation(aside);
        let victims = [ahead, Transform::from_xyz(50.0, 0.0, 0.0)];
        let victims = victims.map(|at| world.spawn(GlobalTransform::from(at)).id());
        world.write_message(SkillSwingStarted {
            owner: caster,
            wrapper: body,
            skill_id: Some(SKILL),
            codename: "SKILL_A".into(),
            anim_type: Some(5),
            charge_secs: 0.0,
            hit_times: vec![0.5],
            duration_secs: 1.0,
            waits: false,
            target: Some(victims[0]),
            flying_speed: None,
            instance: None,
            flight_secs: 0.0,
        });
        Self {
            app,
            caster,
            hand,
            victims,
        }
    }

    /// So many seconds go by.
    fn pass(&mut self, seconds: f32) {
        for _ in 0..(seconds * 100.0).round() as u32 {
            let mut time = self.app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_millis(10));
            self.app.update();
        }
    }

    /// The server names them in this order.
    fn strikes(&mut self, victims: [Entity; 2]) {
        for anchor in victims {
            self.app.world_mut().write_message(DamagePopup {
                anchor,
                world: Vec3::ZERO,
                delay: 0.0,
                amount: 7,
                critical: false,
                blocked: false,
                resisted: false,
                killing_blow: false,
                set: HitcountSet::Other,
                knockdown: None,
                blow: Some(Blow {
                    attacker: self.caster,
                    skill: SKILL,
                }),
            });
        }
    }

    /// All of this name that are in sight, and where, by their x.
    fn seen(&mut self, name: &str) -> Vec<(Entity, Vec3)> {
        let world = self.app.world_mut();
        let mut all = world.query::<(Entity, &Name, &Transform, &Visibility)>();
        let seen = all.iter(world).filter_map(|(object, of, place, sight)| {
            let shows = of.as_str() == name && *sight != Visibility::Hidden;
            shows.then_some((object, place.translation.round()))
        });
        let mut seen: Vec<_> = seen.collect();
        seen.sort_by(|(_, a), (_, b)| a.x.total_cmp(&b.x));
        seen
    }

    fn places(&mut self, name: &str) -> Vec<Vec3> {
        let seen = self.seen(name).into_iter();
        seen.map(|(_, place)| place).collect()
    }
}

/// One thing falls beside its target and bursts there, whichever way that one looks. Another
/// stands at its side.
#[test]
fn a_skill_sets_things_on_its_target() {
    let mut stage = Stage::new(&[
        &[
            (13, "AT_TARGET"),
            (14, "MOV_STRAIGHT,300,200,200"),
            (18, "rock.bsr"),
            (20, "10,100,0"),
            (22, "10,0,0"),
            (23, "burst.efp"),
        ],
        &[
            (13, "AT_TARGET"),
            (14, "MOV_NONE,200,0,0"),
            (18, "dust.efp"),
            (20, "0,50,0"),
            (22, "0,5,8"),
        ],
    ]);
    let [rock, dust] = ["skill effect: rock.bsr", "skill effect: dust.efp"];
    stage.pass(0.6);
    assert!(stage.places(dust).is_empty());
    stage.pass(0.15);
    assert_eq!(stage.places(dust), [Vec3::new(8.0, 5.0, -50.0)]);
    assert!(stage.places(rock).is_empty());
    stage.pass(0.3);
    let falls = stage.places(rock)[0];
    let expected = Vec3::new(-10.0, 52.0, -50.0);
    assert!(falls.distance(expected) < 5.0, "{falls}");
    assert!(stage.places("skill impact: burst.efp").is_empty());
    stage.pass(0.35);
    let burst = stage.places("skill impact: burst.efp");
    assert_eq!(burst, [Vec3::new(-10.0, 0.0, -50.0)]);
}

#[test]
fn an_arrow_leaves_from_the_hand() {
    let mut stage = Stage::new(&ARROW);
    stage.pass(0.4);
    let held = stage.seen("skill effect: arrow.bsr")[0].0;
    let on = stage.app.world().get::<ChildOf>(held).unwrap().parent();
    assert_eq!(on, stage.hand);

    stage.pass(0.15);
    let seen = stage.seen("skill effect: arrow.bsr");
    assert_eq!(
        seen.iter().map(|&(arrow, _)| arrow).collect::<Vec<_>>(),
        [held]
    );
    let arrow = stage.app.world().entity(held);
    assert!(!arrow.contains::<ChildOf>());
    let flight = arrow.get::<Flight>().unwrap();
    let expected = [Vec3::new(-2.0, 10.0, 0.0), Vec3::new(0.0, 10.0, -50.0)];
    // The victim is turned, and that rounds.
    for (end, at) in [flight.from, flight.to].into_iter().zip(expected) {
        assert!(end.distance(at) < 1e-4, "{end} instead of {at}");
    }
    let head = arrow.get::<Transform>().unwrap().rotation * Vec3::NEG_Z;
    let way = (flight.to - flight.from).normalize();
    assert!(head.distance(way) < 1e-4, "{head} on its way {way}");
}

#[test]
fn a_spear_is_thrown_itself() {
    let mut stage = Stage::new(&[&[
        (13, "AT_MOV_1TAR"),
        (14, "MOV_STRAIGHT,0,400,400"),
        (18, "WEAPON"),
        (19, "Hand"),
        (22, "0,10,0"),
    ]]);
    let world = stage.app.world_mut();
    let spear = world.resource::<AssetServer>().load("data://spear.bsr");
    let body = world.get::<ChildOf>(stage.hand).unwrap().parent();
    let in_hand = SpawnedFromResource(Handle::clone(&spear));
    world.spawn((in_hand, WornBy(body), ChildOf(stage.hand)));
    let mut hand = world.entity_mut(stage.hand);
    hand.insert(Name::from("Bip01 R Hand"));

    stage.pass(0.6);
    let flies = stage.seen("skill effect: WEAPON")[0].0;
    let flies = stage.app.world().get::<UnloadedResource>(flies);
    assert_eq!(flies.map(|model| &model.0), Some(&spear));
}

#[test]
fn the_trail_of_an_arrow_is_on_its_tip() {
    let mut stage = Stage::new(&ARROW);
    stage.pass(0.1);
    let arrow = stage.seen("skill effect: arrow.bsr")[0].0;
    let world = stage.app.world_mut();
    let tip = world.spawn(ChildOf(arrow)).id();
    let skeleton = SkeletonBinding {
        bones: [("Bone01".to_string(), tip)].into_iter().collect(),
        bind_poses: default(),
    };
    let model = SpawnedFromResource(default());
    world.entity_mut(arrow).insert((skeleton, model));
    stage.pass(0.1);
    let world = stage.app.world();
    let glows = world.get::<Children>(tip).unwrap().iter();
    let glows = glows.map(|glow| world.get::<Name>(glow).unwrap().as_str());
    let glows: Vec<_> = glows.collect();
    assert_eq!(glows, ["arrow effect: tail.efp", "arrow effect: force.efp"]);
}

#[test]
fn shots_share_those_whom_they_strike() {
    let mut stage = Stage::new(&[&[
        (11, "3"),
        (13, "AT_MOV_1TAR"),
        (14, "MOV_STRAIGHT,0,100,100"),
        (18, "ball.efp"),
    ]]);
    stage.pass(0.1);
    stage.strikes(stage.victims);
    stage.pass(0.5);
    let world = stage.app.world_mut();
    let mut flights = world.query::<&Flight>();
    let mut goals: Vec<_> = flights.iter(world).map(|flight| flight.to).collect();
    goals.sort_by(|a, b| a.x.total_cmp(&b.x));
    let [first, second] = [Vec3::new(0.0, 0.0, -50.0), Vec3::new(50.0, 0.0, 0.0)];
    assert_eq!(goals, [first, first, second]);
}

/// It begins with the one at whom the caster aimed.
#[test]
fn a_blade_goes_through_all_whom_it_strikes() {
    let mut stage = Stage::new(&[&[
        (13, "AT_MOV_SPLASH"),
        (14, "MOV_STRAIGHT,0,100,100"),
        (18, "blade.efp"),
        (23, "burst.efp"),
    ]]);
    stage.pass(0.1);
    let [first, second] = stage.victims;
    stage.strikes([second, first]);
    stage.pass(1.0);
    let [first, second] = [Vec3::new(0.0, 0.0, -50.0), Vec3::new(50.0, 0.0, 0.0)];
    assert_eq!(stage.places("skill impact: burst.efp"), [first]);
    stage.pass(0.8);
    assert_eq!(stage.places("skill impact: burst.efp"), [first, second]);
}

/// It is as large as its victim. The right hand of who looks along -Z is on the side of +x.
#[test]
fn a_cut_is_on_the_victim_and_rolled_to_the_right_of_its_caster() {
    let mut stage = Stage::new(&[&[
        (6, "MOB_BASE"),
        (13, "AT_DMG_POS"),
        (18, "cut.efp"),
        (25, "SCT_RUT,90"),
    ]]);
    let [victim, _] = stage.victims;
    let large = Transform::from_scale(Vec3::splat(1.5));
    stage.app.world_mut().entity_mut(victim).insert(large);
    stage.pass(0.6);
    let cut = stage.seen("skill effect: cut.efp")[0].0;
    let place = stage.app.world().get::<Transform>(cut).unwrap();
    assert_eq!(place.translation, Vec3::NEG_Z * 50.0);
    assert_eq!(place.scale, SRO_MIRROR * 1.5);
    let up = place.rotation * Vec3::Y;
    assert!(up.distance(Vec3::X) < 1e-4, "{up}");
}

/// The first cut of the second clip of a sword.
#[test]
fn a_cut_that_leaves_it_to_the_blow_lies_as_the_sword_goes() {
    let mut stage = Stage::new(&[
        &[(13, "AT_DMG_POS"), (18, "cut.efp"), (25, "SCT_RUT,-1")],
        &[(13, "AT_DMG_POS"), (18, "nowhere.efp")],
    ]);
    stage.pass(0.6);
    let cut = stage.seen("skill effect: cut.efp")[0].0;
    let up = stage.app.world().get::<Transform>(cut).unwrap().rotation * Vec3::Y;
    let down = Quat::from_rotation_z(-150.0_f32.to_radians()) * Vec3::Y;
    assert!(up.distance(down) < 1e-4, "{up}");
    assert!(stage.seen("skill effect: nowhere.efp").is_empty());
}

/// It leaves to the far side of the victim, and does not burst at the caster.
#[test]
fn what_is_drawn_out_of_a_victim_swings_round_to_the_caster() {
    let mut stage = Stage::new(&[&[
        (13, "AT_SOURCE"),
        (14, "MOV_HWAN,0,60,60"),
        (18, "orb.efp"),
        (23, "burst.efp"),
    ]]);
    let mut way = Vec::new();
    for _ in 0..500 {
        stage.pass(0.01);
        way.extend(stage.places("skill effect: orb.efp"));
    }
    let farthest = way.iter().map(|at| at.z).fold(0.0, f32::min);
    assert!(farthest < -50.0, "{farthest}");
    let last = way.last().unwrap();
    assert!(last.length() < 10.0, "{last}");
    assert!(stage.places("skill effect: orb.efp").is_empty());
    assert!(stage.places("skill impact: burst.efp").is_empty());
}

/// It flies aside, and what it leaves goes out of sight together with it.
#[test]
fn ice_is_left_standing_on_its_way() {
    let mut stage = Stage::new(&[&[
        (12, "300,300"),
        (13, "AT_MOV_1TAR"),
        (14, "MOV_STRAIGHT,0,100,100"),
        (16, "true,90,50,10,3000,true"),
        (18, "ice.efp"),
    ]]);
    stage.pass(0.95);
    let ice = "skill effect: ice.efp";
    let standing = [-40.0, -30.0, -20.0, -10.0].map(|x| Vec3::X * x);
    assert_eq!(stage.places(ice)[1..], standing);
    stage.pass(0.2);
    let all = stage.seen(ice);
    let world = stage.app.world();
    let end = |&(ice, place): &(Entity, Vec3)| (place.x, world.get::<TimedEffect>(ice).is_some());
    let ends: Vec<_> = all.iter().map(end).collect();
    assert_eq!(ends, [-50.0, -40.0, -30.0, -20.0, -10.0].map(|x| (x, true)));
}

/// The arrow in his hand is gone at once, and what glows on him plays out. One that a later row
/// sends off goes with the rest of the cast, by `player::interrupt_incapacitated_casts`.
#[test]
fn who_is_stunned_lets_go() {
    let glow: Row = &[
        (2, "READY"),
        (3, "0"),
        (13, "AT_LOOP"),
        (18, "glow.efp"),
        (19, "Hand"),
    ];
    let mut stage = Stage::new(&[ARROW[0], glow]);
    stage.pass(0.2);
    assert_eq!(stage.places("skill effect: arrow.bsr").len(), 1);
    let stun = Stunned(Timer::from_seconds(2.0, TimerMode::Once));
    let caster = stage.caster;
    stage.app.world_mut().entity_mut(caster).insert(stun);
    stage.pass(0.1);
    assert!(stage.places("skill effect: arrow.bsr").is_empty());
    let glow = stage.seen("skill effect: glow.efp")[0].0;
    assert!(stage.app.world().get::<TimedEffect>(glow).is_some());
}
