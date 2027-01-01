//! One bot with a job.
//!
//! Idea: what comes next follows from what the server told it ([`Worker::next`]), and it goes on
//! only once the answer to what it asked for came. A trader calls its animal, buys, rides to the
//! other market, sells there and buys for the way back. A thief calls its animal where it waits
//! and gets off; what falls from the animals of others it takes to the den, where a fence buys
//! it. A hunter goes with a trader. Whom thieves and hunters strike the scene's fight has from
//! [`Worker::foes`].

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use packets::agent::character_data::{ItemClass, ItemClassResolver};
use packets::agent::ingame::{
    ActionCommand, ActionTarget, GetUpRequest, MovementRequest, ObjectActionRequest,
    ObjectActionUpdate, SelectEntityRequest, TeleportRequest, TeleportResponse,
};
use packets::agent::inventory::{
    CargoBuyRequest, CargoSellRequest, InventoryOperationRequest, InventoryOperationResult,
    ItemUseRequest, ItemUseResponse,
};
use packets::agent::pet::{PetActionRequest, PetMountRequest, PetTerminateRequest, PetUpdate};
use packets::Packet;

use super::way::{beside, point_at, spot, Next, REACHED};
use super::{Job, Jobs, Step};
use crate::accounts::Account;
use crate::fight::place;
use crate::matches::{apart, At};
use crate::scene::Rng;

/// The opcodes a bot with a job reacts to: that it goes to another place and comes there, its
/// death and that of others, blows, its animal, and the answers.
const HEARD: [u16; 14] = [
    0x34B5, 0x3020, 0x3011, 0x30BF, 0xB070, 0x30C8, 0x30C9, 0xB0CB, 0xB0C6, 0xB04C, 0xB045, 0xB034,
    0xB021, 0xB05A,
];

/// The scrolls that lie in the first slots of the bag, each with its type: that which calls the
/// animal, and of a thief those to the den and back.
const CALLS: (u8, u16) = (13, 0x11EC);
const TO_THE_DEN: (u8, u16) = (14, 0x09EC);
const BACK: (u8, u16) = (15, 0x19EC);
/// `target` of the last one: to where it read the one to the den.
const LAST_RETURN: u32 = 2;
/// How many pieces of a good are in a full stack; no more go over the counter at once.
const STACK: u16 = 40;
/// How near to an NPC a bot trades. The server lets it from 300.
const TRADES: f64 = 250.0;
/// Who is so near to the fence is in the den.
const DEN: f64 = 1000.0;
/// How far beside the points of the way a bot keeps, so that a caravan is no file.
const LANE: i32 = 30;
/// How near to its trader a hunter stays.
const BESIDE: f64 = 60.0;
/// How long a bot stands on its way until it takes it that something is in its way, and how far
/// it goes aside then.
const HELD: Duration = Duration::from_secs(3);
const ASIDE: i32 = 120;
/// How long it waits for an answer, how long it does nothing after a refusal, and how long
/// after it or its animal came or went.
const WITHIN: Duration = Duration::from_secs(10);
const REFUSED: Duration = Duration::from_secs(6);
const SETTLES: Duration = Duration::from_secs(2);
/// `update_type` of the 0x30C9 that says that an animal is gone.
const GONE: u8 = 1;
/// `kind` of the 0x30BF that says whether a scroll works on somebody that takes it away.
const SCROLL: u8 = 11;
/// `kind` of the 0x705A to another teleport point, and the status that says that it goes there.
const TO_A_POINT: u8 = 2;
const ACCEPTED: u16 = 1;

/// What an animal takes from the ground is goods of a market.
struct Goods;

impl ItemClassResolver for Goods {
    fn item_class(&self, _: u32) -> ItemClass {
        ItemClass::Expendable { tid3: 8, tid4: 1 }
    }
}

