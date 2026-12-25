//! A hurt monster in-process that neither walks of itself nor fights back.

use packets::agent::prelude::SelectEntityRequest;

use super::hero;
use crate::features::combat::api::kill;
use crate::features::testing::fight::{arena, armed, attack, MANGNYANG};
use crate::features::testing::{character, frames, of, row, send, shard};
use crate::walk::{in_world, Point};
use crate::world::World;

/// Hero leaves a Mangnyang 40 of its 54 HP at most, and his death ends its
/// fight, in which it would not walk away. It regains 3 HP every 120 steps until
/// it is whole, but misses the two beats while it walks and two while it is
/// frozen. Hero, who has it selected, is told each time (0x3057), and Bystander
/// is not.
#[test]
fn a_hurt_monster_regains_hp_every_4_seconds_when_it_stands() {
    let mut refdata = arena(MANGNYANG);
    let kind = [(1, "1933"), (9, "1"), (10, "2"), (11, "1"), (12, "1")];
    let still = row(105, &[&kind[..], &[(40, "3"), (59, "54")]].concat());
    refdata.add_characters(&still).unwrap();
    let cast = [hero(), character("Bystander", 969.0, 1419.0)];
    let (mut world, cast) = shard(refdata, |_| {}, cast.map(armed).into());
    let ((a, uid), (b, _)) = (cast[0], cast[1]);
    let mob = world.monsters().next().unwrap().0;
    send(&mut world, a, SelectEntityRequest { unique_id: mob });
    send(&mut world, a, attack(mob));
    let hp = |world: &World| world.monster(mob).unwrap().hp;
    while hp(&world) > 40 {
        world.step();
    }
    assert!(kill(&mut world, uid));
    let left = hp(&world);
    for session in [a, b] {
        frames(&mut world, session);
    }

    let mut told = Vec::new();
    for step in 0..30 * 120 {
        world.step();
        let seen = frames(&mut world, a).into_iter();
        let bars = seen.filter(|(opcode, _)| *opcode == 0x3057);
        told.extend(bars.map(|(_, body)| (step, body)));
        if told.len() == 2 && told[1].0 == step {
            let from = in_world(world.monster(mob).unwrap().position);
            let to = Point {
                x: from.x + 45.0,
                ..from
            };
            // 270 steps.
            assert!(world.walk_monster(mob, to, 5.0));
        }
        if told.len() == 4 && told[3].0 == step {
            let thawed = world.steps() + 270;
            world.monster_mut(mob).unwrap().still_until = thawed;
        }
    }
    let (at, bars): (Vec<u64>, Vec<_>) = told.into_iter().unzip();
    let gaps: Vec<u64> = at.windows(2).map(|two| two[1] - two[0]).collect();
    assert_eq!(gaps[..4], [120, 360, 120, 360]);
    assert!(gaps[4..].iter().all(|gap| *gap == 120), "{gaps:?}");
    let regained = (left..54).step_by(3).map(|hp| (hp + 3).min(54));
    let told = regained.map(|hp| {
        let rest = [&[0x10, 0, 5][..], &hp.to_le_bytes(), &[0; 4]].concat();
        of(mob, &rest)
    });
    assert_eq!(bars, told.collect::<Vec<_>>());
    let others = frames(&mut world, b);
    assert!(others.iter().all(|(opcode, _)| *opcode != 0x3057));
}
