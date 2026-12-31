//! What a skill leaves on the ground: a thing of the world, seen like any other there. What
//! it does to who stands there is its feature's (`features/buff/ground.rs`).

use std::collections::BTreeMap;

use packets::agent::entity_spawn::{SpawnKind, SpawnedEntity, NO_MODEL};

use crate::registrar::Registrar;
use crate::sight;
use crate::store::Position;
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<SkillObjects>();
}

/// How many steps pass before what does something to who comes near looks around it again,
/// 0.3 s [F OpenVSRO, e404152d5].
pub(crate) const LOOKS: u64 = 9;

/// Those there are, by unique id.
#[derive(Default)]
struct SkillObjects(BTreeMap<u32, SkillObject>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkillObject {
    pub skill: u32,
    /// The character that cast it, or the flag or structure that has it.
    pub caster: u32,
    /// The number of the guild that alone it is for, if it is of a flag or a structure.
    pub guild: Option<u32>,
    pub position: Position,
    /// The step it goes at.
    pub ends: u64,
    /// The first step in which it may strike, if it does ([`Buff::strikes`]).
    ///
    /// [`Buff::strikes`]: crate::refdata::Buff::strikes
    pub strikes_at: u64,
}

/// Its record in a spawn. The 0x54 is what the original writes [F OpenVSRO, e404152d5];
/// its meaning is [U].
pub(crate) fn entity(uid: u32, object: &SkillObject) -> SpawnedEntity {
    SpawnedEntity {
        ref_id: NO_MODEL,
        unique_id: uid,
        position: object.position.into(),
        name: None,
        guild: None,
        movement: None,
        state: None,
        spawn_rarity: None,
        talk_options: Vec::new(),
        interaction: None,
        kind: SpawnKind::Skill {
            unknown: 0x54,
            skill_id: object.skill,
        },
    }
}

impl World {
    /// `object` lies where it says it does, and whoever sees that place is shown it. Its
    /// unique id.
    pub(crate) fn add_skill_object(&mut self, object: SkillObject) -> u32 {
        let uid = self.place(sight::square(object.position));
        self.state_mut::<SkillObjects>().0.insert(uid, object);
        sight::came_up(self, uid, object.position);
        uid
    }

    /// It is gone for everyone who saw it.
    pub(crate) fn remove_skill_object(&mut self, uid: u32) {
        let removed = self.state_mut::<SkillObjects>().0.remove(&uid);
        if let Some(object) = removed {
            self.unplace(uid, sight::square(object.position));
        }
        for session in self.observers(uid) {
            self.hide(session, uid);
        }
    }

    /// Its time is up from here.
    pub(crate) fn end_skill_object(&mut self, uid: u32) {
        let now = self.steps();
        if let Some(object) = self.state_mut::<SkillObjects>().0.get_mut(&uid) {
            object.ends = now;
        }
    }

    pub(crate) fn skill_objects(&self) -> impl Iterator<Item = (u32, &SkillObject)> {
        let all = self.state::<SkillObjects>().0.iter();
        all.map(|(uid, object)| (*uid, object))
    }

    pub(crate) fn skill_object(&self, uid: u32) -> Option<&SkillObject> {
        self.state::<SkillObjects>().0.get(&uid)
    }

    pub(crate) fn skill_object_mut(&mut self, uid: u32) -> Option<&mut SkillObject> {
        self.state_mut::<SkillObjects>().0.get_mut(&uid)
    }
}
