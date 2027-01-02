//! A trial through which somebody goes with the character, who brings it to where the way ends.
//!
//! Idea: it is a companion like those that a quest has the character catch ([`World::lead`]), which
//! goes after its owner and is gone when that dies. So all that the trial does is to look once a
//! second whether it is still there, and where the two are. The copy closes when it is not, and the
//! character gives the quest up where it comes to ([`super::give_up_others`]).
//!
//! In the original a character that lost its companion stays there until the time is up
//! [F OpenVSRO, e404152d5]. Here it is brought back soon.

use super::{hold_all, note, over, pass, tell, time_left, Trials, FAREWELL, SAID};
use crate::features::combat::api::play_scene;
use crate::features::quest::foe::come_up;
use crate::features::travel::api as travel;
use crate::layer::Layer;
use crate::quests::{Escort, Trial};
use crate::store::Position;
use crate::walk::distance;
use crate::world::World;

/// How many seconds the last thing that the companion says takes [F OpenVSRO, e404152d5].
const LAST: u32 = 10;

/// How many seconds before the end the player is told that the time is running out.
const LATE: [u32; 2] = [600, 300];

/// What the second `now` brings in the copy `layer`, through which the character `hero` brings
/// the companion of an `escort`.
pub(super) fn goes_on(
    world: &mut World,
    layer: Layer,
    (hero, now): (u32, u32),
    trial: &Trial,
    escort: &Escort,
) {
    let run = &world.state::<Trials>().0[&layer];
    let (id, arrived) = (run.quest, run.arrived);
    let Some(since) = now.checked_sub(trial.waits) else {
        return;
    };
    if since == 0 {
        world.lead(hero, escort.companion);
        if let Some((companion, greets)) = led(world, hero, escort).zip(escort.greets.as_ref()) {
            world.says(companion, greets);
        }
        tell(world, &[hero], &escort.begins);
        return time_left(world, &[hero], id, trial.lasts);
    }
    let companion = led(world, hero, escort);
    if let Some(arrived) = arrived {
        return rests(world, layer, (hero, now), arrived, escort, companion);
    }
    let Some(companion) = companion.filter(|_| since < trial.lasts) else {
        let stays = if since < trial.lasts { FAREWELL } else { 0 };
        return over(world, layer, id, now + stays);
    };
    if is_there(world, if escort.brings { companion } else { hero }, escort) {
        note(world, layer, |run| run.arrived = Some(now));
        hold_all(world, layer, rest(escort));
        if let Some((scene, seconds)) = &escort.scene {
            play_scene(world, hero, scene, *seconds);
        }
        return rests(world, layer, (hero, now), now, escort, Some(companion));
    }
    let left = trial.lasts - since;
    if let Some((_, text)) = LATE
        .iter()
        .zip(&escort.late)
        .find(|(late, _)| **late == left)
    {
        tell(world, &[hero], text);
        time_left(world, &[hero], id, left);
    }
    if since.checked_rem(trial.every) == Some(0) {
        for helper in &trial.helpers {
            come_up(world, layer, helper);
        }
    }
}

/// The unique id of the companion of the `escort`, if the character `hero` has it.
fn led(world: &World, hero: u32, escort: &Escort) -> Option<u32> {
    let mut all = world.companions_of(hero);
    let its = all.find(|(_, companion)| companion.ref_id == escort.companion);
    its.map(|(uid, _)| uid)
}

/// Whether `uid`, the character or its companion, is where the way ends.
fn is_there(world: &World, uid: u32, escort: &Escort) -> bool {
    let ground = &world.refdata().ground;
    let companion = world.companion(uid);
    let companion = companion.map(|its| ground.place(its.walk, its.position));
    let character = world.player(uid).map(|player| player.character.position);
    let here = companion.or(character).expect("both are in the copy");
    let near =
        |(place, reach): &(Position, f32)| distance(here, place.in_layer(here.layer)) <= *reach;
    escort.ends.iter().any(near)
}

/// How many seconds they are there before the trial is over.
fn rest(escort: &Escort) -> u32 {
    let says = match escort.says.len() as u32 {
        0 => 0,
        says => SAID * (says - 1) + LAST,
    };
    escort.scene.as_ref().map_or(says, |(_, seconds)| *seconds)
}

/// They have been where the way ends since the second `arrived`: the companion speaks, and then
/// the trial is passed.
fn rests(
    world: &mut World,
    layer: Layer,
    (hero, now): (u32, u32),
    arrived: u32,
    escort: &Escort,
    companion: Option<u32>,
) {
    let id = world.state::<Trials>().0[&layer].quest;
    let since = now - arrived;
    if since >= rest(escort) {
        pass(world, layer, id);
        if let Some(out) = escort.out {
            travel::start_teleport(world, hero, out);
        }
        return over(world, layer, id, now);
    }
    let text = escort.says.get((since / SAID) as usize);
    if let Some((companion, text)) = companion.zip(text).filter(|_| since % SAID == 0) {
        world.says(companion, text);
    }
}
