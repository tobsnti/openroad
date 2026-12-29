//! The booth of a stall, which its owner bought in the item mall and used. No capture has it: what
//! the client reads of it is the original's [F OpenVSRO, e404152d5].

use super::*;
use crate::features::testing::{on_store, row};
use crate::refdata::RefData;

/// `ITEM_MALL_BOOTH_MOB_MANGYANG` and `ITEM_MALL_BOOTH_MOB_BIGEYEGHOST` of the user's itemdata,
/// items of the kinds 3/3/3/4, and the slots of Ada's bag that hold them.
const MANGYANG: u32 = 3847;
const BIGEYE: u32 = 3848;
const FIRST: u8 = 17;
const SECOND: u8 = 18;

/// The kinds of items of [`scene`], and the two booths.
fn booth_data() -> RefData {
    let mut refdata = itemdata();
    refdata.add_characters(&pet_rows()).unwrap();
    let kind = [(9, "3"), (10, "3"), (11, "3"), (12, "4"), (16, "1")];
    let booths = [MANGYANG, BIGEYE].map(|ref_id| {
        let id = ref_id.to_string();
        row(161, &[&[(1, &*id)][..], &kind].concat())
    });
    refdata.add_items(&booths.join("\n")).unwrap();
    refdata
}

/// [`cast`] in a world that knows the booths, one of each in Ada's bag.
fn with_booths() -> Scene {
    let mut cast = cast();
    cast[A]
        .bag
        .extend([item(FIRST, MANGYANG, 1), item(SECOND, BIGEYE, 1)]);
    let (world, who) = shard(booth_data(), |_| {}, cast);
    Scene { world, who }
}

/// Ada uses the booth in `slot` of her bag. What the clients are sent for it is dropped.
fn use_booth(scene: &mut Scene, slot: u8) {
    let (session, _) = scene.who[A];
    scene
        .world
        .receive(session, 0x704C, vec![slot, 0xEC, 0x21].into());
    for (session, _) in scene.who.clone() {
        frames(&mut scene.world, session);
    }
}

/// [`OPEN`] for a stall that stands in `booth`.
fn opens_in(booth: u32) -> String {
    let [a, b, c, d] = booth.to_le_bytes();
    OPEN.replace("00000000", &format!("{a:02X}{b:02X}{c:02X}{d:02X}"))
}

const CLOSE: &str = "
    A> 70B2
    A< 30B9 {A} 173C
    A< B0B2 01
    B< 30B9 {A} 173C
    C< 30B9 {A} 173C
    D< 30B9 {A} 173C
";

/// A booth is used up, and the stall of who used it stands in it, for those who are near when it
/// opens and for those who come later. The next booth takes the place of the one before.
#[test]
fn a_stall_stands_in_the_booth_its_owner_used() {
    let mut scene = with_booths();
    use_booth(&mut scene, FIRST);
    assert!(scene.character(A).bag.iter().all(|item| item.slot != FIRST));
    scene.play(&opens_in(MANGYANG));
    scene.play(CLOSE);

    use_booth(&mut scene, SECOND);
    scene.play(&opens_in(BIGEYE));
    scene.world.disconnect(scene.who[C].0);
    let (cleo, _) = enter(&mut scene.world, "Cleo");
    let seen = frames(&mut scene.world, cleo).into_iter();
    let tables = scene.world.refdata().spawn_tables();
    let mut worn = None;
    for (_, record) in seen.filter(|(opcode, _)| *opcode == 0x3015) {
        let (shown, _) = parse_single_spawn(&record, &tables).unwrap();
        if let (true, SpawnKind::Player { stall, .. }) =
            (shown.unique_id == scene.who[A].1, shown.kind)
        {
            worn = stall;
        }
    }
    assert_eq!(worn, Some(("Shop".to_owned(), BIGEYE)));
}

/// It stays through a restart of the server: the original keeps it in a table of the character.
#[test]
fn a_booth_outlives_the_server() {
    let mut scene = with_booths();
    use_booth(&mut scene, FIRST);
    let mut world = on_store(scene.world.take_store(), booth_data(), |_| {});
    let (session, ada) = enter(&mut world, "Ada");
    let title = StallCreateRequest {
        title: "Shop".into(),
    };
    send(&mut world, session, title);
    let notice = [
        &ada.to_le_bytes()[..],
        &[4, 0],
        b"Shop",
        &MANGYANG.to_le_bytes(),
    ]
    .concat();
    assert!(frames(&mut world, session).contains(&(0x30B8, notice)));
}
