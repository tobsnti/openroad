//! Who takes hits: a monster, a companion, or a character, for which its mount takes them
//! in the saddle. The uid of a target is its own, and that of the character then
//! [F OpenVSRO, e404152d5].

use packets::agent::pet::CosKind;

use super::ailment;
use super::attack::{CHARACTER_RADIUS, NO_TARGET};
use super::blow::{radius, striker};
use super::damage::{self, Guard};
use super::death;
use super::knockdown;
use crate::boosts::{Returns, Value};
use crate::features::buff::api as buff;
use crate::monster::Monster;
use crate::outfit::is_robbed_by;
use crate::refdata::{AttackSkill, MonsterRef};
use crate::registrar::Assault;
use crate::sight;
use crate::store::Position;
use crate::values;
use crate::walk::{air_distance, distance};
use crate::world::{Player, World};

/// One of the two is in a town.
const TOWN: u16 = 0x3018;
/// The target cannot be attacked now.
const SPARED: u16 = 0x3020;
const SAME_PARTY: u16 = 0x3022;

/// Why the character `uid` may not attack `target`, if it may not: of the robbers it may its
/// foes ([`is_robbed_by`]) and every other monster, and of the characters that live its foes
/// ([`World::foes`]) and whom else a module lets it ([`World::assault`]), if both are outside
/// of the towns and in no party together. A companion that lives counts as its owner, a dead
/// one too, but nobody may attack a grab pet. Around itself, which has no `target`, it may not
/// strike in a town [F OpenVSRO, e404152d5]. A monster of a match may not be attacked before
/// that has begun ([`World::in_match`]), and of a structure or a guard the war for its fortress
/// says it ([`World::structure_barred`]). Nobody may attack whom it cannot aim at ([`aims`]).
pub(crate) fn barred(world: &World, uid: u32, target: Option<u32>) -> Option<u16> {
    let in_town = |p: &Player| {
        let region = p.character.position.region;
        !world.refdata().is_battlefield(region)
    };
    let own = world.player(uid)?;
    let Some(target) = target else {
        return in_town(own).then_some(TOWN);
    };
    if let Some(monster) = world.monster(target) {
        if monster.structure.is_some() {
            return world.structure_barred(uid, target);
        }
        if let Some(code) = monster
            .guard
            .and_then(|_| world.structure_barred(uid, target))
        {
            return Some(code);
        }
        let is_foe = |side| is_robbed_by(world.refdata(), &own.character, side);
        let may = monster.data.side.is_none_or(is_foe)
            && aims(world, uid, target)
            && world.in_match(target) != Some(false);
        return (!may).then_some(NO_TARGET);
    }
    let owner = world.master(target);
    let other = world.player(owner)?;
    let there = match world.companion(target) {
        Some(pet) => pet.hp > 0 && pet.kind != CosKind::GrabPet,
        None => !other.dead,
    };
    if uid == owner || !there {
        Some(NO_TARGET)
    } else if !death::attackable(world, target) {
        Some(SPARED)
    } else if !aims(world, uid, target) {
        Some(NO_TARGET)
    } else if in_town(own) || in_town(other) {
        Some(TOWN)
    } else if world.comrades(uid).contains(&owner) {
        Some(SAME_PARTY)
    } else if let Some(code) = world.attack_barred(uid, owner) {
        Some(code)
    } else if world.foes(uid, owner) {
        None
    } else {
        match world.assault(uid, owner) {
            Some(Assault::Open | Assault::Aimed) => None,
            Some(Assault::Barred(code)) => Some(code),
            None => Some(NO_TARGET),
        }
    }
}

/// Whether an attack of `uid` that hits more than its target takes in `other` of those that
/// it may hit ([`known`]): a monster's does, if it is a foe ([`is_foe`]) that it does not fear.
/// That of a character or its companion takes in one that the character may attack ([`barred`]),
/// but no character that has to be aimed at.
pub(super) fn taken_in(world: &World, uid: u32, other: u32) -> bool {
    if world.monster(uid).is_some() {
        return is_foe(world, uid, other) && !ailment::fears(world, uid, other);
    }
    let [uid, owner] = [uid, other].map(|uid| world.master(uid));
    let aimed = || world.player(owner).is_some() && !world.foes(uid, owner);
    barred(world, uid, Some(other)).is_none()
        && !(aimed() && world.assault(uid, owner) == Some(Assault::Aimed))
}

/// Where the monster, the companion or the character `uid` is and whether it walks.
pub(super) fn at(world: &World, uid: u32) -> Option<(Position, bool)> {
    let (position, walk) = if let Some(monster) = world.monster(uid) {
        (monster.position, monster.walk)
    } else if let Some(companion) = world.companion(uid) {
        (companion.position, companion.walk)
    } else {
        let player = world.player(uid)?;
        (player.character.position, player.walk)
    };
    Some((position, walk.is_some()))
}

/// Where `uid` is and whether it walks, if it can be struck ([`standing`]) and `by` can aim at it
/// ([`aims`]).
pub(crate) fn stands(world: &World, by: u32, uid: u32) -> Option<(Position, bool)> {
    standing(world, uid).filter(|_| aims(world, by, uid))
}

