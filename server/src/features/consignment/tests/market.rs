//! Kiro searches the goods with the merchant, looks at Hero's blade and buys it, and
//! Hero fetches the gold.

use packets::agent::consignment::{
    consignment_page, consignment_search, ConsignmentBuyRequest, ConsignmentBuyResponse,
    ConsignmentCloseRequest, ConsignmentCloseResponse, ConsignmentItemRequest,
    ConsignmentItemResponse, ConsignmentSearchRequest, ConsignmentSearchResponse,
    ConsignmentSettleRequest, ConsignmentSettleResponse, FoundGood,
};

use super::*;

/// A blade of the second grade.
pub(super) const FINE_BLADE: u32 = 8;
// The kinds of blades and potions.
pub(super) const BLADES: u32 = 2;
pub(super) const POTIONS: u32 = 42;

/// With a blade more, and what kinds of items there are.
pub(super) fn refdata() -> RefData {
    let mut refdata = super::refdata();
    let type_ids = [(9, "3"), (10, "1"), (11, "6"), (12, "3")];
    let fine_blade = [&[(1, "8"), (16, "1"), (61, "4")][..], &type_ids].concat();
    refdata.add_items(&row(161, &fine_blade)).unwrap();
    refdata.add_kinds("1\t2\t3\t1\t6\t3\n1\t42\t3\t3\t1\t1");
    refdata
}

/// Hero left his blade as good 1 and his potions as good 2. Kiro, of another
/// account, deals with the merchant too.
fn market() -> (World, [(SessionId, u32); 2]) {
    let kiro = Character {
        gold: 1_500_000,
        inventory_size: BAG_START + 2,
        ..character("Kiro", 969.0, 1419.0)
    };
    let (mut world, cast) = shard(refdata(), note_items, vec![hero(), kiro]);
    for (session, _) in &cast {
        talk(&mut world, *session);
    }
    ask(&mut world, cast[0].0, two_goods());
    (world, [cast[0], cast[1]])
}

pub(super) fn search(step: u8, page: u8, kind: u32) -> ConsignmentSearchRequest {
    ConsignmentSearchRequest {
        step,
        page,
        kind,
        grade: 0,
        name: String::new(),
    }
}

fn search_blades(world: &mut World, session: SessionId) {
    ask(world, session, search(consignment_search::FIRST, 0, BLADES));
}

pub(super) fn buy(id: u32, seller: &str) -> ConsignmentBuyRequest {
    ConsignmentBuyRequest {
        seller: seller.to_owned(),
        id,
        ref_id: BLADE,
    }
}

pub(super) fn fetch(ids: &[u32]) -> ConsignmentSettleRequest {
    ConsignmentSettleRequest { ids: ids.to_vec() }
}

/// The answer with the goods `ids`, on one of so many pages.
fn on_page(world: &World, pages: u8, ids: &[u32]) -> [Frame; 1] {
    let goods = &world.state::<Goods>().0;
    let found = |id: &u32| goods.get(*id).unwrap().found(*id);
    let goods: Vec<FoundGood> = ids.iter().map(found).collect();
    let count = goods.len().try_into().unwrap();
    [wire(ConsignmentSearchResponse::Found {
        count,
        pages,
        goods,
    })]
}

