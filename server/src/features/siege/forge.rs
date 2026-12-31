//! What the smith and the trainer of a fortress make for the guild that holds it: barricades,
//! flags, bombs and tools the one, beasts of burden the other. Each has one order at a time,
//! which is paid at once and takes its time, whether the server runs or not. The checks, their
//! order, their codes and the costs are the original's [F OpenVSRO, e404152d5].

use packets::agent::guild_leadership::GP_FOR_FORGE;
use packets::agent::siege_request::{
    ForgeCancelled, ForgeCollected, ForgeInfo, ForgeJob, ForgeOrdered, SiegeAsk, SiegeDone,
};

use super::officers::post_of;
use super::upgrade::pay;
use super::{applications, holder, leads, war};
use crate::clock::unix_now;
use crate::features::inventory::api::give;
use crate::persist::Kept;
use crate::placed::{SMITH_OF_FORTRESS, TRAINER_OF_FORTRESS};
use crate::registrar::Registrar;
use crate::store::Item;
use crate::talk::counter;
use crate::world::World;

const NOT_THERE: u16 = 3;
const OTHER_GUILD: u16 = 0x2806;
const HAS_AN_ORDER: u16 = 0x280A;
const NOT_ENOUGH_POINTS: u16 = 0x280E;
const NOT_ENOUGH_GOLD: u16 = 0x280F;
const TOO_MANY: u16 = 0x2816;
const NO_RIGHT: u16 = 0x2817;
const WAR: u16 = 0x2818;
const NO_ORDER: u16 = 0x2819;
const NOT_DONE: u16 = 0x281A;
const NOT_SO_MANY: u16 = 0x281B;
const NO_ROOM: u16 = 0x281C;

/// So many pieces can be ordered at a time.
const MOST: u16 = 20;

/// What gold, points and time come down to if somebody in the guild has the post for it.
const WITH_A_POST: f32 = 0.85;

