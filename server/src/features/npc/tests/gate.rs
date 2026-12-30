//! Gate buildings in-process: they stand where `teleportbuilding.txt` places
//! them, answer a selection, a talk and a close as the vSRO server answered at
//! the Jangan gate, offer the services of their teleporter's row, teleport
//! within 320, and a town gate becomes a character's return point (0x7059).

use bytes::Bytes;
use packets::agent::ingame::{
    GetUpRequest, TeleportRecallRequest, TeleportRequest, TeleportResponse,
};
use packets::agent::prelude::{
    CloseTalkRequest, MovementRequest, SelectEntityRequest, TalkRequest,
};
use packets::Packet;

use super::{building, made, made_gate, opened_gate, FORTRESS, OPENED_GATE, WAYS};
use crate::features::combat::api::kill;
use crate::features::murder::testing::guilty;
use crate::features::testing::{character, empty_shard, frames, loading, model_row, send, wire};
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::{Character, Position};
use crate::world::{SessionId, World};

/// Jangan's and Donwhang's gates, `GATE_TD`, the Roc's mountain gate and its
/// front gate (`teleportdata.txt:1-2,8,154,157`); the links between the first
/// two, 5000 gold each way, and the mountain gate's (`teleportlink.txt:1-2,204`).
const TELEPORTERS: &str = "1\t1\tGATE_CH\t2094\tSN_ZONE_22001\t25000\t969\t0\t1369\t150\t1\t0\t1\n\
                           1\t2\tGATE_WC\t2095\tSN_ZONE_22002\t26265\t957\t-80\t1508\t200\t1\t0\t1\n\
                           1\t8\tGATE_TD\t2197\tSN_ZONE_25022\t24758\t760\t-28\t900\t80\t0\t1\t1\n\
                           1\t160\tGATE_RC_MOUNTAIN_GATE\t24296\tSN_ZONE_24013\t23406\t1382\t4056\t1558\t300\t0\t0\t1\n\
                           1\t163\tGATE_RC_ROC_FRONT_GATE\t24297\t25792\t25792\t1013\t0\t423\t200\t0\t0\t1\n";
const LINKS: &str = "1\t1\t2\t5000\t0\t0\t0\t2\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\n\
                     1\t2\t1\t5000\t0\t0\t0\t2\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\n\
                     1\t160\t162\t0\t0\t0\t0\t4\t23973\t0\t5\t23973\t0\t1\t80\t102\t6\t0\t0\t0\t0\t0\n";

/// The smith of Jangan (`npcpos.txt`), an NPC placed before the buildings.
const NPCPOS: &str = "2003\t25000\t332.73001\t0.0\t1406.7\r\n";

const JANGAN_GATE: u32 = 2094;
/// `STORE_TOMB_GATE_IN` (`teleportbuilding.txt`), one of the four gates whose
/// selection the original client reads with more fields.
const TOMB_GATE: u32 = 27744;
/// `STORE_TD_GATE`, whose point offers 9 and owns no link.
const TD_GATE: u32 = 2197;
/// `STORE_ROC_FRONT_GATE`, whose point offers nothing.
const ROC_GATE: u32 = 24297;
/// `STORE_RC_TAHOMET_GATE`, the Roc's mountain gate, whose point owns a link.
const MOUNTAIN_GATE: u32 = 24296;

/// Hero, level 30 with 10000 gold, at `(x, z)` in Jangan's region.
fn hero(x: f32, z: f32) -> Character {
    Character {
        level: 30,
        max_level: 30,
        gold: 10000,
        ..character("Hero", x, z)
    }
}

/// By Donwhang's gate, 292 from it.
fn by_donwhang() -> Character {
    let position = Position::at(26521, 962.0, -35.0, 300.0);
    Character {
        position,
        ..hero(0.0, 0.0)
    }
}

/// By the tomb's gate, 100 from it, one region east of Jangan's.
fn by_the_tomb() -> Character {
    let position = Position::at(25001, 100.0, 0.0, 1400.0);
    Character {
        position,
        ..hero(0.0, 0.0)
    }
}

/// `hero` in the game, in a world of five gates, the smith and the player
/// model 1907; the entry's frames are handed back, the rest dropped. Fortress
/// Jangan is listed and Donwhang's is not, as in the user's data.
fn entered(hero: Character) -> (World, SessionId, u32, Vec<(u16, Vec<u8>)>) {
    entered_with(hero, |_| {})
}

