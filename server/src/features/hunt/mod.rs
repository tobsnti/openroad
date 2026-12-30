//! The hunts: festivals during which a monster of theirs comes up in place of every other
//! champion. It attacks nobody, any hit takes one HP of it, whoever strikes, and it leaves
//! something that So-Ok, who stands in six towns, has gifts for.
//!
//! - `snowmen` is the winter event of 2009, of which the original has the rules and the gifts
//!   [F OpenVSRO, e404152d5]. Its item mall sold the pine, for five weeks of one winter
//!   [V PK2]. Here it falls from the snowmen too [S].
//! - `halloween` is the event of that autumn. The user's data has the ghost, the candy, the
//!   bombs, the days and what So-Ok says: that she gives a bomb "or others to help you hunting
//!   monsters" for a candy [V PK2]. How the ghosts come up, how many of them have a candy and
//!   what the others are, is our own choice [S].

pub(crate) mod api;
mod bomb;
mod missions;
#[cfg(test)]
mod tests;

use crate::drops::weighted;
use crate::features::inventory::api::{give, held, take, tell_left};
use crate::registrar::{Festival, Guest, Registrar};
use crate::store::Item;
use crate::talk::{self, say, Entry};
use crate::world::World;

use missions::{Deed, Mission};

/// `NPC_CH_EVENT_KISAENG1`
const SO_OK: u32 = 3861;

