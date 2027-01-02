//! What a world does when those in it have done something ([`crate::trigger`]): the door opens and
//! the next monsters come when those before it are dead.

use std::collections::{BTreeMap, HashMap, HashSet};

use packets::agent::ingame::NoticeUpdate;
use packets::Packet;

use super::life;
use crate::layer::Layer;
use crate::registrar::Registrar;
use crate::sight;
use crate::trigger::{Condition, Deed, Event, Trigger, Whom};
use crate::walk::{in_region, in_world};
use crate::world::{SessionId, World};

/// How far from somebody the monsters that are sent come up at most, and how many there are at
/// most [F OpenVSRO, e404152d5].
const AROUND: f32 = 300.0;
const MOST: u8 = 250;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Runs>();
    r.on_enter(enters);
    r.on_kill(kills);
    r.on_close(|world, layer| {
        world.state_mut::<Runs>().0.remove(&layer);
    });
}

/// How far those in each layer have come.
#[derive(Default)]
struct Runs(BTreeMap<Layer, Run>);

#[derive(Default)]
struct Run {
    /// How many monsters of each hive were killed, by its number.
    killed: HashMap<u32, u32>,
    /// The triggers that are done for good, by their indexes in
    /// [`crate::refdata::RefData::triggers_in`].
    spent: HashSet<usize>,
}

fn run(world: &mut World, layer: Layer) -> &mut Run {
    world.state_mut::<Runs>().0.entry(layer).or_default()
}

/// The character `uid` has come into its layer.
fn enters(world: &mut World, uid: u32) {
    if let Some(player) = world.player(uid) {
        let layer = player.character.position.layer;
        happens(world, layer, Event::Enters, (uid, None));
    }
}

/// Monster `uid` was killed by `who`. The original counts only what a player kills itself; here
/// its animal does as well, or a wave that it killed one of would never end.
fn kills(world: &mut World, who: u32, uid: u32) {
    let Some(monster) = world.monster(uid) else {
        return;
    };
    let layer = monster.position.layer;
    if let Some(at) = monster.nest {
        let hive = world.refdata().nests_in(layer)[at].hive_id;
        *run(world, layer).killed.entry(hive).or_default() += 1;
    }
    happens(world, layer, Event::Kills, (who, Some(uid)));
}

/// `event` happens in `layer`, and its triggers do what they do. `who` came in, or killed the
/// monster `killed`.
fn happens(world: &mut World, layer: Layer, event: Event, (who, killed): (u32, Option<u32>)) {
    let run_so_far = world.state::<Runs>().0.get(&layer);
    let is_spent = |at: &usize| run_so_far.is_some_and(|run| run.spent.contains(at));
    let triggers = world.refdata().triggers_in(layer).iter().enumerate();
    let triggers = triggers.filter(|(at, trigger)| trigger.on == event && !is_spent(at));
    let go_off = triggers.filter(|(_, trigger)| {
        let mut asks = trigger.asks.iter();
        asks.all(|asked| is_true(world, layer, *asked, (who, killed)))
    });
    let go_off: Vec<(usize, Trigger)> = go_off.map(|(at, its)| (at, its.clone())).collect();
    for (at, trigger) in go_off {
        if !trigger.repeats {
            run(world, layer).spent.insert(at);
        }
        for deed in trigger.deeds {
            act(world, layer, who, deed);
        }
    }
}

/// Whether `asked` is true in `layer`, where `who` killed the monster `killed`, if any.
fn is_true(
    world: &World,
    layer: Layer,
    asked: Condition,
    (who, killed): (u32, Option<u32>),
) -> bool {
    let killed = killed.and_then(|uid| world.monster(uid));
    match asked {
        Condition::IsOf(model) => killed.is_some_and(|it| it.ref_id == model),
        Condition::HasRarity(rarity) => killed.is_some_and(|it| it.data.rarity == rarity),
        Condition::HasLevel(least, most) => {
            killed.is_some_and(|it| (least..=most).contains(&it.data.level))
        }
        Condition::KillerHasLevel(least, most) => {
            let killer = world.player(who);
            killer.is_some_and(|it| (least..=most).contains(&it.character.level))
        }
        Condition::HiveIsDead(hive) => {
            let nests = world.refdata().nests_in(layer).iter();
            let nests = nests.filter(|nest| nest.hive_id == hive);
            let all: u32 = nests.map(|nest| nest.count).sum();
            let run = world.state::<Runs>().0.get(&layer);
            let dead = run.and_then(|run| run.killed.get(&hive));
            dead.is_some_and(|dead| *dead >= all)
        }
    }
}

/// Does `deed` in `layer`, which `who` set off.
fn act(world: &mut World, layer: Layer, who: u32, deed: Deed) {
    match deed {
        Deed::Wake(nest) => life::wake(world, layer, nest),
        Deed::Switch { door, is_open } => world.switch_door(layer, &door, is_open),
        Deed::Tell { place, key, whom } => {
            let to = chosen(world, layer, who, whom).into_iter();
            let to = to.filter_map(|uid| Some(world.player(uid)?.session));
            let to: Vec<SessionId> = to.collect();
            let text = NoticeUpdate::TextAt { place, key };
            world.broadcast(&to, Packet::NoticeUpdate(text));
        }
        Deed::Send {
            ref_id,
            rarity,
            chance,
            count,
            whom,
        } => {
            if world.chance().f32() >= chance {
                return;
            }
            for uid in chosen(world, layer, who, whom) {
                for _ in 0..count.clamp(1, MOST) {
                    send(world, uid, (ref_id, rarity));
                }
            }
        }
    }
}

/// Those in `layer` that `whom` means, when `who` set it off.
fn chosen(world: &mut World, layer: Layer, who: u32, whom: Whom) -> Vec<u32> {
    let all = world.characters_in(layer);
    match whom {
        Whom::All => all,
        Whom::Anyone => world.chance().choice(all).into_iter().collect(),
        Whom::Who => vec![who],
    }
}

/// A monster of the model `ref_id` comes up somewhere around the character `uid`, before the wall
/// if one is in the way.
fn send(world: &mut World, uid: u32, (ref_id, rarity): (u32, u8)) -> Option<()> {
    let middle = world.player(uid)?.character.position;
    let data = world.refdata().monster_as(ref_id, rarity & 0xf)?;
    let heading = world.chance().u16(..);
    let mut up = life::around(middle, AROUND, world.chance());
    up.heading = heading;
    match world.refdata().ground.way(middle, in_world(up)) {
        Ok(height) => up.y = height,
        Err(wall) => {
            let (region, at) = in_region(wall);
            (up.region, up.x, up.y, up.z) = (region, at.x, at.y, at.z);
        }
    }
    let sent = world.place_monster(ref_id, up)?;
    let monster = world.monster_mut(sent)?;
    (monster.data, monster.hp) = (data, data.max_hp);
    sight::monster_returned(world, sent);
    world.appeared(sent);
    Some(())
}
