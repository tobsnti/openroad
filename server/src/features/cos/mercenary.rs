//! The mercenaries of a guild: its master reads a scroll (0x704C), and as many soldiers as its
//! guild may call stand at its side for 20 minutes. They are companions like the pets, but no item
//! of their owner stands for them, as the scroll is used up.
//!
//! Idea: what an owner has called is a [`Squad`] of its character, by the character's id in the
//! store: the model, until when the soldiers stay, until when no more may be called, and what each
//! has left of its HP while the owner is away. In the world the soldiers are companions and nothing
//! else keeps them, so whoever leaves, by a teleport or a logout, takes them along as that list of
//! HP, and they come up again where it enters [F OpenVSRO, e404152d5:
//! CGObjPC_COSManager::SpawnLoaded]. Whoever calls the soldiers is the guild's master, how many
//! the guild says ([`Registrar::mercenaries`]).

use std::f32::consts::TAU;
use std::mem;

use packets::agent::guild_mercenary::{
    MERCENARY_ATTACK, MERCENARY_DEFENCE, MERCENARY_HEALTH, MERCENARY_HIT,
};
use packets::agent::pet::{
    CosBody, CosKind, MercenariesReleaseRequest, PetData, PetUpdatePayload, PET_UPDATE_UNSUMMONED,
};
use packets::agent::prelude::{GuildMasterTransferAck, GuildMasterTransferRequest};
use packets::agent::wait::WaitUpdate;
use packets::Packet;

use super::first_of;
use super::pets::{falls, tell, updated, vanish};
use crate::boosts::{Boosts, Value};
use crate::clock::unix_now;
use crate::companion::{Companion, Task};
use crate::features::combat::api as combat;
use crate::features::movement::api::{motion, Motion};
use crate::features::travel::api::scroll_holds;
use crate::outfit;
use crate::persist::Kept;
use crate::refdata::MonsterRef;
use crate::registrar::{Phases, Registrar};
use crate::sight;
use crate::tick::{fires, Stage, STEPS_PER_SECOND};
use crate::waits;
use crate::walk::{distance, on_one_floor};
use crate::world::{Reason, SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    const MIGRATIONS: &[&str] = &[include_str!("migrations/mercenaries/0001_squads.sql")];
    r.persist::<Squads>("cos_mercenaries", MIGRATIONS);
    r.item_use((3, 3, 12, 1), may_call, call);
    r.handle(release, Phases::GAME);
    r.bars_request::<GuildMasterTransferRequest>(keeps_the_guild);
    r.timer(Stage::Ai, look);
    r.timer(Stage::Timers, tend);
    r.on_enter(arrives);
    r.on_leave(leaves);
    r.boosts(abilities);
    r.on_erase(|world, character| {
        world.state_mut::<Squads>().0.remove(character.id);
    });
}

/// What the characters have called, by their ids in the store.
pub(super) struct Squads(pub Kept<Squad, u32>);

#[derive(Clone)]
pub(super) struct Squad {
    /// The model of each of the soldiers.
    pub ref_id: u32,
    /// Until when they stay, in Unix seconds; `None` once they are gone.
    pub ends: Option<u64>,
    /// Until when no more may be called, in Unix seconds.
    pub locked_until: u64,
    /// What each of them has left of its HP, while their owner is out of the world.
    pub away: Vec<u32>,
}

// Why a scroll calls no mercenaries (0xB04C) [F OpenVSRO, e404152d5:
// CGItemExpendable::UseGuildItem].
const TELEPORTS: u16 = 0x1869;
const NOT_NOW: u16 = 5;
const CHANGES_SUIT: u16 = 0x189D;
const CHANGES_CAPE: u16 = 0x18AD;
const IN_CAPE: u16 = 0x18C8;
const LOCKED: u16 = 0x18BF;
const OTHER_PEOPLE: u16 = 0x18D2;
const NO_SUCH_SOLDIER: u16 = 0x1811;
/// Who has soldiers out calls none more [F OpenVSRO, e404152d5: CGObjPC_COSManager::CanSummon].
const ONE_IS_OUT: u16 = 0x18C9;

/// What a master is told that hands its guild over while the lock holds, as its soldiers are its
/// own [F OpenVSRO, e404152d5: CGuildManager::RequestB103].
const HANDS_OVER_WITH_SOLDIERS: u16 = 0x4C55;

/// How long after a call the next is refused, in seconds [F OpenVSRO, e404152d5:
/// CGObjPC_COSManager::OnCOSJob, CTimedJobManager::AddJob].
const LOCKED_FOR: u64 = 1200;

