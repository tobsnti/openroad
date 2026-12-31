//! A match of a flag war: the keys to the gates, the flag, and what who wins gets
//! [F OpenVSRO, e404152d5].
//!
//! Idea: each team has a camp, and monsters come into both. One of them in each has a key,
//! which opens the gate of whoever takes it: that leads from the camp to the flag in the
//! middle. The team on whose flagpole that is at the end has won.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};
use std::ops::Range;

use packets::agent::barena::ArenaSide;
use packets::agent::flagwar::{FlagWarNotice, FlagWarUpdate};
use packets::Packet;

use super::{notify, packet};
use crate::features::arena::battle::Teams;
use crate::features::arena::matches::{self, Kit, News, Rules};
use crate::features::inventory::api::{stow, tell_given, GIVEN};
use crate::layer::Layer;
use crate::registrar::{Death, Registrar};
use crate::sight;
use crate::store::{Character, Item, Position};
use crate::tick::STEPS_PER_SECOND;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Games>();
    r.on_kill(monster_fell);
    r.on_death(foe_fell);
    r.on_select(clicked);
    r.on_zone(at_gate);
    r.earned_buffs(KIT.buffs, matches::carried);
    r.on_close(|world, layer| {
        world.state_mut::<Games>().0.remove(&layer);
    });
}

/// `INS_EVENT_RANDOMMATCH`, and the cave in it.
pub(super) const WORLD: u16 = 29;
const CAVE: u16 = 0x8009;
/// Where the teams come in, that of [`ArenaSide::A`] first, and where the monsters do.
const CAMPS: [Position; 2] = [at(2_104.0, -8.0), at(-183.0, 5.0)];
const LAIRS: [Position; 2] = [at(1_314.0, 255.0), at(607.0, 200.0)];
/// Whose each flagpole is, whether it has the flag, and where it stands.
const POLES: [(Option<ArenaSide>, bool, Position); 3] = [
    (None, true, at(992.0, -340.0)),
    (Some(ArenaSide::A), false, at(1_578.0, 202.0)),
    (Some(ArenaSide::B), false, at(339.0, 198.0)),
];
/// The gates of the teams, by their names in the ground's files, and by their ids in
/// `eventzonedata.txt` for the clients.
const GATES: [(&str, u32); 2] = [
    ("structure_pos_event_gate_red_r00", 233),
    ("structure_pos_event_gate_blue_r00", 232),
];

/// The models `NPC_EVENT_FLAGWAR_FLAGPOLE_*`, `.._FLAP_FLAGPOLE_*`, `.._FLAG` and
/// `.._MASTERKEY`, and `SKILL_EVENT_FLAG_GET_01`.
const KIT: Kit = Kit {
    poles: [[23_924, 23_925], [23_922, 23_923], [23_926, 23_927]],
    flag: 23_928,
    buffs: &[30_613],
    tells,
};
const KEY: u32 = 23_921;
/// From `MOB_EV_BEAR_25` to `MOB_EV_JINN_95`, one for each group of levels.
const MONSTERS: [u32; 6] = [24_339, 24_340, 24_341, 24_342, 24_343, 24_344];
/// `ITEM_ETC_E080723_ICETROPHY`.
const TROPHY: u32 = 24_324;

const fn at(x: f32, z: f32) -> Position {
    Position::at(CAVE, x, 0.0, z)
}

/// The matches by the layers of their caves, until these close.
#[derive(Default)]
struct Games(BTreeMap<Layer, Game>);

struct Game {
    /// Which of [`MONSTERS`] are there.
    levels: u8,
    /// The monsters that have a key, and the keys on the ground, by their unique ids.
    bearers: Vec<u32>,
    keys: Vec<u32>,
    /// Whether the gates of the teams are open, that of [`ArenaSide::A`] first.
    open: [bool; 2],
}

pub(super) fn has_world(world: &World) -> bool {
    world.refdata().worlds.contains_key(&WORLD)
}

fn layers(world: &World) -> Vec<Layer> {
    world.state::<Games>().0.keys().copied().collect()
}

/// The `teams` come into a cave of their own, where they fight during the steps `fights`.
/// Without one they stay where they are.
pub(super) fn begin(world: &mut World, teams: Teams, fights: Range<u64>) -> Option<()> {
    let rules = Rules {
        gates: CAMPS.map(|camp| (camp, 0.0)),
        back: 30 * STEPS_PER_SECOND,
        last_back: fights.end,
        fights,
        comes_back: packet(FlagWarNotice::BackToCamp),
    };
    let members = teams.members.into_iter().collect();
    let layer = matches::open(world, WORLD, members, rules)?;
    let its = Game {
        levels: teams.levels,
        bearers: vec![],
        keys: vec![],
        open: [false; 2],
    };
    world.state_mut::<Games>().0.insert(layer, its);
    matches::raise(world, layer, KIT, &POLES);
    matches::gather(world, layer, false);
    Some(())
}

/// The fight begins, and the monsters come.
pub(super) fn fight(world: &mut World) {
    const COUNT: usize = 10;
    for layer in layers(world) {
        for lair in LAIRS {
            let come: Vec<u32> = (0..COUNT)
                .filter_map(|_| place(world, layer, lair))
                .collect();
            let bearer = world.chance().choice(come);
            let its = world.state_mut::<Games>().0.get_mut(&layer);
            its.expect("it is on").bearers.extend(bearer);
        }
    }
}

/// One of the monsters of the match in `layer` comes near `lair`; its unique id.
fn place(world: &mut World, layer: Layer, lair: Position) -> Option<u32> {
    const RADIUS: f32 = 300.0;
    let levels = usize::from(world.state::<Games>().0[&layer].levels);
    let heading = world.chance().u16(..);
    let at = matches::near(world, lair.facing(heading).in_layer(layer), RADIUS);
    let uid = world.place_monster(MONSTERS[levels.saturating_sub(1)], at)?;
    sight::monster_returned(world, uid);
    world.appeared(uid);
    Some(uid)
}

