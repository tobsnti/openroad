//! A third member and more (0x7062), leaving (0x7061), expelling (0x7063) and
//! the end of a party.

use packets::agent::party::{PartyKickRequest, PartyLeave};

use super::*;
use crate::features::testing::{arrive, steps, teleport};

/// 0x7063 from `session`: expel the member with the JID `jid`.
fn expel(world: &mut World, session: SessionId, jid: u32) {
    send(world, session, PartyKickRequest { join_id: jid });
}

/// 0x3864 type 3: the member with the JID `jid` went, for the reason `why`.
fn went(jid: u8, why: u8) -> (u16, Vec<u8>) {
    (0x3864, vec![3, jid, 0, 0, 0, why])
}

fn dissolved() -> (u16, Vec<u8>) {
    (0x3864, vec![1, 0x0B, 0x00])
}

/// Rin is asked (0x3080 type 3, Hero's uid, the party's setup) and nobody else
/// hears of it. Its yes brings it in: it gets its JID and the roster of all
/// three, the others its record.
#[test]
fn a_yes_brings_the_third_in() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), (rin, rin_uid), ..]) = five();
    found(&mut world, (hero, kiro), kiro_uid);
    invite(&mut world, hero, rin_uid);
    let [a, b, c, d] = hero_uid.to_le_bytes();
    assert_eq!(party(&mut world, rin), [(0x3080, vec![3, a, b, c, d, 7])]);
    assert_eq!(party(&mut world, hero), []);

    answer(&mut world, rin, &[1, 1]);
    let hero_record = record(1, "Hero", 0xAA, [969, 0, 1419], [274, 257]);
    let kiro_record = record(2, "Kiro", 0xA5, [975, 65503, 1419], [0, 0]);
    let rin_record = record(3, "Rin", 0xAA, [980, 0, 1419], [275, 0]);
    let came = [(0x3864, [&[2][..], &rin_record].concat())];
    assert_eq!(party(&mut world, hero), came);
    assert_eq!(party(&mut world, kiro), came);
    let to_rin = [
        (0xB067, vec![1, 3, 0, 0, 0]),
        roster(1, &[&hero_record, &kiro_record, &rin_record]),
    ];
    assert_eq!(party(&mut world, rin), to_rin);
}

/// Into a party only the answer byte 1 is a yes [F OpenVSRO, 3fd41c714]. Any
/// other and the client's refusal tell both 0x2C17, no answer in 30 s 0x2C10.
#[test]
fn without_a_yes_both_hear_why() {
    let no = Some(&[1, 0][..]);
    for (reply, code) in [
        (no, 0x17),
        (Some(&[1, 2]), 0x17),
        (Some(&[2, 0x17, 0x2C]), 0x17),
        (None, 0x10),
    ] {
        let (mut world, [(hero, _), (kiro, kiro_uid), (rin, rin_uid), ..]) = five();
        found(&mut world, (hero, kiro), kiro_uid);
        invite(&mut world, hero, rin_uid);
        party(&mut world, rin);
        match reply {
            Some(body) => answer(&mut world, rin, body),
            None => steps(&mut world, 900),
        }
        assert_eq!(party(&mut world, hero), [(0xB062, vec![2, code, 0x2C])]);
        assert_eq!(party(&mut world, rin), [(0xB067, vec![2, code, 0x2C])]);
        assert_eq!(party(&mut world, kiro), []);
    }
}

/// Kiro, not the leader, asks Rin: only the setup's flag 4 lets it.
#[test]
fn a_member_invites_where_the_setup_allows_it() {
    for (setup, may) in [(7, true), (3, false)] {
        let (mut world, [(hero, _), (kiro, kiro_uid), (rin, rin_uid), ..]) = five();
        ask_with(&mut world, hero, kiro_uid, setup);
        answer(&mut world, kiro, &[1, 1]);
        invite(&mut world, kiro, rin_uid);
        assert_eq!(party(&mut world, rin).len(), usize::from(may));
        let dropped = [not_handled(kiro, 0x7062, 4)];
        assert_eq!(world.take_events(), dropped[usize::from(may)..]);
    }
}

