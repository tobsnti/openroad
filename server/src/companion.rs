//! What belongs to a character and gets about on its own legs: a companion, as
//! the original has it in a COS that nobody rides. It has a place and a way, and
//! clients see it beside the monsters.
//!
//! Idea: who calls a companion and where it goes is up to a feature
//! (`features/cos`). But the sight shows it, and whoever takes an item from its
//! owner has to know that it called one, so companions are kept here.

use std::collections::BTreeMap;

use packets::agent::character_data::EntityState;
use packets::agent::entity_spawn::{Interaction, SpawnKind, SpawnedEntity};
use packets::agent::ingame::{
    EntitySpeedUpdate, LIFE_STATE_ALIVE, LIFE_STATE_DEAD, MOTION_STATE_RUN,
};
use packets::agent::pet::{CosKind, PetActionResponse, PetStateUpdate, PET_ACTION_ITEM_PICKUP};
use packets::Packet;

use crate::boosts::Value;
use crate::outfit::{job_of, job_state};
use crate::refdata::MonsterRef;
use crate::registrar::Registrar;
use crate::sight;
use crate::store::{Item, Position};
use crate::tick::Stage;
use crate::walk::{self, Point, Walk};
use crate::world::World;

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Companions>();
    r.timer(Stage::Movement, walk_on);
    r.on_suit(tell_owner_job);
}

/// The companions in the world, by their unique ids.
#[derive(Default)]
struct Companions(BTreeMap<u32, Companion>);

/// What a companion is about.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Task {
    /// It runs after its owner.
    #[default]
    Follows,
    /// It goes for the item on the ground with this unique id.
    Fetches(u32),
    /// It fights the monster with this unique id.
    Fights(u32),
    /// It is dead, and its body lies there up to this step.
    Lies(u64),
}

#[derive(Clone, Debug)]
pub(crate) struct Companion {
    /// The unique id of the character it belongs to.
    pub owner: u32,
    /// The serial number of the item that called it, 0 for a transport, whose scroll is
    /// used up.
    pub summoner: u64,
    pub ref_id: u32,
    pub kind: CosKind,
    pub data: MonsterRef,
    /// Empty until its owner gives it one. A mercenary has the name of its owner's guild.
    pub name: String,
    pub hp: u32,
    /// How full a growth pet is, of 10,000: with 0 it dies.
    pub hgp: u16,
    /// The step until which it cannot be hurt.
    pub spared_until: u64,
    /// The unique id of who took HP from it last, 0 if that was nobody or its hunger.
    pub hurt_by: u32,
    pub position: Position,
    pub walk: Option<Walk>,
    /// How fast it is to run, in world units per second: it never walks [F OpenVSRO,
    /// e404152d5]. A state may slow it.
    pub speed: f32,
    pub task: Task,
    /// The step up to which it stays where it is of itself: after a blow, and after it
    /// picked something up, to be sent for more.
    pub rests_until: u64,
}

impl World {
    pub(crate) fn companion(&self, uid: u32) -> Option<&Companion> {
        self.state::<Companions>().0.get(&uid)
    }

    pub(crate) fn companion_mut(&mut self, uid: u32) -> Option<&mut Companion> {
        self.state_mut::<Companions>().0.get_mut(&uid)
    }

    /// All companions, by their unique ids.
    pub(crate) fn companions(&self) -> impl Iterator<Item = (u32, &Companion)> {
        let all = self.state::<Companions>().0.iter();
        all.map(|(uid, companion)| (*uid, companion))
    }

    /// Those of the character `owner`.
    pub(crate) fn companions_of(&self, owner: u32) -> impl Iterator<Item = (u32, &Companion)> {
        let own = move |(_, companion): &(u32, &Companion)| companion.owner == owner;
        self.companions().filter(own)
    }

    /// Whether `uid` is a guild's mercenary, whom the monsters take for no foe [F OpenVSRO,
    /// e404152d5: CGObjMob::IsEnemyDefault].
    pub(crate) fn is_mercenary(&self, uid: u32) -> bool {
        let companion = self.companion(uid);
        companion.is_some_and(|companion| companion.kind == CosKind::Fellow)
    }

