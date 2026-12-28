//! The academy's notice.

use packets::agent::academy::AcademyNoticeEditRequest;

use super::*;

/// 0x7477 from `session`: the notice is now `notice` under `title`.
fn write(world: &mut World, session: SessionId, title: &str, notice: &str) {
    let request = AcademyNoticeEditRequest {
        title: title.to_owned(),
        notice: notice.to_owned(),
    };
    send(world, session, request);
}

/// Hero hears it with the others, before its answer, and the academy keeps it.
#[test]
fn the_notice_is_for_all_members() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = two();
    write(&mut world, hero, "Hi", "All!");
    let written = update(7, &[text("Hi"), text("All!")].concat());
    let to_hero = [written.clone(), (0xB477, vec![1])];
    assert_eq!(told(&mut world, hero), to_hero);
    assert_eq!(told(&mut world, kiro), [written]);
    assert_eq!(told(&mut world, rin), []);
    let academy = academy(&world, 1);
    assert_eq!((&*academy.title, &*academy.notice), ("Hi", "All!"));
}

/// Rin is in no academy, Kiro does not lead, and a title and a text have at least a letter
/// and at most 128 and 2048.
#[test]
fn who_may_not_write_is_told_why() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = two();
    let (long_title, long_text) = ("a".repeat(129), "a".repeat(2049));
    for (who, title, notice, code) in [
        (rin, "Hi", "All!", 0x680B),
        (kiro, "Hi", "All!", 0x6816),
        (hero, "", "All!", 0x6817),
        (hero, "Hi", "", 0x6817),
        (hero, &*long_title, "All!", 0x6817),
        (hero, "Hi", &*long_text, 0x6817),
    ] {
        write(&mut world, who, title, notice);
        assert_eq!(told(&mut world, who), [(0xB477, refusal(code))]);
    }
}
