//! A monster's blow at a character: [`super::attack`] the other way round, with
//! the same frames, counters and rules of damage. When it strikes, at whom and
//! with what is its own business (`features/monster/fight.rs`).
//!
//! In the saddle the mount takes the blow for its rider: the frames name the
//! mount, and its row and its HP are what the hits reckon with [F OpenVSRO,
//! 3fd41c714].

use std::collections::{BTreeMap, HashMap};

use packets::agent::ingame::{
    ActionKind, DamageContent, EntityBarsUpdate, ObjectActionUpdate, PerEntityDamage, SkillEnd,
    SkillEvent, BARS_FLAG_HP, BARS_SOURCE_DAMAGE,
};
use packets::Packet;

use super::attack::{seeing_both, SWING_WORD};
use super::damage::{self, Dice};
use super::wear::{self, Hits};
use super::{death, penalty, stance};
use crate::features::buff::api as buff;
use crate::features::movement::api::{dismount, rise, tell_mount_hp};
use crate::refdata::AttackSkill;
use crate::registrar::Registrar;
use crate::tick::{steps, Stage};
use crate::walk::{in_world, span};
use crate::world::World;

/// How near those of the party are that take a part of each hit [F OpenVSRO, e404152d5].
const SHARED_WITHIN: f32 = 1000.0;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Blows>();
    r.timer(Stage::Combat, step);
    r.on_kill(|world, _, uid| {
        world.state_mut::<Blows>().dice.remove(&uid);
    });
}

#[derive(Default)]
struct Blows {
    /// Those with a casting time, by the step their hits land.
    landing: BTreeMap<u64, Vec<Blow>>,
    /// The counters of each monster's skills.
    dice: HashMap<u32, HashMap<u32, Dice>>,
}

#[derive(Clone, Copy)]
struct Blow {
    by: u32,
    /// The character it is meant for.
    target: u32,
    /// Who takes it: the character, or the mount under it.
    takes: u32,
    skill: AttackSkill,
    instance: u32,
}

/// Monster `by` strikes character `target` with `skill`, and who sees both is
/// told (0xB070). The hits come along, or in a 0xB071 a casting time later (18
/// of 18) [V capture, peer vSRO].
pub(crate) fn strike(world: &mut World, by: u32, target: u32, skill: AttackSkill) {
    let blow = Blow {
        by,
        target,
        takes: world.mover(target),
        skill,
        instance: world.next_action(),
    };
    let (kind, toll) = if skill.cast.casting_ms == 0 {
        hits(world, &blow)
    } else {
        let at = world.steps() + steps(skill.cast.casting_ms);
        let landing = &mut world.state_mut::<Blows>().landing;
        landing.entry(at).or_default().push(blow);
        (ActionKind::None, Toll::default())
    };
    let update = ObjectActionUpdate::Success {
        unknown: SWING_WORD,
        skill_id: skill.cast.skill,
        source: by,
        instance: blow.instance,
        target: blow.takes,
        kind,
    };
    let both = seeing_both(world, target, Some(by));
    world.broadcast(&both, Packet::ObjectActionUpdate(update));
    if skill.cast.casting_ms == 0 {
        hurt(world, &blow, toll);
    }
}

/// Each step: the hits that are due land, unless the monster has died or froze,
/// the character cannot be attacked any more, or it got on or off a mount since.
fn step(world: &mut World) {
    let now = world.steps();
    let due = world.state_mut::<Blows>().landing.remove(&now);
    for blow in due.unwrap_or_default() {
        let by = world.monster(blow.by);
        let strikes = by.is_some_and(|m| m.hp > 0 && m.still_until <= now);
        let there = world.mover(blow.target) == blow.takes;
        if !strikes || !there || !death::attackable(world, blow.target) {
            continue;
        }
        let (kind, toll) = hits(world, &blow);
        let end = SkillEnd::Success {
            instance: blow.instance,
            target: blow.takes,
            kind,
        };
        let both = seeing_both(world, blow.target, Some(blow.by));
        world.broadcast(&both, Packet::SkillEnd(end));
        hurt(world, &blow, toll);
    }
}

/// What the hits of a blow deal together to who takes them and how they went, and who
/// takes which parts of them for it.
#[derive(Default)]
struct Toll {
    dealt: u32,
    counted: Hits,
    parts: Vec<(u32, Vec<u32>)>,
}

/// Who takes a part of each hit on character `uid` while a buff on it says so
/// ([`buff::divides`]), and how many percent together: the living of the party it shares
/// the EXP with, [`SHARED_WITHIN`] of it. In the saddle nobody does, for the mount takes
/// the hits [F OpenVSRO, e404152d5].
fn others(world: &World, uid: u32) -> (u32, Vec<u32>) {
    let percent = buff::divides(world, uid).filter(|_| world.mount(uid).is_none());
    let Some(percent) = percent else {
        return (0, Vec::new());
    };
    let character = |of: u32| &world.player(of).expect("it is in the game").character;
    let place = |of: u32| in_world(character(of).position);
    let near = |of: &u32| span(place(*of), place(uid)) <= SHARED_WITHIN;
    let mut others = world.hunters(uid);
    others.retain(|of| *of != uid && character(*of).hp > 0 && near(of));
    (percent, others)
}