/// How far ahead of its owner a soldier comes up [F OpenVSRO, e404152d5:
/// CGObjPC_COSManager::SpawnCOS].
const AHEAD: f32 = 20.0;

/// How far a soldier sees past its own body, and how far from its owner a foe may draw it: the
/// 15 rows of `reftactics` of the soldiers have 130 and 500, the latter as the length of a chase
/// [V PK2]. From where it is measured they leave open; its owner is where it comes back to [U].
const SIGHT: f32 = 130.0;
const PURSUIT: f32 = 500.0;

/// Whether the scroll `scroll` calls the mercenaries of the guild of the character `uid` now.
/// The questions stand in the original's order, but for the one about a quest, which this server
/// does not know [F OpenVSRO, e404152d5: CGItemExpendable::UseGuildItem].
fn may_call(world: &World, uid: u32, scroll: u32) -> Result<(), u16> {
    let player = world.player(uid).expect("who uses an item is a player");
    let character = &player.character;
    let sits = matches!(motion(world, uid), Motion::Sits | Motion::Changes);
    let changing = outfit::changing(world, uid);
    world.mercenaries(uid).unwrap_or(Err(NOT_NOW))?;
    first_of([
        (scroll_holds(world, uid), TELEPORTS),
        (sits, NOT_NOW),
        (changing == Some(outfit::SUIT), CHANGES_SUIT),
        (changing == Some(outfit::CAPE), CHANGES_CAPE),
        (outfit::wears_cape(world, uid), IN_CAPE),
        (combat::casts(world, uid), NOT_NOW),
    ])?;
    let soldier = soldier(world, scroll, character.level);
    let people = world.refdata().country(character.ref_id).map(u32::from);
    let squad = world.state::<Squads>().0.get(character.id);
    first_of([
        (is_out(world, uid), ONE_IS_OUT),
        (
            squad.is_some_and(|squad| squad.locked_until > unix_now()),
            LOCKED,
        ),
        (
            soldier.is_some_and(|(_, country)| people != Some(country)),
            OTHER_PEOPLE,
        ),
        (soldier.is_none(), NO_SUCH_SOLDIER),
    ])
}

/// Who called soldiers does not hand its guild over until the lock on calling more is over.
fn keeps_the_guild(world: &World, uid: u32, _: &GuildMasterTransferRequest) -> Option<Vec<Packet>> {
    let owner = world.player(uid)?.character.id;
    let squad = world.state::<Squads>().0.get(owner)?;
    let refusal = GuildMasterTransferAck::of(Err(HANDS_OVER_WITH_SOLDIERS));
    let locked = squad.locked_until > unix_now();
    locked.then(|| vec![Packet::GuildMasterTransferAck(refusal)])
}

/// Whether the character `uid` has soldiers in the world.
fn is_out(world: &World, uid: u32) -> bool {
    let mut companions = world.companions_of(uid);
    companions.any(|(_, companion)| companion.kind == CosKind::Fellow)
}

/// The character `uid` read the scroll `scroll`: the soldiers of the guild come up, and stay as
/// long as the scroll says. Nothing happens if the user's data lack their model.
fn call(world: &mut World, uid: u32, scroll: u32) {
    let player = world.player(uid).expect("who uses an item is a player");
    let (id, level) = (player.character.id, player.character.level);
    let called = world.mercenaries(uid).and_then(Result::ok);
    let model = soldier(world, scroll, level).zip(called);
    let Some(((ref_id, _), count)) = model else {
        return;
    };
    let minutes = world.refdata().item(scroll).and_then(|row| row.param(1));
    let stay = u64::try_from(minutes.unwrap_or(0)).unwrap_or(0) * 60;
    let now = unix_now();
    let squad = Squad {
        ref_id,
        ends: Some(now + stay),
        locked_until: now + LOCKED_FOR,
        away: Vec::new(),
    };
    world.state_mut::<Squads>().0.insert(id, squad);
    waits::tell_penalty(world, uid, WaitUpdate::MERCENARIES, LOCKED_FOR);
    let hp = trained(world, uid, ref_id).map_or(0, |data| data.max_hp);
    for _ in 0..count {
        come_up(world, uid, ref_id, hp);
    }
}