/// The target is checked as for a founding: Far stands too far, Low is asked
/// by Rin (0x2C1F) and then in Rin's party (0x2C18), and Kiro is in Hero's
/// own (0x2C12) [V capture, peer vSRO]. Without a party, or for oneself, there
/// is no answer.
#[test]
fn an_invitation_is_refused_with_a_code() {
    let (mut world, cast) = five();
    let [(hero, hero_uid), (kiro, kiro_uid), (rin, _), (low, low_uid), (_, far_uid)] = cast;
    invite(&mut world, hero, kiro_uid);
    found(&mut world, (hero, kiro), kiro_uid);
    invite(&mut world, hero, hero_uid);
    let dropped = [forbidden(hero, 0x7062, 4), not_handled(hero, 0x7062, 4)];
    assert_eq!(world.take_events(), dropped);

    let refused = |world: &mut World, target| {
        invite(world, hero, target);
        party(world, hero)
    };
    let code = |low, high| [(0xB062, vec![2, low, high])];
    assert_eq!(refused(&mut world, far_uid), code(4, 0));
    assert_eq!(refused(&mut world, kiro_uid), code(0x12, 0x2C));
    ask(&mut world, rin, low_uid);
    assert_eq!(refused(&mut world, low_uid), code(0x1F, 0x2C));
    answer(&mut world, low, &[1, 1]);
    assert_eq!(refused(&mut world, low_uid), code(0x18, 0x2C));
}

/// A party holds four, with shared experience (setup flag 1) eight. One more
/// than fits is asked: the last yes finds it full, 0x2C14 or 0x2C13 for both,
/// and so does the next invitation.
#[test]
fn a_full_party_takes_no_other() {
    for (setup, size, code) in [(0, 4, 0x14), (1, 8, 0x13)] {
        let names = (0..=size).map(|i| format!("P{i}"));
        let cast = names.map(|name| character(&name, 969.0, 1419.0)).collect();
        let (mut world, cast) = shard(RefData::default(), |_| {}, cast);
        let (leader, (last, last_uid)) = (cast[0].0, cast[size]);
        ask_with(&mut world, leader, cast[1].1, setup);
        answer(&mut world, cast[1].0, &[1, 1]);
        for (_, uid) in &cast[2..] {
            invite(&mut world, leader, *uid);
        }
        for (session, _) in &cast[2..size] {
            answer(&mut world, *session, &[1, 1]);
        }
        party(&mut world, leader);
        party(&mut world, last);

        let full = vec![2, code, 0x2C];
        answer(&mut world, last, &[1, 1]);
        assert_eq!(party(&mut world, leader), [(0xB062, full.clone())]);
        assert_eq!(party(&mut world, last), [(0xB067, full.clone())]);
        invite(&mut world, leader, last_uid);
        assert_eq!(party(&mut world, leader), [(0xB062, full)]);
    }
}

/// Hero asks Rin and leaves before the answer, which dissolves the party: the
/// yes finds none and is 0x2C0D for both.
#[test]
fn a_yes_into_a_party_that_is_over_is_0x2c0d() {
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, rin_uid), ..]) = five();
    found(&mut world, (hero, kiro), kiro_uid);
    invite(&mut world, hero, rin_uid);
    send(&mut world, hero, PartyLeave);
    party(&mut world, hero);
    party(&mut world, rin);
    answer(&mut world, rin, &[1, 1]);
    assert_eq!(party(&mut world, hero), [(0xB062, vec![2, 0x0D, 0x2C])]);
    assert_eq!(party(&mut world, rin), [(0xB067, vec![2, 0x0D, 0x2C])]);
}

/// All three hear that Kiro left (reason 2), Kiro too [V capture, peer vSRO].
/// It is free then and founds a party with Low.
#[test]
fn a_member_leaves() {
    let (mut world, [(hero, _), (kiro, _), (rin, _), (low, low_uid), _]) = three();
    send(&mut world, kiro, PartyLeave);
    for session in [hero, kiro, rin] {
        assert_eq!(party(&mut world, session), [went(2, 2)]);
    }
    ask(&mut world, kiro, low_uid);
    answer(&mut world, low, &[1, 1]);
    assert_eq!(party(&mut world, kiro)[0], (0xB060, vec![1, 2, 0, 0, 0]));
}