struct Hunt {
    festival: &'static str,
    days: [(u32, u32); 2],
    prey: u32,
    /// What the prey leaves, and how many of 100 do.
    left: &'static [(u32, u8)],
    /// What So-Ok takes for a gift.
    price: &'static [(u32, u32)],
    /// The gifts by their code names, each with how often of 100 times it is one of them.
    gifts: &'static [(f32, &'static [&'static str])],
    /// The key of what a character can ask So-Ok about.
    topic: &'static str,
    /// What the keys of the talk about it begin with. A letter follows: A for the event, B for
    /// what the character answers, C with a gift, D without room for it.
    talk: &'static str,
    /// The letter of what who cannot pay is told.
    poor: char,
    /// What all players do together meanwhile.
    missions: &'static [Mission],
}

const HUNTS: &[Hunt; 2] = &[
    Hunt {
        festival: "snowmen",
        // The days of its notice (`SN_NOTICE_SERVER_EVENT_QUEST`) [V PK2].
        days: [(12, 15), (1, 12)],
        prey: SNOWMAN,
        left: &[(SNOWFLAKE, 50), (PINE, 5)],
        price: &[(PINE, 1), (SNOWFLAKE, 10)],
        gifts: &WINTER_GIFTS,
        topic: "SN_QEV_SERVER_EVENT_QUEST_A",
        talk: "SN_TALK_QEV_SERVER_EVENT_QUEST_",
        poor: 'E',
        missions: &missions::WINTER,
    },
    Hunt {
        festival: "halloween",
        // From its notice too (`SN_NOTICE_EVENT_KISAENG_HALLOWEEN`) [V PK2].
        days: [(10, 20), (11, 3)],
        prey: GHOST,
        left: &[(CANDY, 50)],
        price: &[(CANDY, 1)],
        gifts: &HALLOWEEN_GIFTS,
        topic: "SN_QEV_CH_EVENT_KISAENG_HALLOWEEN",
        talk: "SN_TALK_QEV_CH_EVENT_KISAENG_HALLOWEEN_",
        // It has no words for the poor, so they are told of the event again.
        poor: 'A',
        missions: &[],
    },
];

/// `MOB_EV_WINTER_SNOWMAN`
const SNOWMAN: u32 = 28811;
/// `ITEM_ETC_E091216_SNOWFLAKE`
const SNOWFLAKE: u32 = 28681;
/// `ITEM_ETC_E091216_PINE`
const PINE: u32 = 38837;
/// `MOB_EV_GHOSTSUNGSUNG`
const GHOST: u32 = 26665;
/// `ITEM_ETC_HALLOWEEN_CANDY`
const CANDY: u32 = 26662;

/// The original has the dresses as `ITEM_EVENT_AVATAR_*`, which the user's data does not know.
const WINTER_GIFTS: [(f32, &[&str]); 5] = [
    (
        15.0,
        &[
            "ITEM_EVENT_RETURN_SCROLL_HIGH_SPEED",
            "ITEM_EVENT_REPAIR_HAMMER",
        ],
    ),
    (
        6.0,
        &[
            "ITEM_EVENT_COS_C_SCARABAEUS_SCROLL",
            "ITEM_EVENT_COS_C_WILDPIG_SCROLL",
            "ITEM_EVENT_COS_C_OSTRICH_SCROLL",
            "ITEM_EVENT_COS_C_PEGASUS_SCROLL",
            "ITEM_EVENT_COS_C_RUDOLPH",
        ],
    ),
    (
        5.0,
        &[
            "ITEM_EVENT_BALLOON_A_EDENP_DMG_ABS",
            "ITEM_EVENT_BALLOON_A_EDENP_DMG_UP",
            "ITEM_EVENT_BALLOON_B_EDENP_INT",
            "ITEM_EVENT_BALLOON_B_EDENP_STR",
            "ITEM_EVENT_DAMAGE_ABS_20P_SCROLL",
            "ITEM_EVENT_DAMAGE_INC_20P_SCROLL",
            "ITEM_EVENT_GLOBAL_CHATTING",
        ],
    ),
    (4.095, &["ITEM_EVENT_REVERSE_RETURN_SCROLL"]),
    (
        0.045,
        &[
            "ITEM_EU_AXE_11_A",
            "ITEM_EU_CROSSBOW_11_A",
            "ITEM_EU_DAGGER_11_A",
            "ITEM_EU_DARKSTAFF_11_A",
            "ITEM_EU_HARP_11_A",
            "ITEM_EU_STAFF_11_A",
            "ITEM_EU_SWORD_11_A",
            "ITEM_EU_TSTAFF_11_A",
            "ITEM_EU_TSWORD_11_A",
            "ITEM_CH_BLADE_11_A",
            "ITEM_CH_BOW_11_A",
            "ITEM_CH_SPEAR_11_A",
            "ITEM_CH_SWORD_11_A",
            "ITEM_CH_TBLADE_11_A",
            "ITEM_MALL_AVATAR_M_NEWHALLOWEEN",
            "ITEM_MALL_AVATAR_M_NEWHALLOWEEN_ATTACH",
            "ITEM_MALL_AVATAR_M_NEWHALLOWEEN_HAT",
            "ITEM_MALL_AVATAR_W_NEWHALLOWEEN",
            "ITEM_MALL_AVATAR_W_NEWHALLOWEEN_ATTACH",
            "ITEM_MALL_AVATAR_W_NEWHALLOWEEN_HAT",
        ],
    ),
];

const HALLOWEEN_GIFTS: [(f32, &[&str]); 3] = [
    (
        16.0,
        &[
            "ITEM_ETC_HALLOWEEN_BOMB_EGG",
            "ITEM_ETC_HALLOWEEN_BOMB_REDPAINT",
            "ITEM_ETC_HALLOWEEN_BOMB_BKPAINT",
            "ITEM_ETC_HALLOWEEN_BOMB_DUST",
            "ITEM_ETC_HALLOWEEN_BOMB_SPIDERWEB",
        ],
    ),
    (
        4.75,
        &[
            "ITEM_EVENT_DAMAGE_ABS_20P_SCROLL",
            "ITEM_EVENT_DAMAGE_INC_20P_SCROLL",
            "ITEM_EVENT_REPAIR_HAMMER",
            "ITEM_EVENT_RETURN_SCROLL_HIGH_SPEED",
        ],
    ),
    (
        0.17,
        &[
            "ITEM_MALL_AVATAR_M_NEWHALLOWEEN",
            "ITEM_MALL_AVATAR_M_NEWHALLOWEEN_ATTACH",
            "ITEM_MALL_AVATAR_M_NEWHALLOWEEN_HAT",
            "ITEM_MALL_AVATAR_W_NEWHALLOWEEN",
            "ITEM_MALL_AVATAR_W_NEWHALLOWEEN_ATTACH",
            "ITEM_MALL_AVATAR_W_NEWHALLOWEEN_HAT",
        ],
    ),
];

/// Of each of [`HUNTS`] while it goes on: the gifts that the user's data has, each with its share.
#[derive(Default)]
struct GoingOn([Option<Vec<(f32, u32)>>; HUNTS.len()]);

pub(crate) fn register(r: &mut Registrar) {
    r.state::<GoingOn>();
    add::<0>(r);
    add::<1>(r);
    r.drops(leave);
    r.wants(|_, _, ref_id| {
        let mut left = HUNTS.iter().flat_map(|hunt| hunt.left);
        left.any(|(item, _)| *item == ref_id)
    });
    r.topics(topics);
    r.on_kill(fell);
    bomb::register(r);
    missions::register(r);
}

/// Adds the hunt `N` of [`HUNTS`]. The registrar takes plain functions, so each hunt has its own.
fn add<const N: usize>(r: &mut Registrar) {
    let hunt = &HUNTS[N];
    r.festival(Festival {
        name: hunt.festival,
        days: hunt.days,
        turn: |world, begins| turn(world, N, begins),
    });
    r.guest(Guest {
        ref_id: hunt.prey,
        comes: |world| goes_on(world, N),
    });
}

fn turn(world: &mut World, hunt: usize, begins: bool) {
    let gifts = HUNTS[hunt].gifts.iter();
    let gifts = gifts.flat_map(|(share, names)| names.iter().map(move |name| (*share, *name)));
    let known = gifts.filter_map(|(share, name)| Some((share, world.refdata().item_named(name)?)));
    let known = begins.then(|| known.collect());
    world.state_mut::<GoingOn>().0[hunt] = known;
    missions::turn(world, HUNTS[hunt].missions, begins);
}

fn goes_on(world: &World, hunt: usize) -> bool {
    world.state::<GoingOn>().0[hunt].is_some()
}

/// The hunt that goes on and has `monster` as its prey.
fn hunted(world: &World, monster: u32) -> Option<&'static Hunt> {
    let kind = world.monster(monster)?.ref_id;
    let mut hunts = HUNTS.iter().enumerate();
    let hunt = hunts.find(|(n, hunt)| hunt.prey == kind && goes_on(world, *n));
    hunt.map(|(_, hunt)| hunt)
}

