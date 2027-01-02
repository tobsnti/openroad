//! The soldier sends the hero to Tina, who has gloves for it and wants to see them on its hands, to
//! the merchant, who wants two potions, and then to the weasels. Only one step of it is open.

use packets::agent::inventory::{InventoryMoveRequest, InventoryOperationRequest};

use super::{
    ask, choose, hero_among, kill, last_word, menu, nothing, notice, take, talk_to, with_givers,
    Journals, HUNTRESS, MERCHANT, SOLDIER,
};
use crate::features::quest::steps;
use crate::features::testing::{character, row, unnumbered};
use crate::quests::tests::{given_steps, GLOVES};
use crate::quests::Pay;
use crate::store::Item;
use crate::world::{SessionId, World};

const POTION: u32 = 4;

/// What the NPC `model` says first when the hero asks it for its first topic.
fn hears(world: &mut World, session: SessionId, model: u32) -> Vec<(u16, Vec<u8>)> {
    talk_to(world, session, model);
    choose(world, session, 0)
}

/// The text `number` of the quest, after which the NPC goes on.
fn more(number: &str) -> (u16, Vec<u8>) {
    let text = format!("SN_TALK_QNO_CH_SOLDIER_EA1_1_{number}");
    menu(&text, &["SN_TALK_COMMON_NEXT"])
}

/// What the journal shows of the quest: its state, the number, the end of the text and the count of
/// each line, and the NPCs that it leads to.
fn shown(world: &World, uid: u32) -> (u8, Vec<(u8, String, u32)>, Vec<u32>) {
    let hero = world.player(uid).unwrap().character.id;
    let journal = world.state::<Journals>().0.get(hero).unwrap();
    let quest = &world.refdata().quests()[0];
    let record = journal.record(world, uid, quest).unwrap();
    let lines = record.objectives.iter().map(|line| {
        let text = line.name.replace("SN_CON_QNO_CH_SOLDIER_EA1_1", "");
        (line.id, text, line.tasks[0])
    });
    (record.state.unwrap(), lines.collect(), record.target_npcs)
}

fn lines(lines: &[(u8, &str, u32)]) -> Vec<(u8, String, u32)> {
    let lines = lines.iter();
    lines
        .map(|(id, text, count)| (*id, (*text).to_owned(), *count))
        .collect()
}

