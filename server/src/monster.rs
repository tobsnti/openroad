//! What a monster is and how a client is shown it. Where monsters come from
//! ([`crate::nest`]) and what they do is `features/monster`'s.
//!
//! A structure of a fortress is a monster too, one that never does anything: so it is seen,
//! struck and loses HP as any other. What is its own is in [`Structure`] and in
//! `features/siege`.

use std::ops::RangeInclusive;

use bytes::{BufMut, BytesMut};
use packets::agent::character_data::EntityState;
use packets::agent::entity_spawn::{Interaction, SpawnKind, SpawnedEntity};
use packets::agent::ingame::{
    BODY_STATE_NONE, BODY_STATE_UNTOUCHABLE, MOTION_STATE_RUN, MOTION_STATE_WALK,
};
use packets::agent::prelude::SelectEntityResponse;
use sro_textdata::characterdata::{GuardKind, StructureKind};

use crate::nest::Tactics;
use crate::refdata::MonsterRef;
use crate::sight;
use crate::store::Position;
use crate::tick::STEPS_PER_SECOND;
use crate::walk::Walk;
use crate::world::World;

/// How fast a body goes and acts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// The part of its speed that it goes at.
    pub goes: f32,
    /// How many times as long as usual takes what it does.
    pub lasts: f32,
}

impl Pace {
    pub const FULL: Pace = Pace {
        goes: 1.0,
        lasts: 1.0,
    };
}

#[derive(Clone, Debug, PartialEq)]
pub struct Monster {
    pub ref_id: u32,
    /// What it is by its row, or as a champion, giant or party monster of it.
    pub data: MonsterRef,
    pub position: Position,
    pub hp: u32,
    pub walk: Option<Walk>,
    /// The place of its nest, or where it was placed without one; it wanders
    /// around it.
    pub home: Position,
    /// Its nest in [`crate::refdata::RefData::nests`]. A monster without one is
    /// not replaced when it dies.
    pub nest: Option<usize>,
    /// How it behaves, as its nest says.
    pub tactics: Tactics,
    /// Whether it runs where it goes, as it does in a fight.
    pub running: bool,
    pub pace: Pace,
    /// The step until which it is frozen or thaws: it neither goes, strikes nor
    /// recovers.
    pub still_until: u64,
    /// The step until which it is new: it neither goes nor attacks of itself.
    pub new_until: u64,
    /// The step until which it rests, if it is calm.
    pub rest_until: u64,
    /// Which of its shapes it has ([`crate::refdata::AttackSkill::turns`]): 0 the first.
    pub shape: u8,
    /// Whether nobody can strike it.
    pub untouchable: bool,
    /// The players that hurt it and their damage, in the order of their first
    /// hit; each gains for its share when it dies (`features/progress`).
    pub hurt_by: Vec<(u32, u32)>,
    /// What it is besides, if it is a structure of a fortress.
    pub structure: Option<Structure>,
    /// The same, if a guild has put it into a fortress.
    pub guard: Option<Guard>,
}

/// The gate that the winch `ref_id` moves, with its unique id.
pub(crate) fn gate_of(world: &World, ref_id: u32) -> Option<(u32, Structure)> {
    let place = world.refdata().place_of_gate(ref_id)?.id;
    let mut structures = world
        .monsters()
        .filter_map(|(uid, m)| Some((uid, m.structure?)));
    structures.find(|(_, structure)| structure.place == place)
}

/// A gate, a tower or another structure of a fortress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Structure {
    pub kind: StructureKind,
    pub fortress: u32,
    /// The number of its place ([`crate::refdata::SiegePlace`]).
    pub place: u32,
    /// The bits [`STRUCTURE_DESTROYED`] and [`STRUCTURE_OPEN`].
    ///
    /// [`STRUCTURE_DESTROYED`]: packets::agent::entity_spawn::STRUCTURE_DESTROYED
    /// [`STRUCTURE_OPEN`]: packets::agent::entity_spawn::STRUCTURE_OPEN
    pub state: u16,
    /// The number of the guild whose command post or barricade it is, else 0.
    pub guild: u32,
}

