//! The nicknames the master gives.

use packets::agent::guild_leadership::GuildNicknameRequest;

use super::*;
use crate::features::testing::enter;

/// 0x7256 from `session`: the member `member_id` is `nickname`.
fn name(world: &mut World, session: SessionId, member_id: u32, nickname: &str) {
    let nickname = nickname.to_owned();
    let request = GuildNicknameRequest {
        member_id,
        nickname,
    };
    send(world, session, request);
}

/// Rin is no member and sees Kiro. Each hears it once, and the master gets its
/// answer behind it. An empty nickname takes it away.
#[test]
fn a_nickname_stands_over_the_head_of_a_member() {
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, _)], _) = two();
    roster::guild_mut(&mut world, 1).level = 4;
    for nickname in ["", "Smith"] {
        name(&mut world, hero, 2, nickname);
        let shown = [&[1, 0, 0, 0][..], &text("Kiro"), &text(nickname)].concat();
        let shown = (0x3256, shown);
        let given = [&[1, 1, 0, 0, 0, 2, 0, 0, 0][..], &text(nickname)].concat();
        let to_hero = [shown.clone(), (0xB256, given)];
        assert_eq!(told(&mut world, hero), to_hero);
        for session in [kiro, rin] {
            assert_eq!(told(&mut world, session), [shown.clone()]);
        }
    }

    world.disconnect(kiro);
    assert_eq!(world.session_of(kiro_uid), None);
    let mut world = restart(world);
    let (kiro, _) = enter(&mut world, "Kiro");
    let shown = told(&mut world, kiro).into_iter();
    let shown: Vec<_> = shown.filter(|(opcode, _)| *opcode == 0x30FF).collect();
    let nickname = [text("OpenRoad"), text("Smith")].concat();
    let has = |(_, frame): &(u16, Vec<u8>)| frame[8..].starts_with(&nickname);
    assert!(shown.iter().any(has), "{shown:?}");
}

/// The refusals in the original's order [F OpenVSRO, e404152d5]. The guild has to
/// be at level 4, whoever asks.
#[test]
fn who_cannot_give_a_nickname_is_told_why() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = two();
    let refuses = |world: &mut World, session, member_id, nickname: &str, code| {
        name(world, session, member_id, nickname);
        assert_eq!(
            told(world, session),
            [(0xB256, refusal(code))],
            "{nickname}"
        );
    };
    refuses(&mut world, rin, 2, "Smith", 0x4C0D);
    refuses(&mut world, kiro, 2, "Smith", 0x4C51);
    roster::guild_mut(&mut world, 1).level = 4;
    refuses(&mut world, kiro, 2, "Smith", 0x4C1E);
    refuses(&mut world, hero, 2, "ThirteenBytes", 0x4C4D);
    refuses(&mut world, hero, 2, "a b", 0x4C4D);
    refuses(&mut world, hero, 99, "Smith", 0x4C1D);
}
