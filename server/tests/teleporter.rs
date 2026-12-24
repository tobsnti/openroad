//! The NPC teleporter in-process (0x705A): the original's checks and codes
//! [V original server], and a teleport for a fee.

use std::sync::Arc;

use bytes::Bytes;
use packets::agent::ingame::{
    CharacterPointsUpdate, TeleportRecallRequest, TeleportRequest, TeleportResponse,
};
use packets::agent::prelude::{AgentLoginRequest, CharacterJoinRequest, SelectEntityRequest};
use packets::Packet;
use server::refdata::RefData;
use server::store::{login, Character, MemoryStore, Position, Store};
use server::world::{Event, Phase, Reason, SessionId, World};

/// The user's teleporters (`teleportdata.txt:1,3,4,36-38`): Jangan's gate,
/// the two ferries and three of Jangan's town soldiers.
const TELEPORTERS: &str = "1\t1\tGATE_CH\t2094\tSN_ZONE_22001\t25000\t969\t0\t1369\t150\t1\t0\t1\n\
     1\t3\tGATE_NPC_CH_FERRY\t2011\tSN_ZONE_21002\t24993\t560\t140\t1460\t200\t0\t0\t1\n\
     1\t4\tGATE_NPC_WC_FERRY\t2056\tSN_ZONE_21004\t25761\t636\t160\t1482\t200\t0\t0\t1\n\
     1\t42\tGATE_NPC_CH_SOLDIER_EM1\t2031\tSN_ZONE_13002\t25000\t976\t-6\t1834\t60\t0\t0\t1\n\
     1\t43\tGATE_NPC_CH_SOLDIER_EA2\t2034\tSN_ZONE_14022\t25001\t1340\t0\t1817\t60\t0\t0\t1\n\
     1\t44\tGATE_NPC_CH_SOLDIER_SO1\t2037\tSN_ZONE_14031\t25000\t983\t0\t77\t60\t0\t0\t1\n";

/// The user's links (`teleportlink.txt:4,50`): the ferry's for 500 and the
/// soldier's to SO1 for nothing (type 1, levels 0 to 999). The soldier's
/// link to EA2 carries a level floor of 105 here, as the user's desert gates
/// do (`teleportlink.txt:215`); the user's own row has none.
const LINKS: &str = "1\t3\t4\t500\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\n\
     1\t42\t43\t0\t0\t0\t0\t1\t105\t999\t2\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\n\
     1\t42\t44\t0\t0\t0\t0\t1\t0\t999\t2\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\n";

/// Where the user's data puts the soldiers EM1 and SO1 and the Chinese ferry
/// (`npcpos.txt:7,1735,1578`), and the smith, who is no teleporter.
const NPCPOS: &str = "2031\t25000\t1009.54\t0.0\t1902.64\r\n\
                      2037\t25000\t930.07001\t-0.41\t30.66\r\n\
                      2011\t24993\t362.29999\t72.480003\t1761.33\r\n\
                      2003\t25000\t332.73001\t0.0\t1406.7\r\n";

/// The soldier EM1, one of the two guides that the original gives service
/// 0x1E by their code name [V original server].
/// Fortresses Jangan and Bijeokdan (`siegefortress.txt:1,3`), those of the
/// smith and the ferry.
const FORTRESSES: &str = "1\t1\tFORTRESS_JANGAN\t?\tSN_FORTRESS_JANGAN\tGATE_CH\t0\t300\t30\t25\t63\t1000000\tetc\\fort_jangan.ddj\tNPC_CH_FORTRESS_OFFICIAL\n\
                           1\t6\tFORTRESS_BIJEOKDAN\t?\tSN_FORTRESS_BIJEOKDAN\tGATE_CH\t1\t200\t15\t20\t96\t500000\tetc\\fort_bijeokdan.ddj\tNPC_KT_FORTRESS_OFFICIAL\n";

const SOLDIER: u32 = 2031;
const FERRY: u32 = 2011;
const SMITH: u32 = 2003;

/// By the soldier EM1: its arrival point, 76 from it.
fn by_the_soldier() -> Position {
    Position {
        region: 25000,
        x: 976.0,
        y: -6.0,
        z: 1834.0,
        heading: 0,
    }
}

