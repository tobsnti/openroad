//! Whom a buff is on: one character, or several at once.

use crate::refdata::{Buff, Shape};
use crate::values::maxima;
use crate::walk::{apart, in_world};
use crate::world::World;

/// Whom `buff` of the character `uid` is on, and what share of its fixed HP and MP
/// each gets, in percent. Without an area that is `target`. An area takes in the
/// living, and the dead too if it raises them, of the party of `uid`, or of all where
/// it takes in who is on its side, within its radius, which counts no bodies here, and
/// `uid` only if it says so or nobody else is there. A circle is around `uid`. A chain
/// starts from `target`, or for a buff that asks for none from who around `uid` has the
/// least of their HP left, and takes in the nearest to that one [F OpenVSRO, e404152d5].
pub(super) fn whom(world: &World, uid: u32, buff: &Buff, target: u32) -> Vec<(u32, u32)> {
    let Some(area) = buff.area else {
        return vec![(target, 100)];
    };
    let all = match area.whom & 2 {
        0 => world.comrades(uid),
        _ => {
            let all = world.players().map(|(uid, _)| uid);
            all.filter(|other| !world.shuns(uid, *other)).collect()
        }
    };
    let character = |of: u32| &world.player(of).expect("it is in the game").character;
    let around = |centre: u32| {
        let place = |of: u32| in_world(character(of).position);
        let far = |of: &u32| apart(place(centre), place(*of));
        let mut around = all.clone();
        let able = |of: &u32| character(*of).hp > 0 || buff.revives.is_some();
        around.retain(|of| able(of) && far(of) <= area.radius);
        around.retain(|of| *of != uid || area.whom & 1 != 0);
        around.sort_by(|a, b| far(a).total_cmp(&far(b)));
        around
    };
    let left = |of: &u32| hp_left(world, *of);
    let first = match area.shape {
        Shape::Chain if buff.targeted => target,
        Shape::Chain => {
            let weakest = around(uid)
                .into_iter()
                .min_by(|a, b| left(a).total_cmp(&left(b)));
            weakest.unwrap_or(uid)
        }
        _ => uid,
    };
    let mut others = around(first);
    others.retain(|of| *of != first);
    others.truncate(area.most - 1);
    let left_out = first == uid && area.whom & 1 == 0 && !others.is_empty();
    let mut whom = Vec::from_iter((!left_out).then_some((first, 100)));
    let mut share = 100;
    for other in others {
        share = share * area.share / 100;
        whom.push((other, share));
    }
    whom
}

/// What part of its HP the character `uid` has left.
pub(super) fn hp_left(world: &World, uid: u32) -> f32 {
    let c = &world.player(uid).expect("it is in the game").character;
    let (max_hp, _) = maxima(c, &world.boosts(uid));
    c.hp as f32 / max_hp as f32
}
