//! A click on an NPC in-process: its selection, a talk and its end.

use packets::agent::ingame::{LogoutRequest, LOGOUT_MODE_EXIT};
use packets::agent::job::{Job, JobProgress};
use packets::agent::prelude::{CloseTalkRequest, SelectEntityRequest, TalkRequest};
use packets::agent::quest::{TalkMenu, TalkMenuAnswer};
use packets::Packet;

use super::{npc, npc_row, open_store, FORTRESS};
use crate::features::combat::api::kill;
use crate::features::jobs::has_job;
use crate::features::testing::transport::{add_suits, SUITS};
use crate::features::testing::{character, frames, opcodes, send, shard, steps, teleport, wire};
use crate::outfit::SUIT_SLOT;
use crate::placed::options;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::Item;
use crate::talk::{partner, say, Entry};
use crate::world::World;

/// The smith of Jangan by the hero, a warehouse one square east, and an NPC
/// two squares east, out of its sight (`npcpos.txt`).
const NPCPOS: &str = "2003\t25000\t332.73001\t0.0\t1406.7\r\n\
                      2013\t25000\t900.0\t-32.43\t1400.0\r\n\
                      2028\t25000\t1100.0\t0.0\t1400.0\r\n";

/// The three of them, of whom the smith has a store.
fn refdata() -> RefData {
    let mut refdata = RefData::default();
    for (id, name, fortress) in [
        (2003, "NPC_CH_SMITH", "FORTRESS_JANGAN"),
        (2013, "NPC_CH_WAREHOUSE_M", "xxx"),
        (2028, "NPC_CH_ISLAM", "xxx"),
    ] {
        let row = npc_row(id, name, fortress);
        refdata.add_characters(&row).unwrap();
    }
    open_store(&mut refdata, "NPC_CH_SMITH");
    refdata.add_npcs(NPCPOS).unwrap();
    refdata
}

/// The smith (a Jangan fortress NPC) and the warehouse, selected, talked to
/// and closed: the selection carries the options and, for the smith only,
/// the fortress's two bytes. There is nothing to talk about with the smith, so 02
/// is not among his. A talk is refused with the vSRO server's codes: 5
/// about an option the NPC does not offer, 4 with one too far away, and 0 with
/// one the client was not shown.
#[test]
fn an_npc_is_selected_talked_to_and_closed() {
    let mut refdata = refdata();
    refdata.add_fortresses(FORTRESS).unwrap();
    let hero = character("Hero", 350.0, 1419.0);
    let (mut world, cast) = shard(refdata, |_| {}, vec![hero]);
    let (s, _) = cast[0];
    let [smith, warehouse, far] = [2003, 2013, 2028].map(|ref_id| npc(&world, ref_id));
    let mut ask = |packet: Packet| {
        send(&mut world, s, packet);
        frames(&mut world, s)
    };
    let select = |unique_id| SelectEntityRequest { unique_id }.into();
    let talk = |unique_id, talk_flag| {
        TalkRequest {
            unique_id,
            talk_flag,
        }
        .into()
    };
    let selected = |uid: u32, tail: &[u8]| (0xB045, [&[1], &uid.to_le_bytes()[..], tail].concat());
    assert_eq!(
        ask(select(smith)),
        [selected(smith, &[0, 3, 1, 4, 0x20, 0, 0, 0])]
    );
    assert_eq!(
        ask(select(warehouse)),
        [selected(warehouse, &[0, 3, 1, 3, 0x23, 0])]
    );
    let refused = |code| (0xB046, vec![2, code, 0]);
    assert_eq!(ask(talk(smith, 3)), [refused(5)]);
    assert_eq!(ask(talk(warehouse, 1)), [refused(4)]);
    assert_eq!(ask(talk(far, 1)), [refused(0)]);
    assert_eq!(ask(talk(smith, 1)), [(0xB046, vec![0x01, 0x01])]);
    let close = CloseTalkRequest { unique_id: smith };
    assert_eq!(ask(close.into()), [(0xB04B, vec![0x01])]);
}

/// A player that the client was shown is selected, and so is oneself, which is answered
/// with the header alone; one in the far west of the region, whom it was not shown, is
/// not.
#[test]
fn a_player_is_selected() {
    let heroes = [("Ada", 1100.0), ("Bela", 1110.0), ("Cem", 350.0)];
    let heroes = heroes.map(|(name, x)| character(name, x, 1419.0));
    let (mut world, cast) = shard(refdata(), |_| {}, heroes.to_vec());
    let [(ada, own), (_, bela), (_, cem)] = cast[..] else {
        panic!("three came into the game");
    };
    let mut selected = |unique_id: u32| {
        send(&mut world, ada, SelectEntityRequest { unique_id });
        let told = frames(&mut world, ada);
        assert_eq!(world.selected(ada) == Some(unique_id), told[0].1[0] == 1);
        told
    };
    for (uid, tail) in [(bela, &[1, 5, 4][..]), (own, &[][..])] {
        let answer = [&[1], &uid.to_le_bytes()[..], tail].concat();
        assert_eq!(selected(uid), [(0xB045, answer)]);
    }
    assert_eq!(selected(cem), [(0xB045, vec![2, 3, 0])]);
}

