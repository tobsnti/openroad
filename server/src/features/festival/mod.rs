//! What goes on only at some time of the year: snow everywhere, the monsters and the people of
//! a season.
//!
//! Idea: a module says what its festival does when it begins and when it ends, and on which
//! days it is held ([`Registrar::festival`]). This one begins and ends them. The original has
//! no such calendar: its operators begin each festival by hand [F OpenVSRO, e404152d5]. So all
//! of them wait here too, until the operator begins one or lets it keep to its days ([`hold`]).

pub(crate) mod api;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use crate::clock::{civil_time, unix_now};
use crate::registrar::{Festival, Registrar};
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::World;

/// How often the server looks at the calendar.
const LOOKS: u64 = 10 * STEPS_PER_SECOND;

/// When a festival is held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Held {
    #[default]
    Never,
    Now,
    OnItsDays,
}

#[derive(Default)]
struct Festivals {
    held: BTreeMap<&'static str, Held>,
    /// Those that go on.
    on: BTreeSet<&'static str>,
}

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Festivals>();
    r.timer(Stage::World, |world| {
        if fires(world.steps(), LOOKS) {
            look(world);
        }
    });
}

/// Has the festival `name` held as `held` says. False if there is none.
pub fn hold(world: &mut World, name: &str, held: Held) -> bool {
    let registrar = world.registrar();
    let mut festivals = registrar.festivals().iter();
    let Some(festival) = festivals.find(|festival| festival.name == name) else {
        return false;
    };
    let state = world.state_mut::<Festivals>();
    state.held.insert(festival.name, held);
    look(world);
    true
}

/// Every festival, and whether it goes on.
pub fn festivals(world: &World) -> Vec<(&'static str, bool)> {
    let on = &world.state::<Festivals>().on;
    let registrar = world.registrar();
    let names = registrar.festivals().iter().map(|festival| festival.name);
    names.map(|name| (name, on.contains(name))).collect()
}

/// Begins and ends the festivals that are due to.
fn look(world: &mut World) {
    let [_, month, day, ..] = civil_time(unix_now());
    for festival in world.registrar().festivals() {
        let Festivals { held, on } = world.state_mut();
        let goes_on = match held.get(festival.name).copied().unwrap_or_default() {
            Held::Never => false,
            Held::Now => true,
            Held::OnItsDays => is_held(festival, (month, day)),
        };
        let turns = if goes_on {
            on.insert(festival.name)
        } else {
            on.remove(festival.name)
        };
        if turns {
            (festival.turn)(world, goes_on);
        }
    }
}

fn is_held(festival: &Festival, day: (u32, u32)) -> bool {
    let [first, last] = festival.days;
    if first <= last {
        (first..=last).contains(&day)
    } else {
        day >= first || day <= last
    }
}