/// The newest first, ten on a page, and not what is sold or over. What goes later
/// is missing on its page.
#[test]
fn a_search_finds_what_is_for_sale_of_a_kind() {
    let (mut world, [_, (kiro, _)]) = market();
    for id in 3..14 {
        is_there(&mut world, id, blade(id, 1, consignment_state::FOR_SALE));
    }
    is_there(&mut world, 14, blade(14, 1, consignment_state::EXPIRED));
    is_there(&mut world, 15, blade(15, 1, consignment_state::SOLD));
    let over = Good {
        ends: 0,
        ..blade(16, 1, consignment_state::FOR_SALE)
    };
    is_there(&mut world, 16, over);
    let fine = Good {
        ref_id: FINE_BLADE,
        item: Some(item(0, FINE_BLADE, 1)),
        ..blade(17, 1, consignment_state::FOR_SALE)
    };
    is_there(&mut world, 17, fine);

    let of_grade_2 = ConsignmentSearchRequest {
        grade: 2,
        ..search(consignment_search::FIRST, 0, BLADES)
    };
    let answer = ask(&mut world, kiro, of_grade_2);
    assert_eq!(answer, on_page(&world, 1, &[17]));

    let turn = |page| search(consignment_search::PAGE, page, 0);
    let first = search(consignment_search::AGAIN, 0, BLADES);
    let answer = ask(&mut world, kiro, first);
    let page = [17, 13, 12, 11, 10, 9, 8, 7, 6, 5];
    assert_eq!(answer, on_page(&world, 2, &page));
    let answer = ask(&mut world, kiro, turn(1));
    assert_eq!(answer, on_page(&world, 2, &[4, 3, 1]));
    let answer = ask(&mut world, kiro, turn(2));
    assert_eq!(answer, on_page(&world, 2, &[]));
    world.state_mut::<Goods>().0.remove(17);
    let answer = ask(&mut world, kiro, turn(0));
    assert_eq!(answer, on_page(&world, 2, &page[1..]));

    let answer = ask(&mut world, kiro, search(consignment_search::AGAIN, 0, 1));
    assert_eq!(answer, on_page(&world, 0, &[]));
    let potions = search(consignment_search::AGAIN, 0, POTIONS);
    let answer = ask(&mut world, kiro, potions);
    let goods = vec![FoundGood {
        id: 2,
        seller: "Hero".to_owned(),
        state: consignment_state::FOR_SALE,
        ref_id: POTION,
        pieces: 9,
        price: PRICE,
        ends: world.state::<Goods>().0.get(2).unwrap().ends,
    }];
    let found = ConsignmentSearchResponse::Found {
        count: 1,
        pages: 1,
        goods,
    };
    assert_eq!(answer, [wire(found)]);
}

#[test]
fn a_search_finds_500_goods_at_most() {
    let (mut world, [_, (kiro, _)]) = market();
    for id in 100..600 {
        is_there(&mut world, id, blade(id, 1, consignment_state::FOR_SALE));
    }
    let answer = ask(
        &mut world,
        kiro,
        search(consignment_search::FIRST, 0, BLADES),
    );
    let newest: Vec<u32> = (590..600).rev().collect();
    assert_eq!(answer, on_page(&world, 50, &newest));
}

#[test]
fn a_search_without_a_kind_and_a_page_without_a_search_are_refused() {
    let (mut world, [_, (kiro, _)]) = market();
    for (request, code) in [
        (search(consignment_search::PAGE, 0, BLADES), 0x701B),
        (search(consignment_search::FIRST, 1, BLADES), 0x701B),
        (search(consignment_search::FIRST, 0, 0), 0x701B),
        (search(0, 0, BLADES), 2),
    ] {
        let answer = ask(&mut world, kiro, request);
        assert_eq!(answer, [wire(ConsignmentSearchResponse::Refused { code })]);
    }
}

/// Then there is no other page either.
#[test]
fn a_search_is_done_with_when_the_window_closes() {
    let (mut world, [_, (kiro, _)]) = market();
    search_blades(&mut world, kiro);
    let answer = ask(&mut world, kiro, ConsignmentCloseRequest);
    assert_eq!(answer, [wire(ConsignmentCloseResponse::Closed)]);
    let turn = search(consignment_search::PAGE, 0, BLADES);
    let answer = ask(&mut world, kiro, turn);
    let code = 0x701B;
    assert_eq!(answer, [wire(ConsignmentSearchResponse::Refused { code })]);
}