/// A player says which job it wears the suit of, and how far it came in that: one that has
/// the job and wears no suit says nothing of it.
#[test]
fn a_player_in_a_suit_says_its_job() {
    let mut refdata = refdata();
    add_suits(&mut refdata);
    let heroes = [("Ada", 1100.0), ("Bela", 1110.0)];
    let heroes = heroes.map(|(name, x)| character(name, x, 1419.0));
    let (mut world, cast) = shard(refdata, |_| {}, heroes.to_vec());
    let [(ada, _), (_, bela)] = cast[..] else {
        panic!("two came into the game");
    };
    let progress = JobProgress {
        level: 7,
        experience: 0,
    };
    has_job(&mut world, bela, Job::Thief, progress);
    let selected = |world: &mut World, tail: &[u8]| {
        send(world, ada, SelectEntityRequest { unique_id: bela });
        let answer = [&[1], &bela.to_le_bytes()[..], tail].concat();
        assert_eq!(frames(world, ada), [(0xB045, answer)]);
    };
    selected(&mut world, &[1, 5, 4]);
    let suit = vec![Item::one(SUIT_SLOT, SUITS[1])];
    world.player_mut(bela).unwrap().character.equipment = suit;
    selected(&mut world, &[1, 5, 2, 7]);
}

/// What an NPC offers goes by its code name and its store, in every town alike.
#[test]
fn an_npc_offers_its_trade_in_every_town() {
    for (name, has_store, offered) in [
        ("NPC_WC_SMITH", true, &[0x01, 0x04, 0x20][..]),
        ("NPC_KT_ARMOR_SILSAMO", false, &[0x04]),
        ("NPC_CA_POTION", true, &[0x01, 0x02]),
        ("NPC_EU_WAREHOUSE", false, &[0x01, 0x03, 0x23]),
        ("NPC_SD_M_AREA_HORSE", false, &[0x01, 0x0B]),
        ("NPC_SD_T_AREA_GUILD2", false, &[0x01, 0x0F]),
        ("NPC_WC_GENARAL_SP", false, &[]),
        ("NPC_CH_FORTRESS_SMITH1", false, &[0x04, 0x1A]),
        ("NPC_WC_SPECIAL", true, &[0x01, 0x0C]),
        ("NPC_TD_THIEF_BUY", true, &[0x01, 0x0C, 0x0D]),
    ] {
        let mut refdata = RefData::default();
        refdata.add_characters(&npc_row(1, name, "xxx")).unwrap();
        if has_store {
            open_store(&mut refdata, name);
        }
        assert_eq!(options(&refdata, 1), offered, "{name}");
    }
}

/// An NPC offers to talk, with 02, to a character that some module has a topic
/// for, and to no other. It lists the topics in the step after its answer. The
/// chosen one goes to its module, and a number that is no entry ends the talk.
#[test]
fn an_npc_talks_about_the_topics_of_the_modules() {
    fn tell(world: &mut World, uid: u32, about: u32) {
        say(world, uid, format!("TOLD_{about}"), Vec::new());
    }
    let topics = |r: &mut Registrar| {
        r.topics(
            |world, uid, _| match world.player(uid).unwrap().character.id {
                1 => vec![Entry::new("A", tell, 7), Entry::new("B", tell, 8)],
                _ => Vec::new(),
            },
        );
    };
    let heroes = ["Ada", "Bela"].map(|name| character(name, 350.0, 1419.0));
    let (mut world, cast) = shard(refdata(), topics, heroes.to_vec());
    let [(ada, _), (bela, _)] = cast[..] else {
        panic!("two came into the game");
    };
    let smith = npc(&world, 2003);
    let mut ask = |session, packet: Packet| {
        send(&mut world, session, packet);
        let answer = frames(&mut world, session);
        steps(&mut world, 1);
        (answer, frames(&mut world, session))
    };
    let select = || Packet::from(SelectEntityRequest { unique_id: smith });
    let talk = || {
        Packet::from(TalkRequest {
            unique_id: smith,
            talk_flag: 2,
        })
    };
    let answer = |answer| Packet::from(TalkMenuAnswer { answer });
    let menu = |text: &str, entries: &[&str]| {
        wire(TalkMenu::List {
            text: text.to_owned(),
            entries: entries.iter().map(|&key| key.to_owned()).collect(),
        })
    };
    let options = |frames: &[(u16, Vec<u8>)]| frames[0].1[6..].to_vec();

    assert_eq!(options(&ask(bela, select()).0), [3, 1, 4, 0x20, 0]);
    assert_eq!(ask(bela, talk()), (vec![(0xB046, vec![2, 5, 0])], vec![]));

    assert_eq!(options(&ask(ada, select()).0), [4, 1, 2, 4, 0x20, 0]);
    let topics = menu("SN_NPC_CH_SMITH_QS", &["A", "B"]);
    let agreed = (vec![(0xB046, vec![1, 2])], vec![topics]);
    assert_eq!(ask(ada, talk()), agreed);
    assert_eq!(ask(ada, answer(4)), (vec![(0xB04B, vec![1])], vec![]));
    assert_eq!(ask(ada, talk()), agreed);
    assert_eq!(ask(ada, answer(6)), (vec![menu("TOLD_8", &[])], vec![]));
}