fn fell(world: &mut World, killer: u32, monster: u32) {
    if let Some(hunt) = hunted(world, monster) {
        missions::count(world, hunt.missions, Deed::Kill, 1, killer);
    }
}

/// What `monster` leaves for the character `killer`.
fn leave(world: &mut World, killer: u32, monster: u32) -> Vec<(u32, Item)> {
    let left = hunted(world, monster).into_iter();
    let left = left.flat_map(|hunt| hunt.left);
    let left = left.filter(|(_, share)| world.chance().u8(..100) < *share);
    left.map(|(item, _)| (killer, Item::one(0, *item)))
        .collect()
}

fn topics(world: &World, _: u32, npc: u32) -> Vec<Entry> {
    let so_ok = world.npc(npc).is_some_and(|npc| npc.ref_id == SO_OK);
    let hunts = HUNTS.iter().enumerate();
    let hunts = hunts.filter(|(n, _)| so_ok && goes_on(world, *n));
    let topics = hunts.map(|(n, hunt)| Entry::new(hunt.topic, offer, n as u32));
    topics.collect()
}

fn offer(world: &mut World, uid: u32, hunt: u32) {
    let talk = HUNTS[hunt as usize].talk;
    let entries = vec![
        Entry::new(format!("{talk}B"), trade, hunt),
        Entry::new("SN_TALK_COMMON_EXIT", go, 0),
    ];
    say(world, uid, format!("{talk}A"), entries);
}

/// The character `uid` gets gifts for all that it has of the price, as long as there is a free
/// slot for the next one.
fn trade(world: &mut World, uid: u32, hunt: u32) {
    let hunt = hunt as usize;
    let Hunt {
        price, talk, poor, ..
    } = HUNTS[hunt];
    let (mut answer, mut given) = (poor, 0);
    while can_pay(world, uid, price) {
        let Some(gift) = draw(world, hunt) else {
            break;
        };
        let player = world.player(uid).expect("it can pay");
        let session = player.session;
        if player.character.free_slots().next().is_none() {
            if answer == poor {
                answer = 'D';
            }
            break;
        }
        for &(item, count) in price {
            for left in take(world, uid, item, count) {
                tell_left(world, session, &left, 0);
            }
        }
        give(world, uid, Item::one(0, gift)).expect("there is room");
        (answer, given) = ('C', given + 1);
    }
    missions::count(world, HUNTS[hunt].missions, Deed::Gift, given, uid);
    let entries = vec![Entry::new("SN_TALK_COMMON_EXIT", go, 0)];
    say(world, uid, format!("{talk}{answer}"), entries);
}

fn go(world: &mut World, uid: u32, _: u32) {
    talk::dismiss(world, uid);
}

fn can_pay(world: &World, uid: u32, price: &[(u32, u32)]) -> bool {
    let bag = world.player(uid).map(|player| &player.character.bag);
    bag.is_some_and(|bag| {
        let mut price = price.iter();
        price.all(|&(item, count)| held(bag, item) >= count)
    })
}

/// The next gift; `None` without the event.
fn draw(world: &mut World, hunt: usize) -> Option<u32> {
    let mut dice = world.chance().fork();
    let gifts = world.state::<GoingOn>().0[hunt].as_ref()?;
    let gift = weighted(gifts.iter().map(|(share, _)| *share), &mut dice)?;
    Some(gifts[gift].1)
}