/// A bot with a job.
pub struct Worker {
    jobs: Arc<Jobs>,
    job: Job,
    /// Its place among the bots with a job, and that of the trader a hunter goes with.
    number: usize,
    ward: Option<usize>,
    uid: Option<u32>,
    lives: bool,
    /// Its animal, and whether it sits on it.
    animal: Option<u32>,
    rides: bool,
    /// How many pieces are in each slot of the animal.
    goods: BTreeMap<u8, u16>,
    /// The market it goes to or is at, and whether it bought its goods there. Without goods it
    /// is the nearer one.
    market: usize,
    stocked: bool,
    /// The NPC it has chosen.
    chosen: Option<u32>,
    /// When it left the last market or took the first of its goods.
    left: Option<Instant>,
    /// A scroll works that takes it away.
    vanishes: bool,
    /// Where it stood at first, and where a thief waits.
    lair: Option<At>,
    /// Where it goes now, how far beside the points of the way, and how often it did not get on.
    goal: Option<At>,
    lane: At,
    tries: usize,
    /// Where it was seen last, and since when it is there or goes.
    stands: Option<(At, Instant)>,
    /// What it asked for and when, until the answer comes.
    asked: Option<(Step, Instant)>,
    answers: Vec<Packet>,
    /// It does nothing until then: at first seconds after the start.
    late: Duration,
    rests: Option<Instant>,
    rng: Rng,
}

impl Worker {
    /// Bot `number` with the `account`, unless that has no job.
    pub fn new(jobs: &Arc<Jobs>, number: usize, account: &Account) -> Option<Worker> {
        let mut rng = Rng::new(number as u64 + 1);
        let [east, north] = [(); 2].map(|()| f64::from(rng.between(-LANE, LANE)));
        let known = jobs.known();
        let people = &known.people;
        let number = people.iter().position(|one| one.user == account.user)?;
        let job = people[number].job;
        let with = |job: Job| {
            let all = people.iter().enumerate();
            all.filter(move |(_, one)| one.job == job).map(|(at, _)| at)
        };
        let nth = with(job).take_while(|at| *at < number).count();
        let traders = with(Job::Trader).filter(|_| job == Job::Hunter);
        let traders: Vec<usize> = traders.collect();
        Some(Worker {
            jobs: Arc::clone(jobs),
            job,
            number,
            ward: traders.iter().cycle().nth(nth).copied(),
            uid: None,
            lives: true,
            animal: None,
            rides: false,
            goods: BTreeMap::new(),
            market: 0,
            stocked: false,
            chosen: None,
            left: None,
            vanishes: false,
            lair: account.place.map(|at| {
                let [east, north] = place(at.region, at.x, at.z);
                [east, at.y, north]
            }),
            goal: None,
            lane: [east, 0.0, north],
            tries: 0,
            stands: None,
            asked: None,
            answers: Vec::new(),
            late: Duration::from_secs_f64(jobs.rules.each * nth as f64),
            rests: None,
            rng,
        })
    }

