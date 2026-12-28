//! The party's chat channel (type 4).

use packets::agent::chat::chat_type;

use super::*;
use crate::features::testing::arrive;
use crate::features::testing::client::{chat, say};

/// Kiro's line reaches Hero, Rin and Kiro with Kiro's name, and Kiro's client
/// gets the acknowledgement before it [V capture, peer vSRO: 3 of 3]. Low, who
/// stands by and is no member, hears nothing.
#[test]
fn a_line_to_the_party_is_heard_by_its_members() {
    let (mut world, [(hero, _), (kiro, _), (rin, _), (low, _), _]) = three();
    say(&mut world, kiro, chat_type::PARTY, "Hallo");
    let line = (0x3026, b"\x04\x04\x00Kiro\x05\x00Hallo".to_vec());
    let to_kiro = [(0xB025, vec![1, 4, 3]), line.clone()];
    assert_eq!(chat(&mut world, kiro), to_kiro);
    for session in [hero, rin] {
        assert_eq!(chat(&mut world, session), [line.clone()]);
    }
    assert_eq!(chat(&mut world, low), []);
}

/// The client of a member that teleports is not sent the line, for a chat
/// frame before its 0x3012 crashes it [V original handler].
#[test]
fn a_member_on_its_way_does_not_hear_a_line() {
    let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = three();
    depart(&mut world, kiro_uid);
    say(&mut world, hero, chat_type::PARTY, "Hallo");
    assert_eq!(chat(&mut world, hero).len(), 2);
    arrive(&mut world, kiro);
    assert_eq!(chat(&mut world, kiro), []);
}

/// Who is in no party is told 0x200A [F OpenVSRO, 3fd41c714]
/// [V capture, peer vSRO].
#[test]
fn a_line_without_a_party_is_0x200a() {
    let (mut world, [(hero, _), ..]) = five();
    say(&mut world, hero, chat_type::PARTY, "Hallo");
    assert_eq!(
        chat(&mut world, hero),
        [(0xB025, vec![2, 0x0A, 0x20, 4, 3])]
    );
}