/// By the smith, 67 from him.
fn by_the_smith() -> Position {
    Position {
        region: 25000,
        x: 400.0,
        y: 0.0,
        z: 1400.0,
        heading: 0,
    }
}

/// By the Chinese ferry, 72 from it.
fn by_the_ferry() -> Position {
    Position {
        region: 24993,
        x: 400.0,
        y: 72.0,
        z: 1700.0,
        heading: 0,
    }
}

fn hero(level: u8, gold: u64, position: Position) -> Character {
    Character {
        id: 0,
        name: "Hero".to_owned(),
        ref_id: 1907,
        scale: 0x22,
        level,
        max_level: level,
        exp: 0,
        skill_exp: 0,
        gold,
        skill_points: 0,
        strength: 20,
        intellect: 20,
        stat_points: 0,
        hp: 200,
        mp: 200,
        inventory_size: 109,
        masteries: Vec::new(),
        skills: Vec::new(),
        position,
        return_point: 2094,
        returned_from: None,
        died_at: None,
        equipment: Vec::new(),
        avatar: Vec::new(),
        bag: Vec::new(),
    }
}

/// `hero` in the game, in a world of the teleporters above and their NPCs
/// (1/2/2), with the fortresses of the user's data (col 55), and the player
/// model 1907; what its client was sent and what was reported so far is
/// dropped.
fn entered(hero: Character) -> (World, SessionId, u32) {
    let mut refdata = RefData::default();
    let model = |id: u32, name: &str, tid: [&str; 3], speeds: (&str, &str), fortress: &str| {
        let mut row = vec![String::from("0"); 105];
        (row[1], row[2], row[9], row[10], row[11]) = (
            id.to_string(),
            name.into(),
            tid[0].into(),
            tid[1].into(),
            tid[2].into(),
        );
        (row[46], row[47]) = (speeds.0.into(), speeds.1.into());
        row[55] = fortress.into();
        row.join("\t")
    };
    let player = model(
        1907,
        "CHAR_CH_MAN_ADVENTURER",
        ["1", "1", "0"],
        ("16", "50"),
        "xxx",
    );
    refdata.add_characters(&player).unwrap();
    for (npc, name, fortress) in [
        (SOLDIER, "NPC_CH_SOLDIER_EM1", "xxx"),
        (2037, "NPC_CH_SOLDIER_SO1", "xxx"),
        (FERRY, "NPC_CH_FERRY", "FORTRESS_BIJEOKDAN"),
        (SMITH, "NPC_CH_SMITH", "FORTRESS_JANGAN"),
    ] {
        let row = model(npc, name, ["1", "2", "2"], ("0", "0"), fortress);
        refdata.add_characters(&row).unwrap();
    }
    refdata.add_fortresses(FORTRESSES).unwrap();
    refdata.add_npcs(NPCPOS).unwrap();
    refdata.add_teleports([TELEPORTERS, LINKS, ""]).unwrap();
    let mut store = MemoryStore::default();
    store.add_account("a", "a", vec![hero]);
    let store = Arc::new(store);
    let mut world = World::seeded(store.clone(), refdata, 19);
    let account = login(store.as_ref(), "a", "a").unwrap();
    let token = world
        .admit(
            account,
            "a",
            store.characters(account),
            store.storage(account),
        )
        .unwrap();
    let s = world.connect();
    let login = AgentLoginRequest {
        token,
        username: "a".to_owned(),
        password: String::new(),
        content_id: 22,
        mac_address: [0; 6],
    };
    send(&mut world, s, Packet::AgentLoginRequest(login));
    world.receive(s, 0x7007, Bytes::from_static(&[0x02]));
    let join = CharacterJoinRequest {
        character_name: "Hero".to_owned(),
    };
    send(&mut world, s, Packet::CharacterJoinRequest(join));
    world.receive(s, 0x3012, Bytes::new());
    world.take_frames(s);
    world.take_events();
    let Some(Phase::Game { uid, .. }) = world.phase(s) else {
        panic!("Hero is in the game");
    };
    (world, s, uid)
}

fn send(world: &mut World, session: SessionId, packet: Packet) {
    let (opcode, body) = packet.into_serialize();
    world.receive(session, opcode, body);
}

