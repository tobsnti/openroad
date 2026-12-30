//! What the players do, and how often.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use fastrand::Rng;
use packets::agent::chat::ChatRequest;
use packets::agent::ingame::{
    ActionCommand, ActionTarget, BuffAdd, BuffRemove, EmoteRequest, MovementRequest,
    ObjectActionRequest,
};
use packets::agent::inventory::ItemUseRequest;
use packets::region::{region_id, sector, REGION_SIZE};
use packets::Packet;
use server::outbox::Frame;
use server::store::{Character, Position};
use server::tick::STEPS_PER_SECOND;
use server::world::{SessionId, World};

use crate::people::{Cast, Kind, HP_POTIONS, MP_POTIONS, STACKS};

/// What a character spends its time with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Habit {
    /// Strolls and chats on the market place of Jangan, or has a stall there.
    Market,
    /// Goes about the merchants of a town.
    Town,
    /// Fights beside its party.
    Hunt,
    /// Runs across the land.
    Travel,
}

/// The steps between two things that somebody does who does not fight: about 2.5 s.
const IDLE: std::ops::RangeInclusive<u64> = 60..=90;
/// And who fights: about 2 s.
const BUSY: std::ops::RangeInclusive<u64> = 45..=75;

/// The type ids of the potions in a request to drink one.
const HP_POTION: u16 = 0x08EC;
const MP_POTION: u16 = 0x10EC;

/// The side of a square of [`Known::monsters`]: nobody looks further for a monster.
const SIDE: f32 = 300.0;

/// A place on the map as a whole, east and north.
pub type Spot = (f32, f32);

pub fn spot(position: &Position) -> Spot {
    let (east, north) = sector(position.region);
    let on_map = |sector: u8, inside: f32| f32::from(sector) * REGION_SIZE + inside;
    (on_map(east, position.x), on_map(north, position.z))
}

/// The position at `at`, as high as `level_with`.
pub fn position(at: Spot, level_with: &Position) -> Position {
    let region = region_id((at.0 / REGION_SIZE) as u8, (at.1 / REGION_SIZE) as u8);
    let inside = |on_map: f32| on_map % REGION_SIZE;
    Position::at(region, inside(at.0), level_with.y, inside(at.1))
}

/// A place at most `room` east or west and at most `room` north or south of `at`.
pub fn about(at: Spot, room: f32, chance: &mut Rng) -> Spot {
    let mut off = || (chance.f32() * 2.0 - 1.0) * room;
    (at.0 + off(), at.1 + off())
}

/// What the players know of the world without asking it.
#[derive(Default)]
pub struct Known {
    /// What a character of each kind casts.
    pub casts: BTreeMap<Kind, Vec<Cast>>,
    /// The monsters by square of the map.
    monsters: HashMap<(i32, i32), Vec<(u32, Spot)>>,
    /// What lies on the ground for each account.
    things: HashMap<u32, Vec<u32>>,
}

impl Known {
    /// They look around again.
    pub fn look(&mut self, world: &World) {
        self.monsters.clear();
        self.things.clear();
        for (uid, monster) in world.monsters() {
            let at = spot(&monster.position);
            self.monsters.entry(square(at)).or_default().push((uid, at));
        }
        for (uid, item) in world.ground_items() {
            if let Some(owner) = &item.owner {
                self.things.entry(owner.jid).or_default().push(uid);
            }
        }
    }

    /// The living monster nearest to `at`, before all others one that nobody has hurt yet.
    fn foe(&self, world: &World, at: Spot) -> Option<u32> {
        let (east, north) = square(at);
        let squares =
            (east - 1..=east + 1).flat_map(|x| (north - 1..=north + 1).map(move |z| (x, z)));
        let near = squares
            .filter_map(|square| self.monsters.get(&square))
            .flatten();
        let near = near.filter_map(|(uid, there)| {
            let monster = world
                .monster(*uid)
                .filter(|m| m.hp > 0 && m.structure.is_none())?;
            let far = (there.0 - at.0).hypot(there.1 - at.1);
            Some((!monster.hurt_by.is_empty(), far, *uid))
        });
        let near = near.filter(|(_, far, _)| *far <= SIDE);
        let first = near.min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))?;
        Some(first.2)
    }
}

fn square(at: Spot) -> (i32, i32) {
    ((at.0 / SIDE) as i32, (at.1 / SIDE) as i32)
}

pub struct Bot {
    pub session: SessionId,
    pub uid: u32,
    habit: Habit,
    /// Where it stays, and how far it goes from there.
    home: Spot,
    room: f32,
    /// Its account's number, which is its character's too.
    account: u32,
    /// Its HP and MP when nothing is lacking.
    whole: (u32, u32),
    foe: Option<u32>,
    /// What it casts, each with the step from which it can be cast again.
    casts: Vec<(Cast, u64)>,
    /// The buffs that run on it, by the numbers its client was told.
    pub buffs: BTreeSet<u32>,
    /// The step at which it does something again.
    next: u64,
}

impl Bot {
    pub fn new(
        (session, uid): (SessionId, u32),
        character: &Character,
        casts: &[Cast],
        habit: Habit,
        (home, room): (Spot, f32),
        next: u64,
    ) -> Bot {
        let lasts = |cast: &Cast| {
            cast.runs
                .is_some_and(|steps| steps >= 60 * STEPS_PER_SECOND)
        };
        let casts = casts.iter().filter(|cast| match habit {
            Habit::Hunt => true,
            Habit::Town | Habit::Travel => lasts(cast),
            Habit::Market => false,
        });
        Bot {
            session,
            uid,
            habit,
            home,
            room,
            account: character.id,
            whole: (character.hp, character.mp),
            foe: None,
            casts: casts.map(|cast| (*cast, 0)).collect(),
            buffs: BTreeSet::new(),
            next,
        }
    }

