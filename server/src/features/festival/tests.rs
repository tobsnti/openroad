//! When a festival is held, in-process.

use super::{festivals, hold, is_held, Held};
use crate::features::testing::{empty_shard, steps};
use crate::refdata::RefData;
use crate::registrar::{Festival, Registrar};
use crate::tick::STEPS_PER_SECOND;

const LANTERNS: Festival = Festival {
    name: "lanterns",
    days: [(1, 1), (12, 31)],
    turn: |world, begins| world.state_mut::<Turns>().0.push(begins),
};

#[derive(Default)]
struct Turns(Vec<bool>);

fn lanterns(r: &mut Registrar) {
    r.state::<Turns>();
    r.festival(LANTERNS);
}

#[test]
fn a_festival_waits_for_the_operator() {
    let mut world = empty_shard(RefData::default(), lanterns, Vec::new());
    steps(&mut world, 11 * STEPS_PER_SECOND);
    assert!(world.state::<Turns>().0.is_empty());

    for held in [Held::OnItsDays, Held::Now, Held::Now] {
        assert!(hold(&mut world, "lanterns", held));
        steps(&mut world, 11 * STEPS_PER_SECOND);
    }
    assert_eq!(world.state::<Turns>().0, [true]);
    assert!(festivals(&world).contains(&("lanterns", true)));

    assert!(hold(&mut world, "lanterns", Held::Never));
    assert_eq!(world.state::<Turns>().0, [true, false]);
    assert!(festivals(&world).contains(&("lanterns", false)));
    assert!(!hold(&mut world, "carnival", Held::Now));
}

#[test]
fn the_days_may_go_on_into_the_next_year() {
    let held = |days, day| is_held(&Festival { days, ..LANTERNS }, day);
    let christmas = [(12, 24), (1, 1)];
    for day in [(12, 24), (12, 31), (1, 1)] {
        assert!(held(christmas, day), "{day:?}");
    }
    for day in [(12, 23), (1, 2), (7, 1)] {
        assert!(!held(christmas, day), "{day:?}");
    }
    let halloween = [(10, 25), (11, 1)];
    for day in [(10, 25), (10, 31), (11, 1)] {
        assert!(held(halloween, day), "{day:?}");
    }
    for day in [(10, 24), (11, 2), (1, 1)] {
        assert!(!held(halloween, day), "{day:?}");
    }
}