/// A guard, or a monster or a flag, that a guild has put into a fortress. It goes for whoever may
/// attack it ([`World::structure_barred`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guard {
    pub kind: GuardKind,
    pub fortress: u32,
    /// The number of the guild.
    pub guild: u32,
    /// Its own number among those that stand there over a restart too, if it is one of them.
    pub number: Option<u32>,
}

impl Monster {
    /// One of the model `ref_id` that stands at `position`, at its full HP.
    pub(crate) fn new(ref_id: u32, data: MonsterRef, position: Position) -> Monster {
        Monster {
            ref_id,
            data,
            position,
            hp: data.max_hp,
            walk: None,
            home: position,
            nest: None,
            tactics: Tactics::default(),
            running: false,
            pace: Pace::FULL,
            still_until: 0,
            new_until: 0,
            rest_until: 0,
            shape: 0,
            untouchable: false,
            hurt_by: Vec::new(),
            structure: None,
            guard: None,
        }
    }

    /// Whether only a plain attack hurts it, no skill: a structure or a flag of a fortress
    /// [F OpenVSRO, e404152d5].
    pub(crate) fn takes_no_skill(&self) -> bool {
        let is_flag = |its: Guard| its.kind == GuardKind::Flag;
        self.structure.is_some() || self.guard.is_some_and(is_flag)
    }

    /// Whether it is a gate that is open or destroyed, or a place where nothing is built yet:
    /// nobody can select one [F OpenVSRO, e404152d5].
    pub(crate) fn is_vacant(&self) -> bool {
        let vacant = |structure: Structure| self.hp == 0 || structure.state != 0;
        self.structure.is_some_and(vacant)
    }

    /// Notes `damage` by player `uid`.
    pub(crate) fn hurt(&mut self, uid: u32, damage: u32) {
        match self.hurt_by.iter_mut().find(|(by, _)| *by == uid) {
            Some((_, sum)) => *sum += damage,
            None => self.hurt_by.push((uid, damage)),
        }
    }

    /// How fast it goes now, walking and running.
    pub(crate) fn speeds(&self) -> (f32, f32) {
        let speeds = [self.data.walk_speed, self.data.run_speed];
        speeds.map(|speed| speed * self.pace.goes).into()
    }
}

/// How long a monster is new: 3 s [F OpenVSRO, e404152d5]. One attacked 3.4 s
/// after it came up [V capture, peer vSRO].
pub(crate) const NEW_STEPS: u64 = 3 * STEPS_PER_SECOND;

/// How long a calm monster rests before it does something: 2 to 6 s
/// [F OpenVSRO, e404152d5].
const REST_STEPS: RangeInclusive<u64> = 2 * STEPS_PER_SECOND..=6 * STEPS_PER_SECOND;

/// A time of [`REST_STEPS`].
pub(crate) fn rest(chance: &mut fastrand::Rng) -> u64 {
    chance.u64(REST_STEPS)
}

/// The talk option every monster offers in its record and its selection, as the
/// vSRO server sends it (4323 of 4323 monster records, 73 of 73 selections)
/// [V capture, peer vSRO]. Its meaning and source are open [U].
const OPTIONS: [u8; 1] = [0x05];

/// [`OPTIONS`], but none of a structure or a guard.
fn options(monster: &Monster) -> &'static [u8] {
    match (monster.structure, monster.guard) {
        (None, None) => &OPTIONS,
        _ => &[],
    }
}

