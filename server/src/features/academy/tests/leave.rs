//! Going out of an academy: by the member itself, or thrown out.

use packets::agent::academy::AcademyLeaveRequest;

use super::*;
use crate::features::testing::{arrive, depart, enter};

/// [`two`] with Rin as a guardian. The first day of both members is over.
fn three() -> (World, [(SessionId, u32); 3]) {
    let (mut world, cast, _) = two();
    comes(&mut world, cast[0].0, cast[2]);
    days_go_by(&mut world, 1);
    drop_frames(&mut world, &cast);
    (world, cast)
}

/// 0x7474 from `session`: leave the academy.
fn leave(world: &mut World, session: SessionId) {
    send(world, session, AcademyLeaveRequest);
}

/// All members hear that one goes, and it too, before its answer. It is asked into no
/// academy for a day, a guardian for three.
#[test]
fn who_leaves_waits_before_the_next_academy() {
    for (id, days) in [(2, 1), (3, 3)] {
        let (mut world, cast) = three();
        let ((hero, _), (session, uid)) = (cast[0], cast[usize::from(id) - 1]);
        leave(&mut world, session);
        let to_who_leaves = [gone(id, 1), (0xB474, vec![1])];
        assert_eq!(told(&mut world, session), to_who_leaves);
        assert_eq!(told(&mut world, hero), [gone(id, 1)]);
        assert_eq!(days_left(&world, id.into(), Barred::Joining), days);
        invite(&mut world, hero, uid);
        assert_eq!(told(&mut world, hero), [(0xB472, refusal(0x681E))]);
    }
}

/// Hero leads, Kiro came today, and Rin is in no academy.
#[test]
fn who_cannot_leave_is_told_why() {
    let (mut world, [(hero, _), (kiro, _), (rin, _)], _) = two();
    for (session, code) in [(hero, 0x6816), (kiro, 0x6821), (rin, 0x680B)] {
        leave(&mut world, session);
        assert_eq!(told(&mut world, session), [(0xB474, refusal(code))]);
    }
}

/// Without an apprentice Hero asks nobody in for a day; the apprentice has to wait for
/// nothing. A guardian costs Hero no day.
#[test]
fn an_expelled_apprentice_costs_the_leader_a_day() {
    for (id, days) in [(2, 1), (3, 0)] {
        let (mut world, cast) = three();
        let ((hero, _), (session, _)) = (cast[0], cast[usize::from(id) - 1]);
        expel(&mut world, hero, CAST[usize::from(id) - 1].0);
        assert_eq!(told(&mut world, hero), [gone(id, 2), (0xB473, vec![1])]);
        assert_eq!(told(&mut world, session), [gone(id, 2)]);
        assert_eq!(days_left(&world, 1, Barred::Inviting), days);
        assert_eq!(days_left(&world, id.into(), Barred::Joining), 0);
    }
}

/// Kiro is thrown out while it is not in the game. The next time it comes, it has no academy.
#[test]
fn a_member_is_expelled_in_its_absence() {
    let (mut world, [(hero, _), (kiro, _), _]) = three();
    world.disconnect(kiro);
    told(&mut world, hero);
    expel(&mut world, hero, "Kiro");
    assert_eq!(told(&mut world, hero), [gone(2, 2), (0xB473, vec![1])]);
    let (kiro, _) = enter(&mut world, "Kiro");
    assert_eq!(told(&mut world, kiro), []);
}

/// Kiro loses its academy while its client loads the place it teleports to: it is thrown out,
/// or the academy ends. It is told nothing there, and hears it when it is back.
#[test]
fn who_is_on_its_way_hears_the_end_there() {
    type Way = fn(&mut World, SessionId);
    let ways: [(Way, (u16, Vec<u8>)); 2] = [
        (|world, hero| expel(world, hero, "Kiro"), gone(2, 2)),
        (|world, hero| disband(world, hero), update(1, &[])),
    ];
    for (way, end) in ways {
        let (mut world, [(hero, _), (kiro, kiro_uid), _]) = three();
        days_go_by(&mut world, 7);
        depart(&mut world, kiro_uid);
        way(&mut world, hero);
        assert_eq!(told(&mut world, kiro), []);
        arrive(&mut world, kiro);
        assert_eq!(told(&mut world, kiro), [end]);
    }
}

/// Kiro does not lead, nobody has the name, Hero cannot throw itself out, and Rin came today.
#[test]
fn who_may_not_expel_is_told_why() {
    let (mut world, [hero, kiro, rin]) = three();
    let refuses = |world: &mut World, who: (SessionId, u32), name: &str, code: u16| {
        world.take_frames(who.0);
        expel(world, who.0, name);
        assert_eq!(told(world, who.0), [(0xB473, refusal(code))]);
    };
    refuses(&mut world, kiro, "Rin", 0x6816);
    refuses(&mut world, hero, "Nobody", 0x6815);
    refuses(&mut world, hero, "Hero", 0x6816);
    leave(&mut world, rin.0);
    refuses(&mut world, rin, "Kiro", 0x680B);
    world.state_mut::<Penalties>().0.remove(3);
    comes(&mut world, hero.0, rin);
    refuses(&mut world, hero, "Rin", 0x6820);
}
