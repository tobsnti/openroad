//! Flags, which the teams of a match take from each other's flagpoles [F OpenVSRO, e404152d5].
//!
//! Idea: who clicks on a flagpole with a flag, but for one of its own team, stands there for a
//! while and carries that flag from then on. It places it on an empty flagpole of its team, as
//! slowly. If it dies or leaves before that, or after a minute, the flag lies on the ground for
//! whoever clicks on it first. A flagpole with a flag is another NPC than one without.

use std::collections::BTreeMap;

use packets::agent::barena::ArenaSide;
use packets::agent::ingame::{
    ActionCommand, MovementRequest, ObjectActionRequest, ObjectActionResponse, ObjectActionUpdate,
};
use packets::Packet;

use super::fight::{inside, members, runs, side};
use crate::features::combat::api::{break_off, held};
use crate::features::movement::api::{approach, halt};
use crate::layer::Layer;
use crate::registrar::Registrar;
use crate::sight::shown_name;
use crate::store::Position;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::walk::distance;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.state::<Fields>();
    r.timer(Stage::Timers, |world| {
        let fields = world.state::<Fields>().0.keys();
        for layer in fields.copied().collect::<Vec<_>>() {
            tick(world, layer);
        }
    });
    r.on_select(clicked);
    r.on_leave(lets_go);
    r.on_close(|world, layer| {
        world.state_mut::<Fields>().0.remove(&layer);
    });
    r.bars_request::<MovementRequest>(|world, uid, _| stands(world, uid).then(Vec::new));
    r.bars_request::<ObjectActionRequest>(no_action);
}

/// What there is of flags in the matches, by the layers of these until they close.
#[derive(Default)]
struct Fields(BTreeMap<Layer, Field>);

struct Field {
    kit: Kit,
    poles: Vec<Pole>,
    /// The flags on the ground by their unique ids.
    fallen: Vec<u32>,
    /// Who carries one, by the unique ids, and the step until which it may.
    carriers: BTreeMap<u32, u64>,
}

#[derive(Clone, Copy)]
struct Pole {
    /// Whose it is. That in the middle is nobody's.
    side: Option<ArenaSide>,
    uid: u32,
    flies: bool,
    /// The unique id of who takes or places a flag there, and the step at which it has done so.
    busy: Option<(u32, u64)>,
}

/// What the flags of a game are like.
#[derive(Clone, Copy)]
pub(crate) struct Kit {
    /// The models of the flagpoles of [`ArenaSide::A`], of [`ArenaSide::B`] and of nobody, each
    /// without a flag and with one.
    pub(crate) poles: [[u32; 2]; 3],
    /// That of a flag on the ground.
    pub(crate) flag: u32,
    /// The buffs that are on who carries a flag ([`carried`]).
    pub(crate) buffs: &'static [u32],
    /// The packet that tells the character `to` some news, if it is to hear them.
    pub(crate) tells: fn(News, to: u32) -> Option<Packet>,
}

impl Kit {
    fn pole(&self, side: Option<ArenaSide>, flies: bool) -> u32 {
        let nobody = 2;
        self.poles[side.map_or(nobody, |side| side as usize)][usize::from(flies)]
    }
}

/// What characters hear of the flags.
pub(crate) enum News {
    /// The character `who` begins to take one or to place one.
    AtPole {
        who: u32,
    },
    /// One of the reader's own team has got one.
    Taken {
        by: String,
    },
    TakenByFoe,
    /// One lies on the ground.
    Dropped,
    Placed {
        side: ArenaSide,
        by: String,
    },
    /// Another character is taking that one already, or placing one there.
    IsTaken,
    IsPlaced,
    /// The reader carries one already.
    HasOne,
}

/// Flagpoles come up in the match in `layer`: whose each is, whether it has a flag, and where
/// it stands.
pub(crate) fn raise(
    world: &mut World,
    layer: Layer,
    kit: Kit,
    poles: &[(Option<ArenaSide>, bool, Position)],
) {
    let poles = poles.iter().map(|&(side, flies, at)| Pole {
        side,
        uid: world.add_npc(kit.pole(side, flies), at.in_layer(layer)),
        flies,
        busy: None,
    });
    let field = Field {
        kit,
        poles: poles.collect(),
        fallen: vec![],
        carriers: BTreeMap::new(),
    };
    world.state_mut::<Fields>().0.insert(layer, field);
}