    /// A packet came in.
    pub fn hear(&mut self, now: Instant, opcode: u16, data: &Bytes) {
        if !HEARD.contains(&opcode) {
            return;
        }
        let packet = match Packet::deserialize(opcode, data.clone()) {
            Ok(packet) => packet,
            Err(why) => return self.fails(now, format!("{opcode:#06X}: {why}")),
        };
        match packet {
            Packet::GameReset(_) => (self.uid, self.asked) = (None, None),
            Packet::CelestialPosition(own) => {
                (self.uid, self.lives) = (Some(own.unique_id), true);
                (self.rides, self.vanishes) = (false, false);
                (self.chosen, self.goal) = (None, None);
                self.rests = Some(now + SETTLES);
            }
            Packet::CharacterDied(_) => {
                self.lives = false;
                self.answers.push(GetUpRequest::return_to_town().into());
            }
            Packet::EntityStateUpdate(state) if state.is_death() => {
                for one in &mut self.jobs.known().people {
                    one.struck_by.remove(&state.unique_id);
                }
            }
            Packet::EntityStateUpdate(state) => {
                if state.kind == SCROLL && self.uid == Some(state.unique_id) {
                    self.vanishes = state.value != 0;
                }
            }
            Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, target, .. }) => {
                let own = [self.uid, self.animal];
                if own.contains(&Some(target)) && !own.contains(&Some(source)) {
                    let mut known = self.jobs.known();
                    known.people[self.number].struck_by.insert(source, now);
                }
            }
            Packet::PetData(pet) => {
                self.animal = Some(pet.unique_id);
                self.jobs.known().animals.insert(pet.unique_id);
                self.done(now, Step::Call);
            }
            Packet::PetUpdate(PetUpdate {
                unique_id,
                update_type: GONE,
                ..
            }) if self.animal == Some(unique_id) => {
                (self.animal, self.rides, self.goal) = (None, false, None);
                self.rests = Some(now + SETTLES);
            }
            Packet::PetPlayerMounted(seat) => {
                if let Some(code) = seat.error_code {
                    self.refused(now, Some(code));
                } else if seat.player_unique_id == self.uid {
                    self.rides = seat.is_mounting == Some(true);
                    let step = [Step::Dismount, Step::Mount][usize::from(self.rides)];
                    self.done(now, step);
                }
            }
            Packet::PetTerminateResponse(answer) => match answer.error_code {
                None => self.done(now, Step::Dismiss),
                code => self.refused(now, code),
            },
            Packet::ItemUseResponse(ItemUseResponse::Success { .. }) => {
                self.done(now, Step::Escape);
                self.done(now, Step::Return);
            }
            Packet::ItemUseResponse(ItemUseResponse::Error { code }) => {
                self.refused(now, Some(code));
            }
            Packet::SelectEntityResponse(chosen) => {
                if chosen.result == 1 {
                    self.chosen = Some(chosen.unique_id);
                    self.done(now, Step::Choose);
                } else {
                    self.refused(now, None);
                }
            }
            Packet::InventoryOperationResponse(answer) => match answer.operation {
                Some(operation) => self.trades(now, operation),
                None => self.refused(now, answer.error),
            },
            Packet::MovementResponse(goes) => {
                if self.animal == Some(goes.unique_id) {
                    self.done(now, Step::Ride);
                } else if self.uid == Some(goes.unique_id) {
                    self.done(now, Step::Walk);
                }
            }
            Packet::TeleportResponse(TeleportResponse::Success) => self.done(now, Step::Cross),
            Packet::TeleportResponse(TeleportResponse::Status { code }) if code != ACCEPTED => {
                self.refused(now, Some(code));
            }
            _ => {}
        }
    }

    /// Goods came to its animal, or went from it.
    fn trades(&mut self, now: Instant, operation: InventoryOperationResult) {
        match operation {
            InventoryOperationResult::BuyIntoPet {
                destinations,
                quantity,
                ..
            } => {
                let lands = destinations.into_iter().map(|slot| (slot, quantity));
                self.goods.extend(lands);
                self.stocked = true;
                self.done(now, Step::Buy);
            }
            InventoryOperationResult::SellFromPet { slot, .. } => {
                self.goods.remove(&slot);
                self.done(now, Step::Sell);
                if let Some(left) = self.left.take_if(|_| self.goods.is_empty()) {
                    self.count(Step::Deliver, Ok(now - left));
                }
            }
            taken => {
                if let Some(item) = taken.pet_pickup_item(&Goods) {
                    let quantity = item.data.stack_count().unwrap_or(1);
                    self.goods.insert(item.slot, quantity);
                    self.left.get_or_insert(now);
                    self.done(now, Step::Take);
                }
            }
        }
    }

    fn count(&self, step: Step, how: Result<Duration, String>) {
        self.jobs.count(self.job, step, how);
    }

    /// The answer to `step` came, if that is what it asked for.
    fn done(&mut self, now: Instant, step: Step) {
        if let Some((step, since)) = self.asked.take_if(|(asked, _)| *asked == step) {
            self.count(step, Ok(now - since));
        }
    }

    /// The server refused what it asked for.
    fn refused(&mut self, now: Instant, code: Option<u16>) {
        let why = code.map_or("refused".to_owned(), |code| format!("{code:#06X}"));
        self.fails(now, why);
    }

    /// Nothing comes of what it asked for.
    fn fails(&mut self, now: Instant, why: String) {
        let Some((step, _)) = self.asked.take() else {
            return;
        };
        self.count(step, Err(why));
        self.rests = Some(now + REFUSED);
        if step == Step::Buy && !self.goods.is_empty() {
            self.leaves(now);
        }
    }

    /// A trader goes to the other market with what it has.
    fn leaves(&mut self, now: Instant) {
        self.market = 1 - self.market;
        (self.stocked, self.left) = (false, Some(now));
    }

    /// Whom it strikes, each with how far it is. It leaves them alone while it waits for an
    /// answer, for a blow would end what it does.
    pub fn foes(&self, now: Instant) -> Vec<(u32, f64)> {
        if self.asked.is_some() || self.rides {
            return Vec::new();
        }
        self.jobs.known().foes(self.number, self.ward, now)
    }

    /// What it sends now. The scene's clock runs from `signal` on. While it `fights` it does
    /// only what cannot wait.
    pub fn act(&mut self, now: Instant, signal: Option<Instant>, fights: bool) -> Vec<Packet> {
        let mut out = std::mem::take(&mut self.answers);
        if let Some((step, _)) = self.asked.take_if(|(_, since)| now >= *since + WITHIN) {
            self.count(step, Err("no answer".to_owned()));
        }
        self.tells();
        let begins = signal.is_some_and(|signal| now >= signal + self.late);
        let rests = self.rests.is_some_and(|until| now < until);
        if self.asked.is_none() && self.lives && begins && !rests {
            let next = self.next(now, fights);
            let goes = match &next {
                Some((step, _)) => matches!(step, Step::Ride | Step::Walk),
                None => !fights,
            };
            self.goal = self.goal.filter(|_| goes);
            if let Some((step, packet)) = next {
                self.asked = Some((step, now));
                out.push(packet);
            }
        }
        out
    }

    /// It tells the others how it is.
    fn tells(&self) {
        let mut known = self.jobs.known();
        let own = &mut known.people[self.number];
        own.uid = self.uid.filter(|_| self.lives);
        own.laden = self.animal.is_some() && !self.goods.is_empty();
        let takes = self.asked.is_some_and(|(step, _)| step == Step::Take);
        own.takes = own.takes.filter(|_| takes);
    }

    /// What it does next.
    fn next(&mut self, now: Instant, fights: bool) -> Option<(Step, Packet)> {
        let at = self.jobs.known().at(self.number)?;
        if self.animal.is_none() && !std::mem::take(&mut self.goods).is_empty() {
            self.left = None;
            self.count(Step::Deliver, Err("its animal is gone".to_owned()));
        }
        match self.job {
            Job::Trader => self.deals(now, at),
            Job::Thief => self.robs(now, at, fights),
            Job::Hunter if fights => None,
            Job::Hunter => self.guards(now, at),
        }
    }

    /// A trader buys in one market and sells in the other.
    fn deals(&mut self, now: Instant, at: At) -> Option<(Step, Packet)> {
        let [first, second] = self.jobs.rules.markets.map(|npc| self.jobs.npc(npc));
        let markets = [first?, second?];
        if self.goods.is_empty() {
            let [first, second] = markets.map(|(_, stands)| apart(at, stands));
            self.market = usize::from(second < first);
        }
        let (npc, stands) = markets[self.market];
        let Some(animal) = self.animal else {
            return Some(calls());
        };
        if apart(at, stands) > TRADES {
            if !self.rides {
                return Some(changes_seat(Step::Mount, animal));
            }
            let way = &self.jobs.rules.way;
            let end = spot(way[[0, way.len() - 1][self.market]]);
            let end = beside(end, self.lane);
            return self.goes(now, at, end);
        }
        if !self.stocked && !self.goods.is_empty() {
            return self.sells(npc, animal);
        }
        if self.chosen != Some(npc) {
            return Some(chooses(npc));
        }
        let has: u16 = self.goods.values().sum();
        let quantity = self.jobs.rules.load.saturating_sub(has).min(STACK);
        if quantity == 0 {
            self.leaves(now);
            return None;
        }
        let purchase = CargoBuyRequest {
            cos_unique_id: animal,
            tab: 0,
            slot: 0,
            quantity,
            npc_unique_id: npc,
        };
        let purchase = InventoryOperationRequest::BuyIntoPet(purchase);
        Some((Step::Buy, purchase.into()))
    }

    /// It chooses an NPC and sells it what its animal carries, slot after slot.
    fn sells(&self, npc: u32, animal: u32) -> Option<(Step, Packet)> {
        if self.chosen != Some(npc) {
            return Some(chooses(npc));
        }
        let (&slot, &quantity) = self.goods.first_key_value()?;
        let sale = CargoSellRequest {
            cos_unique_id: animal,
            slot,
            quantity,
            npc_unique_id: npc,
        };
        let sale = InventoryOperationRequest::SellFromPet(sale);
        Some((Step::Sell, sale.into()))
    }

    /// A thief waits in its lair until it has somebody to strike. With goods it reads the
    /// scroll to the den, which works for minutes, and does not stop it meanwhile.
    fn robs(&mut self, now: Instant, at: At, fights: bool) -> Option<(Step, Packet)> {
        let (fence, den) = self.jobs.npc(self.jobs.rules.fence?)?;
        if apart(at, den) < DEN {
            return self.fences(now, at, fence, den);
        }
        if self.goods.is_empty() {
            let mut known = self.jobs.known();
            let loot = known.loot(self.number).filter(|_| self.animal.is_some());
            known.people[self.number].takes = loot;
            if let Some(unique_id) = loot {
                return Some((Step::Take, takes(unique_id)));
            }
        } else if !self.vanishes {
            let (slot, type_id) = TO_THE_DEN;
            let scroll = ItemUseRequest::Simple { slot, type_id };
            return Some((Step::Escape, scroll.into()));
        }
        if fights {
            return None;
        }
        let lair = self.lair?;
        if apart(at, lair) > REACHED {
            return self.goes(now, at, lair);
        }
        let Some(animal) = self.animal else {
            return Some(calls());
        };
        self.rides.then(|| changes_seat(Step::Dismount, animal))
    }

    /// In the den a thief sells what it has. The scroll back does not work while its animal is
    /// out.
    fn fences(&mut self, now: Instant, at: At, fence: u32, den: At) -> Option<(Step, Packet)> {
        if self.vanishes {
            return None;
        }
        let Some(animal) = self.animal else {
            let (slot, type_id) = BACK;
            let scroll = ItemUseRequest::WithTarget {
                slot,
                type_id,
                target: LAST_RETURN,
            };
            return Some((Step::Return, scroll.into()));
        };
        if self.goods.is_empty() {
            let gone = PetTerminateRequest { unique_id: animal };
            return Some((Step::Dismiss, gone.into()));
        }
        if apart(at, den) > TRADES {
            return self.heads(now, at, den);
        }
        self.sells(fence, animal)
    }

    /// A hunter stays beside its trader.
    fn guards(&mut self, now: Instant, at: At) -> Option<(Step, Packet)> {
        let ward = self.jobs.known().at(self.ward?)?;
        let to = beside(ward, self.lane);
        if apart(at, to) <= BESIDE {
            return None;
        }
        self.goes(now, at, to)
    }

    /// It goes by the way `to` a place, and over with the ferry.
    fn goes(&mut self, now: Instant, at: At, to: At) -> Option<(Step, Packet)> {
        match self.jobs.rules.next(at, to, self.lane) {
            Next::To(place) => self.heads(now, at, place),
            Next::Over(ferry, there) => {
                let over = TeleportRequest {
                    npc_unique_id: self.jobs.npc(ferry.men[1 - there])?.0,
                    kind: TO_A_POINT,
                    destination_id: Some(ferry.lands[there]),
                    extra: None,
                };
                Some((Step::Cross, over.into()))
            }
        }
    }

    /// It goes straight `to` a place, unless it is about it already, or first aside, if it does
    /// not get on.
    fn heads(&mut self, now: Instant, at: At, to: At) -> Option<(Step, Packet)> {
        let since = self.stands.filter(|(seen, _)| *seen == at);
        let since = since.map_or(now, |(_, since)| since);
        self.stands = Some((at, since));
        if self.goal.is_none_or(|goal| apart(goal, to) > REACHED) {
            self.tries = 0;
        } else if now < since + HELD {
            return None;
        } else {
            self.tries += 1;
        }
        (self.goal, self.stands) = (Some(to), Some((at, now)));
        let mut off = || f64::from(self.rng.between(-ASIDE, ASIDE));
        let to = match self.tries % 2 {
            0 => to,
            _ => [at[0] + off(), to[1], at[2] + off()],
        };
        let (region, x, y, z) = point_at(to);
        Some(match self.animal.filter(|_| self.rides) {
            Some(pet_unique_id) => {
                let ride = PetActionRequest::Movement {
                    pet_unique_id,
                    region,
                    x,
                    y,
                    z,
                };
                (Step::Ride, ride.into())
            }
            None => {
                let walk = MovementRequest::ToLocation { region, x, y, z };
                (Step::Walk, walk.into())
            }
        })
    }
}

/// It reads the scroll that calls its animal.
fn calls() -> (Step, Packet) {
    let (slot, type_id) = CALLS;
    (Step::Call, ItemUseRequest::Simple { slot, type_id }.into())
}

/// It gets on its animal or off it.
fn changes_seat(step: Step, animal: u32) -> (Step, Packet) {
    let seat = PetMountRequest {
        mount_state: u8::from(step == Step::Mount),
        cos_unique_id: animal,
    };
    (step, seat.into())
}

fn chooses(npc: u32) -> (Step, Packet) {
    let choice = SelectEntityRequest { unique_id: npc };
    (Step::Choose, choice.into())
}

/// Its animal takes the goods `unique_id` from the ground.
fn takes(unique_id: u32) -> Packet {
    let goods = ActionTarget::Entity { unique_id };
    ObjectActionRequest::Execute(ActionCommand::Pickup(goods)).into()
}