    /// The character that `uid` is, or that the companion `uid` belongs to: what a
    /// companion does counts for it.
    pub(crate) fn master(&self, uid: u32) -> u32 {
        self.companion(uid).map_or(uid, |companion| companion.owner)
    }

    /// Whether what `item` calls is in the world: as long as it is, its owner
    /// cannot part with the item.
    pub(crate) fn is_out(&self, item: &Item) -> bool {
        let mut all = self.companions();
        all.any(|(_, pet)| pet.kind.is_pet() && pet.summoner == item.serial)
    }

    /// `companion` comes up where it says it is, and whoever sees that place is
    /// shown it. Its unique id, another one each time [F OpenVSRO, 3fd41c714].
    pub(crate) fn add_companion(&mut self, companion: Companion) -> u32 {
        let uid = self.place(sight::square(companion.position));
        self.state_mut::<Companions>().0.insert(uid, companion);
        sight::companion_came(self, uid);
        uid
    }

    /// The mount `uid` has lost its rider and gets about on its own legs from here on,
    /// as `companion`: whoever knows it still does.
    pub(crate) fn unsaddle(&mut self, uid: u32, companion: Companion) {
        self.stand_in(sight::square(companion.position), uid);
        self.state_mut::<Companions>().0.insert(uid, companion);
    }

    /// The companion `uid` is about to carry its owner, who is where it is: it has no
    /// place of its own any more, and nobody is told that it is gone.
    pub(crate) fn saddle(&mut self, uid: u32) -> Option<Companion> {
        let companion = self.state_mut::<Companions>().0.remove(&uid)?;
        self.unplace(uid, sight::square(companion.position));
        Some(companion)
    }

    /// The companion `uid` is gone for everyone who saw it.
    pub(crate) fn remove_companion(&mut self, uid: u32) -> Option<Companion> {
        let companion = self.saddle(uid)?;
        for session in self.observers(uid) {
            self.hide(session, uid);
        }
        Some(companion)
    }

    /// The companion `uid` runs to `goal` at `speed`, or up to the first wall on
    /// the way. Whoever sees it is told a new speed (0x30D0) and the whole way, as
    /// with a monster. At a wall it stands until there is a way, and it goes nowhere while it
    /// is rooted.
    pub(crate) fn send_companion(&mut self, uid: u32, goal: Point, speed: f32) {
        if self.rooted(uid) {
            return;
        }
        let companion = self.companion(uid).expect("whoever sends one has it");
        let ground = &self.refdata().ground;
        let at = ground.place(companion.walk, companion.position);
        let from = walk::in_world(at);
        let (goal, to) = match ground.way(at, goal) {
            Ok(height) => (Point { y: height, ..goal }, Point { y: height, ..goal }),
            Err(wall) => (goal, wall),
        };
        let walk = Walk {
            from,
            to,
            goal,
            speed: self.boosts(uid).on(Value::Speed, speed),
            steps: 0,
            onward: false,
        };
        let stuck = walk.ends_at_a_wall() && walk::span(from, to) < walk::AT_A_WALL;
        let companion = self.companion_mut(uid).expect("it was just there");
        let other_speed = companion.speed != speed;
        let walked = companion.walk.is_some();
        companion.position = Position {
            heading: walk::heading(from, goal),
            ..at
        };
        companion.speed = speed;
        companion.walk = (!stuck).then_some(walk);
        if other_speed {
            self.update_companion_speed(uid);
        }
        if !stuck {
            self.tell_way(uid, goal);
        } else if walked {
            self.tell_stop(uid);
        }
    }

    /// The owner of the companion `uid` is told that it picked `item` up, or the code
    /// of the reason why it does not (0xB0C5).
    pub(crate) fn tell_fetched(&mut self, uid: u32, item: u32, done: Result<(), u16>) {
        let companion = self.companion(uid).expect("whoever sends one has it");
        let answer = PetActionResponse {
            result: if done.is_ok() { 1 } else { 2 },
            action: PET_ACTION_ITEM_PICKUP,
            error_code: done.err(),
            unique_id: uid,
            item_gid: Some(item),
        };
        if let Some(session) = self.session_of(companion.owner) {
            self.send(session, Packet::PetActionResponse(answer));
        }
    }

