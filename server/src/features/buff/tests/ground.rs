//! What lies on the ground and is on who stands there: [`HARMONY`], which Hero casts at
//! his place.

use packets::agent::cape::CapeRequest;
use packets::agent::entity_spawn::SpawnKind;

use super::others::{four, of};
use crate::features::buff::cast::running;
use crate::features::testing::{fight, frames, record, send, steps};
use crate::skill_object::SkillObject;
use crate::world::World;

/// The object that lies there, after the 2 s of the cast and the 0.3 s until it looks
/// around it.
fn laid(world: &mut World) -> (u32, SkillObject) {
    steps(world, 60 + 10);
    let (uid, object) = world.skill_objects().next().expect("it lies there");
    (uid, *object)
}

/// It is on who stands within 60 units of it, in his party or not. Who goes loses it, he
/// too, and who comes gets it. After 300 s it goes, and the buff with it
/// [F OpenVSRO, e404152d5].
#[test]
fn a_circle_on_the_ground_is_on_who_stands_in_it() {
    let (mut world, all) = four(true);
    let on = |world: &World| all.map(|(_, uid)| running(world, uid).len());
    let [(a, hero), (_, near), (_, far), (stranger, _)] = all;
    send(&mut world, a, fight::cast(155));
    let (uid, object) = laid(&mut world);
    assert_eq!(on(&world), [1, 1, 0, 1]);
    let shown = record(&mut world, stranger, uid);
    let circle = SpawnKind::Skill {
        unknown: 0x54,
        skill_id: 155,
    };
    assert_eq!(shown.kind, circle);
    for (uid, x) in [(hero, 1224.0), (near, 1030.0), (far, 1029.0)] {
        of(&mut world, uid).position.x = x;
    }
    steps(&mut world, 9);
    assert_eq!(on(&world), [0, 0, 1, 1]);
    let left = object.ends - world.steps();
    steps(&mut world, left - 1);
    assert_eq!(on(&world), [0, 0, 1, 1]);
    frames(&mut world, stranger);
    steps(&mut world, 10);
    assert_eq!(on(&world), [0; 4]);
    let gone = (0x3016, uid.to_le_bytes().to_vec());
    assert!(frames(&mut world, stranger).contains(&gone));
}

/// It goes with its caster, whether he dies or leaves the world [F OpenVSRO, e404152d5].
#[test]
fn a_circle_on_the_ground_goes_with_its_caster() {
    for leaves in [false, true] {
        let (mut world, [(a, hero), (_, near), ..]) = four(true);
        send(&mut world, a, fight::cast(155));
        laid(&mut world);
        assert_eq!(running(&world, near).len(), 1);
        if leaves {
            world.disconnect(a);
        } else {
            of(&mut world, hero).hp = 0;
        }
        steps(&mut world, 9);
        assert_eq!(running(&world, near).len(), 0);
        assert_eq!(world.skill_objects().count(), 0);
    }
}

/// No matter who cast it, unlike a buff that is given to some [F OpenVSRO, e404152d5].
#[test]
fn a_circle_on_the_ground_is_on_an_enemy_too() {
    let (mut world, all) = four(false);
    let [(a, _), _, _, (d, _)] = all;
    for (session, cape) in [(a, 1), (d, 3)] {
        send(&mut world, session, CapeRequest { cape });
    }
    steps(&mut world, 301);
    send(&mut world, a, fight::cast(155));
    laid(&mut world);
    assert_eq!(all.map(|(_, uid)| running(&world, uid).len()), [1, 1, 0, 1]);
}