/// Whether `by` sees `uid` ([`buff::sees`]) and is not afraid of it ([`ailment::fears`]).
fn aims(world: &World, by: u32, uid: u32) -> bool {
    buff::sees(world, by, uid) && !ailment::fears(world, by, uid)
}

/// Where `uid` is and whether it walks ([`at`]), if it can be struck ([`death::attackable`]). Not
/// of a structure, which only a basic attack of a character strikes ([`place`]).
fn standing(world: &World, uid: u32) -> Option<(Position, bool)> {
    let is_structure = world.monster(uid).is_some_and(|m| m.structure.is_some());
    at(world, uid).filter(|_| !is_structure && death::attackable(world, uid))
}

/// Where `uid` is and whether it walks, if the monster `by` strikes it ([`stands`]): no character
/// that is a stone, and only its foes ([`is_foe`]) [F OpenVSRO, e404152d5].
pub(crate) fn exposed(world: &World, by: u32, uid: u32) -> Option<(Position, bool)> {
    stands(world, by, uid).filter(|_| !is_statue(world, uid) && is_foe(world, by, uid))
}

/// Whether the monster `by` would strike `uid`: another monster only if one of both is confused,
/// and a guard of a fortress only a character that may strike it too, or a companion of such a
/// one.
fn is_foe(world: &World, by: u32, uid: u32) -> bool {
    if world.monster(uid).is_some() {
        let confused = |uid| ailment::confused(world, uid).is_some();
        return confused(by) || confused(uid);
    }
    let is_guard = world.monster(by).is_some_and(|its| its.guard.is_some());
    !is_guard || world.structure_barred(world.master(uid), by).is_none()
}

fn is_statue(world: &World, uid: u32) -> bool {
    world.player(uid).is_some() && buff::petrified(world, uid)
}

/// Where `target` is, and what the bodies of both add to a reach, if it lives, the character
/// `uid` may attack it and `skill` reaches it, standing or lying ([`knockdown::taken`]). Of a
/// structure it is the place nearest to `uid`, and no body counts ([`super::batter`]).
pub(super) fn aim(
    world: &World,
    uid: u32,
    target: u32,
    skill: Option<u32>,
) -> Option<(Position, f32)> {
    let (at, radius) = place(world, uid, target, skill)?;
    if barred(world, uid, Some(target)).is_some() {
        return None;
    }
    let Some(structure) = world.monster(target).and_then(|m| m.structure) else {
        return Some((at, CHARACTER_RADIUS + radius));
    };
    let from = world.player(uid)?.character.position;
    let edge = world.refdata().beside_structure(structure.place, from);
    Some((edge.unwrap_or(at), 0.0))
}

/// Where `target` is, and the radius of its body, if `skill` of `uid` reaches it, whether
/// that may attack it or not. A character's skill may be for other characters alone, or for none
/// ([`SkillDataRow::is_for`]) [F OpenVSRO, e404152d5].
///
/// [`SkillDataRow::is_for`]: sro_textdata::skilldata::SkillDataRow::is_for
fn place(world: &World, uid: u32, target: u32, skill: Option<u32>) -> Option<(Position, f32)> {
    knockdown::taken(world, uid, target, skill)?;
    let monster = world.monster(target);
    if skill.is_some() && monster.is_some_and(Monster::takes_no_skill) {
        return None;
    }
    let cast = skill.filter(|_| world.player(uid).is_some());
    let row = cast.and_then(|skill| world.refdata().skill(skill));
    if row.is_some_and(|row| !row.is_for(world.player(target).is_some())) {
        return None;
    }
    let position = match monster.filter(|m| m.structure.is_some()) {
        Some(structure) => (structure.hp > 0).then_some(structure.position)?,
        None => standing(world, target)?.0,
    };
    Some((position, radius(world, target)))
}

/// Whom `skill` of `uid` may hit besides its target, each with its [`place`]: those that the
/// client of the character, or of the owner of the companion, knows, or the [`prey`] of a
/// monster. A strike at many looks at nobody else: the world holds tens of thousands of
/// monsters.
pub(super) fn known(
    world: &World,
    uid: u32,
    skill: Option<u32>,
) -> impl Iterator<Item = (u32, Position, f32)> + '_ {
    let known = match world.player(world.master(uid)) {
        Some(player) => world.known(player.session),
        None => prey(world, uid),
    };
    known.into_iter().filter_map(move |target| {
        let (at, radius) = place(world, uid, target, skill)?;
        Some((target, at, radius))
    })
}

/// Whom `skill` of the character `uid` may hit less than `radius` away from `centre`, where it
/// lies: whom that one may attack ([`taken_in`]), whether its client knows them or not. No body
/// counts [F OpenVSRO, e404152d5].
pub(super) fn near(
    world: &World,
    uid: u32,
    skill: u32,
    centre: Position,
    radius: f32,
) -> impl Iterator<Item = u32> + '_ {
    let characters = world.players().map(|(character, _)| character);
    let companions = world.companions().map(|(companion, _)| companion);
    let squares = sight::around(centre, radius);
    let placed = squares.flat_map(move |square| world.placed_in(square).iter().copied());
    characters
        .chain(companions)
        .chain(placed)
        .filter(move |other| {
            let there = place(world, uid, *other, Some(skill));
            there.is_some_and(|(at, _)| air_distance(centre, at) < radius)
                && taken_in(world, uid, *other)
        })
}