/// The same with what `extra` registers.
fn entered_with(
    hero: Character,
    extra: impl FnOnce(&mut Registrar),
) -> (World, SessionId, u32, Vec<(u16, Vec<u8>)>) {
    let mut refdata = RefData::default();
    refdata
        .add_characters(&model_row(2003, [1, 2, 2], [0, 0]))
        .unwrap();
    refdata.add_npcs(NPCPOS).unwrap();
    // The tomb's gate, `STORE_TD_GATE` and the Roc's two gates stand together
    // here, one region east.
    let buildings = [
        building(
            TOMB_GATE,
            "STORE_TOMB_GATE_IN",
            ["25001", "100", "0", "1300"],
            "xxx",
        ),
        building(
            TD_GATE,
            "STORE_TD_GATE",
            ["25001", "300", "0", "1300"],
            "xxx",
        ),
        building(
            ROC_GATE,
            "STORE_ROC_FRONT_GATE",
            ["25001", "100", "0", "1500"],
            "xxx",
        ),
        building(
            MOUNTAIN_GATE,
            "STORE_RC_TAHOMET_GATE",
            ["25001", "300", "0", "1500"],
            "xxx",
        ),
        building(OPENED_GATE, "INS_QUEST_TELEPORT", ["0"; 4], "xxx"),
        building(
            JANGAN_GATE,
            "STORE_CH_GATE",
            ["25000", "1254", "-6", "1374"],
            "FORTRESS_JANGAN",
        ),
        building(
            2095,
            "STORE_WC_GATE",
            ["26521", "962", "-35", "8"],
            "FORTRESS_DONWHANG",
        ),
    ];
    refdata
        .add_teleports([TELEPORTERS, LINKS, &buildings.join("\n")])
        .unwrap();
    refdata.add_fortresses(FORTRESS).unwrap();
    let mut world = empty_shard(refdata, extra, vec![hero]);
    let s = loading(&mut world, "Hero");
    frames(&mut world, s);
    world.receive(s, 0x3012, Bytes::new());
    let entry = frames(&mut world, s);
    world.take_events();
    let uid = world.uid(s).expect("Hero is in the game");
    (world, s, uid, entry)
}

fn gate(world: &World, ref_id: u32) -> u32 {
    world.gates().find(|(_, g)| g.ref_id == ref_id).unwrap().0
}

/// The Jangan gate's spawn record: the 36 bytes of the vSRO server's 20
/// records (`packet_dump/0x3019.log`), its uid aside.
fn jangan_record(uid: u32) -> Vec<u8> {
    [
        &JANGAN_GATE.to_le_bytes()[..],
        &uid.to_le_bytes(),
        &[0xa8, 0x61],
        &[
            0x00, 0xc0, 0x9c, 0x44, 0x00, 0x00, 0xc0, 0xc0, 0x00, 0xc0, 0xab, 0x44,
        ],
        &[0x00, 0x00],
        &[1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0],
    ]
    .concat()
}

/// Whether a spawn group in `frames` carries the Jangan gate's record.
fn shows_jangan(frames: &[(u16, Vec<u8>)], uid: u32) -> bool {
    let record = jangan_record(uid);
    let groups = frames.iter().filter(|f| f.0 == 0x3019);
    groups
        .into_iter()
        .any(|g| g.1.windows(36).any(|w| w == record))
}

/// The uids the despawn groups in `frames` name (0x3017 kind 2, then 0x3019
/// of uids).
fn hidden(frames: &[(u16, Vec<u8>)]) -> Vec<u32> {
    let mut uids = Vec::new();
    for pair in frames.windows(2) {
        if pair[0].0 == 0x3017 && pair[0].1[0] == 2 && pair[1].0 == 0x3019 {
            let records = pair[1].1.chunks(4);
            uids.extend(records.map(|r| u32::from_le_bytes(r.try_into().unwrap())));
        }
    }
    uids.sort_unstable();
    uids
}