    /// The companion `uid` stops where it is, as [`Self::halt_monster`].
    pub(crate) fn halt_companion(&mut self, uid: u32) {
        let companion = self.companion(uid).filter(|c| c.walk.is_some());
        let Some(companion) = companion else {
            return;
        };
        let ground = &self.refdata().ground;
        let at = ground.place(companion.walk, companion.position);
        let companion = self.companion_mut(uid).expect("just seen");
        (companion.position, companion.walk) = (at, None);
        self.tell_stop(uid);
    }

    /// The companion `uid` goes at the speed it is sent at, with what boosts or slows it, on
    /// its way from where it is, and whoever sees it is told (0x30D0).
    pub(crate) fn update_companion_speed(&mut self, uid: u32) {
        let companion = self.companion(uid).expect("who has a speed is there");
        let ground = &self.refdata().ground;
        let at = ground.place(companion.walk, companion.position);
        let speeds = speeds(self, uid, companion);
        let speed = speeds.run_speed;
        let companion = self.companion_mut(uid).expect("it was just there");
        if let Some(walk) = companion.walk.as_mut().filter(|w| w.speed != speed) {
            (walk.from, walk.speed, walk.steps) = (walk::in_world(at), speed, 0);
        }
        let observers = self.observers(uid);
        self.broadcast(&observers, Packet::EntitySpeedUpdate(speeds));
    }

    /// The companion `uid` is at `place` at once. Whoever sees that place is shown
    /// it, or told where it stands (0xB023).
    pub(crate) fn bring_companion(&mut self, uid: u32, place: Position) {
        let companion = self.companion_mut(uid).expect("whoever brings one has it");
        companion.walk = None;
        sight::put(self, uid, place);
        self.tell_stop(uid);
    }
}

/// The character `owner` put the suit of a job on, or took it off: whoever sees what
/// belongs to it is told (0x30CA), but not of its grab pet, which nobody can attack
/// [F OpenVSRO, e404152d5]. The original also says it right after the record that has
/// said so.
fn tell_owner_job(world: &mut World, owner: u32) {
    let job = job_state(job_of(world, owner));
    let own = world.companions_of(owner);
    let own = own.map(|(uid, companion)| (uid, companion.kind));
    let own = own.filter(|(_, kind)| *kind != CosKind::GrabPet && !kind.is_of_a_quest());
    for uid in own.map(|(uid, _)| uid).collect::<Vec<_>>() {
        let state = PetStateUpdate {
            unique_id: uid,
            mask: 1,
            state_bit0: Some(job),
            state_bit1: None,
        };
        let observers = world.observers(uid);
        world.broadcast(&observers, Packet::PetStateUpdate(state));
    }
}

/// Every companion on its way goes on for a step.
fn walk_on(world: &mut World) {
    let (mut crossed, mut stopped) = (Vec::new(), Vec::new());
    for (uid, companion) in &mut world.state_mut::<Companions>().0 {
        let from = sight::square(companion.position);
        if walk::advance(&mut companion.walk, &mut companion.position) {
            stopped.push(*uid);
        }
        if sight::square(companion.position) != from {
            crossed.push((*uid, from));
        }
    }
    sight::walkers_crossed(world, crossed);
    for uid in stopped {
        world.tell_stop(uid);
    }
}

/// What the record of a COS says of its owner, the character `uid`: its name, which is
/// its alias in the suit of a job, that job, its [`Mark`](packets::agent::murder::Mark),
/// which the record of a grab pet leaves out, and its unique id [F OpenVSRO, e404152d5].
pub(crate) fn owned(
    world: &World,
    kind: CosKind,
    uid: u32,
    owner: Option<&SpawnedEntity>,
) -> SpawnKind {
    let mark = (kind != CosKind::GrabPet).then(|| world.guilt(uid).mark as u8);
    SpawnKind::Cos {
        kind,
        pet_name: None,
        owner_name: owner.and_then(|owner| owner.name.clone()),
        owner_bytes: Some((job_state(job_of(world, uid)), mark, None)),
        owner_uid: Some(uid),
    }
}

