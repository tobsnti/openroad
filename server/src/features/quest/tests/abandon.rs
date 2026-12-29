//! A character gives up a quest that it took.

use packets::agent::quest::{
    QuestAbandonRequest, QuestAbandonResponse, QuestJournalUpdate, QUEST_UPDATE_ABANDON,
    QUEST_UPDATE_ADD,
};

use super::{
    after, ask, frames, hero, hero_among, hunt, nothing, take, take_from, talk, with_givers,
    MERCHANT,
};
use crate::features::testing::{enter, on_store, opcodes, unnumbered, wire};
use crate::quests::tests::given_with;
use crate::store::Item;
use crate::world::{SessionId, World};

fn give_up(world: &mut World, session: SessionId, quest: u32) -> Vec<(u16, Vec<u8>)> {
    ask(world, session, QuestAbandonRequest { quest }.into())
}

/// What the client is told when the quest `id` is given up, and nothing went with it.
fn given_up(id: u32) -> [(u16, Vec<u8>); 2] {
    let left = QuestJournalUpdate {
        kind: QUEST_UPDATE_ABANDON,
        quest_id: id,
        quest: None,
    };
    [
        wire(QuestAbandonResponse::Abandoned { quest: id }),
        wire(left),
    ]
}

/// Its kills are forgotten, and it does not count as done: the soldier gives it anew.
#[test]
fn a_quest_that_is_given_up_starts_again() {
    let (mut world, s, _) = after(13);
    assert_eq!(give_up(&mut world, s, 5), given_up(5));
    assert_eq!(give_up(&mut world, s, 5), []);

    let anew = QuestJournalUpdate {
        kind: QUEST_UPDATE_ADD,
        quest_id: 5,
        quest: Some(hunt()),
    };
    assert_eq!(take(&mut world, s)[0], wire(anew));
}

/// The contents of some quests say so. The server does not forget it.
#[test]
fn a_quest_can_be_given_up_for_good() {
    let once = || with_givers(given_with("\txxx\t1\tSN_CON", "\txxx\t0\tSN_CON"));
    let (mut world, s, _) = hero_among(once(), 3);
    take(&mut world, s);
    assert_eq!(give_up(&mut world, s, 5), given_up(5));
    assert_eq!(talk(&mut world, s), [nothing()]);

    world.disconnect(s);
    let mut world = on_store(world.take_store(), once(), |_| {});
    let (s, _) = enter(&mut world, "Hero");
    frames(&mut world, s);
    assert_eq!(talk(&mut world, s), [nothing()]);
}

/// Every stack of the molars goes, and nothing else.
#[test]
fn what_was_gathered_goes_with_the_quest() {
    const MOLAR: u32 = 3955;
    let potions = Item::new(14, 4, 30);
    let (mut world, s, uid) = hero(13);
    take_from(&mut world, s, MERCHANT);
    let molars = [Item::new(13, MOLAR, 2), Item::new(15, MOLAR, 1)];
    let bag = &mut world.player_mut(uid).unwrap().character.bag;
    *bag = vec![molars[0], potions, molars[1]];
    let told = give_up(&mut world, s, 48);
    assert_eq!(opcodes(&told), [0xB0D9, 0xB034, 0xB034, 0x30D5]);
    let bag = &world.player(uid).unwrap().character.bag;
    assert_eq!(unnumbered(bag), [potions]);
}

#[test]
fn no_quest_is_given_up_in_a_talk() {
    let (mut world, s, _) = after(1);
    talk(&mut world, s);
    let refused = QuestAbandonResponse::Refused { code: 5 };
    assert_eq!(give_up(&mut world, s, 5), [wire(refused)]);
}