    /// It does nothing any more.
    pub fn rest(&mut self) {
        self.next = u64::MAX;
    }

    /// It reads which buffs begin and end on it.
    pub fn read(&mut self, frames: &[Frame]) {
        for frame in frames {
            let body = || frame.body.clone();
            match frame.opcode {
                0xB0BD => {
                    let buff = BuffAdd::try_from(body()).expect("the world wrote it");
                    if buff.unique_id == self.uid {
                        self.buffs.insert(buff.buff_instance_id);
                    }
                }
                0xB072 => {
                    let over = BuffRemove::try_from(body()).expect("the world wrote it");
                    let over = over.buff_instance_ids;
                    self.buffs.retain(|buff| !over.contains(buff));
                }
                _ => {}
            }
        }
    }

    /// What it sends now, if it does something now: it drinks, renews a buff that is over, or
    /// goes on with what it is there for.
    pub fn act(&mut self, world: &World, known: &Known, chance: &mut Rng) -> Option<Packet> {
        let now = world.steps();
        if now < self.next {
            return None;
        }
        let player = world.player(self.uid).filter(|player| !player.dead)?;
        let pause = if self.habit == Habit::Hunt {
            BUSY
        } else {
            IDLE
        };
        self.next = now + chance.u64(pause);
        let me = &player.character;
        if let Some(potion) = self.drink(me) {
            // Nobody stands still to drink.
            self.next = now + STEPS_PER_SECOND;
            return Some(potion);
        }
        if let Some(ref_skill_id) = self.ready(false, me.mp, now) {
            let target = ActionTarget::None;
            let cast = ActionCommand::CastSkill {
                ref_skill_id,
                target,
            };
            return Some(ObjectActionRequest::Execute(cast).into());
        }
        match self.habit {
            Habit::Market | Habit::Town => self.stroll(me, chance),
            Habit::Hunt => Some(self.fight(world, known, me, chance)),
            Habit::Travel => {
                let at = &me.position;
                Some(go(about(spot(at), 1500.0, chance), at))
            }
        }
    }

    /// The first of its blows, or else of its buffs, that it can cast with `mp` MP. It is as
    /// good as cast.
    fn ready(&mut self, blow: bool, mp: u32, now: u64) -> Option<u32> {
        let mut casts = self.casts.iter_mut();
        let (cast, ready) = casts
            .find(|(cast, ready)| cast.runs.is_none() == blow && cast.mp <= mp && *ready <= now)?;
        *ready = now + cast.every;
        Some(cast.skill)
    }

    /// A potion, when half of its HP or its MP is gone.
    fn drink(&self, me: &Character) -> Option<Packet> {
        let potion = |first: u8, type_id: u16| {
            let mut slots = me.bag.iter().map(|item| item.slot);
            let slot = slots.find(|slot| (first..first + STACKS).contains(slot))?;
            Some(ItemUseRequest::Simple { slot, type_id }.into())
        };
        let lacks_hp = me.hp < self.whole.0 / 2;
        let lacks_mp = me.mp < self.whole.1 / 2;
        let hp = lacks_hp.then(|| potion(HP_POTIONS, HP_POTION)).flatten();
        hp.or_else(|| lacks_mp.then(|| potion(MP_POTIONS, MP_POTION)).flatten())
    }

    /// Of fifteen times it goes somewhere eight times, talks and gestures once each, and stands
    /// still otherwise.
    fn stroll(&self, me: &Character, chance: &mut Rng) -> Option<Packet> {
        match chance.u8(..15) {
            0..8 => Some(go(about(self.home, self.room, chance), &me.position)),
            8 => {
                let line = ChatRequest {
                    chat_type: 1,
                    chat_index: 1,
                    receiver: None,
                    message: "I buy and sell everything".to_owned(),
                };
                Some(line.into())
            }
            9 => Some(EmoteRequest { emote: 1 }.into()),
            _ => None,
        }
    }

    /// It picks up what fell for it, and goes from monster to monster with every blow that is
    /// ready.
    fn fight(&mut self, world: &World, known: &Known, me: &Character, chance: &mut Rng) -> Packet {
        let lives = |uid: &u32| world.monster(*uid).is_some_and(|monster| monster.hp > 0);
        if !self.foe.as_ref().is_some_and(lives) {
            let mut things = known.things.get(&self.account).into_iter().flatten();
            if let Some(thing) = things.find(|uid| world.ground_item(**uid).is_some()) {
                return on(ActionCommand::Pickup, *thing);
            }
            self.foe = known.foe(world, spot(&me.position));
        }
        let Some(foe) = self.foe else {
            return go(about(self.home, self.room, chance), &me.position);
        };
        let Some(ref_skill_id) = self.ready(true, me.mp, world.steps()) else {
            return on(ActionCommand::Attack, foe);
        };
        on(
            |target| ActionCommand::CastSkill {
                ref_skill_id,
                target,
            },
            foe,
        )
    }
}

fn on(command: impl Fn(ActionTarget) -> ActionCommand, unique_id: u32) -> Packet {
    ObjectActionRequest::Execute(command(ActionTarget::Entity { unique_id })).into()
}

/// The request to go to `at`.
fn go(at: Spot, level_with: &Position) -> Packet {
    let to = position(at, level_with);
    let whole = |inside: f32| inside as i32;
    let (region, x, y, z) = (to.region, whole(to.x), whole(to.y), whole(to.z));
    MovementRequest::ToLocation { region, x, y, z }.into()
}
