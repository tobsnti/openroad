//! A monster's blow at a character: [`super::attack`] the other way round, with
//! the same frames, counters and rules of damage. When it strikes, at whom and
//! with what is its own business (`features/monster/fight.rs`).

use std::collections::{BTreeMap, HashMap};

use packets::agent::ingame::{
    ActionKind, DamageContent, EntityBarsUpdate, ObjectActionUpdate, PerEntityDamage, SkillEnd,
    BARS_FLAG_HP, BARS_SOURCE_DAMAGE,
};
use packets::Packet;

use super::attack::{seeing_both, SWING_WORD};
use super::damage::{self, Dice};
use super::wear::{self, Hits};
use super::{death, penalty, stance};
use crate::features::movement::api::rise;
use crate::refdata::AttackSkill;
use crate::registrar::Registrar;
use crate::tick::{steps, Stage};
use crate::world::World;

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
    target: u32,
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
        skill,
        instance: world.next_action(),
    };
    let (kind, dealt, counted) = if skill.cast.casting_ms == 0 {
        hits(world, &blow)
    } else {
        let at = world.steps() + steps(skill.cast.casting_ms);
        let landing = &mut world.state_mut::<Blows>().landing;
        landing.entry(at).or_default().push(blow);
        (ActionKind::None, 0, Hits::default())
    };
    let update = ObjectActionUpdate::Success {
        unknown: SWING_WORD,
        skill_id: skill.cast.skill,
        source: by,
        instance: blow.instance,
        target,
        kind,
    };
    let both = seeing_both(world, target, by);
    world.broadcast(&both, Packet::ObjectActionUpdate(update));
    if skill.cast.casting_ms == 0 {
        hurt(world, target, dealt, counted);
    }
}

/// Each step: the hits that are due land, unless the monster has died or the
/// character cannot be attacked any more.
fn step(world: &mut World) {
    let now = world.steps();
    let due = world.state_mut::<Blows>().landing.remove(&now);
    for blow in due.unwrap_or_default() {
        let alive = world.monster(blow.by).is_some_and(|m| m.hp > 0);
        if !alive || !death::attackable(world, blow.target) {
            continue;
        }
        let (kind, dealt, counted) = hits(world, &blow);
        let end = SkillEnd::Success {
            instance: blow.instance,
            target: blow.target,
            kind,
        };
        let both = seeing_both(world, blow.target, blow.by);
        world.broadcast(&both, Packet::SkillEnd(end));
        hurt(world, blow.target, dealt, counted);
    }
}

/// The hits of `blow`, taken off its target's HP, what they deal together and
/// how they went.
fn hits(world: &mut World, blow: &Blow) -> (ActionKind, u32, Hits) {
    let &Blow {
        by, target, skill, ..
    } = blow;
    let monster = world.monster(by).expect("who strikes is there");
    let row = world.refdata().monster(monster.ref_id);
    let row = row.expect("a placed monster has its row");
    let hitter = damage::monster_hitter(&row, &skill);
    let player = world.player(target).expect("it is there to be hit");
    let boosts = world.boosts(target);
    let guard = damage::guard(&player.character, &boosts, &skill, world.refdata());
    let mut hp = player.character.hp;
    let dice = &world.state::<Blows>().dice;
    let dice = dice.get(&by).and_then(|dice| dice.get(&skill.cast.skill));
    let mut dice = dice.copied().unwrap_or_default();
    let (hits, dealt) = damage::roll(&hitter, &guard, &skill, &mut hp, &mut dice, world.chance());
    let all = &mut world.state_mut::<Blows>().dice;
    all.entry(by).or_default().insert(skill.cast.skill, dice);
    let player = world.player_mut(target).expect("it was hit");
    player.character.hp = hp;
    let damage = DamageContent {
        instance_count: skill.hits,
        entities: vec![PerEntityDamage { target, hits }],
    };
    let counted = Hits::from(&damage);
    let damage = Some(damage);
    (ActionKind::Attack { damage }, dealt, counted)
}

/// After hits that `dealt` damage to character `uid`: it gets up if it sits,
/// even if they dealt none [F OpenVSRO, e404152d5], and is in a fight; what it
/// wears may lose a point, then its client, and no other, is told its HP
/// (0x3057), or it dies (3 of 3) [V capture, peer vSRO], which costs it EXP
/// ([`penalty`]). That it is told so before its death is [U]; both came in the
/// same millisecond (3 of 3).
fn hurt(world: &mut World, uid: u32, dealt: u32, counted: Hits) {
    rise(world, uid);
    stance::engage(world, uid);
    wear::armour(world, uid, counted);
    let player = world.player(uid).expect("it was hit");
    let (session, hp) = (player.session, player.character.hp);
    if dealt == 0 {
        return;
    }
    if hp == 0 {
        penalty::lose(world, uid);
        death::kill(world, uid);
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