/// The hero goes the whole way. No NPC hears of a step before its turn and no kill counts, and the
/// journal has no more lines than the hero came to. Steps of the same line change its text.
#[test]
fn a_quest_leads_the_hero_step_by_step() {
    let (mut world, s, uid) = hero_among(with_givers(given_steps()), 2);
    take(&mut world, s);
    let first = (1, lines(&[(1, "_02", 0)]), vec![HUNTRESS]);
    assert_eq!(shown(&world, uid), first);
    assert_eq!(kill(&mut world, s, uid, 1936), []);
    assert_eq!(talk_to(&mut world, s, MERCHANT), [nothing()]);
    assert_eq!(hears(&mut world, s, SOLDIER), [last_word("11")]);
    choose(&mut world, s, 0);

    // Her gloves need a free slot.
    let hero = &mut world.player_mut(uid).unwrap().character;
    hero.bag = hero
        .free_slots()
        .map(|slot| Item::one(slot, POTION))
        .collect();
    assert_eq!(hears(&mut world, s, HUNTRESS), [more("07")]);
    assert_eq!(choose(&mut world, s, 0), [last_word("08")]);
    assert_eq!(choose(&mut world, s, 0), [last_word("09")]);
    choose(&mut world, s, 0);
    assert_eq!(shown(&world, uid), first);
    world.player_mut(uid).unwrap().character.bag.truncate(1);
    hears(&mut world, s, HUNTRESS);
    choose(&mut world, s, 0);
    assert!(choose(&mut world, s, 0).contains(&notice("10")));
    let hero = &world.player(uid).unwrap().character;
    assert_eq!((hero.gold, hero.exp), (200, 60));
    let gloves = Item::one(14, GLOVES[1]);
    assert_eq!(unnumbered(&hero.bag), [Item::one(13, POTION), gloves]);

    // She waits until they are worn.
    let second = (7, lines(&[(1, "_03", 0)]), vec![HUNTRESS]);
    assert_eq!(shown(&world, uid), second);
    assert_eq!(hears(&mut world, s, HUNTRESS), [last_word("13")]);
    choose(&mut world, s, 0);
    let put_on = InventoryMoveRequest {
        source: 14,
        target: 3,
        amount: 0,
    };
    ask(
        &mut world,
        s,
        InventoryOperationRequest::Move(put_on).into(),
    );
    assert_eq!(hears(&mut world, s, HUNTRESS), [last_word("12")]);
    choose(&mut world, s, 0);
    let third = (7, lines(&[(1, "_03", 1), (2, "_04", 0)]), vec![MERCHANT]);
    assert_eq!(shown(&world, uid), third);

    // One potion is not enough. He takes them with the hero's last word.
    assert_eq!(talk_to(&mut world, s, MERCHANT), [nothing()]);
    let hero = &mut world.player_mut(uid).unwrap().character;
    hero.bag.push(Item::one(40, POTION));
    assert_eq!(hears(&mut world, s, MERCHANT), [more("14")]);
    choose(&mut world, s, 0);
    assert!(world.player(uid).unwrap().character.bag.is_empty());

    let last = |kills| lines(&[(1, "_03", 1), (2, "_04", 1), (3, "", kills)]);
    assert_eq!(shown(&world, uid), (7, last(0), vec![]));
    assert_eq!(hears(&mut world, s, SOLDIER), [more("15")]);
    assert_eq!(choose(&mut world, s, 0), [last_word("16")]);
    choose(&mut world, s, 0);
    for _ in 0..14 {
        kill(&mut world, s, uid, 1936);
    }
    assert_eq!(shown(&world, uid), (8, last(14), vec![SOLDIER]));

    // The client has no window for a reward that its files do not know.
    assert_eq!(hears(&mut world, s, SOLDIER), [last_word("05")]);
    choose(&mut world, s, 0);
    let hero = &world.player(uid).unwrap().character;
    assert_eq!((hero.gold, hero.exp), (200, 410));
    assert_eq!(unnumbered(&hero.bag), [Item::one(13, 3951)]);
    assert_eq!(talk_to(&mut world, s, SOLDIER), [nothing()]);
}

/// A man gets those for a man, and who wears light armour gets light ones.
#[test]
fn an_npc_pays_with_what_suits_the_hero() {
    const WOMAN: u32 = 1907;
    const MAN: u32 = 1908;
    let mut refdata = given_steps();
    for (model, sex) in [(WOMAN, "0"), (MAN, "1")] {
        let model = model.to_string();
        let values = [(1, &*model), (9, "1"), (10, "1"), (15, sex)];
        refdata.add_characters(&row(105, &values)).unwrap();
    }
    let pays = Pay {
        items: vec![GLOVES.to_vec()],
        ..Pay::default()
    };
    let gets = |ref_id, worn: &[u32]| {
        let mut hero = character("Hero", 0.0, 0.0);
        hero.ref_id = ref_id;
        hero.equipment = worn.iter().map(|item| Item::one(3, *item)).collect();
        steps::chosen(&refdata, &hero, &pays)
    };
    let [man, woman, light] = GLOVES;
    assert_eq!(gets(MAN, &[]), [(man, 1)]);
    assert_eq!(gets(WOMAN, &[]), [(woman, 1)]);
    assert_eq!(gets(WOMAN, &[light]), [(light, 1)]);
    // There are no light ones for a man.
    assert_eq!(gets(MAN, &[light]), [(man, 1)]);
}
