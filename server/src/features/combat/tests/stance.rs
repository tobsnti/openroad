//! The fight a character is in, as its client and the others see it.

use packets::agent::entity_spawn::SpawnKind;
use packets::agent::ingame::STATE_KIND_COMBAT;

use crate::features::combat::api::engage;
use crate::features::testing::{character, empty_shard, enter, frames, of, record, steps};
use crate::refdata::RefData;
use crate::tick::STEPS_PER_SECOND;
use crate::world::World;

/// Hero gives or takes a hit 10 steps after a beat of his timer, and once more
/// 5 s later. He and Bystander are told once that he is in a fight, and at the
/// twentieth beat after the last hit, 590 steps later, that it is over. Late,
/// who comes meanwhile, is shown it with him.
#[test]
fn a_fight_lasts_until_the_twentieth_beat_after_the_last_hit() {
    let cast = ["Hero", "Bystander", "Late"].map(|name| character(name, 969.0, 1419.0));
    let mut world = empty_shard(RefData::default(), |_| {}, cast.into());
    let (a, hero) = enter(&mut world, "Hero");
    let (b, _) = enter(&mut world, "Bystander");
    let told = |world: &mut World| {
        [a, b].map(|session| {
            let states = frames(world, session).into_iter();
            let states = states.filter(|(opcode, _)| *opcode == 0x30BF);
            let states = states.map(|(_, body)| body);
            let of_fights = |body: &Vec<u8>| body[4] == STATE_KIND_COMBAT;
            states.filter(of_fights).collect::<Vec<_>>()
        })
    };
    steps(&mut world, 10);
    engage(&mut world, hero);
    steps(&mut world, 5 * STEPS_PER_SECOND);
    engage(&mut world, hero);
    let (late, _) = enter(&mut world, "Late");
    let SpawnKind::Player { bytes, .. } = record(&mut world, late, hero).kind else {
        panic!("a character is a player");
    };
    assert_eq!(bytes.fighting, 1);
    steps(&mut world, 589);
    let fights = vec![of(hero, &[8, 1])];
    assert_eq!(told(&mut world), [fights.clone(), fights]);
    steps(&mut world, 1);
    let over = vec![of(hero, &[8, 0])];
    assert_eq!(told(&mut world), [over.clone(), over]);
}