fn wire(packet: Packet) -> (u16, Vec<u8>) {
    let (opcode, body) = packet.into_serialize();
    (opcode, body.to_vec())
}

fn npc(world: &World, ref_id: u32) -> u32 {
    world.npcs().find(|(_, n)| n.ref_id == ref_id).unwrap().0
}

/// The frames a 0x705A to `teleporter` brings.
fn ask(
    world: &mut World,
    session: SessionId,
    teleporter: u32,
    kind: u8,
    destination_id: Option<u32>,
    extra: Option<u8>,
) -> Vec<(u16, Vec<u8>)> {
    let request = TeleportRequest {
        npc_unique_id: teleporter,
        kind,
        destination_id,
        extra,
    };
    send(world, session, Packet::TeleportRequest(request));
    let frames = world.take_frames(session).into_iter();
    frames.map(|f| (f.opcode, f.body.to_vec())).collect()
}

fn refused(code: u16) -> Vec<(u16, Vec<u8>)> {
    vec![wire(Packet::TeleportResponse(TeleportResponse::Status {
        code,
    }))]
}

/// The original's two answers on the way to a teleport: `02 01 00`, then `01`.
fn accepted() -> [(u16, Vec<u8>); 2] {
    [
        wire(Packet::TeleportResponse(TeleportResponse::Status {
            code: 1,
        })),
        wire(Packet::TeleportResponse(TeleportResponse::Success)),
    ]
}

fn opcodes(frames: &[(u16, Vec<u8>)]) -> Vec<u16> {
    frames.iter().map(|f| f.0).collect()
}

/// After 0x34B6, where the character stands.
fn arrived(world: &mut World, session: SessionId) -> Position {
    world.receive(session, 0x34B6, Bytes::new());
    let Some(Phase::Joining { uid, .. }) = world.phase(session) else {
        panic!("the client loads the world");
    };
    world.player(uid).unwrap().character.position
}

/// The soldier EM1 links to SO1 for nothing: `02 01 00` and `01`, then the
/// teleport (an empty state board, the client forgets what it knows, then
/// 0x34B5), and after
/// 0x34B6 the character stands at SO1's place (`teleportdata.txt:38`).
#[test]
fn a_soldier_sends_a_character_to_the_soldier_it_links_to() {
    let (mut world, s, _) = entered(hero(30, 100, by_the_soldier()));
    let soldier = npc(&world, SOLDIER);
    let frames = ask(&mut world, s, soldier, 2, Some(44), None);
    assert_eq!(
        opcodes(&frames),
        [0xB05A, 0xB05A, 0x30D2, 0x3017, 0x3019, 0x3018, 0x34B5]
    );
    assert_eq!(frames[..2], accepted());
    assert_eq!(frames[6].1, 25000u16.to_le_bytes());
    let at = arrived(&mut world, s);
    assert_eq!((at.region, at.x, at.y, at.z), (25000, 983.0, 0.0, 77.0));
}

/// The original's checks, each with its code [V original server]: an id that
/// names nothing is not answered; the smith, 772 away, is out of reach (4)
/// before his services count; no link to Jangan's gate (2); below the link's
/// level floor (0x1C15); no portal (2); no saved point or no such choice (2,
/// the original never sends 0x1C21); an unknown kind (0x1C0F).
#[test]
fn a_teleporter_refuses_as_the_original_does() {
    let (mut world, s, _) = entered(hero(30, 100, by_the_soldier()));
    let (soldier, smith) = (npc(&world, SOLDIER), npc(&world, SMITH));
    assert_eq!(ask(&mut world, s, 0xDEAD_BEEF, 2, Some(44), None), []);
    let unanswered = Event::Rejected {
        session: s,
        opcode: 0x705A,
        len: 9,
        reason: Reason::NotHandled,
    };
    assert_eq!(world.take_events(), [unanswered]);
    assert_eq!(ask(&mut world, s, smith, 2, Some(44), None), refused(4));
    assert_eq!(ask(&mut world, s, soldier, 2, Some(1), None), refused(2));
    assert_eq!(
        ask(&mut world, s, soldier, 2, Some(43), None),
        refused(0x1C15)
    );
    assert_eq!(ask(&mut world, s, soldier, 3, None, Some(0)), refused(2));
    assert_eq!(ask(&mut world, s, soldier, 5, None, Some(2)), refused(2));
    assert_eq!(ask(&mut world, s, soldier, 5, None, Some(3)), refused(2));
    assert_eq!(ask(&mut world, s, soldier, 5, None, Some(7)), refused(2));
    assert_eq!(ask(&mut world, s, soldier, 4, None, None), refused(0x1C0F));
    assert!(world.take_events().is_empty());
}

