//! The potion of growth (TypeID 3/3/13/15). It is used on the item of a growth pet that is
//! out, and the pet gains more EXP for a time. That time runs on while the pet is not out.
//!
//! It is the only one of its class that can be had: what gives a pet more room or a skill to
//! fight with has neither a name nor a shop [V PK2], so this server refuses it.

use packets::agent::character_data::{ActiveBuff, CosExtra};
use packets::agent::ingame::{BuffAdd, BuffRemainTime, BuffRemove};
use packets::agent::pet::CosKind;
use packets::Packet;

use super::first_of;
use super::pets::{stored_mut, tell, Pet, Pets};
use super::rent::{in_bag, summoner};
use crate::clock::unix_now;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.item_on((3, 3, 13, 15), may_use, used);
    r.timer(Stage::Timers, tend);
    r.look(|world, uid, shown| {
        if let (Some(state), Some(potion)) = (&mut shown.state, on(world, uid)) {
            state.buffs.push(ActiveBuff {
                ref_skill_id: potion.skill,
                buff_instance_id: potion.instance,
                holder: None,
            });
        }
    });
}

/// The potion that a pet was given last, while it works.
#[derive(Clone, Copy)]
pub(super) struct Potion {
    /// Its skill, which is on the pet.
    pub skill: u32,
    /// When it is over, in Unix seconds.
    pub ends: u64,
    /// The instance of the skill on the pet as it is out now, which is not stored.
    pub instance: u32,
}

impl Potion {
    fn seconds_left(&self) -> u32 {
        let left = self.ends.saturating_sub(unix_now());
        u32::try_from(left).unwrap_or(u32::MAX)
    }

    fn works(&self) -> bool {
        self.seconds_left() > 0
    }
}

/// The skill of the potion `ref_id`, which is named in its second description, and for how
/// many seconds it works. `None` for what is no potion of growth.
fn skill_of(refdata: &RefData, ref_id: u32) -> Option<(u32, u64)> {
    let named = refdata.item(ref_id)?.param_desc(2)?;
    let name = named.strip_prefix("[PSU1:")?.split([',', ']']).next()?;
    let id = refdata.skill_named(name)?;
    percent_of(refdata, id)?;
    let ms = refdata.skill(id)?.param_after("dura")?;
    Some((id, u64::try_from(ms).ok()? / 1000))
}

/// How many percent of EXP the skill `id` adds.
fn percent_of(refdata: &RefData, id: u32) -> Option<u64> {
    let percent = refdata.skill(id)?.param_arg("expi", 1)?;
    u64::try_from(percent).ok()
}

// Why the potion is not used (0xB04C) [F OpenVSRO, e404152d5: CGItemExpendable].
const NOT_IN_BAG: u16 = 3;
const NO_GROWTH_PET: u16 = 3;
const NO_PET_OUT: u16 = 0x18B8;
const LEVEL_TOO_LOW: u16 = 0x186C;
/// "The selected item cannot be used together or the skill is already in use."
const WORKS_YET: u16 = 0x1894;
/// "Cannot be used", for what this server does not carry out [U].
const UNKNOWN: u16 = 0x183E;

/// Whether the potion `ref_id` can be given to the pet of the item in `slot`.
fn may_use(world: &World, uid: u32, ref_id: u32, slot: u32) -> Result<(), u16> {
    let refdata = world.refdata();
    let least = refdata.item(ref_id).and_then(|item| item.required_level());
    let level = u32::from(world.player(uid).expect("it uses an item").character.level);
    first_of([
        (skill_of(refdata, ref_id).is_none(), UNKNOWN),
        (least.is_some_and(|least| level < least), LEVEL_TOO_LOW),
        (!in_bag(world, uid, slot), NOT_IN_BAG),
    ])?;
    let pet = out(world, uid, slot).ok_or(NO_PET_OUT)?;
    let kind = world.companion(pet).map(|pet| pet.kind);
    let works = on(world, pet).is_some_and(|potion| potion.works());
    first_of([
        (kind != Some(CosKind::GrowthPet), NO_GROWTH_PET),
        (works, WORKS_YET),
    ])
}

