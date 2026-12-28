//! What casting a skill takes of a character: the right weapon, the MP, what a bow
//! shoots, and the time until it casts the skill again.
//!
//! Idea: attacks and buffs are modules of their own, and both cast. What the
//! original checks and takes at every cast is here, so neither needs the other
//! for it.

use std::collections::{BTreeMap, HashMap};

use packets::agent::ingame::{
    EntityBarsUpdate, ObjectActionResponse, ObjectActionUpdate, BARS_FLAG_MP,
};
use packets::Packet;

use crate::ammo;
use crate::boosts::Value;
use crate::durability::is_broken;
use crate::refdata::Cast;
use crate::registrar::Registrar;
use crate::tick::steps;
use crate::values::{self, weapon, WEAPON_SLOT};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Cooldowns>();
    r.on_leave(|world, uid| {
        world.state_mut::<Cooldowns>().0.remove(&uid);
    });
}

/// The step from which each skill a character cast, or the skills of its
/// group, may be cast again, by the character's uid.
#[derive(Default)]
struct Cooldowns(BTreeMap<u32, HashMap<Cooling, u64>>);

/// Why a skill is refused (0xB070 `02 <code>`) [V original server].
const NO_MP: u16 = 0x3004;
const COOLING: u16 = 0x3005;
const WRONG_WEAPON: u16 = 0x300D;
/// "Insufficient arrows."
pub(crate) const NO_AMMO: u16 = 0x300E;
/// "Cannot attack because the weapon is broken."
pub(crate) const BROKEN_WEAPON: u16 = 0x300F;

/// The 0xB074 code that comes with a request refused on arrival [V original
/// server]; the vSRO server sent it with 57 of 57 for cooldown or MP
/// [V capture, peer vSRO].
const REFUSED: u16 = 0x4004;

/// The 0x3057 source of a skill's MP cost (28 of 28 near a cast)
/// [V capture, peer vSRO]; `packets` names none for it yet.
const SOURCE_COST: u16 = 0x04;

/// The refusal of a skill for `error` (0xB070 `02 <code>`), with the 0xB074
/// that tells how many actions still run or wait (`queue_len`).
pub(crate) fn refused(error: u16, queue_len: u8) -> [Packet; 2] {
    let update = ObjectActionUpdate::Failure { error };
    [Packet::ObjectActionUpdate(update), failed(queue_len)]
}

/// 0xB074 for a request refused on arrival.
pub(crate) fn failed(queue_len: u8) -> Packet {
    Packet::ObjectActionResponse(ObjectActionResponse::Failed {
        queue_len,
        error: REFUSED,
    })
}

/// Why `uid` may not cast `skill` now, if it may not, in the order the
/// original checks [V original server]: the skill or its group cools down
/// ([`Cooling`]), unless its Action_ReuseDelay is 0; or `uid` is [`unable`]
/// to. In between the original checks the states that bar a cast; none of them
/// exists here yet.
pub(crate) fn refusal(world: &World, uid: u32, skill: &Cast) -> Option<u16> {
    let cooldowns = world.state::<Cooldowns>().0.get(&uid);
    let cooling = cooldowns.and_then(|c| c.get(&Cooling::of(skill)));
    if skill.reuse_ms > 0 && cooling.is_some_and(|&from| world.steps() < from) {
        return Some(COOLING);
    }
    unable(world, uid, skill)
}

/// Why `uid` is not able to cast `skill`, or to end its cast, if it is not:
/// what it wears does not do ([`unfit`]), its MP falls short of the cost
/// ([`cost`]), or it has nothing to shoot ([`unloaded`]).
pub(crate) fn unable(world: &World, uid: u32, skill: &Cast) -> Option<u16> {
    let short = world.player(uid)?.character.mp < cost(world, uid, skill);
    let refusal = unfit(world, uid, skill).or(short.then_some(NO_MP));
    refusal.or(unloaded(world, uid, skill).then_some(NO_AMMO))
}

/// Whether `skill` shoots what `uid` does not wear.
pub(crate) fn unloaded(world: &World, uid: u32, skill: &Cast) -> bool {
    skill
        .ammo
        .is_some_and(|ammo| !ammo::loaded(world, uid, ammo))
}

/// Whether `skill` names gear of which `uid` wears no whole piece, which ends its
/// buff; the weapon it is cast with counts for the cast alone [F OpenVSRO,
/// e404152d5].
pub(crate) fn lost_gear(world: &World, uid: u32, skill: &Cast) -> bool {
    skill.gear.iter().any(Option::is_some) && unfit(world, uid, skill).is_some()
}