/// In reach, the smith offers none of the teleport services: 3, as for an
/// entity that is no NPC [V original server].
#[test]
fn a_teleporter_needs_a_teleport_service() {
    let (mut world, s, _) = entered(hero(30, 100, by_the_smith()));
    let smith = npc(&world, SMITH);
    assert_eq!(ask(&mut world, s, smith, 2, Some(44), None), refused(3));
}

/// Selecting an NPC answers with its services as the original writes them
/// [V original server]: the soldier EM1 offers 8 for its links and 0x1E as a
/// guide, the ferry 8; the smith, who owns no teleport point, what the vSRO
/// server sent for him. The ferry's and the smith's fortresses are listed, so
/// the two bytes the client reads for them follow.
#[test]
fn a_teleporters_selection_offers_its_services() {
    for (at, model, offered, fortress) in [
        (by_the_soldier(), SOLDIER, &[0x08, 0x1E][..], &[][..]),
        (by_the_ferry(), FERRY, &[0x08][..], &[0, 0][..]),
        (
            by_the_smith(),
            SMITH,
            &[0x01, 0x02, 0x04, 0x20][..],
            &[0, 0][..],
        ),
    ] {
        let (mut world, s, _) = entered(hero(30, 100, at));
        let uid = npc(&world, model);
        let select = SelectEntityRequest { unique_id: uid };
        send(&mut world, s, Packet::SelectEntityRequest(select));
        let count = [u8::try_from(offered.len()).unwrap()];
        let answer = [
            &[1][..],
            &uid.to_le_bytes(),
            &[0],
            &count,
            offered,
            &[0],
            fortress,
        ];
        let answer = answer.concat();
        let frames = world.take_frames(s).into_iter();
        let frames: Vec<_> = frames.map(|f| (f.opcode, f.body.to_vec())).collect();
        assert_eq!(frames, [(0xB045, answer)]);
    }
}

/// From the town's start point the soldier is 485 away, past the 300 an NPC
/// teleporter allows: 4.
#[test]
fn a_teleporter_out_of_reach_is_4() {
    let start = Position {
        z: 1419.0,
        ..by_the_soldier()
    };
    let (mut world, s, _) = entered(hero(30, 100, start));
    let soldier = npc(&world, SOLDIER);
    assert_eq!(ask(&mut world, s, soldier, 2, Some(44), None), refused(4));
}

/// The ferry's 500 above level 20: with 100 gold it is 0x1C07; with 1000 the
/// new gold (500) comes between `02 01 00` and `01`; at level 20 it costs
/// nothing.
#[test]
fn the_ferry_charges_its_fee_above_level_20() {
    let (mut world, s, _) = entered(hero(30, 100, by_the_ferry()));
    let ferry = npc(&world, FERRY);
    assert_eq!(ask(&mut world, s, ferry, 2, Some(4), None), refused(0x1C07));

    let (mut world, s, uid) = entered(hero(30, 1000, by_the_ferry()));
    let frames = ask(&mut world, s, ferry, 2, Some(4), None);
    let gold = CharacterPointsUpdate::Gold {
        amount: 500,
        display: 0,
    };
    let [first, then] = accepted();
    let paid = [first, wire(Packet::CharacterPointsUpdate(gold)), then];
    assert_eq!(frames[..3], paid);
    assert_eq!(frames.last().unwrap().1, 25761u16.to_le_bytes());
    assert_eq!(world.player(uid).unwrap().character.gold, 500);

    let (mut world, s, uid) = entered(hero(20, 100, by_the_ferry()));
    let frames = ask(&mut world, s, ferry, 2, Some(4), None);
    assert_eq!(frames[..2], accepted());
    assert_eq!(world.player(uid).unwrap().character.gold, 100);
}

