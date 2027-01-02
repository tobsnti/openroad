//! The hero lays the net of the soldier, who asks for two skins, for weasels.

use packets::agent::pet::MonsterCaught;

use super::tools::{bag, fill, refused, uses, RAG, SKIN, TOOL, WOLF};
use super::*;
use crate::features::testing::{depart, fight, row};
use crate::quests::tests::{given_tool, NET};
use crate::sight;
use crate::skill_object::SkillObject;
use crate::store::Position;

pub(super) const WEASEL: u32 = 1937;
const POTION: u32 = 4;

/// What the net casts: a trap of the user's data, SKILL_QNO_CH_HWAN_1_4_04_01, here for
/// weasels.
pub(super) const LIES: &str =
    "31038 864 1 1 0 0 1000 0 0 qest 1 1937 0 0 lnks 0 300 1 0 dura 60000 \
    efr 3 1 20 1 0 16 trap";

/// The net as an item with the TypeIDs of that trap.
pub(super) const ITEM: [(usize, &str); 10] = [
    (1, "3950"),
    (2, "ITEM_QNO_CH_SOLDIER_EA1_1_01"),
    (9, "3"),
    (10, "3"),
    (11, "13"),
    (12, "1"),
    (13, "180000"),
    (21, "1"),
    (57, "250"),
    (119, "SKILL_31038"),
];

/// A hero that took the quest and has three nets, which give a skin and a rag so many times
/// out of a hundred, and a friend beside it.
fn trapper(skin: u8, rag: u8) -> (World, (SessionId, u32), u32) {
    let net = NET.replace("\t2\t", &format!("\t{skin}\t"));
    let net = net.replace("=28", &format!("={rag}"));
    with_snares(with_givers(given_tool(&net)))
}

/// The same with the tool of the `refdata`, which lies on the ground like the net.
pub(super) fn with_snares(mut refdata: RefData) -> (World, (SessionId, u32), u32) {
    refdata.add_items(&row(161, &ITEM)).unwrap();
    fight::learn(&mut refdata, LIES);
    let cast = ["Hero", "Friend"].map(|name| character(name, 350.0, 1419.0));
    let (mut world, cast) = shard(refdata, |_| {}, cast.into());
    take(&mut world, cast[0].0);
    (world, cast[0], cast[1].1)
}

/// A monster of the `model` comes up `away` from the character `uid`.
pub(super) fn comes(world: &mut World, uid: u32, model: u32, away: f32) -> u32 {
    let mut place = world.player(uid).unwrap().character.position;
    place.x += away;
    let monster = world.place_monster(model, place).unwrap();
    sight::monster_returned(world, monster);
    monster
}

/// Where nets lie.
fn nets(world: &World) -> Vec<Position> {
    let nets = world.skill_objects();
    nets.map(|(_, net)| net.position).collect()
}

/// What the client of `session` is sent until every net has looked around it.
pub(super) fn seen(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    steps(world, 10);
    frames(world, session)
}

/// It lies where the hero stood. The client shows what the net does as long as that is there,
/// so the net goes after the weasel is caught.
#[test]
fn a_monster_steps_into_a_snare() {
    let (mut world, (s, uid), _) = trapper(100, 0);
    let there = world.player(uid).unwrap().character.position;
    uses(&mut world, s);
    assert_eq!(nets(&world), [there]);
    assert_eq!(bag(&world, uid), [(TOOL, 2)]);
    let (net, _) = world.skill_objects().next().unwrap();

    let weasel = comes(&mut world, uid, WEASEL, 19.0);
    let sent = seen(&mut world, s);
    let caught = MonsterCaught {
        skill_object: net,
        monster: weasel,
    };
    let gone = |uid: u32| (0x3016, uid.to_le_bytes().to_vec());
    let order = [wire(caught), gone(net), gone(weasel)];
    let order = order.map(|frame| sent.iter().position(|sent| *sent == frame).unwrap());
    assert!(order.is_sorted(), "{order:?}");
    assert!(sent.contains(&line(hunted(1, OBJECTIVE_OPEN))));
    assert_eq!(bag(&world, uid), [(TOOL, 2), (SKIN, 1)]);
}