/// The two buildings stand where their rows place them, by ref id after the
/// smith of `npcpos.txt`. A character by Jangan's gate is shown it in its
/// entry group.
#[test]
fn a_gate_building_stands_where_its_row_places_it() {
    let (world, _, _, entry) = entered(hero(1000.0, 1300.0));
    let smith = world.npcs().next().unwrap().0;
    let (jangan, donwhang) = (gate(&world, JANGAN_GATE), gate(&world, 2095));
    assert_eq!((jangan, donwhang), (smith + 1, smith + 2));
    let at = world.gate(donwhang).unwrap().position;
    assert_eq!((at.region, at.x, at.y, at.z), (26521, 962.0, -35.0, 8.0));
    assert!(shows_jangan(&entry, jangan), "{entry:02x?}");
}

/// Three squares east the Jangan gate goes out of sight with the smith; one
/// square back it comes into sight again.
#[test]
fn a_gate_building_goes_out_of_sight_and_comes_back() {
    let (mut world, s, hero, _) = entered(hero(800.0, 1300.0));
    let smith = world.npcs().next().unwrap().0;
    let jangan = gate(&world, JANGAN_GATE);
    let mut walk = |x| {
        let to = MovementRequest::ToLocation {
            region: 25000,
            x,
            y: 0,
            z: 1300,
        };
        send(&mut world, s, Packet::MovementRequest(to));
        while world.player(hero).unwrap().walk.is_some() {
            world.step();
        }
        frames(&mut world, s)
    };
    assert_eq!(hidden(&walk(1650)), [smith, jangan]);
    assert!(shows_jangan(&walk(1300), jangan));
}

/// Selecting the Jangan gate answers `01 <uid> 02 07 08 0000`, as the vSRO
/// server did 11 of 11 times: 7 from its row, 8 for its link. Donwhang's gate,
/// whose fortress is not listed, is answered without the two bytes.
#[test]
fn selecting_a_gate_answers_its_options() {
    for (character, building, fortress) in [
        (hero(1000.0, 1300.0), JANGAN_GATE, &[0u8, 0][..]),
        (by_donwhang(), 2095, &[][..]),
    ] {
        let (mut world, s, _, _) = entered(character);
        let uid = gate(&world, building);
        send(
            &mut world,
            s,
            Packet::SelectEntityRequest(SelectEntityRequest { unique_id: uid }),
        );
        let answer = [&[1][..], &uid.to_le_bytes(), &[2, 7, 8], fortress].concat();
        assert_eq!(frames(&mut world, s), [(0xB045, answer)]);
    }
}

/// A building offers the services its teleporter's row gives it, as the
/// original writes them [V original server]: `STORE_TD_GATE` 9, the Roc's
/// front gate, whose point owns no link, none, and its mountain gate none
/// either, though its point owns a link: for 8 the original wants a
/// BindInteractionMask of 1, and this point's is 0
/// [V Shard, _RefTeleport.BindInteractionMask].
#[test]
fn a_gates_options_come_from_its_teleporter() {
    let (mut world, s, _, _) = entered(by_the_tomb());
    for (building, offered) in [
        (TD_GATE, &[1u8, 9][..]),
        (ROC_GATE, &[0][..]),
        (MOUNTAIN_GATE, &[0][..]),
    ] {
        let uid = gate(&world, building);
        send(
            &mut world,
            s,
            Packet::SelectEntityRequest(SelectEntityRequest { unique_id: uid }),
        );
        let answer = [&[1][..], &uid.to_le_bytes(), offered].concat();
        assert_eq!(frames(&mut world, s), [(0xB045, answer)]);
    }
}

/// 0x705A wants a teleport service of a building as of an NPC, once it is in
/// reach [V original server]: the Roc's front gate, which offers none,
/// refuses kind 1 with 3, and `STORE_TD_GATE`, which offers 9, takes it.
#[test]
fn a_gate_without_a_teleport_service_refuses_with_3() {
    let (mut world, s, _, _) = entered(by_the_tomb());
    let mut ask = |building| {
        let request = TeleportRequest {
            npc_unique_id: gate(&world, building),
            kind: 1,
            destination_id: None,
            extra: None,
        };
        send(&mut world, s, Packet::TeleportRequest(request));
        frames(&mut world, s)
    };
    let answer = |code| wire(Packet::TeleportResponse(TeleportResponse::Status { code }));
    assert_eq!(ask(ROC_GATE), [answer(3)]);
    assert_eq!(ask(TD_GATE)[0], answer(1));
}

/// The tomb's gate, selected, is not answered: what the original client reads
/// for it is [U].
#[test]
fn a_gate_of_the_four_read_further_is_not_answered() {
    let (mut world, s, _, _) = entered(by_the_tomb());
    let tomb = gate(&world, TOMB_GATE);
    let select = SelectEntityRequest { unique_id: tomb };
    send(&mut world, s, Packet::SelectEntityRequest(select));
    assert_eq!(frames(&mut world, s), []);
}