/// The fee waiver goes by the highest level the character has reached, not
/// its level now [V original server]: at level 15 after 30 the ferry takes
/// its 500.
#[test]
fn the_fee_goes_by_the_highest_level_reached() {
    let fallen = Character {
        level: 15,
        ..hero(30, 1000, by_the_ferry())
    };
    let (mut world, s, uid) = entered(fallen);
    let ferry = npc(&world, FERRY);
    let frames = ask(&mut world, s, ferry, 2, Some(4), None);
    assert_eq!(frames.last().unwrap().1, 25761u16.to_le_bytes());
    assert_eq!(world.player(uid).unwrap().character.gold, 500);
}

/// Kind 5 goes back to a saved point [V original server], for nothing [U]:
/// choice 2 to where the character last returned from with a return scroll,
/// 3 to where it last died; `02 01 00` and `01`, then the teleport.
#[test]
fn kind_5_goes_back_to_a_saved_point() {
    let returned = Position {
        x: 1100.0,
        z: 1500.0,
        ..by_the_soldier()
    };
    for (choice, to) in [(2, returned), (3, by_the_ferry())] {
        let newbie = Character {
            returned_from: Some(returned),
            died_at: Some(by_the_ferry()),
            ..hero(20, 100, by_the_soldier())
        };
        let (mut world, s, uid) = entered(newbie);
        let soldier = npc(&world, SOLDIER);
        let frames = ask(&mut world, s, soldier, 5, None, Some(choice));
        assert_eq!(
            (&frames[..2], frames.last().unwrap().0),
            (&accepted()[..], 0x34B5)
        );
        assert_eq!(world.player(uid).unwrap().character.gold, 100);
        let at = arrived(&mut world, s);
        assert_eq!((at.region, at.x, at.y, at.z), (to.region, to.x, to.y, to.z));
    }
}

/// Past level 20 kind 5 is refused with 0x1C20 after `02 01 00`, as the
/// original refuses it when the teleport job comes back [V original server].
/// It goes by the highest level reached, so at level 15 after 30 too.
#[test]
fn kind_5_past_level_20_is_0x1c20() {
    for level in [30, 15] {
        let veteran = Character {
            level,
            returned_from: Some(by_the_ferry()),
            ..hero(30, 100, by_the_soldier())
        };
        let (mut world, s, uid) = entered(veteran);
        let soldier = npc(&world, SOLDIER);
        let frames = ask(&mut world, s, soldier, 5, None, Some(2));
        let [first, _] = accepted();
        assert_eq!(frames, [vec![first], refused(0x1C20)].concat());
        let at = world.player(uid).unwrap().character.position;
        assert_eq!(at, by_the_soldier());
    }
}

/// Kind 1 goes to the return point, Jangan's gate (`teleportdata.txt:1`),
/// for nothing and at any level.
#[test]
fn kind_1_goes_to_the_return_point() {
    let (mut world, s, _) = entered(hero(30, 0, by_the_soldier()));
    let soldier = npc(&world, SOLDIER);
    let frames = ask(&mut world, s, soldier, 1, None, None);
    assert_eq!(
        (&frames[..2], frames.last().unwrap().0),
        (&accepted()[..], 0x34B5)
    );
    let at = arrived(&mut world, s);
    assert_eq!((at.region, at.x, at.y, at.z), (25000, 969.0, 0.0, 1369.0));
}

/// An NPC teleporter is no return point: 0x7059 at the soldier is refused
/// with 3, as the original refuses anything but a gate building
/// [V original server].
#[test]
fn a_soldier_is_no_return_point() {
    let (mut world, s, uid) = entered(hero(30, 100, by_the_soldier()));
    let request = TeleportRecallRequest {
        teleport_unique_id: npc(&world, SOLDIER),
    };
    send(&mut world, s, Packet::TeleportRecallRequest(request));
    let frames = world.take_frames(s).into_iter();
    let frames: Vec<_> = frames.map(|f| (f.opcode, f.body.to_vec())).collect();
    assert_eq!(frames, [(0xB059, vec![2, 3, 0])]);
    assert_eq!(world.player(uid).unwrap().character.return_point, 2094);
}