/// How fast the companion `uid` walks and runs now.
fn speeds(world: &World, uid: u32, companion: &Companion) -> EntitySpeedUpdate {
    let boosts = world.boosts(uid);
    EntitySpeedUpdate {
        unique_id: uid,
        walk_speed: boosts.on(Value::Speed, companion.data.walk_speed),
        run_speed: boosts.on(Value::Speed, companion.speed),
    }
}

/// The record of the companion `uid`: an NPC's without an offer, then its name, and
/// its owner ([`owned`]). In the suit of a job an owner goes by its alias, and the name of
/// its pet, which would give it away, is left out [F OpenVSRO, e404152d5].
pub(crate) fn entity(uid: u32, companion: &Companion, world: &World) -> SpawnedEntity {
    let (motion_state, movement) = match companion.walk {
        Some(walk) => (MOTION_STATE_RUN, sight::walking(walk, 1)),
        None => (0, sight::standing(companion.position.heading)),
    };
    let ground = &world.refdata().ground;
    let owner = world.player(companion.owner);
    let owner = owner.map(|owner| sight::character(world, companion.owner, owner));
    let mut kind = owned(world, companion.kind, companion.owner, owner.as_ref());
    if let SpawnKind::Cos { pet_name, .. } = &mut kind {
        let open = job_of(world, companion.owner).is_none();
        *pet_name = open.then(|| companion.name.clone());
    }
    if let SpawnKind::Cos {
        kind: CosKind::Fellow,
        owner_name,
        owner_bytes,
        ..
    } = &mut kind
    {
        // A mercenary shows the guild of its owner, and the model of its owner, which its
        // client dresses it in [F OpenVSRO, e404152d5: CGObjCOS_Mercenary::WriteToStream].
        *owner_name = Some(companion.name.clone());
        let model = owner.as_ref().map(|owner| owner.ref_id);
        *owner_bytes = owner_bytes.map(|(job, murderer, _)| (job, murderer, model));
    }
    let speeds = speeds(world, uid, companion);
    let mut shown = SpawnedEntity {
        ref_id: companion.ref_id,
        unique_id: uid,
        position: ground.place(companion.walk, companion.position).into(),
        name: None,
        guild: None,
        movement: Some(movement),
        state: Some(EntityState {
            life_state: match companion.hp {
                0 => LIFE_STATE_DEAD,
                _ => LIFE_STATE_ALIVE,
            },
            unk: 0,
            motion_state,
            body_state: 0,
            walk_speed: speeds.walk_speed,
            run_speed: speeds.run_speed,
            hwan_speed: 100.0,
            buffs: Vec::new(),
        }),
        spawn_rarity: None,
        talk_options: Vec::new(),
        interaction: Some(Interaction::default()),
        kind,
    };
    world.complete_companion(uid, &mut shown);
    shown
}

#[cfg(test)]
mod tests {
    use packets::agent::pet::COS_HGP_FULL;
    use packets::region::{region_id, sector};

    use super::*;
    use crate::features::testing::transport::{add_transport, SUITS};
    use crate::features::testing::{
        character, frames, opcodes, pet_rows, record, shard, steps, REGION, WOLF,
    };
    use crate::outfit::SUIT_SLOT;
    use crate::refdata::RefData;
    use crate::world::SessionId;

