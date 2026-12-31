//! Whom a buff is on: one character, or several at once.

use crate::refdata::{Area, Buff, Shape};
use crate::values::maxima;
use crate::walk::air_distance;
use crate::world::World;

/// Whom `buff` of the character `uid` is on, and what share of its fixed HP and MP
/// each gets, in percent. Without an area that is `target`, but what makes `uid` look like that
/// one is on `uid`. An area takes in the
/// living, and the dead too if it raises them, of the party of `uid`, or of all where
/// it takes in who is on its side, within its radius, which counts no bodies here, and
/// `uid` only if it says so or nobody else is there. A circle is around `uid`, but for what
/// calms the monsters in it around `target`. A chain starts from `target`, or for a buff that
/// asks for none from who around `uid` has the least of their HP left, and takes in the
/// nearest to that one [F OpenVSRO, e404152d5].
pub(super) fn whom(world: &World, uid: u32, buff: &Buff, target: u32) -> Vec<(u32, u32)> {
    let Some(area) = buff.area else {
        let on = if buff.masks.is_some() { uid } else { target };
        return vec![(on, 100)];
    };
    if buff.reveals.is_some() {
        return searched(world, uid, area, uid);
    }
    if buff.calms.is_some() {
        let found = searched(world, uid, area, target);
        let alone = found.is_empty() && !buff.targeted;
        return if alone { vec![(uid, 100)] } else { found };
    }
    let is_for_all = area.whom & 2 != 0;
    let all = match is_for_all {
        true => world.players().map(|(uid, _)| uid).collect(),
        false => world.comrades(uid),
    };
    let character = |of: u32| &world.player(of).expect("it is in the game").character;
    let around = |centre: u32| {
        let far = |of: &u32| air_distance(character(centre).position, character(*of).position);
        let mut around = all.clone();
        let able = |of: &u32| character(*of).hp > 0 || buff.revives.is_some();
        around.retain(|of| able(of) && far(of) <= area.radius);
        around.retain(|of| *of != uid || area.whom & 1 != 0);
        around.retain(|of| !is_for_all || !world.shuns(uid, *of));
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

/// Whom the character `uid` searches for the hidden, or calms: who lives in `area` around
/// `centre`, foe or not and hidden or not, by the bits 2 and 8 the characters but itself and
/// its party, and by the bit 16 the monsters [F OpenVSRO, e404152d5].
fn searched(world: &World, uid: u32, area: Area, centre: u32) -> Vec<(u32, u32)> {
    let centre = world.player(centre).expect("it is there");
    let here = centre.character.position;
    let party = world.comrades(uid);
    let characters = area.whom & (2 | 8) != 0;
    let players = world.players().filter(|(of, p)| {
        let lives = p.character.hp > 0;
        characters && lives && !party.contains(of)
    });
    let players = players.map(|(of, p)| (of, p.character.position));
    let too = area.whom & 16 != 0;
    let monsters = world.monsters().filter(|(_, m)| too && m.hp > 0);
    let monsters = monsters.map(|(of, m)| (of, m.position));
    let far = players
        .chain(monsters)
        .map(|(of, at)| (air_distance(here, at), of));
    let mut near: Vec<(f32, u32)> = far.filter(|(far, _)| *far <= area.radius).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(area.most);
    near.into_iter().map(|(_, of)| (of, 100)).collect()
}

/// What part of its HP the character `uid` has left.
pub(super) fn hp_left(world: &World, uid: u32) -> f32 {
    let c = &world.player(uid).expect("it is in the game").character;
    let (max_hp, _) = maxima(c, &world.boosts(uid));
    c.hp as f32 / max_hp as f32
}