pub(super) fn register(r: &mut Registrar) {
    r.persist::<Orders>(
        "siege_orders",
        &[include_str!("migrations/0005_orders.sql")],
    );
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Maker {
    Smith,
    Trainer,
}

impl Maker {
    /// What its NPC offers.
    fn option(self) -> u8 {
        match self {
            Self::Smith => SMITH_OF_FORTRESS,
            Self::Trainer => TRAINER_OF_FORTRESS,
        }
    }

    /// The bit of the post in the guild that deals with it.
    fn post(self) -> u8 {
        match self {
            Self::Smith => 0x08,
            Self::Trainer => 0x10,
        }
    }

    /// Who makes this item: the trainer only the scrolls that call a beast of burden.
    fn of(world: &World, item: u32) -> Self {
        let kind = world.refdata().item(item).and_then(|item| item.type_ids());
        match kind {
            Some((3, 3, 3, 2)) => Self::Trainer,
            _ => Self::Smith,
        }
    }
}

/// By fortress and maker.
pub(super) struct Orders(pub(super) Kept<Order, (u32, Maker)>);

#[derive(Clone)]
pub(super) struct Order {
    pub item: u32,
    /// So many have not been taken yet.
    pub count: u16,
    /// In seconds since 1970.
    pub done_at: u64,
}

/// Who is asked, by whom and for which fortress.
#[derive(Clone, Copy)]
struct Counter {
    uid: u32,
    npc: u32,
    maker: Maker,
    fortress_id: u32,
}

impl Counter {
    fn key(self) -> (u32, Maker) {
        (self.fortress_id, self.maker)
    }

    fn order(self, world: &World) -> Option<Order> {
        world.state::<Orders>().0.get(self.key()).cloned()
    }

    /// Whether it does anything now: not in a war.
    fn is_open(self, world: &World) -> Result<(), u16> {
        counter(world, self.uid, self.npc, self.maker.option())?;
        if war::is_on(world) {
            return Err(WAR);
        }
        applications::row(world, self.fortress_id).ok_or(NOT_THERE)?;
        Ok(())
    }

    /// The number of the guild, if the character is of the one that holds the fortress and may
    /// speak for it.
    fn guild(self, world: &World) -> Result<u32, u16> {
        let its = world.guild_of(self.uid).ok_or(OTHER_GUILD)?;
        if holder(world, self.fortress_id) != Some(its) {
            return Err(OTHER_GUILD);
        }
        let guild = world.known_guild(its).ok_or(OTHER_GUILD)?;
        let post = post_of(world, self.uid).unwrap_or(0);
        let may = leads(world, self.uid, &guild) || post & self.maker.post() != 0;
        may.then_some(its).ok_or(NO_RIGHT)
    }

    /// The order for this item, if the character may do something about it.
    fn order_for(self, world: &World, item: u32) -> Result<Order, u16> {
        self.is_open(world)?;
        self.guild(world)?;
        let order = self.order(world).ok_or(NO_ORDER)?;
        (order.item == item).then_some(order).ok_or(NOT_THERE)
    }
}

/// The kind of what the smith or the trainer is asked, and what comes of it; `None` for what is
/// asked of others.
pub(super) fn asked(
    world: &mut World,
    uid: u32,
    npc: u32,
    ask: SiegeAsk,
) -> Option<(u8, Result<SiegeDone, u16>)> {
    let at = |maker, fortress_id| Counter {
        uid,
        npc,
        maker,
        fortress_id,
    };
    let smith = |fortress_id| at(Maker::Smith, fortress_id);
    let trainer = |fortress_id| at(Maker::Trainer, fortress_id);
    Some(match ask {
        SiegeAsk::Forge { fortress_id } => {
            (13, show(world, smith(fortress_id)).map(SiegeDone::Forge))
        }
        SiegeAsk::Training { fortress_id } => (
            17,
            show(world, trainer(fortress_id)).map(SiegeDone::Training),
        ),
        SiegeAsk::ForgeOrder {
            fortress_id,
            item,
            count,
        } => {
            let ordered = order(world, smith(fortress_id), item, count);
            (14, ordered.map(SiegeDone::ForgeOrdered))
        }
        SiegeAsk::TrainingOrder {
            fortress_id,
            item,
            count,
        } => {
            let ordered = order(world, trainer(fortress_id), item, count);
            (18, ordered.map(SiegeDone::TrainingOrdered))
        }
        SiegeAsk::ForgeCancel { fortress_id, item } => {
            let gone = cancel(world, smith(fortress_id), item);
            (15, gone.map(SiegeDone::ForgeCancelled))
        }
        SiegeAsk::TrainingCancel { fortress_id, item } => {
            let gone = cancel(world, trainer(fortress_id), item);
            (19, gone.map(SiegeDone::TrainingCancelled))
        }
        SiegeAsk::ForgeCollect {
            fortress_id,
            item,
            count,
        } => {
            let taken = collect(world, smith(fortress_id), item, count);
            (16, taken.map(SiegeDone::ForgeCollected))
        }
        SiegeAsk::TrainingCollect {
            fortress_id,
            item,
            count,
        } => {
            let taken = collect(world, trainer(fortress_id), item, count);
            (20, taken.map(SiegeDone::TrainingCollected))
        }
        _ => return None,
    })
}

/// What is in the making. Everybody may know.
fn show(world: &World, at: Counter) -> Result<ForgeInfo, u16> {
    counter(world, at.uid, at.npc, at.maker.option())?;
    applications::row(world, at.fortress_id).ok_or(NOT_THERE)?;
    let job = at.order(world).map(|order| {
        let seconds = order.done_at.saturating_sub(unix_now());
        ForgeJob {
            item: order.item,
            count: order.count,
            finished: u8::from(seconds == 0),
            seconds: seconds as i64,
        }
    });
    Ok(ForgeInfo {
        fortress_id: at.fortress_id,
        job,
    })
}

fn order(world: &mut World, at: Counter, item: u32, count: u16) -> Result<ForgeOrdered, u16> {
    at.is_open(world)?;
    if at.order(world).is_some() {
        return Err(HAS_AN_ORDER);
    }
    let guild = at.guild(world)?;
    let ware = world.refdata().forge_ware(at.fortress_id, item);
    let ware = ware.ok_or(NOT_THERE)?.clone();
    if Maker::of(world, item) != at.maker {
        return Err(NOT_THERE);
    }
    // The original also takes an order for none.
    if !(1..=MOST).contains(&count) {
        return Err(TOO_MANY);
    }
    let known = world.known_guild(guild).ok_or(NOT_THERE)?;
    let mut posts = known.members.iter().map(|member| member.fortress_position);
    let has_a_post = posts.any(|post| post & at.maker.post() != 0);
    let rate = if has_a_post { WITH_A_POST } else { 1.0 };
    let of = |each: u32| (f64::from(each) * f64::from(count) * f64::from(rate)) as u32;
    let gold = u64::from(of(ware.gold));
    if world.player(at.uid).ok_or(NOT_THERE)?.character.gold < gold {
        return Err(NOT_ENOUGH_GOLD);
    }
    let points = of(ware.guild_points);
    if known.points < points {
        return Err(NOT_ENOUGH_POINTS);
    }
    let seconds = of(60 * ware.minutes);
    world.spend_guild_points(guild, at.uid, points, GP_FOR_FORGE);
    pay(world, at.uid, gold);
    let done_at = unix_now() + u64::from(seconds);
    let order = Order {
        item,
        count,
        done_at,
    };
    world.state_mut::<Orders>().0.insert(at.key(), order);
    Ok(ForgeOrdered {
        fortress_id: at.fortress_id,
        item,
        count,
        seconds: seconds.into(),
    })
}

/// The order is gone, and what it has cost with it.
fn cancel(world: &mut World, at: Counter, item: u32) -> Result<ForgeCancelled, u16> {
    at.order_for(world, item)?;
    world.state_mut::<Orders>().0.remove(at.key());
    Ok(ForgeCancelled {
        fortress_id: at.fortress_id,
        item,
    })
}

/// So many of the wares go into a free slot of the character's bag.
fn collect(world: &mut World, at: Counter, item: u32, count: u16) -> Result<ForgeCollected, u16> {
    let order = at.order_for(world, item)?;
    if order.done_at > unix_now() {
        return Err(NOT_DONE);
    }
    let most = u32::from(order.count).min(world.refdata().max_stack(item));
    if !(1..=most).contains(&u32::from(count)) {
        return Err(NOT_SO_MANY);
    }
    give(world, at.uid, Item::new(0, item, count)).map_err(|_| NO_ROOM)?;
    let orders = &mut world.state_mut::<Orders>().0;
    if count == order.count {
        orders.remove(at.key());
    } else {
        let count = order.count - count;
        orders.insert(at.key(), Order { count, ..order });
    }
    Ok(ForgeCollected {
        fortress_id: at.fortress_id,
        item,
        count,
    })
}

/// Another guild holds the fortress: what the last one has ordered is gone.
pub(super) fn clear(world: &mut World, fortress: u32) {
    let orders = &mut world.state_mut::<Orders>().0;
    for maker in [Maker::Smith, Maker::Trainer] {
        orders.remove((fortress, maker));
    }
}