/// How many flags are on the flagpoles of each team in `layer`, those of [`ArenaSide::A`] first.
pub(crate) fn placed(world: &World, layer: Layer) -> [usize; 2] {
    let field = world.state::<Fields>().0.get(&layer);
    let poles: Vec<&Pole> = field.into_iter().flat_map(|its| &its.poles).collect();
    [ArenaSide::A, ArenaSide::B].map(|side| {
        let its = poles.iter().filter(|pole| pole.side == Some(side));
        its.filter(|pole| pole.flies).count()
    })
}

/// Whether the character `uid` is near enough to the NPC `npc` to touch it. If not it walks
/// there, and has to click on it once more.
pub(crate) fn reaches(world: &mut World, uid: u32, npc: u32) -> bool {
    const REACH: f32 = 15.0;
    const SHORT: f32 = 10.0;
    let there = world.npc(npc).map(|npc| npc.position);
    let here = world.player(uid).map(|player| player.character.position);
    let Some((here, there)) = here.zip(there) else {
        return false;
    };
    let near = distance(here, there) <= REACH;
    if !near {
        approach(world, uid, there, SHORT);
    }
    near
}

/// The buffs that are on the character `uid` for a flag that it carries. For
/// [`Registrar::earned_buffs`].
pub(crate) fn carried(world: &World, uid: u32) -> &'static [u32] {
    carries(world, uid).map_or(&[], |its| its.kit.buffs)
}

/// The flags of the match in which the character `uid` carries one.
fn carries(world: &World, uid: u32) -> Option<&Field> {
    let mut fields = world.state::<Fields>().0.values();
    fields.find(|its| its.carriers.contains_key(&uid))
}

fn field(world: &mut World, layer: Layer) -> &mut Field {
    let its = world.state_mut::<Fields>().0.get_mut(&layer);
    its.expect("the flags go as the match closes")
}

/// Whether the character `uid` takes or places a flag right now.
fn stands(world: &World, uid: u32) -> bool {
    let mut poles = world
        .state::<Fields>()
        .0
        .values()
        .flat_map(|its| &its.poles);
    poles.any(|pole| pole.busy.is_some_and(|(by, _)| by == uid))
}

/// Who takes or places a flag does nothing else, and who carries one neither attacks nor casts.
fn no_action(world: &World, uid: u32, request: &ObjectActionRequest) -> Option<Vec<Packet>> {
    use ActionCommand::{Attack, CastSkill};
    const CANNOT: u16 = 0x3006;
    let fights = matches!(
        request,
        ObjectActionRequest::Execute(Attack(_) | CastSkill { .. })
    );
    (fights && carries(world, uid).is_some() || stands(world, uid)).then(|| {
        vec![
            Packet::ObjectActionUpdate(ObjectActionUpdate::Failure { error: CANNOT }),
            Packet::ObjectActionResponse(ObjectActionResponse::Ended { queue_len: 0 }),
        ]
    })
}

/// The character `uid` clicks on the NPC `npc`, which may be a flagpole or a flag.
fn clicked(world: &mut World, uid: u32, npc: u32) {
    let Some((layer, own)) = side(world, uid) else {
        return;
    };
    let Some(its) = world.state::<Fields>().0.get(&layer) else {
        return;
    };
    let pole = its.poles.iter().position(|pole| pole.uid == npc);
    if pole.is_none() && !its.fallen.contains(&npc) {
        return;
    }
    let dead = world.player(uid).is_none_or(|player| player.dead);
    if dead || held(world, uid) || stands(world, uid) || !runs(world, layer) {
        return;
    }
    let carries = its.carriers.contains_key(&uid);
    let refusal = match pole.map(|at| its.poles[at]) {
        Some(pole) if !pole.flies => {
            if !carries || pole.side != Some(own) {
                return;
            }
            pole.busy.map(|_| News::IsPlaced)
        }
        _ if carries => Some(News::HasOne),
        Some(pole) if pole.side == Some(own) => return,
        Some(pole) => pole.busy.map(|_| News::IsTaken),
        None => None,
    };
    if let Some(news) = refusal {
        let packet = (its.kit.tells)(news, uid);
        return told(world, uid, packet);
    }
    if !reaches(world, uid, npc) {
        return;
    }
    if let Some(pole) = pole {
        begins(world, (layer, pole), uid);
    } else {
        field(world, layer).fallen.retain(|flag| *flag != npc);
        world.remove_npc(npc);
        takes(world, layer, uid);
    }
}