/// Why what `uid` wears does not do for `skill`, if it does not
/// [F OpenVSRO, e404152d5]: a skill that names gear wants a whole piece of it,
/// whatever the weapon. Any other wants no broken weapon ([`weapon_broke`])
/// and one of the types it names, bare hands type 1.
fn unfit(world: &World, uid: u32, skill: &Cast) -> Option<u16> {
    let c = &world.player(uid)?.character;
    let refdata = world.refdata();
    if skill.gear.iter().any(Option::is_some) {
        let mut error = WRONG_WEAPON;
        for item in &c.equipment {
            let gear = refdata.gear(item.ref_id);
            if gear.is_some() && skill.gear.contains(&gear) {
                if !is_broken(item, refdata) {
                    return None;
                }
                error = BROKEN_WEAPON;
            }
        }
        return Some(error);
    }
    let kind = refdata.weapon_kind(weapon(c));
    let named = |(a, b): (u8, u8)| kind.is_some_and(|k| k == a || k == b);
    if weapon_broke(world, uid, skill) {
        Some(BROKEN_WEAPON)
    } else {
        (!skill.weapons.is_none_or(named)).then_some(WRONG_WEAPON)
    }
}

/// Whether `uid` holds a broken weapon and `skill` asks for one, whichever it
/// names [F OpenVSRO, e404152d5].
pub(crate) fn weapon_broke(world: &World, uid: u32, skill: &Cast) -> bool {
    let equipment = world.player(uid).map(|player| &player.character.equipment);
    let mut worn = equipment.into_iter().flatten();
    let weapon = worn.find(|item| item.slot == WEAPON_SLOT);
    skill.weapons.is_some() && weapon.is_some_and(|item| is_broken(item, world.refdata()))
}

/// The MP `uid` pays for `skill`: its Consume_MP, less for a light armour set
/// ([`values::mp_percent`]), by what saves MP and by a passive skill. The original
/// adds a share of the maximum MP (Consume_MPRatio) [V original server]; that share
/// is 0 in all 30,661 rows of the user's skilldata, so it is left out.
fn cost(world: &World, uid: u32, skill: &Cast) -> u32 {
    let c = &world.player(uid).expect("who casts is a player").character;
    let percent = values::mp_percent(&c.equipment, world.refdata());
    let saved = world.boosts(uid).on(Value::MpSaved, 0.0) as u32;
    let mp = skill.mp * percent.saturating_sub(saved) / 100;
    let less = world.refdata().passive(&c.skills, skill.passives.mp);
    (f64::from(mp) * (1.0 - f64::from(less) / 100.0)) as u32
}

/// What a cast cools down: the group of its skill, when it has one, or else
/// the skill. A skill of a group is checked by the group's cooldown alone,
/// which every cast of a skill of the group sets [V original server]. In the
/// user's data SMASH A and D share group 2, and PIERCE A has 17.
#[derive(PartialEq, Eq, Hash)]
enum Cooling {
    Group(u8),
    Skill(u32),
}

impl Cooling {
    fn of(skill: &Cast) -> Self {
        match skill.group {
            0 => Cooling::Skill(skill.skill),
            group => Cooling::Group(group),
        }
    }
}

/// How long `skill` cools down from its 0xB070, in ms: its
/// Action_ReuseDelay, and for a skill with an action at least its casting
/// time and duration, which the original scales by the attack speed, 100
/// for a player [V original server]; when it takes other values is open
/// [U]. The vSRO server refused SMASH until 5.86 s after its cast and took it
/// from 5.98 s, where the user's data says 3 s; the original adds nothing to
/// the delay, so that server's data presumably holds about 6 s [S].
fn cooldown(skill: &Cast) -> u32 {
    match skill.duration_ms {
        0 => skill.reuse_ms,
        _ => skill.reuse_ms.max(skill.lasts_ms()),
    }
}

/// `uid` casts `skill` now, and it starts to cool down ([`cooldown`]).
pub(crate) fn cool(world: &mut World, uid: u32, skill: &Cast) {
    let from = world.steps() + steps(cooldown(skill));
    let cooldowns = world.state_mut::<Cooldowns>().0.entry(uid);
    cooldowns.or_default().insert(Cooling::of(skill), from);
}

/// `uid` pays the MP of `skill` ([`cost`]) and what it shoots as it takes effect.
pub(crate) fn pay(world: &mut World, uid: u32, skill: &Cast) {
    spend(world, uid, cost(world, uid, skill));
    if let Some(ammo) = skill.ammo {
        ammo::shoot(world, uid, ammo);
    }
}

/// `uid` has `mp` less, and its client alone is told what is left (0x3057): a client that
/// saw 7 imbues of another character was told nothing of their MP [V capture, peer vSRO].
pub(crate) fn spend(world: &mut World, uid: u32, mp: u32) {
    if mp == 0 {
        return;
    }
    let player = world.player_mut(uid).expect("who casts is a player");
    player.character.mp = player.character.mp.saturating_sub(mp);
    let bars = EntityBarsUpdate {
        unique_id: uid,
        source: SOURCE_COST,
        flag: BARS_FLAG_MP,
        hp: None,
        mp: Some(player.character.mp),
        unknown16: None,
        bad_status: None,
        bad_status_levels: Vec::new(),
    };
    let session = player.session;
    world.send(session, Packet::EntityBarsUpdate(bars));
}