/// The pet that the item in `slot` called and that is out and lives.
fn out(world: &World, uid: u32, slot: u32) -> Option<u32> {
    let serial = summoner(world, uid, slot)?.serial;
    let mut pets = world.companions_of(uid);
    let pet = pets.find(|(_, pet)| pet.kind.is_pet() && pet.summoner == serial && pet.hp > 0);
    pet.map(|(pet, _)| pet)
}

/// The potion of the pet `uid`, which is out.
fn on(world: &World, uid: u32) -> Option<Potion> {
    let summoner = world.companion(uid)?.summoner;
    world.state::<Pets>().0.get(summoner)?.potion
}

/// The potion `ref_id` works on the pet of the item in `slot` from now on. Who sees the pet
/// sees that (0xB0BD).
fn used(world: &mut World, uid: u32, ref_id: u32, slot: u32) {
    let (skill, seconds) = skill_of(world.refdata(), ref_id).expect("it was asked for");
    let pet = out(world, uid, slot).expect("it was asked for");
    let summoner = world.companion(pet).expect("just seen").summoner;
    let instance = world.next_action();
    stored_mut(world, summoner).potion = Some(Potion {
        skill,
        ends: unix_now() + seconds,
        instance,
    });
    let added = BuffAdd {
        unique_id: pet,
        ref_skill_id: skill,
        buff_instance_id: instance,
        skill_fields: Default::default(),
    };
    let observers = world.observers(pet);
    world.broadcast(&observers, Packet::BuffAdd(added));
    tell_left(world, pet);
}

/// The pet of the item `summoner` comes up again: its potion is on it anew, if it works yet.
pub(super) fn renew(world: &mut World, summoner: u64) {
    let instance = world.next_action();
    let pet = stored_mut(world, summoner);
    let works = pet.potion.filter(Potion::works);
    pet.potion = works.map(|potion| Potion { instance, ..potion });
}

/// The owner of the pet `uid` is told how long its potion still works (0x3206), if it has one.
pub(super) fn tell_left(world: &mut World, uid: u32) {
    let Some(potion) = on(world, uid) else {
        return;
    };
    let left = BuffRemainTime::Entity {
        unique_id: uid,
        buff_instance_id: potion.instance,
        remaining_ms: potion.seconds_left().saturating_mul(1000),
    };
    let owner = world.master(uid);
    tell(world, owner, Packet::BuffRemainTime(left));
}

/// Each second: the potions that are over are gone from the pets that are out (0xB072).
fn tend(world: &mut World) {
    if !fires(world.steps(), STEPS_PER_SECOND) {
        return;
    }
    let over = |uid| on(world, uid).filter(|potion| !potion.works());
    let pets = world.companions();
    let pets = pets.filter_map(|(uid, pet)| Some((uid, pet.summoner, over(uid)?.instance)));
    for (uid, summoner, instance) in pets.collect::<Vec<_>>() {
        stored_mut(world, summoner).potion = None;
        let ended = BuffRemove {
            buff_instance_ids: vec![instance],
        };
        let observers = world.observers(uid);
        world.broadcast(&observers, Packet::BuffRemove(ended));
    }
}

/// How many percent of EXP the potion adds for the pet `uid`.
pub(super) fn percent(world: &World, uid: u32) -> u64 {
    let potion = on(world, uid).filter(Potion::works);
    let percent = potion.and_then(|potion| percent_of(world.refdata(), potion.skill));
    percent.unwrap_or(0)
}

/// What the item of `pet` tells of its potion.
pub(super) fn extras(pet: &Pet) -> Vec<CosExtra> {
    let works = pet.potion.filter(Potion::works);
    let extra = works.map(|potion| CosExtra {
        kind: CosExtra::SKILL,
        id: potion.skill,
        seconds: i32::try_from(potion.seconds_left()).unwrap_or(i32::MAX),
        status: None,
    });
    extra.into_iter().collect()
}