/// The character `uid` begins to take or to place a flag, and does nothing else until then.
fn begins(world: &mut World, (layer, pole): (Layer, usize), uid: u32) {
    const TAKES: u64 = 5 * STEPS_PER_SECOND;
    let done = world.steps() + TAKES;
    break_off(world, uid);
    halt(world, uid);
    field(world, layer).poles[pole].busy = Some((uid, done));
    tell(world, layer, |_| News::AtPole { who: uid });
}

fn tick(world: &mut World, layer: Layer) {
    let now = world.steps();
    let its = &world.state::<Fields>().0[&layer];
    let poles = its.poles.iter().enumerate();
    let busy: Vec<_> = poles
        .filter_map(|(at, pole)| Some((at, pole.busy?)))
        .collect();
    let carriers: Vec<_> = its
        .carriers
        .iter()
        .map(|(uid, until)| (*uid, *until))
        .collect();
    let fell = |world: &World, uid| world.player(uid).is_none_or(|player| player.dead);
    for (pole, (uid, done)) in busy {
        if fell(world, uid) {
            lets_go(world, uid);
        } else if done <= now {
            does(world, (layer, pole), uid);
        }
    }
    for (uid, until) in carriers {
        if fell(world, uid) || until <= now {
            lets_go(world, uid);
        }
    }
}

/// The character `uid` has taken the flag of that flagpole, or placed its own there.
fn does(world: &mut World, (layer, pole): (Layer, usize), uid: u32) {
    let its = field(world, layer);
    let (
        kit,
        Pole {
            side,
            uid: npc,
            flies,
            ..
        },
    ) = (its.kit, its.poles[pole]);
    let at = world.npc(npc).expect("a flagpole stays").position;
    world.remove_npc(npc);
    let its = Pole {
        side,
        uid: world.add_npc(kit.pole(side, !flies), at),
        flies: !flies,
        busy: None,
    };
    field(world, layer).poles[pole] = its;
    if flies {
        takes(world, layer, uid);
    } else if let Some(side) = side {
        field(world, layer).carriers.remove(&uid);
        let by = shown_name(world, uid);
        tell(world, layer, |_| News::Placed {
            side,
            by: by.clone(),
        });
    }
}

/// The character `uid` carries a flag from now on, for a minute at most.
fn takes(world: &mut World, layer: Layer, uid: u32) {
    const LASTS: u64 = 60 * STEPS_PER_SECOND;
    let until = world.steps() + LASTS;
    field(world, layer).carriers.insert(uid, until);
    let own = side(world, uid).map(|(_, side)| side);
    let by = shown_name(world, uid);
    tell(world, layer, |side| match own == Some(side) {
        true => News::Taken { by: by.clone() },
        false => News::TakenByFoe,
    });
}

/// The character `uid` is at no flagpole any more, and the flag that it carries lies where it is.
fn lets_go(world: &mut World, uid: u32) {
    let Some(at) = world.player(uid).map(|player| player.character.position) else {
        return;
    };
    let Some(its) = world.state_mut::<Fields>().0.get_mut(&at.layer) else {
        return;
    };
    for pole in &mut its.poles {
        pole.busy = pole.busy.filter(|(by, _)| *by != uid);
    }
    let model = its.kit.flag;
    if its.carriers.remove(&uid).is_some() {
        let flag = world.add_npc(model, at);
        field(world, at.layer).fallen.push(flag);
        tell(world, at.layer, |_| News::Dropped);
    }
}

/// The members of the match in `layer` are told the `news` for their team.
fn tell(world: &mut World, layer: Layer, news: impl Fn(ArenaSide) -> News) {
    let tells = field(world, layer).kit.tells;
    for (id, side) in members(world, layer) {
        if let Some(uid) = inside(world, layer, id) {
            told(world, uid, tells(news(side), uid));
        }
    }
}

fn told(world: &mut World, uid: u32, packet: Option<Packet>) {
    if let Some((session, packet)) = world.session_of(uid).zip(packet) {
        world.send(session, packet);
    }
}