/// By Jangan's gate, one that Hero opened to the first room of the Forgotten World.
fn opened(world: &mut World) -> u32 {
    let to = Position::at(32484, 1063.5, -693.9, 1125.0);
    opened_gate(world, "Hero", Position::at(25000, 1000.0, 0.0, 1310.0), to)
}

/// A gate that a character opened is shown alone (0x3015) to whoever sees its place, with
/// that one's name and the item, and is taken back (0x3016) when it goes.
/// Witness: [F OpenVSRO, e404152d5] alone.
#[test]
fn an_opened_gate_comes_and_goes() {
    let (mut world, s, _, _) = entered(hero(1000.0, 1300.0));
    let gate = opened(&mut world);
    let shown = frames(&mut world, s);
    let whose = [&[1, 6, 4, 0][..], b"Hero", &35883u32.to_le_bytes(), &[1]].concat();
    assert_eq!((shown.len(), shown[0].0), (1, 0x3015));
    assert!(shown[0].1.ends_with(&whose), "{:02x?}", shown[0].1);
    world.remove_gate(gate);
    let gone = (0x3016, gate.to_le_bytes().to_vec());
    assert_eq!(frames(&mut world, s), [gone]);
}

/// It offers 0x1C and says where it leads: to one place, by its region and three whole
/// numbers.
/// Witness: [F OpenVSRO, e404152d5] alone, its server and its client.
#[test]
fn selecting_an_opened_gate_tells_where_it_leads() {
    let (mut world, s, _, _) = entered(hero(1000.0, 1300.0));
    let unique_id = opened(&mut world);
    frames(&mut world, s);
    let select = SelectEntityRequest { unique_id };
    send(&mut world, s, Packet::SelectEntityRequest(select));
    let mut answer = [&[1][..], &unique_id.to_le_bytes(), &[1, 0x1C, 1, 2]].concat();
    answer.extend(32484u16.to_le_bytes());
    answer.extend([1063i32, -693, 1125].iter().flat_map(|n| n.to_le_bytes()));
    assert_eq!(frames(&mut world, s), [(0xB045, answer)]);
}

/// A gate that a module put up offers 0x1C and the places that the module says, each by its
/// region and three whole numbers, to whoever selects it.
/// Witness: [F OpenVSRO, e404152d5] alone, its server and its client.
#[test]
fn selecting_a_gate_of_a_module_tells_where_it_leads() {
    let (mut world, s, _, _) = entered_with(hero(1000.0, 1300.0), |r| r.passage(made));
    let unique_id = made_gate(&mut world, Position::at(25000, 1000.0, 0.0, 1310.0));
    frames(&mut world, s);
    let select = SelectEntityRequest { unique_id };
    send(&mut world, s, Packet::SelectEntityRequest(select));
    let mut answer = [&[1][..], &unique_id.to_le_bytes(), &[1, 0x1C, 2]].concat();
    for to in WAYS {
        answer.push(2);
        answer.extend(to.region.to_le_bytes());
        answer.extend(
            [to.x, to.y, to.z]
                .iter()
                .flat_map(|n| (*n as i32).to_le_bytes()),
        );
    }
    assert_eq!(frames(&mut world, s), [(0xB045, answer)]);
}

/// A talk at the gate is refused with 3 and its close answered 0x1C0D, as the
/// vSRO server answered (4 of 4, and 6 of 8; before the other two an NPC was
/// selected).
#[test]
fn a_gate_refuses_a_talk_with_3() {
    let (mut world, s, _, _) = entered(hero(1000.0, 1300.0));
    let jangan = gate(&world, JANGAN_GATE);
    for option in [1, 8] {
        let talk = TalkRequest {
            unique_id: jangan,
            talk_flag: option,
        };
        send(&mut world, s, Packet::TalkRequest(talk));
        assert_eq!(frames(&mut world, s), [(0xB046, vec![2, 3, 0])]);
    }
    send(
        &mut world,
        s,
        Packet::CloseTalkRequest(CloseTalkRequest { unique_id: jangan }),
    );
    assert_eq!(frames(&mut world, s), [(0xB04B, vec![2, 0x0D, 0x1C])]);
}