/// The characters whose clients know the monster `uid`, one that hides from it too, and
/// their companions, but no mercenary [F OpenVSRO, e404152d5].
fn prey(world: &World, uid: u32) -> Vec<u32> {
    let observers = world.observers(uid).into_iter();
    let characters = observers.filter_map(|session| world.uid(session).ok());
    let with_pets = characters.flat_map(|owner| {
        let pets = world.companions_of(owner).map(|(pet, _)| pet);
        std::iter::once(owner).chain(pets.filter(|pet| !world.is_mercenary(*pet)))
    });
    with_pets.filter(|uid| !is_statue(world, *uid)).collect()
}

/// The row of the monster, the companion or the mount `uid`.
pub(super) fn creature(world: &World, uid: u32) -> Option<MonsterRef> {
    if let Some((_, data)) = striker(world, uid) {
        return Some(data);
    }
    let (_, mount) = world.ridden(uid)?;
    world.refdata().mount(mount.ref_id)
}

/// The level of `uid`, or 0 if it is gone.
pub(super) fn level(world: &World, uid: u32) -> u8 {
    match world.player(uid) {
        Some(player) => player.character.level,
        None => creature(world, uid).map_or(0, |creature| creature.level),
    }
}

/// What `target` may give back of a hit of `by`, if it [`answers`] that.
pub(super) fn returns(world: &World, by: u32, target: u32) -> Option<Returns> {
    let returns = world.boosts(target).returns()?;
    answers(world, by, target, returns.range).then_some(returns)
}

/// The skill on `target` that may stun `by` for a hit, if it [`answers`] that.
pub(super) fn stuns(world: &World, by: u32, target: u32) -> Option<u32> {
    let (skill, range) = buff::stuns(world, target)?;
    answers(world, by, target, range).then_some(skill)
}

/// Whether a hit of `by` comes back upon it from `target`: not upon a structure, nor from as
/// far away as `range`, nor in the saddle, for the mount takes the hits [F OpenVSRO,
/// e404152d5].
fn answers(world: &World, by: u32, target: u32, range: f32) -> bool {
    let from = standing(world, by);
    let to = standing(world, target).filter(|_| !world.rides(target));
    let places = from.zip(to);
    places.is_some_and(|((from, _), (to, _))| distance(from, to) < range)
}

/// How `uid`, or the mount under it, defends itself against `skill`.
pub(super) fn guard(world: &World, uid: u32, skill: &AttackSkill) -> Guard {
    let uid = world.mover(uid);
    let boosts = world.boosts(uid);
    if let Some(player) = world.player(uid) {
        return damage::guard(&player.character, &boosts, skill, world.refdata());
    }
    let creature = creature(world, uid).expect("it is there to be hit");
    let mut guard = damage::monster_guard(&creature, skill);
    let defense = if skill.magical {
        Value::MagDefense
    } else {
        Value::PhyDefense
    };
    guard.defense = boosts.on(defense, guard.defense);
    guard.parry = boosts.on(Value::Parry, guard.parry).max(1.0);
    guard.taken = boosts.taken(skill.magical);
    guard.suffers = boosts.on(Value::Suffered, 1.0);
    let monster = world.monster(uid);
    guard.frail = monster.is_some_and(|monster| world.is_guest(monster.ref_id));
    guard
}

/// The most HP of `uid`, or of the mount under it.
pub(super) fn most_hp(world: &World, uid: u32) -> u32 {
    most_own_hp(world, world.mover(uid))
}

/// The most HP of `uid` itself, in the saddle too.
pub(super) fn most_own_hp(world: &World, uid: u32) -> u32 {
    let boosts = world.boosts(uid);
    if let Some(player) = world.player(uid) {
        return values::maxima(&player.character, &boosts).0;
    }
    let most = creature(world, uid).map_or(0, |creature| creature.max_hp);
    (u64::from(most) * u64::from(100 - boosts.lost(Value::MaxHp)) / 100) as u32
}

/// The HP that hits on `uid` are taken off.
pub(super) fn hp(world: &mut World, uid: u32) -> &mut u32 {
    let struck = world.mover(uid);
    own_hp(world, struck)
}

/// The HP of `uid` itself, in the saddle too.
pub(super) fn own_hp(world: &mut World, uid: u32) -> &mut u32 {
    if world.player(uid).is_some() {
        let player = world.player_mut(uid).expect("it is there");
        return &mut player.character.hp;
    }
    if world.monster(uid).is_some() {
        return &mut world.monster_mut(uid).expect("it is there").hp;
    }
    if world.companion(uid).is_some() {
        return &mut world.companion_mut(uid).expect("it is there").hp;
    }
    let (rider, _) = world.ridden(uid).expect("it is there to be hit");
    &mut world.mount_mut(rider).expect("just seen").hp
}
