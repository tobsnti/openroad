//! A party in a part of the Forgotten World: whom its leader can call.

use packets::agent::party_call::{
    Callable, CallableMember, PartyCallListRequest, PartyCallListResponse,
};

use super::super::copies::open;
use super::super::entry::{Visit, Visits};
use super::copies::go_in;
use crate::clock::unix_now;
use crate::features::testing::client::select;
use crate::features::testing::{
    arrive, character, found_party, frames, npc, npc_row, send, shard, wire,
};
use crate::gameworld::{Entry, GameWorld, Lock};
use crate::layer::Layer;
use crate::refdata::RefData;
use crate::store::Character;
use crate::world::{SessionId, World};

type Who = (SessionId, u32);

/// The NPC, as the user's data has it.
const CALLS: u32 = 36033;

/// The accounts of the others.
const BELA: u32 = 2;
const CLEO: u32 = 3;

/// World 63 takes three characters from level 10 on, and the NPC stands where one comes in.
fn refdata() -> RefData {
    let mut refdata = RefData::default();
    let model = npc_row(CALLS, "NPC_FWORLD_RECALL_PARTY");
    refdata.add_characters(&model).unwrap();
    let there = format!("{CALLS}\t25000\t969.0\t0.0\t1419.0\r\n");
    refdata.add_npcs(&there).unwrap();
    let nests = std::mem::take(&mut refdata.nests);
    let entry = Entry {
        least_level: 10,
        ..Entry::default()
    };
    let lock = Lock {
        group: 1,
        seconds: 5 * 60 * 60,
    };
    let world = GameWorld {
        copies: 1,
        players: 3,
        start: Some(nests[0].position),
        entry,
        lock: Some(lock),
        nests,
        ..GameWorld::default()
    };
    refdata.worlds.insert(63, world);
    refdata
}

/// Ada leads Cleo and Bela, and is in the copy alone. Dora is in no party.
fn party() -> (World, Layer, [Who; 4]) {
    const HOUR: u32 = 60 * 60 * 1000;
    let cast = ["Ada", "Bela", "Cleo", "Dora"].map(|name| character(name, 969.0, 1419.0));
    let (mut world, who) = shard(refdata(), |_| {}, cast.to_vec());
    let [ada, bela, cleo, dora]: [Who; 4] = who.try_into().expect("four came in");
    found_party(&mut world, &[ada, cleo, bela], 7);
    let copy = open(&mut world, 63, HOUR, HOUR).expect("none is open yet");
    let ada = enters(&mut world, ada, copy);
    (world, copy, [ada, bela, cleo, dora])
}

fn enters(world: &mut World, (session, uid): Who, copy: Layer) -> Who {
    go_in(world, uid, copy);
    (session, arrive(world, session))
}

fn her(world: &mut World, uid: u32) -> &mut Character {
    &mut world.player_mut(uid).unwrap().character
}

/// The character `uid` was in `copy`, or in one that is gone, and waits for `seconds`.
fn waits(world: &mut World, uid: u32, seconds: u64, copy: Option<Layer>) {
    let id = her(world, uid).id;
    let ends = unix_now() + seconds;
    let visits = &mut world.state_mut::<Visits>().0;
    visits.insert((id, 1), Visit { ends, copy });
}

/// What the client of `session` is told when it asks the NPC who can come.
fn lists(world: &mut World, session: SessionId) -> Vec<(u16, Vec<u8>)> {
    let npc_unique_id = npc(world, CALLS);
    select(world, session, npc_unique_id);
    frames(world, session);
    send(world, session, PartyCallListRequest { npc_unique_id });
    frames(world, session)
}

/// Their accounts go up. How long Bela waits is shown beside that she can come.
#[test]
fn the_leader_is_shown_who_can_come() {
    let (mut world, copy, [ada, bela, cleo, dora]) = party();
    let cleo = enters(&mut world, cleo, copy);
    // Half a minute more, for the time that the test takes.
    waits(&mut world, bela.1, 90 * 60 + 30, None);
    waits(&mut world, cleo.1, 299 * 60 + 30, Some(copy));
    let member = |member_id, state, minutes| CallableMember {
        member_id,
        state,
        level: 10,
        minutes,
    };
    for (dead, can_come) in [(false, Callable::Yes), (true, Callable::No)] {
        world.player_mut(bela.1).unwrap().dead = dead;
        let members = vec![
            member(BELA, can_come, 90),
            member(CLEO, Callable::IsHere, 299),
        ];
        let list = PartyCallListResponse::Members { members };
        assert_eq!(lists(&mut world, ada.0), [wire(list)]);
    }
    let dora = enters(&mut world, dora, copy);
    for (who, code) in [(cleo, 0x1C34), (dora, 0x1C33)] {
        let refused = PartyCallListResponse::Refused { code };
        assert_eq!(lists(&mut world, who.0), [wire(refused)]);
    }
}
