use packets::agent::ingame::{LogoutRequest, LOGOUT_MODE_EXIT};

use crate::features::festival::api::{hold, Held};
use crate::features::testing::fight::arena;
use crate::features::testing::scene::{itemdata, Scene};
use crate::features::testing::{character, frames, row, send, shard};
use crate::store::{Character, Item};

/// The red firework and the spinning one, which nobody can use.
fn fireworks() -> String {
    let rows = [("63", "1"), ("67", "0")].map(|(id, can_use)| {
        let type_ids = [(9, "3"), (10, "3"), (11, "6"), (12, "1")];
        row(161, &[&type_ids[..], &[(1, id), (24, can_use)]].concat())
    });
    rows.join("\n")
}

/// Hero with two red fireworks in slot 0x0D and a spinning one in slot 0x0E, and Ada beside.
fn scene() -> Scene {
    let mut refdata = itemdata();
    refdata.add_items(&fireworks()).unwrap();
    let hero = Character {
        bag: vec![Item::new(0x0D, 63, 2), Item::new(0x0E, 67, 1)],
        ..character("Hero", 969.0, 1419.0)
    };
    let cast = vec![hero, character("Ada", 979.0, 1419.0)];
    let (world, who) = shard(refdata, |_| {}, cast);
    Scene { world, who }
}

/// Witness: [F OpenVSRO, e404152d5] alone.
#[test]
fn who_stands_by_is_told_which_firework_is_lit() {
    scene().play(
        "A> 704C 0D 6C0B
         A< B04C 01 0D 0100 6C0B
         A< 305C {A} 3F 000000
         B< 305C {A} 3F 000000",
    );
}

/// Witness: [F OpenVSRO, e404152d5] alone.
#[test]
fn a_firework_that_nobody_can_use_stays_in_the_bag() {
    scene().play(
        "A> 704C 0E 6C0B
         A< B04C 02 3E18",
    );
}

/// Witness: [F OpenVSRO, e404152d5] alone.
#[test]
fn who_logs_out_lights_nothing() {
    let mut scene = scene();
    let hero = scene.who[0].0;
    let mode = LOGOUT_MODE_EXIT;
    send(&mut scene.world, hero, LogoutRequest { mode });
    frames(&mut scene.world, hero);
    scene.play(
        "A> 704C 0D 6C0B
         A< B04C 02 6B18",
    );
}

/// Then about one monster in ten leaves a firework, but none that nobody can light. Before that
/// and after it none does.
#[test]
fn at_new_year_monsters_leave_fireworks() {
    let mut refdata = arena("");
    refdata.add_items(&fireworks()).unwrap();
    let hero = character("Hero", 969.0, 1419.0);
    let place = hero.position;
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let hero = cast[0].1;
    let monster = world.place_monster(1933, place).unwrap();
    let mut left = |held| {
        assert!(hold(&mut world, "fireworks", held));
        let left = (0..1000).flat_map(|_| world.more_drops(hero, monster));
        left.collect::<Vec<_>>()
    };
    assert_eq!(left(Held::Never), []);
    let fireworks = left(Held::Now);
    assert!((50..150).contains(&fireworks.len()), "{}", fireworks.len());
    let red = (hero, Item::one(0, 63));
    assert!(fireworks.iter().all(|firework| *firework == red));
    assert_eq!(left(Held::Never), []);
}
