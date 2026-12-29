//! The winter event of 2009: a snowman comes up in place of every other champion. He attacks
//! nobody, falls after eleven hits, whoever strikes, and leaves a snowflake half of the time.
//! So-Ok, who stands in six towns, has a gift for ten flakes and a pine [F OpenVSRO, e404152d5].
//!
//! The original sold the pine in its item mall, for five weeks of one winter [V PK2]. Here it
//! falls from the snowmen too [S].

#[cfg(test)]
mod tests;

use crate::drops::weighted;
use crate::features::inventory::api::{give, held, take, tell_left};
use crate::registrar::{Festival, Guest, Registrar};
use crate::store::Item;
use crate::talk::{self, say, Entry};
use crate::world::World;

/// `MOB_EV_WINTER_SNOWMAN`
const SNOWMAN: u32 = 28811;
/// `NPC_CH_EVENT_KISAENG1`
const SO_OK: u32 = 3861;
/// `ITEM_ETC_E091216_SNOWFLAKE`
const SNOWFLAKE: u32 = 28681;
/// `ITEM_ETC_E091216_PINE`
const PINE: u32 = 38837;

/// What a snowman leaves, and how many of 100 do.
const LEFT: [(u32, u8); 2] = [(SNOWFLAKE, 50), (PINE, 5)];

/// What So-Ok takes for a gift.
const PRICE: [(u32, u32); 2] = [(PINE, 1), (SNOWFLAKE, 10)];

/// The gifts by their code names, each with how often of 100 times it is one of them. The
/// original has the dresses as `ITEM_EVENT_AVATAR_*`, which the user's data does not know.
const GIFTS: [(f32, &[&str]); 5] = [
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

/// The event while it goes on: the gifts that the user's data has, each with its share.
#[derive(Default)]
struct Winter(Option<Vec<(f32, u32)>>);

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Winter>();
    r.festival(Festival {
        name: "snowmen",
        // The days of its notice (`SN_NOTICE_SERVER_EVENT_QUEST`) [V PK2].
        days: [(12, 15), (1, 12)],
        turn,
    });
    r.guest(Guest {
        ref_id: SNOWMAN,
        comes: goes_on,
    });
    r.drops(leave);
    r.wants(|_, _, ref_id| LEFT.iter().any(|(item, _)| *item == ref_id));
    r.topics(topics);
}

fn turn(world: &mut World, begins: bool) {
    let gifts = GIFTS.iter();
    let gifts = gifts.flat_map(|(share, names)| names.iter().map(move |name| (*share, *name)));
    let known = gifts.filter_map(|(share, name)| Some((share, world.refdata().item_named(name)?)));
    let known: Option<Vec<_>> = begins.then(|| known.collect());
    world.state_mut::<Winter>().0 = known;
}

fn goes_on(world: &World) -> bool {
    world.state::<Winter>().0.is_some()
}

/// What `monster` leaves for the character `killer`, if it is a snowman.
fn leave(world: &mut World, killer: u32, monster: u32) -> Vec<(u32, Item)> {
    let monster = world.monster(monster);
    if !goes_on(world) || monster.is_none_or(|monster| monster.ref_id != SNOWMAN) {
        return Vec::new();
    }
    let left = LEFT.into_iter();
    let left = left.filter(|(_, share)| world.chance().u8(..100) < *share);
    left.map(|(item, _)| (killer, Item::one(0, item))).collect()
}

fn topics(world: &World, _: u32, npc: u32) -> Vec<Entry> {
    let so_ok = world.npc(npc).is_some_and(|npc| npc.ref_id == SO_OK);
    let topic = Entry::new("SN_QEV_SERVER_EVENT_QUEST_A", offer, 0);
    Vec::from_iter((so_ok && goes_on(world)).then_some(topic))
}

fn offer(world: &mut World, uid: u32, _: u32) {
    let entries = vec![
        Entry::new("SN_TALK_QEV_SERVER_EVENT_QUEST_B", trade, 0),
        Entry::new("SN_TALK_COMMON_EXIT", go, 0),
    ];
    say(world, uid, said('A'), entries);
}

/// The character `uid` gets gifts for all the flakes and pines it has, as long as there is a
/// free slot for the next one.
fn trade(world: &mut World, uid: u32, _: u32) {
    let mut answer = 'E';
    while can_pay(world, uid) {
        let Some(gift) = draw(world) else {
            break;
        };
        let player = world.player(uid).expect("it can pay");
        let session = player.session;
        if player.character.free_slots().next().is_none() {
            if answer == 'E' {
                answer = 'D';
            }
            break;
        }
        for (item, count) in PRICE {
            for left in take(world, uid, item, count) {
                tell_left(world, session, &left, 0);
            }
        }
        give(world, uid, Item::one(0, gift)).expect("there is room");
        answer = 'C';
    }
    let entries = vec![Entry::new("SN_TALK_COMMON_EXIT", go, 0)];
    say(world, uid, said(answer), entries);
}

fn go(world: &mut World, uid: u32, _: u32) {
    talk::dismiss(world, uid);
}

/// The key of what So-Ok says: A of the event, C with a gift, D without room for it, and E to
/// who cannot pay.
fn said(what: char) -> String {
    format!("SN_TALK_QEV_SERVER_EVENT_QUEST_{what}")
}

fn can_pay(world: &World, uid: u32) -> bool {
    let bag = world.player(uid).map(|player| &player.character.bag);
    bag.is_some_and(|bag| {
        let mut price = PRICE.into_iter();
        price.all(|(item, count)| held(bag, item) >= count)
    })
}

/// The next gift; `None` without the event.
fn draw(world: &mut World) -> Option<u32> {
    let mut dice = world.chance().fork();
    let gifts = world.state::<Winter>().0.as_ref()?;
    let gift = weighted(gifts.iter().map(|(share, _)| *share), &mut dice)?;
    Some(gifts[gift].1)
}