/// The key that a monster had lies where it fell.
fn monster_fell(world: &mut World, _: u32, monster: u32) {
    let at = world.monster(monster).expect("it is there yet").position;
    let its = world.state_mut::<Games>().0.get_mut(&at.layer);
    let bearers = its.map(|its| &mut its.bearers);
    let bearer = bearers.and_then(|its| Some((its.iter().position(|uid| *uid == monster)?, its)));
    if let Some((bearer, bearers)) = bearer {
        bearers.remove(bearer);
        let key = world.add_npc(KEY, at);
        let its = world.state_mut::<Games>().0.get_mut(&at.layer);
        its.expect("it was just there").keys.push(key);
    }
}

/// The character `uid` clicks on the NPC `npc`. If that is a key it takes that, and the gate of
/// its team is open.
fn clicked(world: &mut World, uid: u32, npc: u32) {
    let Some((layer, own)) = matches::side(world, uid) else {
        return;
    };
    let its = world.state::<Games>().0.get(&layer);
    let is_key = its.is_some_and(|its| its.keys.contains(&npc));
    let dead = world.player(uid).is_none_or(|player| player.dead);
    if !is_key || dead || !matches::reaches(world, uid, npc) {
        return;
    }
    let its = world.state_mut::<Games>().0.get_mut(&layer);
    let its = its.expect("it was just there");
    its.keys.retain(|key| *key != npc);
    its.open[own as usize] = true;
    world.remove_npc(npc);
    let (_, zone) = GATES[own as usize];
    let by = sight::shown_name(world, uid);
    for (id, side) in matches::members(world, layer) {
        let mate = matches::inside(world, layer, id).filter(|_| side == own);
        if let Some(mate) = mate {
            let by = by.clone();
            notify(world, mate, FlagWarNotice::KeyFound { zone, side, by });
        }
    }
}

/// The character `uid` came into the `zone`. If that is a gate, and shut, it stands before it.
fn at_gate(world: &mut World, uid: u32, zone: &str) {
    /// More than anybody goes in a step.
    const BACK: f32 = 10.0;
    let here = world.player(uid).expect("who walks is a player");
    let here = here.character.position;
    let its = world.state::<Games>().0.get(&here.layer);
    let gate = GATES.iter().position(|(name, _)| *name == zone);
    let is_shut = its.zip(gate).is_some_and(|(its, gate)| !its.open[gate]);
    if !is_shut {
        return;
    }
    let from = f32::from(here.heading) / 65_536.0 * TAU + PI;
    let (Ok(before) | Err(before)) = world.refdata().ground.beside(here, from, BACK);
    let player = world.player_mut(uid).expect("it was just there");
    (player.walk, player.character.position) = (None, before);
    world.tell_stop(uid);
    notify(world, uid, FlagWarNotice::GateShut);
}

/// Who killed a foe of about its own level gets a trophy for it.
fn foe_fell(world: &mut World, death: Death) {
    const APART: u8 = 9;
    let by = world.player(death.by).map(|player| &player.character);
    let is_match = |by: &&Character| {
        let games = &world.state::<Games>().0;
        games.contains_key(&by.position.layer) && by.level.abs_diff(death.level) <= APART
    };
    if by.filter(is_match).is_some() {
        reward(world, death.by);
    }
}

/// The character `uid` gets a trophy, if its bag has a place for it.
fn reward(world: &mut World, uid: u32) {
    let session = world.player(uid).expect("who gets it is there").session;
    if let Ok(got) = stow(world, uid, Item::new(0, TROPHY, 1), GIVEN) {
        tell_given(world, session, &got);
    }
}

/// The fight is over. Who did not win leaves at once.
pub(super) fn finish(world: &mut World) {
    for layer in layers(world) {
        let [a, b] = matches::placed(world, layer);
        let won = match a.cmp(&b) {
            Ordering::Greater => Some(ArenaSide::A),
            Ordering::Less => Some(ArenaSide::B),
            Ordering::Equal => None,
        };
        for (id, side) in matches::members(world, layer) {
            let Some(uid) = matches::inside(world, layer, id) else {
                continue;
            };
            if won == Some(side) {
                reward(world, uid);
                notify(world, uid, FlagWarNotice::Won);
            } else {
                let notice = won.map_or(FlagWarNotice::Drawn, |_| FlagWarNotice::Lost);
                notify(world, uid, notice);
                matches::leave(world, uid);
            }
        }
    }
}

/// The caves close.
pub(super) fn end(world: &mut World) {
    for layer in layers(world) {
        matches::close(world, layer);
    }
}

/// Everybody in a match is told the `notice`.
pub(super) fn tell(world: &mut World, notice: FlagWarNotice) {
    for layer in layers(world) {
        matches::tell(world, layer, packet(notice.clone()));
    }
}

/// What characters are told of the flag.
fn tells(news: News, _: u32) -> Option<Packet> {
    Some(packet(match news {
        News::AtPole { who } => {
            let update = FlagWarUpdate::AtFlagpole { unique_id: who };
            return Some(Packet::FlagWarUpdate(update));
        }
        News::Taken { by } => FlagWarNotice::FlagTaken { by },
        News::TakenByFoe => FlagWarNotice::FoeTookFlag,
        News::Dropped => FlagWarNotice::FlagDropped,
        News::Placed { side, by } => FlagWarNotice::FlagPlaced { side, by },
        News::IsTaken => FlagWarNotice::FlagIsTaken,
        News::IsPlaced => FlagWarNotice::FlagIsPlaced,
        News::HasOne => return None,
    }))
}