/// The row of the soldier that the scroll `scroll` calls for a character of `level`, and the
/// people it is of. The scroll names the first row of its kind, and the rows follow it one for
/// each level [V PK2]; the refdata has no index of them, but one that may be asked for any id.
fn soldier(world: &World, scroll: u32, level: u8) -> Option<(u32, u32)> {
    let refdata = world.refdata();
    let name = refdata.item(scroll)?.param_desc(1)?;
    let first = (0..=u32::from(u16::MAX)).find(|id| refdata.code_name(*id) == Some(name))?;
    let ref_id = first + u32::from(level.checked_sub(1)?);
    let row = refdata.row(ref_id)?;
    let is_it = row.org_obj_code() == Some(name) && row.level() == Some(u32::from(level));
    is_it.then_some((ref_id, row.country()?))
}

/// What the server takes of the characterdata row of the soldier `ref_id`, as it does of the
/// rows of monsters and companions, which this kind is not among.
fn model_of(world: &World, ref_id: u32) -> Option<MonsterRef> {
    let row = world.refdata().row(ref_id)?;
    let level = row.level().and_then(|level| u8::try_from(level).ok());
    Some(MonsterRef {
        max_hp: row.max_hp()?,
        level: level.unwrap_or(0),
        regeneration: row.regeneration().unwrap_or(0),
        walk_speed: row.walk_speed().unwrap_or(0.0),
        run_speed: row.run_speed().unwrap_or(0.0),
        radius: row.radius() as f32,
        defense: row.physical_defence().map_or(0.0, |value| value as f32),
        absorption: row.physical_absorption().map_or(0.0, |value| value as f32),
        parry: row.parry_ratio().map_or(0.0, |value| value as f32),
        mag_defense: row.magical_defence() as f32,
        mag_absorption: row.magical_absorption() as f32,
        block: row
            .block_ratio()
            .and_then(|value| i32::try_from(value).ok())
            .unwrap_or(0),
        hit: row.hit_ratio() as f32,
        critical: i32::try_from(row.critical_ratio()).unwrap_or(0),
        ..MonsterRef::default()
    })
}

/// How much better each ability of a guild's mercenaries makes them, in percent [F OpenVSRO,
/// e404152d5: CGObjCOS_Mercenary::ApplyOwnerGuildBonus].
const BETTER: f32 = 35.0;

/// What its guild has made better at the companion `uid`, if it is a soldier, but for its HP
/// ([`trained`]).
///
/// The original's server keeps parameters for the defence and reads them nowhere, so a guild
/// pays there for nothing. Here each hit on the soldier loses that much of its damage [U].
fn abilities(world: &World, uid: u32) -> Boosts {
    let soldier = world.companion(uid);
    let soldier = soldier.filter(|companion| companion.kind == CosKind::Fellow);
    let has = soldier.map_or(0, |soldier| world.mercenary_abilities(soldier.owner));
    if has == 0 {
        return Boosts::default();
    }
    let mut attack = Boosts::default();
    attack.more(Value::PhyDamage, BETTER);
    attack.more(Value::MagDamage, BETTER);
    let all = [
        (MERCENARY_DEFENCE, Boosts::sparing(BETTER)),
        (MERCENARY_ATTACK, attack),
        (MERCENARY_HIT, Boosts::percent(Value::Hit, BETTER)),
        (MERCENARY_HIT, Boosts::percent(Value::Parry, BETTER)),
    ];
    let given = all.into_iter().filter(|(ability, _)| has & ability != 0);
    given.map(|(_, boosts)| boosts).sum()
}

/// The soldier `ref_id` with the HP that the guild of the character `uid` has given all of them.
fn trained(world: &World, uid: u32, ref_id: u32) -> Option<MonsterRef> {
    let mut data = model_of(world, ref_id)?;
    if world.mercenary_abilities(uid) & MERCENARY_HEALTH != 0 {
        let more = Boosts::percent(Value::MaxHp, BETTER);
        data.max_hp = more.on(Value::MaxHp, data.max_hp as f32) as u32;
    }
    Some(data)
}

/// Every second the soldiers that are out may have as many HP as their guild lets them by then.
/// Those they have stay, if they are not too many.
fn train(world: &mut World) {
    let all = world.companions();
    let soldiers = all.filter(|(_, companion)| companion.kind == CosKind::Fellow);
    let soldiers =
        soldiers.map(|(soldier, companion)| (soldier, companion.owner, companion.ref_id));
    for (soldier, owner, ref_id) in soldiers.collect::<Vec<_>>() {
        let data = trained(world, owner, ref_id).expect("it came up with them");
        let companion = world.companion_mut(soldier).expect("just listed");
        companion.data = data;
        companion.hp = companion.hp.min(data.max_hp);
    }
}

