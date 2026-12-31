//! What nobody may do in the arena, and what stays there as it was before.

use packets::agent::cape::{Cape, CapeRequest};
use packets::agent::guild_war::{GuildWarStartRequest, GuildWarTerms};
use packets::agent::ingame::PartyInviteRequest;
use packets::agent::party::{
    PartyCreationRequest, PartyMatchCreationRequest, PartyMatchJoinRequest,
};
use packets::agent::prelude::ItemUseRequest;
use packets::agent::siege_request::SiegeReturnRequest;

use super::*;
use crate::features::testing::transport::{add_transport, COW_SCROLL};
use crate::outfit::wears_cape;

/// ITEM_ETC_SCROLL_RETURN_01 and ITEM_ETC_SCROLL_RETURN_THIEFDEN_01.
const HOME: u32 = 61;
const DEN: u32 = 2128;

/// What the client is told that something is refused with.
fn refusal(code: u16) -> Vec<u8> {
    [&[2][..], &code.to_le_bytes()].concat()
}

/// Four are in the arena. No4 is in the town and is refused nothing with these codes.
#[test]
fn nobody_leaves_the_arena_or_changes_its_foes_there() {
    let mut refdata = refdata();
    add_transport(&mut refdata, "5");
    for (id, leads) in [(HOME, "RESURRECT"), (DEN, "THIEFDEN")] {
        let id = id.to_string();
        let is = [(1, &*id), (9, "3"), (10, "3"), (11, "3"), (12, "1")];
        let what = [(118, "30000"), (123, leads), (125, "GATE")];
        refdata
            .add_items(&row(161, &[&is[..], &what].concat()))
            .unwrap();
    }
    let (mut world, cast) = town_of(refdata, 5);
    let scrolls = [(20, HOME), (21, DEN), (22, COW_SCROLL)];
    for (_, uid) in &cast {
        let scrolls = scrolls.map(|(slot, scroll)| Item::one(slot, scroll));
        own(&mut world, *uid).bag.extend(scrolls);
    }
    let kind = ArenaKind::Random;
    round(&mut world, kind, &cast[..4], &[]);
    let [first, _] = come_in(&mut world, kind, &cast[..4]);

    let scroll = |slot, type_id| Packet::from(ItemUseRequest::Simple { slot, type_id });
    let entry = PartyMatchCreationRequest {
        party_number: 0,
        unknown: 0,
        setup: 0,
        purpose: 0,
        level_min: 1,
        level_max: 20,
        title: String::from("Party"),
    };
    let war = GuildWarStartRequest {
        guild: String::from("Guild"),
        terms: GuildWarTerms {
            kind: 0,
            period: GuildWarTerms::lasting(0, 1, 0),
            goal: 0,
            stake: 0,
        },
    };
    let asked = [
        (Packet::from(CapeRequest { cape: 1 }), 0xB516, 0x8006),
        (scroll(20, 0x09EC), 0xB04C, 0x187A),
        (scroll(21, 0x09EC), 0xB04C, 0x187A),
        (scroll(22, 0x11EC), 0xB04C, 0x1879),
        (SiegeReturnRequest { fortress_id: 6 }.into(), 0xB05D, 0x7C09),
        (entry.into(), 0xB069, 0x2C29),
        (PartyMatchJoinRequest { number: 1 }.into(), 0xB06D, 0x2C29),
        (war.into(), 0xB110, 0x4C7A),
    ];
    assert_eq!(world.suit_barred(first[0].1), Some(0x18A2));
    assert_eq!(world.suit_barred(cast[4].1), None);
    for (request, opcode, code) in asked {
        for ((session, _), barred) in [(first[0], true), (cast[4], false)] {
            frames(&mut world, session);
            send(&mut world, session, request.clone());
            let told = frames(&mut world, session).contains(&(opcode, refusal(code)));
            assert_eq!(told, barred, "{opcode:#06X} in the arena: {barred}");
        }
    }
}

#[test]
fn a_party_is_for_one_team() {
    let (mut world, [first, second]) = two_against_two();
    let (ada, _) = first[0];
    let (bela, friend) = first[1];
    let (carl, unique_id) = second[0];
    let setup = PartySetup::EXP_SHARED;
    let is_asked = |world: &mut World, session| opcodes(&frames(world, session)).contains(&0x3080);

    send(&mut world, ada, PartyCreationRequest { unique_id, setup });
    assert!(frames(&mut world, ada).contains(&(0xB060, refusal(0x2C28))));
    assert!(!is_asked(&mut world, carl));

    found_party(&mut world, &first, setup);
    assert!(is_asked(&mut world, bela));
    assert_eq!(world.comrades(friend).len(), 2);
    send(&mut world, ada, PartyInviteRequest { unique_id });
    assert!(frames(&mut world, ada).contains(&(0xB062, refusal(0x2C28))));
    assert!(!is_asked(&mut world, carl));
}

/// By a scroll one still goes back to where one fell before.
#[test]
fn a_fall_in_the_arena_is_not_kept() {
    let (mut world, [first, second]) = two_against_two();
    let foe = second[0].1;
    let before = Some(Position::at(REGION, 980.0, 0.0, 1419.0));
    own(&mut world, foe).died_at = before;
    seconds(&mut world, 15);
    kills(&mut world, first[0].0, foe);
    assert_eq!(own(&mut world, foe).died_at, before);
}

/// Who began to put a cape on before the round wears it there. By the red ones nobody would be a
/// foe of another, and by the yellow ones everybody.
#[test]
fn the_team_goes_before_the_cape() {
    for cape in [Cape::Red, Cape::Yellow] {
        let cape = cape as u8;
        let (mut world, cast) = town(4);
        let kind = ArenaKind::Random;
        round(&mut world, kind, &cast, &[]);
        assert!(hurry(&mut world, kind));
        seconds(&mut world, 55);
        for (session, _) in &cast {
            send(&mut world, *session, CapeRequest { cape });
        }
        seconds(&mut world, 6);
        let teams = arrivals(&mut world, &cast);
        seconds(&mut world, 15);
        let [[a, friend], [foe, _]] = teams.map(|team| [0, 1].map(|at| team[at].1));
        assert!([a, friend, foe].iter().all(|&uid| wears_cape(&world, uid)));
        assert!(!world.foes(a, friend));
        assert!(world.foes(a, foe));
    }
}