/// Kiro has the blade for his gold. Hero hears of it, and fetches the price and his
/// deposit, less the fee.
#[test]
fn a_sold_good_goes_to_the_buyer_and_its_gold_to_the_seller() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid)]) = market();
    let left = world.state::<Goods>().0.get(1).unwrap().item.unwrap();
    let held = Item { slot: 13, ..left };
    search_blades(&mut world, kiro);
    frames(&mut world, hero);
    let answer = ask(&mut world, kiro, buy(1, "Hero"));
    assert_eq!(opcodes(&answer), [0x304E, 0xB50A]);
    let good = GoodItem {
        id: 1,
        item: held_item(&held, &world).unwrap(),
    };
    let bought = ConsignmentBuyResponse::bought(good, world.refdata().items());
    assert_eq!(answer[1], wire(bought.unwrap()));
    let buyer = hero_of(&world, kiro_uid);
    assert_eq!((buyer.gold, &buyer.bag[..]), (500_000, &[held][..]));

    let ends = world.state::<Goods>().0.get(1).unwrap().ends;
    assert!(in_days(28) - ends < 60);
    let change = ConsignmentChange {
        id: 1,
        ref_id: BLADE,
        state: consignment_state::SOLD,
        ends,
    };
    let goods = vec![change];
    let told = frames(&mut world, hero);
    assert_eq!(told, [wire(ConsignmentUpdate { goods })]);

    let answer = ask(&mut world, hero, fetch(&[1]));
    assert_eq!(opcodes(&answer), [0x304E, 0xB50B]);
    let settled = ConsignmentSettleResponse::Settled { ids: vec![1] };
    assert_eq!(answer[1], wire(settled));
    assert_eq!(hero_of(&world, hero_uid).gold, 30_000 + 980_000);
    assert_eq!(world.state::<Goods>().of(1).count(), 1);

    assert_eq!(world.state::<NotedItems>().0.last(), Some(&(BLADE, 1)));
    let [hero, kiro] = [hero_uid, kiro_uid].map(|uid| u64::from(hero_of(&world, uid).id));
    let lines = [
        [0x2C, kiro, 0, 0, 0, PRICE],
        [0xA6, kiro, 0, held.serial, BLADE.into(), 1],
        [0x2D, hero, 0, 0, 0, 980_000],
    ];
    let lines = lines.map(|line: [u64; 6]| line.map(Value::from).to_vec());
    assert_eq!(item_log(world)[3..], lines);
}

/// Nothing changes then.
#[test]
fn what_cannot_be_bought_is_refused_with_its_code() {
    let (mut world, [_, (kiro, uid)]) = market();
    for id in 3..6 {
        is_there(&mut world, id, blade(id, 1, consignment_state::FOR_SALE));
    }
    search_blades(&mut world, kiro);
    let goods = &mut world.state_mut::<Goods>().0;
    goods.remove(3);
    goods.get_mut(4).unwrap().state = consignment_state::SOLD;
    goods.get_mut(5).unwrap().ends = 0;
    let refused = |world: &mut World, (id, seller): (u32, &str), code: u16| {
        let answer = ask(world, kiro, buy(id, seller));
        let expected = wire(ConsignmentBuyResponse::Refused { code });
        assert_eq!(answer, [expected], "good {id}");
    };
    for (good, code) in [
        ((2, "Hero"), 3),
        ((1, "Kiro"), 3),
        ((3, "Hero"), 0x701A),
        ((4, "Hero"), 0x701A),
        ((5, "Hero"), 0x7019),
    ] {
        refused(&mut world, good, code);
    }
    for (gold, inventory_size, code) in [
        (PRICE - 1, BAG_START + 2, 0x700D),
        (PRICE, BAG_START, 0x700E),
    ] {
        let character = &mut world.player_mut(uid).unwrap().character;
        character.gold = gold;
        character.inventory_size = inventory_size;
        refused(&mut world, (1, "Hero"), code);
        let buyer = hero_of(&world, uid);
        assert_eq!((buyer.gold, buyer.bag.len()), (gold, 0));
    }
    let good = world.state::<Goods>().0.get(1).unwrap();
    assert_eq!(good.state, consignment_state::FOR_SALE);
}