/// A talk lasts until its client closes it, or until the character leaves for
/// another place.
#[test]
fn a_talk_ends_with_its_close_or_a_teleport() {
    let hero = character("Hero", 350.0, 1419.0);
    let (mut world, cast) = shard(refdata(), |_| {}, vec![hero]);
    let (s, uid) = cast[0];
    let smith = npc(&world, 2003);
    let talk = TalkRequest {
        unique_id: smith,
        talk_flag: 1,
    };
    send(&mut world, s, talk.clone());
    assert_eq!(partner(&world, uid), Some(smith));
    send(&mut world, s, CloseTalkRequest { unique_id: smith });
    assert_eq!(partner(&world, uid), None);
    send(&mut world, s, talk);
    let again = teleport(&mut world, s, 969.0, 1419.0);
    assert_eq!(partner(&world, uid), None);
    assert_eq!(partner(&world, again), None);
}

/// A death ends an open menu, and the client is told (0xB04B `01`)
/// [F OpenVSRO, e404152d5]. A wish to log out does not end it.
#[test]
fn a_death_ends_a_menu_and_a_wish_to_log_out_does_not() {
    let hero = character("Hero", 350.0, 1419.0);
    let (mut world, cast) = shard(refdata(), |_| {}, vec![hero]);
    let (s, uid) = cast[0];
    let smith = npc(&world, 2003);
    let talk = TalkRequest {
        unique_id: smith,
        talk_flag: 1,
    };
    send(&mut world, s, talk);
    let mode = LOGOUT_MODE_EXIT;
    send(&mut world, s, LogoutRequest { mode });
    assert_eq!(opcodes(&frames(&mut world, s)), [0xB046, 0xB005]);
    assert_eq!(partner(&world, uid), Some(smith));
    assert!(kill(&mut world, uid));
    assert!(frames(&mut world, s).contains(&(0xB04B, vec![1])));
    assert_eq!(partner(&world, uid), None);
}

/// An open menu refuses every other talk with 0x1C0B until its close. A client
/// closes first: none of 37 captured talks began before the last one had ended
/// [V capture, peer vSRO].
#[test]
fn a_menu_refuses_another_talk_until_its_close() {
    let hero = character("Hero", 350.0, 1419.0);
    let (mut world, cast) = shard(refdata(), |_| {}, vec![hero]);
    let (s, unique_id) = (cast[0].0, npc(&world, 2003));
    let mut ask = |packet: Packet| {
        send(&mut world, s, packet);
        frames(&mut world, s)
    };
    let talk = TalkRequest {
        unique_id,
        talk_flag: 1,
    };
    let agreed = [(0xB046, vec![1, 1])];
    assert_eq!(ask(talk.clone().into()), agreed);
    assert_eq!(ask(talk.clone().into()), [(0xB046, vec![2, 0x0B, 0x1C])]);
    ask(CloseTalkRequest { unique_id }.into());
    assert_eq!(ask(talk.into()), agreed);
}

/// How the vSRO server answers a close (0x704B, 73 of 74 answers): a menu that
/// closes leaves the selection before it, which the next close ends; a talk
/// (option 2) takes the selection along. With nothing left it is 0x1C0D.
#[test]
fn a_close_ends_the_menu_and_then_the_selection() {
    let hero = character("Hero", 350.0, 1419.0);
    let (mut world, cast) = shard(refdata(), |_| {}, vec![hero]);
    let (s, unique_id) = (cast[0].0, npc(&world, 2003));
    let mut closes = |option| {
        send(&mut world, s, SelectEntityRequest { unique_id });
        if let Some(talk_flag) = option {
            let talk = TalkRequest {
                unique_id,
                talk_flag,
            };
            send(&mut world, s, talk);
        }
        frames(&mut world, s);
        [(); 3].map(|()| {
            send(&mut world, s, CloseTalkRequest { unique_id });
            frames(&mut world, s).remove(0).1
        })
    };
    let (done, nothing) = (vec![1], vec![2, 0x0D, 0x1C]);
    let once = [done.clone(), nothing.clone(), nothing.clone()];
    assert_eq!(closes(Some(1)), [done.clone(), done, nothing]);
    assert_eq!(closes(Some(2)), once);
    assert_eq!(closes(None), once);
}