/// A soldier of the model `ref_id` with `hp` HP comes up ahead of the character `uid`, or before
/// the first wall there. Whoever sees it is shown it (0x3015), and its owner alone is told what
/// it has (0x30C8).
fn come_up(world: &mut World, uid: u32, ref_id: u32, hp: u32) {
    let Some(data) = trained(world, uid, ref_id) else {
        return;
    };
    let player = world.player(uid).expect("a soldier has an owner");
    let at = player.character.position;
    let guild = world.guild_name(player.character.id).to_owned();
    let ahead = f32::from(at.heading) / 65_536.0 * TAU;
    let place = world.refdata().ground.beside(at, ahead, AHEAD);
    let hp = hp.min(data.max_hp);
    let soldier = world.add_companion(Companion {
        owner: uid,
        summoner: 0,
        ref_id,
        kind: CosKind::Fellow,
        data,
        name: guild,
        hp,
        hgp: 0,
        spared_until: 0,
        hurt_by: 0,
        position: place.unwrap_or_else(|wall| wall),
        walk: None,
        speed: data.run_speed,
        task: Task::Follows,
        rests_until: 0,
    });
    // Its MP is that of its row, which is 0 in all 2100 rows of the user's data [V PK2].
    let body = CosBody {
        hp,
        mp: 0,
        growth: None,
        settings: None,
        name: None,
        inventory_size: 0,
        items: Vec::new(),
        owner: None,
        summon_slot: None,
    };
    let Some(session) = world.session_of(uid) else {
        return;
    };
    let sent = PetData::with_body(soldier, ref_id, &body, world.refdata().items());
    world.send(session, Packet::PetData(sent.expect("it carries nothing")));
}

/// The soldier `soldier` is gone from the windows of its owner `uid` (0x30C9).
fn tell_gone(world: &mut World, uid: u32, soldier: u32) {
    let gone = updated(soldier, PET_UPDATE_UNSUMMONED, PetUpdatePayload::Unsummoned);
    tell(world, uid, gone);
}

/// The soldiers of the character `uid` that are in the world, and how much HP each has.
fn soldiers(world: &World, uid: u32) -> Vec<(u32, u32)> {
    let all = world.companions_of(uid);
    let soldiers = all.filter(|(_, companion)| companion.kind == CosKind::Fellow);
    soldiers
        .map(|(soldier, companion)| (soldier, companion.hp))
        .collect()
}

/// The soldiers of the character `uid` go, and with them what lies of those that fell.
fn dismiss(world: &mut World, uid: u32) {
    for (soldier, hp) in soldiers(world, uid) {
        if hp > 0 {
            tell_gone(world, uid, soldier);
        }
        vanish(world, soldier);
    }
}

/// 0x725A: the character lets all its soldiers go. Nobody is answered, and no more may be
/// called before the time the first call set [F OpenVSRO, e404152d5:
/// CGObjPC_COSManager::ReleaseMercenaries].
fn release(
    world: &mut World,
    session: SessionId,
    _: MercenariesReleaseRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    dismiss(world, uid);
    Ok(())
}

/// The soldier `soldier` lost its last HP. Its owner forgets it at once, and its body lies there
/// for a while [F OpenVSRO, e404152d5: CGObjCOS_Summoned::DieDefault].
pub(super) fn dies(world: &mut World, soldier: u32) {
    let owner = falls(world, soldier);
    tell_gone(world, owner, soldier);
}

/// Once a second, as the monsters that attack of themselves look around, a soldier that follows
/// its owner goes for the foe it sees, and one that fights lets go of a foe that draws it too
/// far from its owner [F OpenVSRO, e404152d5: AI::CTactics::Handler_546CA0]. How it fights is
/// that of the pets (`battle`).
fn look(world: &mut World) {
    if !fires(world.steps(), STEPS_PER_SECOND) {
        return;
    }
    let all = world.companions();
    let living = all.filter(|(_, soldier)| soldier.kind == CosKind::Fellow && soldier.hp > 0);
    let tasks: Vec<(u32, Task)> = living.map(|(uid, soldier)| (uid, soldier.task)).collect();
    for (soldier, task) in tasks {
        match task {
            Task::Follows => {
                if let Some(foe) = foe_in_sight(world, soldier) {
                    world.companion_mut(soldier).expect("just listed").task = Task::Fights(foe);
                }
            }
            Task::Fights(foe) if strays(world, soldier, foe) => {
                world.companion_mut(soldier).expect("just listed").task = Task::Follows;
                world.halt_companion(soldier);
            }
            _ => {}
        }
    }
}

