//! A quest that gives points for a shrine.

use packets::agent::ingame::CharacterPointsUpdate;
use packets::agent::quest::QuestAbandonRequest;
use packets::agent::shrine::ShrineSignUpdate;

use super::{ask, choose, claim, frames, kill, take, talk, with_givers};
use crate::features::testing::transport::{add_suits, SUITS};
use crate::features::testing::{character, enter, shard, wire};
use crate::outfit::SUIT_SLOT;
use crate::quests::tests::given_with;
use crate::store::{Character, Item};

type Frame = (u16, Vec<u8>);

/// What there is of the war for the shrines in what a client was `sent`: the sign, and the points
/// that its character earned.
fn of_the_war(sent: Vec<Frame>) -> Vec<Frame> {
    let points = |(opcode, body): &Frame| *opcode == 0x304E && body[0] == 16;
    let of_the_war = |frame: &Frame| frame.0 == 0x34E1 || points(frame);
    sent.into_iter().filter(of_the_war).collect()
}

/// The hunt gives 100 points for the shrine of Anubis here. Hero, who was at level 105 once and
/// wears the suit of a trader, takes it and gives it up, and then takes it again and finishes it.
#[test]
fn a_quest_for_a_shrine_shows_the_sign_until_it_is_over() {
    let points = given_with("2752\t0\t0\t0\txxx", "2752\t0\t0\t100\tTEMPLE_ANUBIS");
    let mut refdata = with_givers(points);
    add_suits(&mut refdata);
    let hero = Character {
        level: 5,
        max_level: 105,
        equipment: vec![Item::one(SUIT_SLOT, SUITS[0])],
        ..character("Hero", 350.0, 1419.0)
    };
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (s, _) = cast[0];
    let sign = |shown| wire(ShrineSignUpdate { shown });

    assert_eq!(of_the_war(take(&mut world, s)), [sign(true)]);
    let given_up = ask(&mut world, s, QuestAbandonRequest { quest: 5 }.into());
    assert_eq!(of_the_war(given_up), [sign(false)]);

    take(&mut world, s);
    world.disconnect(s);
    let (s, uid) = enter(&mut world, "Hero");
    assert_eq!(of_the_war(frames(&mut world, s)), [sign(true)]);

    for _ in 0..14 {
        kill(&mut world, s, uid, 1936);
    }
    talk(&mut world, s);
    choose(&mut world, s, 0);
    let paid = claim(&mut world, s, 5, vec![]);
    let earned = wire(CharacterPointsUpdate::Kind16 { value: 100 });
    assert_eq!(of_the_war(paid), [earned, sign(false)]);
}
