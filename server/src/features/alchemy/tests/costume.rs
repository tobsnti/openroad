//! What a smith gives a costume. No capture has it, so all of this is the original's
//! [F OpenVSRO, e404152d5].

use packets::agent::magic_option::MagicOptionGrantRequest;

use super::*;
use crate::blue::tests::{blue, with_more_rows, with_rows, OF_COSTUMES};

/// ITEM_MALL_AVATAR_M_2012_NEW_ARABIA, and a red Santa mitten, which can have no option.
const DRESS: u32 = 41802;
const MITTEN: u32 = 7066;

/// Rows of the user's itemdata: the ref, `TypeID4` and how many options it can have.
const COSTUMES: &str = "
    41802 2 4
    7066  1 0
";

const STR: &str = "MATTR_AVATAR_STR";

fn refdata() -> RefData {
    let all = [(9, "3"), (10, "1"), (11, "13"), (61, "1")];
    let refdata = with_items(super::refdata(), COSTUMES, &[1, 12, 158], &all);
    with_more_rows(with_rows(refdata), OF_COSTUMES)
}

/// The answer to Ada, who asked for `option` for what lies in `slot`.
fn asked(scene: &mut Scene, slot: u8, option: &str) -> Vec<u8> {
    let option = option.to_owned();
    let request = MagicOptionGrantRequest { slot, option };
    send(&mut scene.world, scene.who[A].0, request);
    let told = told(scene);
    let [(0x34AA, answer)] = &told[..] else {
        panic!("{told:?}")
    };
    answer.clone()
}

/// A dress has room for four, of which two can be for STR. One that it has can be asked for
/// again, but changes nothing. The store has them too.
#[test]
fn a_dress_gets_four_options() {
    let mut scene = scene_of(refdata(), &[item(13, DRESS, 1)]);
    let mut first = vec![1, 1, 13, 0, 0, 0, 0, 0x4A, 0xA3, 0, 0];
    first.extend([0; 13]);
    first.extend([1, 246, 0, 0, 0, 1, 0, 0, 0, 1, 0, 2, 0]);
    assert_eq!(asked(&mut scene, 13, STR), first);
    let more = ["MATTR_AVATAR_STR_2", "MATTR_AVATAR_HP", "MATTR_AVATAR_LUCK"];
    for option in more.into_iter().chain([STR]) {
        assert_eq!(asked(&mut scene, 13, option)[..3], [1, 1, 13]);
    }
    assert_eq!(asked(&mut scene, 13, "MATTR_AVATAR_INT"), [2, 2, 0]);

    let left = scene.held();
    let has = [(246, 1), (364, 1), (250, 150), (373, 1)];
    assert_eq!(unnumbered(&left[A].0), [blue(13, DRESS, &has)]);
    let mut world = on_store(scene.world.take_store(), refdata(), |_| {});
    let who = vec![enter(&mut world, "Ada")];
    assert_eq!(Scene { world, who }.held(), left);
}

#[test]
fn what_is_no_costume_and_what_is_not_for_it_is_refused() {
    let bag = [item(13, DRESS, 1), item(14, MITTEN, 1), item(15, BLADE, 1)];
    let mut scene = scene_of(refdata(), &bag);
    for (slot, option, code) in [
        (12, STR, 9),
        (112, STR, 9),
        (16, STR, 3),
        (15, STR, 8),
        (13, "MATTR_NONE", 10),
        (13, "MATTR_STR", 10),
        (13, "MATTR_AVATAR_MP", 10),
        (14, STR, 2),
    ] {
        let answer = asked(&mut scene, slot, option);
        assert_eq!(answer, [2, code, 0], "{option} for {slot}");
    }
    assert_eq!(unnumbered(&scene.held()[A].0), bag);
}

/// With a hundred times the luck that a dress can have an elixir always helps.
#[test]
fn the_luck_of_a_costume_helps_an_elixir() {
    let mut scene = scene_of(refdata(), &[]);
    let uid = scene.who[A].1;
    let dress = blue(0, DRESS, &[(373, 100)]);
    let wear = |world: &mut World| {
        let c = &mut world.player_mut(uid).unwrap().character;
        c.avatar.push(dress);
    };
    scene.world.act(wear);
    let blade = Item {
        plus: 8,
        ..item(13, BLADE, 1)
    };
    for _ in 0..20 {
        let left = fused(&mut scene, blade, ELIXIR);
        assert_eq!(left.unwrap().plus, 9);
    }
}