    /// Hero with a wolf at the eastern edge of the region, and Ada two squares
    /// further east, who sees neither.
    fn scene() -> (World, [(SessionId, u32); 2], u32) {
        let mut refdata = RefData::default();
        refdata.add_characters(&pet_rows()).unwrap();
        add_transport(&mut refdata, "99");
        let mut ada = character("Ada", 400.0, 1419.0);
        let (x, z) = sector(REGION);
        ada.position.region = region_id(x + 1, z);
        let cast = vec![character("Hero", 1890.0, 1419.0), ada];
        let (mut world, who) = shard(refdata, |_| {}, cast);
        let (kind, data) = world.refdata().companion(WOLF).unwrap();
        let wolf = world.add_companion(Companion {
            owner: who[0].1,
            summoner: 7,
            ref_id: WOLF,
            kind,
            data,
            name: "Rex".to_owned(),
            hp: data.max_hp,
            // The pets do not know this one, and look it up whenever a tenth is gone.
            hgp: COS_HGP_FULL / 20,
            spared_until: 0,
            hurt_by: 0,
            position: character("", 1910.0, 1419.0).position,
            walk: None,
            speed: data.run_speed,
            task: Task::Follows,
            rests_until: 0,
        });
        (world, [who[0], who[1]], wolf)
    }

    #[test]
    fn a_companion_is_shown_as_its_owners_until_it_is_gone() {
        let (mut world, [(hero, uid), (ada, _)], wolf) = scene();
        let seen = record(&mut world, hero, wolf);
        let SpawnKind::Cos {
            kind,
            pet_name,
            owner_name,
            owner_uid,
            ..
        } = seen.kind
        else {
            panic!("{seen:?} is no companion");
        };
        assert_eq!((kind, owner_uid), (CosKind::GrowthPet, Some(uid)));
        assert_eq!(pet_name.as_deref(), Some("Rex"));
        assert_eq!(owner_name.as_deref(), Some("Hero"));
        assert_eq!(frames(&mut world, ada), []);
        assert!(world.is_out(&Item {
            serial: 7,
            ..Item::one(20, 1)
        }));
        world.remove_companion(wolf);
        let gone = (0x3016, wolf.to_le_bytes().to_vec());
        assert_eq!(frames(&mut world, hero), [gone]);
        assert_eq!(world.companions().count(), 0);
    }

    #[test]
    fn who_wears_a_suit_does_not_show_the_name_of_its_pet() {
        let (mut world, [(_, uid), _], wolf) = scene();
        let hero = &mut world.player_mut(uid).unwrap().character;
        hero.equipment = vec![Item::one(SUIT_SLOT, SUITS[0])];
        let shown = entity(wolf, world.companion(wolf).unwrap(), &world);
        let SpawnKind::Cos { pet_name, .. } = shown.kind else {
            panic!("{shown:?} is no companion");
        };
        assert_eq!(pet_name, None);
    }

    #[test]
    fn a_companion_runs_into_sight_and_out_of_it() {
        let (mut world, [(hero, _), (ada, _)], wolf) = scene();
        frames(&mut world, hero);
        let from = walk::in_world(world.companion(wolf).unwrap().position);
        let east = |x| Point {
            x: from.x + x,
            ..from
        };
        world.send_companion(wolf, east(40.0), 75.0);
        steps(&mut world, 30);
        assert_eq!(opcodes(&frames(&mut world, hero)), [0xB021]);
        let shown = record(&mut world, ada, wolf);
        assert_eq!(shown.unique_id, wolf);
        assert_eq!(world.companion(wolf).unwrap().position.x, 30.0);

        world.send_companion(wolf, east(-40.0), 75.0);
        steps(&mut world, 60);
        assert_eq!(opcodes(&frames(&mut world, ada)), [0xB021, 0x3016]);
        assert_eq!(world.companion(wolf).unwrap().position.x, 1870.0);
    }

    #[test]
    fn who_walks_away_from_a_companion_no_longer_sees_it() {
        let (mut world, [_, (ada, uid)], wolf) = scene();
        let (x, z) = sector(REGION);
        for (east, sees) in [(1, true), (2, false)] {
            let at = &mut world.player_mut(uid).unwrap().character.position;
            (at.region, at.x) = (region_id(x + east, z), 100.0);
            sight::update(&mut world, &[uid]);
            assert_eq!(world.knows(ada, wolf), sees, "{east} regions east");
        }
    }
}
