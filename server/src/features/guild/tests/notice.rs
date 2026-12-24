//! The notice of the guild.

use packets::agent::guild::GuildNoticeEditRequest;

use super::*;
use crate::features::testing::enter;

/// 0x70F9 from `session`.
fn write(world: &mut World, session: SessionId, title: &str, text: &str) {
    let request = GuildNoticeEditRequest {
        title: title.to_owned(),
        message: text.to_owned(),
    };
    send(world, session, request);
}

/// All members hear it, and who comes in later reads it, after a restart too.
/// The store takes no NUL.
#[test]
fn a_notice_stays_until_the_next() {
    let (mut world, [(hero, _), (kiro, _), _], _) = two();
    write(&mut world, hero, "Raid", "8 pm");
    let notice = [text("Raid"), text("8 pm")].concat();
    let shown = (0x38F5, [&[5, 0x10][..], &notice].concat());
    let to_hero = [shown.clone(), (0xB0F9, vec![1])];
    assert_eq!(told(&mut world, hero), to_hero);
    assert_eq!(told(&mut world, kiro), [shown]);

    write(&mut world, hero, "Ra\0id", "8 pm");
    let mut world = restart(world);
    let (hero, _) = enter(&mut world, "Hero");
    let record = &told(&mut world, hero)[1].1;
    let head = [&[1, 0, 0, 0][..], &text("OpenRoad"), &[1, 0, 0, 0, 0]].concat();
    let head = [head, notice].concat();
    assert_eq!(record[..head.len()], head);
}

/// Rin has no guild and Kiro not the right. The title and the text must be
/// there, and not too long.
#[test]
fn who_cannot_write_a_notice_is_told_why() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = two();
    let [longest_title, longest_text] = [128, 2048].map(|n| "a".repeat(n));
    let title = longest_title.as_str();
    let text = longest_text.as_str();
    let tries = [
        (rin, title, text, 0x4C0D),
        (kiro, title, text, 0x4C1E),
        (hero, "", text, 0x4C22),
        (hero, &"a".repeat(129), text, 0x4C22),
        (hero, title, "", 0x4C23),
        (hero, title, &"a".repeat(2049), 0x4C23),
    ];
    for (session, title, text, code) in tries {
        write(&mut world, session, title, text);
        assert_eq!(told(&mut world, session), [(0xB0F9, refusal(code))]);
    }
    write(&mut world, hero, title, text);
    assert_eq!(told(&mut world, hero).pop(), Some((0xB0F9, vec![1])));
}
