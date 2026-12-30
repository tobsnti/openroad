//! A layer: who goes into one is nowhere near who stays outside.

use crate::features::testing::fight::{lair, MANGNYANG};
use crate::features::testing::{arrive, character, frames, own_record, shard, steps};
use crate::features::travel::api::start_teleport;
use crate::layer::Layer;
use crate::nest::Tactics;
use crate::sight;
use crate::tick::STEPS_PER_SECOND;

/// Hero goes into a copy of the place where he and Ada stand, beside a Mangnyang
/// that attacks whom it sees. He knows nothing there of what he knew, Ada knows him
/// no longer, and the Mangnyang bites her alone. What comes up in his copy he alone
/// is shown. His record names world 63, copy 1.
#[test]
fn who_is_in_a_copy_is_nowhere_near_who_is_outside() {
    let cast = ["Hero", "Ada"].map(|name| character(name, 969.0, 1419.0));
    let (mut world, cast) = shard(lair(MANGNYANG, "0"), |_| {}, cast.to_vec());
    let [(h, hero), (a, ada)] = cast[..] else {
        panic!("two characters");
    };
    let outside = world.monsters().next().expect("it is placed").0;
    let here = world.player(hero).unwrap().character.position;
    let copy = here.in_layer(Layer::copy(63, 1));
    assert!(start_teleport(&mut world, hero, copy));
    let hero = arrive(&mut world, h);
    let sent = frames(&mut world, h);
    let extras = own_record(&world, &sent).extras.expect("it has them");
    assert_eq!(extras.world, 0x0001_003F);
    assert_eq!((world.known(h), world.known(a)), (vec![], vec![outside]));

    world.monster_mut(outside).unwrap().tactics = Tactics {
        sight: 100.0,
        aggressive: true,
        sees_hidden: false,
        ..Tactics::default()
    };
    steps(&mut world, 10 * STEPS_PER_SECOND);
    let hp = |uid| world.player(uid).unwrap().character.hp;
    assert!(hp(ada) < 239);
    assert_eq!(hp(hero), 239);

    let inside = world.place_monster(1933, copy).unwrap();
    sight::monster_returned(&mut world, inside);
    assert_eq!(world.known(h), [inside]);
    assert!(!world.knows(a, inside));
}
