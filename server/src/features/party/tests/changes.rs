//! What the members hear as one of them changes (0x3864 type 6).

use super::*;
use crate::features::testing::teleport;
use crate::world::Player;

/// 0x3864 type 6: of the member with the JID `jid` the part `mask`.
fn changed(jid: u8, mask: u8, part: &[u8]) -> (u16, Vec<u8>) {
    (0x3864, [&[6, jid, 0, 0, 0, mask], part].concat())
}

/// [`three`], and what their first step says is dropped. Kiro has 150 of 239
/// HP and MP.
fn settled() -> (World, [(SessionId, u32); 5]) {
    let (mut world, cast) = three();
    let kiro = &mut world.player_mut(cast[1].1).unwrap().character;
    (kiro.hp, kiro.mp) = (150, 150);
    world.step();
    for (session, _) in &cast[..3] {
        news(&mut world, *session);
    }
    (world, cast)
}

/// Who comes in has its HP in tenths, 0xAA when full; a change counts one
/// more, so that 0 is dead, and full is 0xAB [V capture, peer vSRO]. So the
/// first step tells each member's HP anew.
#[test]
fn the_first_step_tells_the_hp_as_a_change() {
    let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = five();
    found(&mut world, (hero, kiro), kiro_uid);
    world.step();
    assert_eq!(news(&mut world, hero), [changed(2, 0x04, &[0xA6])]);
    assert_eq!(news(&mut world, kiro), [changed(1, 0x04, &[0xAB])]);
    world.step();
    assert_eq!(news(&mut world, hero), []);
    assert_eq!(news(&mut world, kiro), []);
}

/// A tenth of HP or MP, a level, a mastery among the two highest, a step into
/// another block of 320 units and another model, which has the name with it: Hero
/// and Rin hear each as its part alone, Kiro itself nothing.
#[test]
fn a_change_is_told_to_the_others() {
    type Change = fn(&mut Player);
    let cases: [(Change, u8, &[u8]); 7] = [
        (|p| p.character.hp = 100, 0x04, &[0x65]),
        (|p| p.character.mp = 191, 0x04, &[0x75]),
        (|p| p.dead = true, 0x04, &[0x70]),
        (
            |p| p.character.masteries = vec![(274, 3)],
            0x08,
            &[0x12, 1, 0, 0, 0, 0, 0, 0],
        ),
        (
            |p| p.character.position.x = 959.9,
            0x20,
            &[0xA8, 0x61, 0xBF, 0x03, 0xDF, 0xFF, 0x8B, 0x05, 1, 0, 1, 0],
        ),
        (|p| p.character.level = 11, 0x02, &[11]),
        (
            |p| p.character.ref_id = 1908,
            0x01,
            b"\x04\0Kiro\x74\x07\0\0",
        ),
    ];
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, _), ..]) = settled();
    for (change, mask, part) in cases {
        change(world.player_mut(kiro_uid).unwrap());
        world.step();
        let told = changed(2, mask, part);
        assert_eq!(news(&mut world, hero), [told.clone()]);
        assert_eq!(news(&mut world, rin), [told]);
        assert_eq!(news(&mut world, kiro), []);
    }
}

/// Kiro has 478 HP at most instead of 239 with twice the strength, and the others hear it
/// with its next wound [F OpenVSRO, e404152d5].
#[test]
fn a_maximum_is_told_with_the_next_change() {
    let (mut world, [(hero, _), (_, kiro), ..]) = settled();
    world.player_mut(kiro).unwrap().character.strength *= 2;
    world.step();
    assert_eq!(news(&mut world, hero), []);
    world.player_mut(kiro).unwrap().character.hp -= 1;
    world.step();
    assert_eq!(news(&mut world, hero), [changed(2, 0x04, &[0x64])]);
}

/// Less than a tenth of HP, a step inside the block and a mastery at level 0
/// are told to nobody. Who comes in next finds Kiro in the roster
/// where the others were last told it is, as with the vSRO server
/// [V capture, peer vSRO].
#[test]
fn what_is_not_told_is_not_in_the_roster_either() {
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, _), (low, low_uid), _]) = settled();
    let kiro_now = &mut world.player_mut(kiro_uid).unwrap().character;
    kiro_now.hp -= 1;
    kiro_now.position.x = 1279.0;
    kiro_now.masteries.push((257, 0));
    world.step();
    for session in [hero, kiro, rin] {
        assert_eq!(news(&mut world, session), []);
    }
    invite(&mut world, hero, low_uid);
    answer(&mut world, low, &[1, 1]);
    let (_, roster) = party(&mut world, low).pop().unwrap();
    let kiro_told = record(2, "Kiro", 0x67, [975, 65503, 1419], [0, 0]);
    assert!(roster.windows(kiro_told.len()).any(|at| at == kiro_told));
}

/// Kiro teleports into another block. Once it is back, the others hear where
/// it is.
#[test]
fn a_member_back_from_a_teleport_is_told_where_it_is() {
    let (mut world, [(hero, _), (kiro, _), ..]) = settled();
    teleport(&mut world, kiro, 100.0, 1419.0);
    world.step();
    let place = [0xA8, 0x61, 100, 0, 0, 0, 0x8B, 0x05, 1, 0, 1, 0];
    assert_eq!(news(&mut world, hero), [changed(2, 0x20, &place)]);
}
