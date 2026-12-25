//! What a monster is and how a client is shown it. Where monsters come from
//! ([`crate::nest`]) and what they do is `features/monster`'s.

use std::ops::RangeInclusive;

use bytes::{BufMut, BytesMut};
use packets::agent::character_data::{EntityMovement, EntityState};
use packets::agent::entity_spawn::{Interaction, SpawnKind, SpawnedEntity};
use packets::agent::ingame::{MOTION_STATE_RUN, MOTION_STATE_WALK};
use packets::agent::prelude::SelectEntityResponse;

use crate::ground::Ground;
use crate::nest::Tactics;
use crate::refdata::MonsterRef;
use crate::sight;
use crate::store::Position;
use crate::tick::STEPS_PER_SECOND;
use crate::walk::{in_region, in_world, Walk};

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
    /// How fast it goes and acts: 1, or less under a frostbite.
    pub pace: f32,
    /// The step until which it is frozen or thaws: it neither goes, strikes nor
    /// recovers.
    pub still_until: u64,
    /// The step until which it is new: it neither goes nor attacks of itself.
    pub new_until: u64,
    /// The step until which it rests, if it is calm.
    pub rest_until: u64,
    /// The players that hurt it and their damage, in the order of their first
    /// hit; each gains for its share when it dies (`features/progress`).
    pub hurt_by: Vec<(u32, u32)>,
}

impl Monster {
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
        speeds.map(|speed| speed * self.pace).into()
    }

    /// Where it is on the `ground`, for a frame: all 3,596 monsters that the
    /// vSRO server showed on a way stood on it [V capture, peer vSRO].
    ///
    /// On a way, `position` has the height of the straight line between its
    /// ends, though a hill may be in between. The ground there is looked up only
    /// here, as few of those that walk are told of at any one step.
    pub(crate) fn place(&self, ground: &Ground) -> Position {
        let Some(walk) = self.walk else {
            return self.position;
        };
        let (region, from) = in_region(walk.from);
        let from = Position {
            region,
            x: from.x,
            y: from.y,
            z: from.z,
            heading: 0,
        };
        let height = ground.way(from, in_world(self.position));
        Position {
            y: height.unwrap_or_else(|stop| stop.y),
            ..self.position
        }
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

/// The monster as its record in a group spawn shows it, for the spawn writer,
/// as the vSRO server sends one (4323 monster records) [V capture, peer vSRO]:
/// alive, the walk and run speeds and the rarity of its characterdata row (all
/// records but the champions, which the server makes from normal ones at run
/// time), Hwan speed 100, no buffs, no name, and interaction flag 2 with its
/// option. Standing, it faces its heading. On its way, it carries its
/// destination, with movement type 0 and motion state 2 when it walks and 1 and
/// 3 when it runs (438 of 438 and 18 of 18 in 0x3015). Under a frostbite it
/// goes at half its speeds, with Hwan speed 200 [F OpenVSRO, e404152d5].
pub(crate) fn entity(uid: u32, monster: &Monster, ground: &Ground) -> SpawnedEntity {
    let (walk_speed, run_speed) = monster.speeds();
    let motion_state = match monster.walk {
        None => 0,
        Some(_) if monster.running => MOTION_STATE_RUN,
        Some(_) => MOTION_STATE_WALK,
    };
    let movement = match monster.walk.map(|walk| in_region(walk.to)) {
        Some((region, to)) => EntityMovement {
            has_destination: true,
            move_type: u8::from(monster.running),
            dest_region: Some(region),
            dest_x: Some(to.x as i32),
            dest_y: Some(to.y as i32),
            dest_z: Some(to.z as i32),
            ..Default::default()
        },
        None => sight::standing(monster.position.heading),
    };
    SpawnedEntity {
        ref_id: monster.ref_id,
        unique_id: uid,
        position: monster.place(ground).into(),
        name: None,
        guild: None,
        movement: Some(movement),
        state: Some(EntityState {
            life_state: 1,
            unk: 0,
            motion_state,
            body_state: 0,
            walk_speed,
            run_speed,
            hwan_speed: 100.0 / monster.pace,
            buffs: Vec::new(),
        }),
        spawn_rarity: Some(monster.data.rarity),
        talk_options: OPTIONS.to_vec(),
        interaction: Some(Interaction {
            flags: 2,
            ..Interaction::default()
        }),
        kind: SpawnKind::Monster { extra: None },
    }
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
    tail.put_u8(u8::try_from(OPTIONS.len()).expect("one option"));
    tail.put_slice(&OPTIONS);
    SelectEntityResponse {
        result: 1,
        unique_id: uid,
        tail: tail.freeze(),
    }
}