/// The monster as its record in a group spawn shows it, for the spawn writer,
/// as the vSRO server sends one (4323 monster records) [V capture, peer vSRO]:
/// alive, the walk and run speeds and the rarity of its characterdata row (all
/// records but the champions, which the server makes from normal ones at run
/// time), Hwan speed 100, no name, and interaction flag 2 with its
/// option, and the buffs it has. Standing, it faces its heading. On its way, it carries its
/// destination, with movement type 0 and motion state 2 when it walks and 1 and
/// 3 when it runs (438 of 438 and 18 of 18 in 0x3015). Under a frostbite it
/// goes at half its speeds, with Hwan speed 200 [F OpenVSRO, e404152d5]. A structure has
/// neither the option nor its flag, and no rarity [F OpenVSRO, e404152d5].
pub(crate) fn entity(uid: u32, monster: &Monster, world: &World) -> SpawnedEntity {
    let (walk_speed, run_speed) = monster.speeds();
    let motion_state = match monster.walk {
        None => 0,
        Some(_) if monster.running => MOTION_STATE_RUN,
        Some(_) => MOTION_STATE_WALK,
    };
    let movement = match monster.walk {
        Some(walk) => sight::walking(walk, u8::from(monster.running)),
        None => sight::standing(monster.position.heading),
    };
    let (spawn_rarity, kind) = match (monster.structure, monster.guard) {
        (_, Some(guard)) => {
            let name = world
                .known_guild(guard.guild)
                .map(|its| its.name.to_owned());
            let guild = name.map_or_else(Default::default, |name| (guard.guild, name));
            (None, SpawnKind::Guard { guild })
        }
        (Some(structure), _) => {
            // Only a command post says whose it is.
            let named = structure.kind == StructureKind::CommandPost;
            let guild = world.known_guild(structure.guild).filter(|_| named);
            let kind = SpawnKind::SiegeStructure {
                hp: monster.hp,
                place: structure.place,
                state: structure.state,
                guild: guild.map(|guild| (structure.guild, guild.name.to_owned())),
            };
            (None, kind)
        }
        _ => {
            // By this byte a client chooses whom a robber looks like.
            let extra = monster.data.side.map(|_| uid as u8);
            (Some(monster.data.rarity), SpawnKind::Monster { extra })
        }
    };
    let options = options(monster);
    // A shape but the first is told as the number that the skill has which gave it.
    let shape = (monster.shape > 0).then(|| (2, u32::from(monster.shape) + 4));
    let mut shown = SpawnedEntity {
        ref_id: monster.ref_id,
        unique_id: uid,
        position: world
            .refdata()
            .ground
            .place(monster.walk, monster.position)
            .into(),
        name: None,
        guild: None,
        movement: Some(movement),
        state: Some(EntityState {
            life_state: 1,
            unk: 0,
            motion_state,
            body_state: match monster.untouchable {
                true => BODY_STATE_UNTOUCHABLE,
                false => BODY_STATE_NONE,
            },
            walk_speed,
            run_speed,
            hwan_speed: 100.0 * monster.pace.lasts,
            buffs: Vec::new(),
        }),
        spawn_rarity,
        talk_options: options.to_vec(),
        interaction: Some(Interaction {
            flags: 2 * u8::from(!options.is_empty()) | 4 * u8::from(shape.is_some()),
            typed_value: shape,
            ..Interaction::default()
        }),
        kind,
    };
    world.complete_monster(uid, &mut shown);
    shown
}

/// The answer to selecting the monster (0x7045), as the vSRO server sends it
/// (73 of 73) [V capture, peer vSRO]: the vital mask 1 and the monster's HP,
/// then its option. At full HP that is its row's HP times the factor of its
/// spawn's rarity byte: once for 18 of 18 normal monsters (e.g.
/// MOB_CH_MANGNYANG 54) and twice for 28 of 28 champions (e.g. MOB_CH_CHAKJI
/// 2062) of the selections whose spawn the capture holds.
pub(crate) fn selection(uid: u32, monster: &Monster) -> SelectEntityResponse {
    let mut tail = BytesMut::new();
    tail.put_u8(1);
    tail.put_u32_le(monster.hp);
    let options = options(monster);
    tail.put_u8(u8::try_from(options.len()).expect("one option"));
    tail.put_slice(options);
    SelectEntityResponse {
        result: 1,
        unique_id: uid,
        tail: tail.freeze(),
    }
}