/// The gold comes for all the goods that are named, or for none.
#[test]
fn what_brought_no_gold_is_refused_with_its_code() {
    let (mut world, [(hero, uid), _]) = market();
    for (id, account) in [(101, 1), (102, 1), (103, 2)] {
        is_there(&mut world, id, blade(id, account, consignment_state::SOLD));
    }
    for (ids, code) in [
        (&[][..], 2),
        (&[101, 100], 0x701E),
        (&[101, 103], 0x701E),
        (&[101, 101], 0x701E),
        (&[101, 1], 2),
    ] {
        let answer = ask(&mut world, hero, fetch(ids));
        assert_eq!(answer, [wire(ConsignmentSettleResponse::Refused { code })]);
        assert_eq!(hero_of(&world, uid).gold, 30_000);
    }
    ask(&mut world, hero, fetch(&[101, 102]));
    assert_eq!(hero_of(&world, uid).gold, 30_000 + 2 * 980_000);
    let left = world.state::<Goods>().0.iter().map(|(id, _)| id);
    assert_eq!(left.collect::<Vec<_>>(), [1, 2, 103]);
}

/// Kiro sees the item of what he found, and Hero that of his own goods.
#[test]
fn an_item_is_shown_to_who_found_it_or_has_it_here() {
    let (mut world, [(hero, _), (kiro, _)]) = market();
    let look = |page, seller: &str, ref_id| ConsignmentItemRequest {
        page,
        seller: seller.to_owned(),
        id: 1,
        ref_id,
    };
    let code = 3;
    let refused = [wire(ConsignmentItemResponse::Refused { code })];
    let found = || look(consignment_page::FOUND, "Hero", BLADE);
    assert_eq!(ask(&mut world, kiro, found()), refused);
    search_blades(&mut world, kiro);

    let held = world.state::<Goods>().0.get(1).unwrap().item.unwrap();
    let good = GoodItem {
        id: 1,
        item: held_item(&held, &world).unwrap(),
    };
    let own = || look(consignment_page::OWN, "", BLADE);
    for (session, request) in [(kiro, found()), (hero, own())] {
        let (page, seller) = (request.page, "Hero".to_owned());
        let answer = ask(&mut world, session, request);
        let items = world.refdata().items();
        let shown = ConsignmentItemResponse::item(page, seller, &good, items);
        assert_eq!(answer, [wire(shown.unwrap())]);
    }
    for request in [
        own(),
        look(consignment_page::FOUND, "Kiro", BLADE),
        look(consignment_page::FOUND, "Hero", POTION),
        look(2, "Hero", BLADE),
    ] {
        assert_eq!(ask(&mut world, kiro, request), refused);
    }
}

/// Whenever the server stops, the blade is with the merchant or in Kiro's bag, and
/// its price is Kiro's, with the merchant or Hero's.
#[test]
fn the_store_has_all_of_a_sale_or_nothing() {
    let (mut world, [(hero, _), (kiro, _)]) = market();
    search_blades(&mut world, kiro);
    let store = world.take_store();
    // What the next server finds if this one stops now: the gold of both, how much is
    // in Kiro's bag, and whether good 1 is sold.
    let stored = || {
        let mut next = on_store(store.clone(), refdata(), |_| {});
        let [hero, kiro] = ["Hero", "Kiro"].map(|name| {
            let (_, uid) = enter(&mut next, name);
            hero_of(&next, uid).clone()
        });
        let good = next.state::<Goods>().0.get(1);
        let sold = good.map(|good| good.item.is_none());
        (hero.gold, kiro.gold, kiro.bag.len(), sold)
    };
    let mut before = (30_000, 1_500_000, 0, Some(false));
    let bought = (30_000, 500_000, 1, Some(true));
    let fetched = (1_010_000, 500_000, 1, None);
    for (session, (opcode, body), after) in [
        (kiro, wire(buy(1, "Hero")), bought),
        (hero, wire(fetch(&[1])), fetched),
    ] {
        world.receive(session, opcode, body.into());
        let orders = world.take_orders();
        assert_eq!((orders.len(), stored()), (1, before));
        for order in orders {
            order.run(&*store).unwrap();
        }
        assert_eq!(stored(), after);
        before = after;
    }
}