/// Where the leader leaves, the next in the list leads: the two that stay hear
/// Kiro's JID (0x3864 type 9) [F OpenVSRO, 3fd41c714]. Kiro may expel then.
#[test]
fn the_second_leads_after_the_leader() {
    let (mut world, [(hero, _), (kiro, _), (rin, _), ..]) = three();
    send(&mut world, hero, PartyLeave);
    assert_eq!(party(&mut world, hero), [went(1, 2)]);
    let leads = (0x3864, vec![9, 2, 0, 0, 0]);
    for session in [kiro, rin] {
        assert_eq!(party(&mut world, session), [went(1, 2), leads.clone()]);
    }
    expel(&mut world, kiro, 3);
    assert_eq!(party(&mut world, rin), [dissolved()]);
}

/// All three hear that Rin was expelled (reason 4), Rin too. Only the leader
/// may, and neither itself nor who is no member.
#[test]
fn the_leader_expels_a_member() {
    let (mut world, [(hero, _), (kiro, _), (rin, _), ..]) = three();
    for (session, jid) in [(kiro, 3), (hero, 1), (hero, 4)] {
        expel(&mut world, session, jid);
        assert_eq!(world.take_events(), [not_handled(session, 0x7063, 4)]);
    }
    expel(&mut world, hero, 3);
    for session in [hero, kiro, rin] {
        assert_eq!(party(&mut world, session), [went(3, 4)]);
    }
}

/// Of two no party is left, whether one leaves or is expelled; both hear it
/// and are free. In no party there is nothing to leave.
#[test]
fn a_party_of_two_is_dissolved() {
    for expels in [false, true] {
        let (mut world, [(hero, _), (kiro, kiro_uid), ..]) = five();
        found(&mut world, (hero, kiro), kiro_uid);
        match expels {
            true => expel(&mut world, hero, 2),
            false => send(&mut world, kiro, PartyLeave),
        }
        assert_eq!(party(&mut world, hero), [dissolved()]);
        assert_eq!(party(&mut world, kiro), [dissolved()]);
        send(&mut world, hero, PartyLeave);
        assert_eq!(world.take_events(), [forbidden(hero, 0x7061, 0)]);
        found(&mut world, (hero, kiro), kiro_uid);
    }
}

/// When the leader's session ends, the others hear that it is gone (reason 1)
/// [V capture, peer vSRO] and who leads now.
#[test]
fn a_member_whose_session_ends_is_gone() {
    let (mut world, [(hero, _), (kiro, _), (rin, _), ..]) = three();
    world.disconnect(hero);
    let leads = (0x3864, vec![9, 2, 0, 0, 0]);
    for session in [kiro, rin] {
        assert_eq!(party(&mut world, session), [went(1, 1), leads.clone()]);
    }
}

/// Rin leaves while Kiro teleports. Kiro's client hears nothing of it on the
/// way, and gets the roster when it is back [F OpenVSRO, 3fd41c714]. Rin, in no
/// party any more, gets none after a teleport.
#[test]
fn a_member_back_from_a_teleport_gets_the_roster() {
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, _), ..]) = three();
    depart(&mut world, kiro_uid);
    send(&mut world, rin, PartyLeave);
    for session in [hero, rin] {
        assert_eq!(party(&mut world, session), [went(3, 2)]);
    }
    assert_eq!(party(&mut world, kiro), []);
    arrive(&mut world, kiro);
    let hero_record = record(1, "Hero", 0xAA, [969, 0, 1419], [274, 257]);
    let kiro_record = record(2, "Kiro", 0xA5, [975, 65503, 1419], [0, 0]);
    let left = roster(1, &[&hero_record, &kiro_record]);
    assert_eq!(party(&mut world, kiro), [left]);
    teleport(&mut world, rin, 980.0, 1419.0);
    assert_eq!(party(&mut world, rin), []);
}

/// Kiro is expelled while it teleports, or the others leave and no party is
/// left. When it is back, it hears that the party is over, and not again after
/// the next teleport [F OpenVSRO, 3fd41c714].
#[test]
fn a_member_back_in_no_party_hears_that_it_is_over() {
    for expelled in [true, false] {
        let (mut world, [(hero, _), (kiro, kiro_uid), (rin, _), ..]) = three();
        depart(&mut world, kiro_uid);
        if expelled {
            expel(&mut world, hero, 2);
        } else {
            send(&mut world, rin, PartyLeave);
            send(&mut world, hero, PartyLeave);
        }
        arrive(&mut world, kiro);
        assert_eq!(party(&mut world, kiro), [dissolved()]);
        teleport(&mut world, kiro, 975.0, 1419.0);
        assert_eq!(party(&mut world, kiro), []);
    }
}