/// The nearest of those in sight of the soldier `uid` that its owner may attack: monsters, and
/// characters and companions that are its foes [F OpenVSRO, e404152d5:
/// CGObjCOS_Mercenary::IsEnemyDefault].
fn foe_in_sight(world: &World, uid: u32) -> Option<u32> {
    let soldier = world.companion(uid)?;
    let (owner, here) = (soldier.owner, soldier.position);
    let sight = SIGHT + soldier.data.radius;
    let near = sight::around(here, sight).flat_map(|square| {
        let placed = world.placed_in(square).iter().copied();
        placed.chain(world.players_in(square).map(|(player, _)| player))
    });
    let foes = near.filter_map(|foe| {
        let (at, _) = combat::stands(world, uid, foe)?;
        let gap = distance(here, at);
        let seen = gap <= sight && on_one_floor(here, at);
        let free = seen && combat::barred(world, owner, Some(foe)).is_none();
        free.then_some((gap, foe))
    });
    foes.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, foe)| foe)
}

/// Whether the foe `foe` of the soldier `uid` is more than [`PURSUIT`] from its owner.
fn strays(world: &World, uid: u32, foe: u32) -> bool {
    let owner = world
        .companion(uid)
        .and_then(|soldier| world.player(soldier.owner));
    let (Some(owner), Some((at, _))) = (owner, combat::stands(world, uid, foe)) else {
        return false;
    };
    distance(owner.character.position, at) > PURSUIT
}

/// Every second the soldiers whose time is over go, those that stay are [`train`]ed, and a squad
/// that has nothing left to say is forgotten [F OpenVSRO, e404152d5:
/// CGObjCOS_Mercenary::OnTick30s].
fn tend(world: &mut World) {
    if !fires(world.steps(), STEPS_PER_SECOND) {
        return;
    }
    train(world);
    let now = unix_now();
    let (mut over, mut done) = (Vec::new(), Vec::new());
    for (owner, squad) in world.state::<Squads>().0.iter() {
        match squad.ends {
            Some(ends) if ends <= now => over.push(owner),
            None if squad.locked_until <= now => done.push(owner),
            _ => {}
        }
    }
    let squads = &mut world.state_mut::<Squads>().0;
    for owner in done {
        squads.remove(owner);
    }
    for owner in over {
        let squads = &mut world.state_mut::<Squads>().0;
        if let Some(squad) = squads.get_mut(owner) {
            squad.ends = None;
            squad.away.clear();
        }
        let found = world
            .players()
            .find(|(_, player)| player.character.id == owner);
        if let Some(uid) = found.map(|(uid, _)| uid) {
            dismiss(world, uid);
        }
    }
}

/// The character `uid` leaves, and its soldiers with it, who come up again where it enters.
fn leaves(world: &mut World, uid: u32) {
    let soldiers = soldiers(world, uid);
    if soldiers.is_empty() {
        return;
    }
    let owner = world.player(uid).expect("it leaves only now").character.id;
    let away = soldiers.iter().map(|(_, hp)| *hp).filter(|hp| *hp > 0);
    let away: Vec<u32> = away.collect();
    if let Some(squad) = world.state_mut::<Squads>().0.get_mut(owner) {
        squad.away = away;
    }
    dismiss(world, uid);
}

/// The soldiers of the character `uid` that stay yet come up beside it, and its client is told
/// for how long it calls no more [F OpenVSRO, e404152d5].
fn arrives(world: &mut World, uid: u32) {
    let owner = world.player(uid).expect("who is in the game is a player");
    let owner = owner.character.id;
    let now = unix_now();
    let Some(squad) = world.state_mut::<Squads>().0.get_mut(owner) else {
        return;
    };
    let away = mem::take(&mut squad.away);
    let (ref_id, stays) = (squad.ref_id, squad.ends.is_some_and(|ends| ends > now));
    let locked = squad.locked_until.saturating_sub(now);
    waits::tell_penalty(world, uid, WaitUpdate::MERCENARIES, locked);
    if !stays {
        return;
    }
    for hp in away {
        come_up(world, uid, ref_id, hp);
    }
}

/// The squad of the character `uid`, for the tests of the module.
#[cfg(test)]
pub(super) fn squad_mut(world: &mut World, uid: u32) -> Option<&mut Squad> {
    let owner = world.player(uid)?.character.id;
    world.state_mut::<Squads>().0.get_mut(owner)
}
