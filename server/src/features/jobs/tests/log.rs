//! What whoever runs the server reads of the jobs.

use packets::agent::ingame::CharacterDied;
use packets::agent::job::Job;

use super::super::experience::change;
use super::super::tables::LOG;
use super::super::{has_job, Careers, BEGINNER};
use super::rival::suited;
use super::{fox, leave, refdata, TRADERS};
use crate::features::testing::fight::died;
use crate::features::testing::scene::TRADE_GOOD;
use crate::features::testing::transport::{add_transport, load, transport_is_out};
use crate::features::testing::{character, npc, npc_row, shard};
use crate::persist::rows::{Row, Value};
use crate::store::Item;
use crate::world::World;

/// A dealer in goods of Jangan (`characterdata_5000.txt`).
const DEALER: u32 = 2010;

/// The lines of the log without their numbers. The store goes with them, so this is the end of
/// `world`.
fn lines(mut world: World) -> Vec<Row> {
    let lines = world.take_store().read(&LOG, &[]).unwrap();
    lines.into_iter().map(|line| line[1..].to_vec()).collect()
}

/// What each of the [`lines`] begins with: the event, what more there is to it, the character and
/// its job.
fn events(world: World) -> Vec<Row> {
    let lines = lines(world).into_iter();
    lines.map(|line| line[..4].to_vec()).collect()
}

/// A line on Hero, the trader called Fox: the event, what more there is to it, and the level and
/// the experience after it.
fn line(event: u8, more: i32, level: u8, experience: u32) -> Row {
    let [hero, trader, earned] = [1_u8, 1, 0].map(Value::from);
    let what = [event.into(), more.into(), hero, trader, "Fox".into()];
    let how_far = [level.into(), experience.into(), earned];
    what.into_iter().chain(how_far).collect()
}

/// Level 1 takes 10 experience, and level 2 takes 20.
#[test]
fn the_log_tells_who_learns_rises_and_leaves() {
    let (mut world, hero, _) = fox();
    let uid = world.uid(hero).unwrap();
    for amount in [9, 2, -1, -1] {
        world.act(|world| change(world, uid, amount));
    }
    world.act(|world| {
        let careers = &mut world.state_mut::<Careers>().0;
        careers.get_mut(1).unwrap().reward = 700;
    });
    leave(&mut world, hero, TRADERS);
    let expected = [
        line(91, 9, 1, 9),
        line(90, 2, 2, 1),
        line(91, -1, 2, 0),
        line(94, 700, 2, 0),
    ];
    assert_eq!(lines(world), expected);
}

/// The first character is a hunter, and the second a thief.
#[test]
fn the_log_tells_who_killed_whom() {
    let (mut world, who) = suited(&[(Job::Hunter, 10), (Job::Thief, 10)]);
    let [hunter, thief] = [who[0].1, who[1].1];
    world.act(|world| died(world, thief, hunter, CharacterDied::JOB));
    assert_eq!(events(world), [[19_u8, 2, 1, 3].map(Value::from)]);
}

/// Nobody does without goods, nor at a master of its guild.
#[test]
fn the_log_tells_who_sets_off_with_goods() {
    let mut refdata = refdata();
    add_transport(&mut refdata, "1");
    let dealer = npc_row(DEALER, "NPC_CH_SPECIAL");
    refdata.add_characters(&dealer).unwrap();
    let place = format!("{DEALER}\t25000\t980.0\t0.0\t1419.0\r\n");
    refdata.add_npcs(&place).unwrap();
    let (mut world, who) = shard(refdata, |_| {}, vec![character("Hero", 969.0, 1419.0)]);
    let hero = who[0];
    world.act(|world| has_job(world, hero.1, Job::Trader, BEGINNER));
    let [master, dealer] = [TRADERS, DEALER].map(|model| npc(&world, model));
    transport_is_out(&mut world, hero, vec![]);
    world.act(|world| world.talk_ends(hero.1, dealer));
    load(&mut world, hero.1, &[Item::one(0, TRADE_GOOD)]);
    for npc in [master, dealer] {
        world.act(|world| world.talk_ends(hero.1, npc));
    }
    assert_eq!(events(world), [[98_u8, 1, 1, 1].map(Value::from)]);
}