/// The net is gone all the same, and the weasel only if the hero got something.
#[test]
fn a_snare_can_give_something_else_or_nothing() {
    for (rag, text, weasels) in [(100, "08", 0), (0, "10", 1)] {
        let (mut world, (s, uid), _) = trapper(0, rag);
        uses(&mut world, s);
        comes(&mut world, uid, WEASEL, 0.0);
        assert!(seen(&mut world, s).contains(&notice(text)));
        let rags = bag(&world, uid).contains(&(RAG, 1));
        assert_eq!((rags, world.monsters().count()), (rag > 0, weasels));
        assert_eq!(nets(&world), []);
    }
}

#[test]
fn a_snare_needs_room_in_the_bag() {
    let (mut world, (s, uid), _) = trapper(100, 0);
    uses(&mut world, s);
    fill(&mut world, uid, &[]);
    let slots = world.player(uid).unwrap().character.free_slots().count();
    fill(&mut world, uid, &vec![(POTION, 1); slots]);
    comes(&mut world, uid, WEASEL, 0.0);
    assert!(seen(&mut world, s).contains(&notice("11")));
    assert_eq!((nets(&world).len(), world.monsters().count()), (0, 1));
}

/// Neither the wolf nor the weasel that fights the friend, but the one that fights the hero.
#[test]
fn a_snare_is_not_for_every_monster() {
    let (mut world, (s, uid), friend) = trapper(100, 0);
    uses(&mut world, s);
    comes(&mut world, uid, WOLF, 0.0);
    comes(&mut world, uid, WEASEL, 21.0);
    let other = comes(&mut world, uid, WEASEL, 0.0);
    world.hurt(friend, other, 1);
    seen(&mut world, s);
    assert_eq!((nets(&world).len(), world.monsters().count()), (1, 3));

    world.dismiss(other);
    let its = comes(&mut world, uid, WEASEL, 0.0);
    world.hurt(uid, its, 1);
    seen(&mut world, s);
    assert!(world.monster(its).is_none());
    assert_eq!((nets(&world).len(), world.monsters().count()), (0, 2));
}

/// The hero keeps the net then.
#[test]
fn a_snare_does_not_lie_everywhere() {
    let text = |text: &str| {
        wire(QuestNotice {
            text: text.to_owned(),
        })
    };
    let watched = refused(text("UIIT_MSG_QUEST_ERR_CANNOT_MAKE_TRAP_EXIST_MONSTER"));
    let taken = refused(text("UIIT_MSG_QUEST_ERR_CANNOT_MAKE_TRAP"));
    let (mut world, (s, uid), friend) = trapper(100, 0);
    let monster = comes(&mut world, uid, WOLF, 99.0);
    assert_eq!(uses(&mut world, s), watched);
    world.dismiss(monster);

    let mut position = world.player(uid).unwrap().character.position;
    position.x += 19.0;
    let ends = world.steps() + 10;
    world.add_skill_object(SkillObject {
        skill: 31038,
        caster: friend,
        guild: None,
        position,
        ends,
        strikes_at: 0,
    });
    assert_eq!(uses(&mut world, s), taken);
    seen(&mut world, s);
    steps(&mut world, 10);
    assert_eq!(bag(&world, uid), [(TOOL, 3)]);

    comes(&mut world, uid, WOLF, 101.0);
    uses(&mut world, s);
    world.player_mut(uid).unwrap().character.position.x -= 200.0;
    assert_eq!(uses(&mut world, s), taken);
    assert_eq!((bag(&world, uid), nets(&world).len()), (vec![(TOOL, 2)], 1));
}

/// Its time is up after a minute. It also goes when the hero is too far from it, on its way
/// to another place, or dead.
#[test]
fn a_snare_does_not_lie_forever() {
    let (mut world, (s, uid), _) = trapper(100, 0);
    uses(&mut world, s);
    steps(&mut world, 59 * STEPS_PER_SECOND);
    assert_eq!(nets(&world).len(), 1);
    steps(&mut world, 2 * STEPS_PER_SECOND);
    assert_eq!(nets(&world), []);

    uses(&mut world, s);
    for (goes, left) in [(299.0, 1), (2.0, 0)] {
        world.player_mut(uid).unwrap().character.position.x += goes;
        seen(&mut world, s);
        assert_eq!(nets(&world).len(), left);
    }

    let ends: [fn(&mut World, u32); 2] = [depart, |world, uid| {
        world.player_mut(uid).unwrap().dead = true;
    }];
    for end in ends {
        let (mut world, (s, uid), _) = trapper(100, 0);
        uses(&mut world, s);
        assert_eq!(nets(&world).len(), 1);
        end(&mut world, uid);
        seen(&mut world, s);
        assert_eq!(nets(&world), []);
    }
}
