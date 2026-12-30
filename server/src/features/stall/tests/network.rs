//! The stall network between the four of [`cast`]: Ada sells, Bela searches and buys. No capture
//! has it: what the client builds and reads is the original's [F OpenVSRO, e404152d5], and what
//! the server makes of it is ours.

use packets::agent::stall_network::StallNetworkSearchResponse;

use super::*;
use crate::features::stall::state::{NewWare, Stall};
use crate::features::testing::REGION;

/// [`cast`] in a world with the kinds of items, and with the stalls outside of the towns if `wild`.
fn network(wild: bool) -> Scene {
    let mut refdata = itemdata();
    refdata.add_characters(&pet_rows()).unwrap();
    // Blades are of kind 2 and potions of kind 42.
    refdata.add_kinds("1\t2\t3\t1\t6\t3\n1\t42\t3\t3\t1\t1");
    refdata
        .add_regions(&format!(
            "{REGION}\t0\t0\tx\tx\t{}\t1\t-1\n",
            u8::from(wild)
        ))
        .unwrap();
    let (world, who) = shard(refdata, |_| {}, cast());
    Scene { world, who }
}

/// Ada puts five potions into slot 0 for 120 gold, and goes on sale and into the network.
const JOIN: &str = "
    A> 70BA 02 00 0E 0500 7800000000000000 01000000 0000
    A< B0BA 01 02 0000 00 00000000 04000000 0500 0E 0500 7800000000000000 FF
    A> 70BA 05 01 0100
    A< B0BA 01 05 01 0100
";

/// Bela finds the potions, which are the second item of all, and buys them.
const FIND: &str = "
    B> 7461 01 00 2A000000 00
    B< B461 01 01 01
       00000000 04000000 0500 {A} 0300 416461 00 0500 00 7800000000000000 0200000000000000
";
const BUY: &str = "7463 {A} 00 7800000000000000 0500 00 0200000000000000";

/// Nobody has to come to the stall for it. Ada pays one of her 120 gold, and hears who bought.
#[test]
fn a_good_is_found_and_bought_from_afar() {
    let mut scene = network(false);
    scene.play(OPEN);
    scene.play(JOIN);
    scene.play(FIND);
    scene.play(&format!(
        "
        B> {BUY}
        A< 304E 01 6004000000000000 00
        A< 304E 01 5F04000000000000 00
        A< 30B7 04 00 0400 42656C61 FF
        B< 304E 01 7C01000000000000 00
        B< B463 01
        B> 7461 03 00 2A000000 00
        B< B461 01 00 01
        B> {BUY}
        B< B463 02 4F3C
        B> 7462
        "
    ));
    let bela = scene.character(B);
    assert_eq!(bela.gold, 380);
    assert!(unnumbered(&bela.bag).contains(&item(14, POTION, 5)));
    assert_eq!(scene.character(A).gold, 1119);
    let lines = [
        [0x50, 2, 1, 0, 0, 120],
        [0x50, 1, 2, 0, 0, 120],
        [0x4B, 1, 2, 2, POTION, 5],
        [0x4D, 2, 1, 2, POTION, 5],
        [253, 1, 0, 0, 0, 1],
    ];
    let lines = lines.map(|line| line.map(Value::from).to_vec());
    assert_eq!(item_log(scene.world), lines);
}

/// A stall is in the network only while it is on sale and only if its owner asked for it.
#[test]
fn who_did_not_join_is_not_found() {
    let mut scene = network(false);
    scene.play(OPEN);
    scene.play(STOCK);
    let nothing = "
        B> 7461 02 00 2A000000 00
        B< B461 01 00 01
    ";
    scene.play(nothing);
    scene.play(
        "
        A> 70BA 05 00 0000
        A< B0BA 01 05 00 0000
        A> 70BA 05 01 0100
        A< B0BA 01 05 01 0100
        ",
    );
    scene.play(FIND);
    scene.play(
        "
        A> 70BA 05 00 0300
        A< B0BA 01 05 00 0000
        ",
    );
    scene.play(&format!("B> {BUY}\nB< B463 02 4F3C"));
    scene.play(nothing);
}

#[test]
fn the_network_is_for_the_towns() {
    let mut scene = network(true);
    scene.play(OPEN);
    scene.play(&JOIN.replace("01 05 01 0100", "01 05 01 4A3C"));
    scene.play(&format!(
        "
        B> 7461 01 00 2A000000 00
        B< B461 02 493C
        B> {BUY}
        B< B463 02 493C
        "
    ));
}

/// It has to be the good that the search showed, for the price that it showed.
#[test]
fn a_refused_purchase() {
    let mut scene = network(false);
    scene.play(OPEN);
    scene.play(JOIN);
    let before = scene.held();
    for (buyer, purchase, code) in [
        ("B", BUY.replace(" 00 78", " 01 78"), 0x3C4F),
        ("B", BUY.replace("7800", "7700"), 0x3C4F),
        ("B", BUY.replace("0500", "0400"), 0x3C4F),
        ("B", BUY.replace("0200", "0300"), 0x3C4F),
        ("B", BUY.replace("{A}", "{B}"), 0x3C4F),
        ("C", BUY.to_owned(), 0x3C52),
        ("D", BUY.to_owned(), 0x3C53),
        ("A", BUY.to_owned(), 0x3C16),
    ] {
        let code = code_hex(code);
        scene.play(&format!("{buyer}> {purchase}\n{buyer}< B463 02 {code}"));
    }
    assert_eq!(scene.held(), before);
}

/// Ada and Bela sell eight single potions each. Cleo gets fifteen on a page, the cheapest first.
#[test]
fn many_goods_take_more_than_one_page() {
    let mut scene = network(false);
    for (at, dearer) in [(A, 0), (B, 1)] {
        let mut stall = Stall::new("Shop".to_owned()).unwrap();
        for slot in 0..8 {
            let new = NewWare {
                slot,
                item: Some(item(20 + slot, POTION, 1)),
                sells: Ok(()),
                quantity: 1,
                price: 100 - 2 * u64::from(slot) + dearer,
                group: 1,
            };
            stall.put(new).unwrap();
        }
        stall.put_on_sale(1, true).unwrap();
        let owner = scene.who[at].1;
        scene.world.state_mut::<Stalls>().open(owner, stall);
    }
    let cleo = scene.who[C].0;
    let mut prices = Vec::new();
    for request in ["01 00", "03 01", "03 02"] {
        let body = scene.bytes(&format!("{request} 2A000000 00")).into();
        scene.world.receive(cleo, 0x7461, body);
        let (_, answer) = frames(&mut scene.world, cleo).pop().expect("a page");
        let answer = StallNetworkSearchResponse::try_from(Bytes::from(answer)).unwrap();
        assert!(matches!(
            answer,
            StallNetworkSearchResponse::Found { pages: 2, .. }
        ));
        let goods = answer.goods(scene.world.refdata().items()).unwrap();
        prices.push(goods.iter().map(|good| good.price).collect::<Vec<_>>());
    }
    let sorted: Vec<u64> = (86..=101).collect();
    assert_eq!(prices, [&sorted[..15], &sorted[15..], &[]]);
}