/// The hits of `blow`, taken off the HP of who takes them, and their [`Toll`]. Who holds a
/// link to its target takes a part of each hit first ([`buff::taker`]), then the others
/// theirs of the rest, or nobody if that is less than 1 each [F OpenVSRO, e404152d5].
fn hits(world: &mut World, blow: &Blow) -> (ActionKind, Toll) {
    let &Blow {
        by,
        target,
        takes,
        skill,
        ..
    } = blow;
    let monster = world.monster(by).expect("who strikes is there");
    let hitter = damage::monster_hitter(&monster.data, &skill);
    let player = world.player(target).expect("it is there to be hit");
    let (guard, mut hp) = match world.mount(target) {
        Some(mount) => {
            let row = world.refdata().mount(mount.ref_id);
            let row = row.expect("a mount has its row");
            (damage::monster_guard(&row, &skill), mount.hp)
        }
        None => {
            let boosts = world.boosts(target);
            let guard = damage::guard(&player.character, &boosts, &skill, world.refdata());
            (guard, player.character.hp)
        }
    };
    let dice = &world.state::<Blows>().dice;
    let dice = dice.get(&by).and_then(|dice| dice.get(&skill.cast.skill));
    let mut dice = dice.copied().unwrap_or_default();
    let taker = buff::taker(world, target, skill.magical);
    let taker = taker.filter(|_| world.mount(target).is_none());
    let (percent, others) = others(world, target);
    let (mut taken, mut parts) = (Vec::new(), Vec::new());
    let share = |amount: u32| {
        let part = taker.map_or(0, |(_, percent)| amount * percent / 100);
        taken.extend((part > 0).then_some(part));
        let amount = amount - part;
        let kept = amount * (100 - percent) / 100;
        match (amount - kept).checked_div(others.len() as u32) {
            None | Some(0) => amount,
            Some(part) => {
                parts.push(part);
                kept
            }
        }
    };
    let blow = (hitter, guard);
    let (hits, dealt) = damage::roll(
        &blow,
        None,
        &skill,
        share,
        &mut hp,
        &mut dice,
        world.chance(),
    );
    let all = &mut world.state_mut::<Blows>().dice;
    all.entry(by).or_default().insert(skill.cast.skill, dice);
    match world.mount_mut(target) {
        Some(mount) => mount.hp = hp,
        None => world.player_mut(target).expect("it was hit").character.hp = hp,
    }
    let damage = DamageContent {
        instance_count: skill.hits,
        entities: vec![PerEntityDamage {
            target: takes,
            hits,
        }],
    };
    let taken = taker.map(|(uid, _)| (uid, taken));
    let parts = others.into_iter().map(|uid| (uid, parts.clone()));
    let toll = Toll {
        dealt,
        counted: Hits::from(&damage),
        parts: taken.into_iter().chain(parts).collect(),
    };
    let damage = Some(damage);
    (ActionKind::Attack { damage }, toll)
}

/// After the hits of `blow`: its target gets up if it sits, even if they dealt none
/// [F OpenVSRO, e404152d5], and is in a fight, in the saddle too [U]; what it wears may
/// lose a point, then it has [`lost`] what they dealt, and after it the others their
/// parts.
fn hurt(world: &mut World, blow: &Blow, toll: Toll) {
    let uid = blow.target;
    rise(world, uid);
    stance::engage(world, uid);
    world.stir(uid);
    if world.mount(uid).is_none() {
        wear::armour(world, uid, toll.counted);
    }
    if toll.dealt > 0 {
        lost(world, uid);
    }
    for (uid, parts) in toll.parts {
        let lives = world.player(uid).is_some_and(|p| !p.dead);
        if lives && !parts.is_empty() {
            take_part(world, uid, blow.skill.cast.skill, &parts);
        }
    }
}

/// Character `uid`, or the mount under it, takes the `parts` of the hits of `skill` on
/// another, and who knows it is told (0xB0BC). It does not get up for them and is in
/// no fight [F OpenVSRO, e404152d5].
fn take_part(world: &mut World, uid: u32, skill: u32, parts: &[u32]) {
    let dealt: u32 = parts.iter().sum();
    let take = |hp: &mut u32| {
        *hp = hp.saturating_sub(dealt);
        *hp == 0
    };
    let killing_blow = match world.mount_mut(uid) {
        Some(mount) => take(&mut mount.hp),
        None => take(&mut world.player_mut(uid).expect("it is there").character.hp),
    };
    let event = SkillEvent::Damage {
        ref_skill_id: skill,
        killing_blow,
        target: world.mover(uid),
        damage: parts.to_vec(),
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::SkillEvent(event));
    lost(world, uid);
}

/// Character `uid` has lost HP: its client, and no other, is told what is left (0x3057),
/// or it dies (3 of 3) [V capture, peer vSRO], which costs it EXP ([`penalty`]) and is
/// told to the modules ([`Registrar::on_death`]). That it is told of the EXP before its
/// death is [U]; both came in the same millisecond (3 of 3).
///
/// In the saddle the mount has lost them: without any left that is gone, and its rider on
/// foot [F OpenVSRO, 3fd41c714].
fn lost(world: &mut World, uid: u32) {
    if let Some(mount) = world.mount(uid) {
        if mount.hp == 0 {
            dismount(world, uid);
        } else {
            tell_mount_hp(world, uid, BARS_SOURCE_DAMAGE);
        }
        return;
    }
    let player = world.player(uid).expect("it was hit");
    let (session, hp) = (player.session, player.character.hp);
    if hp == 0 {
        penalty::lose(world, uid);
        death::kill(world, uid);
        world.died(uid);
        return;
    }
    let bars = EntityBarsUpdate {
        unique_id: uid,
        source: BARS_SOURCE_DAMAGE,
        flag: BARS_FLAG_HP,
        hp: Some(hp),
        mp: None,
        unknown16: None,
        bad_status: None,
        bad_status_levels: Vec::new(),
    };
    world.send(session, Packet::EntityBarsUpdate(bars));
}