/// The Jangan gate teleports to Donwhang's for its link's 5000 from 310
/// away, and refuses with 4 from 330 [V original server]. It takes no murderer
/// [F OpenVSRO, e404152d5].
#[test]
fn a_gate_teleports_within_320() {
    let ask = |z: f32, points: u32| {
        let (mut world, s, _, _) = entered(hero(1254.0, z));
        let uid = world.uid(s).unwrap();
        guilty(&mut world, uid, points);
        frames(&mut world, s);
        let request = TeleportRequest {
            npc_unique_id: gate(&world, JANGAN_GATE),
            kind: 2,
            destination_id: Some(2),
            extra: None,
        };
        send(&mut world, s, Packet::TeleportRequest(request));
        frames(&mut world, s)
    };
    let accepted = wire(Packet::TeleportResponse(TeleportResponse::Status {
        code: 1,
    }));
    let near = ask(1374.0 - 310.0, 0);
    assert_eq!(near[0], accepted);
    assert_eq!(
        near.last().unwrap(),
        &(0x34B5, 26265u16.to_le_bytes().to_vec())
    );
    let refused = |code| {
        let status = TeleportResponse::Status { code };
        wire(Packet::TeleportResponse(status))
    };
    assert_eq!(ask(1374.0 - 330.0, 0), [refused(4)]);
    assert_eq!(ask(1374.0 - 310.0, 1), [refused(0x1C16)]);
}

/// The frames a 0x7059 for `building` brings.
fn designate(world: &mut World, session: SessionId, building: u32) -> Vec<(u16, Vec<u8>)> {
    let request = TeleportRecallRequest {
        teleport_unique_id: building,
    };
    send(world, session, Packet::TeleportRecallRequest(request));
    frames(world, session)
}

/// A character that designates Donwhang's gate is answered `01`; kind 1 and
/// the death window then take it to Donwhang (region 26265), not to Jangan
/// [V original server].
#[test]
fn a_designated_gate_is_where_the_character_returns() {
    for dies in [false, true] {
        let (mut world, s, hero, _) = entered(by_donwhang());
        let donwhang = gate(&world, 2095);
        assert_eq!(designate(&mut world, s, donwhang), [(0xB059, vec![1])]);
        if dies {
            kill(&mut world, hero);
            let get_up = GetUpRequest {
                option: GetUpRequest::RETURN_TO_TOWN,
            };
            send(&mut world, s, Packet::GetUpRequest(get_up));
        } else {
            let request = TeleportRequest {
                npc_unique_id: donwhang,
                kind: 1,
                destination_id: None,
                extra: None,
            };
            send(&mut world, s, Packet::TeleportRequest(request));
        }
        assert_eq!(
            frames(&mut world, s).last().unwrap(),
            &(0x34B5, 26265u16.to_le_bytes().to_vec())
        );
    }
}

/// 0x7059 is refused as the original refuses it [V original server]: 0 for
/// an id that names nothing, 3 for the smith, 4 for the Jangan gate from 330
/// away, and 3 for a building without service 7: `STORE_TD_GATE`, whose
/// point offers 9, and the tomb's gate, which owns no point here. The Jangan
/// gate from 310 away is taken.
#[test]
fn designating_wants_a_gate_building_in_reach() {
    let refused = |code: u16| vec![(0xB059, [&[2][..], &code.to_le_bytes()].concat())];
    let (mut world, s, _, _) = entered(hero(1254.0, 1374.0 - 330.0));
    let smith = world.npcs().next().unwrap().0;
    let jangan = gate(&world, JANGAN_GATE);
    assert_eq!(designate(&mut world, s, 0xDEAD_BEEF), refused(0));
    assert_eq!(designate(&mut world, s, smith), refused(3));
    assert_eq!(designate(&mut world, s, jangan), refused(4));

    let (mut world, s, _, _) = entered(hero(1254.0, 1374.0 - 310.0));
    let jangan = gate(&world, JANGAN_GATE);
    assert_eq!(designate(&mut world, s, jangan), [(0xB059, vec![1])]);

    let (mut world, s, hero, _) = entered(by_the_tomb());
    for building in [TD_GATE, TOMB_GATE] {
        let uid = gate(&world, building);
        assert_eq!(designate(&mut world, s, uid), refused(3));
    }
    assert_eq!(world.player(hero).unwrap().character.return_point, 2094);
}
