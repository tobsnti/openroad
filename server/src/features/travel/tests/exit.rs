//! The way out of a copy of a world, at the NPC for it.

use packets::agent::world_exit::{WorldExitRequest, WorldExitResponse};

use super::super::copies::open;
use super::copies::go_in;
use crate::features::testing::client::select;
use crate::features::testing::transport::{add_transport, transport_is_out};
use crate::features::testing::{
    arrive, character, frames, npc, npc_row, opcodes, send, shard, wire,
};
use crate::gameworld::GameWorld;
use crate::refdata::RefData;
use crate::registrar::Registrar;
use crate::store::Position;
use crate::world::{SessionId, World};

/// The NPC, as the user's data has it.
const LEADS_OUT: u32 = 36032;

/// What everybody is busy with.
#[derive(Default)]
struct Occupation(u8);

/// Hero in a copy of world 63, where the NPC stands, and the place that he came in from.
fn inside() -> (World, (SessionId, u32), Position) {
    let mut refdata = RefData::default();
    add_transport(&mut refdata, "1");
    let model = npc_row(LEADS_OUT, "NPC_INS_EXIT_TELEPORT");
    refdata.add_characters(&model).unwrap();
    let there = format!("{LEADS_OUT}\t25000\t400.0\t0.0\t400.0\r\n");
    refdata.add_npcs(&there).unwrap();
    let nests = std::mem::take(&mut refdata.nests);
    let world = GameWorld {
        copies: 1,
        players: 1,
        start: Some(nests[0].position),
        nests,
        ..GameWorld::default()
    };
    refdata.worlds.insert(63, world);
    let extra = |r: &mut Registrar| {
        r.state::<Occupation>();
        r.dimension("occupation", |world, _| world.state::<Occupation>().0);
    };
    let hero = character("Hero", 969.0, 1419.0);
    let before = hero.position;
    let (mut world, cast) = shard(refdata, extra, vec![hero]);
    let (session, uid) = cast[0];
    let copy = open(&mut world, 63, 60_000, 60_000).expect("none is open yet");
    go_in(&mut world, uid, copy);
    let uid = arrive(&mut world, session);
    (world, (session, uid), before)
}

/// What Hero's client is told when he asks the NPC for the way out.
fn leaves(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let npc_unique_id = npc(world, LEADS_OUT);
    frames(world, session);
    send(world, session, WorldExitRequest { npc_unique_id });
    frames(world, session)
}

/// Somebody asks him for a trade meanwhile, which keeps nobody.
#[test]
fn the_way_out_leads_back_to_where_one_came_in_from() {
    let (mut world, (session, _), before) = inside();
    let npc = npc(&world, LEADS_OUT);
    select(&mut world, session, npc);
    world.state_mut::<Occupation>().0 = 1;
    let told = leaves(&mut world, session);
    assert!(opcodes(&told).contains(&0x34B5));
    assert_eq!(told.last(), Some(&wire(WorldExitResponse::Goes)));
    let uid = arrive(&mut world, session);
    assert_eq!(world.player(uid).unwrap().character.position, before);
}

/// He has not selected the NPC, has its menu open, or has a transport out.
#[test]
fn what_keeps_who_wants_out_is_told() {
    let (mut world, hero, _) = inside();
    let refused = |code| [wire(WorldExitResponse::Refused { code })];
    assert_eq!(leaves(&mut world, hero.0), refused(3));
    let npc = npc(&world, LEADS_OUT);
    select(&mut world, hero.0, npc);
    world.state_mut::<Occupation>().0 = 6;
    assert_eq!(leaves(&mut world, hero.0), refused(2));
    world.state_mut::<Occupation>().0 = 0;
    transport_is_out(&mut world, hero, vec![]);
    assert_eq!(leaves(&mut world, hero.0), refused(0x1C10));
}
