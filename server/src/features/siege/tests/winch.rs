//! The gate and a barricade of the fortress of Jangan under the hands of the Reds, who hold it,
//! and of others.

use packets::agent::entity_spawn::{STRUCTURE_DESTROYED, STRUCTURE_OPEN};
use packets::agent::siege_request::{SiegeAsk, SiegeDone, SiegeRequest, SiegeResponse};

use super::build::{builds, stands, with_items, BARS, BARS_PLACE, GATE_PLACE};
use super::structures::{fortress, structure, BARRICADE, GATE, HEART, INSIDE};
use super::war::war_in;
use super::*;
use crate::features::siege::structures::turn;

/// The winch behind the gate.
const WINCH: u32 = 19551;
const SHUT: u16 = 0;

const MASTER: u8 = 1;
const ENGINEER: u8 = 32;

/// With the winch of the user's data by the gate.
fn with_winch(mut refdata: RefData) -> RefData {
    let winch = npc_row(WINCH, "STRUCTURE_GATE_PULLEY_JA_01");
    let mut winch: Vec<&str> = winch.split('\t').collect();
    winch[4] = "STRUCTURE_POS_JA_GATE_01";
    refdata.add_characters(&winch.join("\t")).unwrap();
    let there = format!("{WINCH}\t{INSIDE}\t955.0\t0.0\t960.0\r\n");
    refdata.add_npcs(&there).unwrap();
    refdata
}

/// What the character is answered who selects the winch and asks for this state of a gate.
fn asks(world: &mut World, who: (SessionId, u32), fortress_id: u32, state: u16) -> Vec<Answer> {
    let target = npc(world, WINCH);
    select(world, who.0, target);
    says(world, who, target, SiegeAsk::Gate { fortress_id, state })
}

type Answer = (u16, Vec<u8>);

pub(super) fn says(
    world: &mut World,
    who: (SessionId, u32),
    target: u32,
    ask: SiegeAsk,
) -> Vec<Answer> {
    world.take_frames(who.0);
    send(world, who.0, SiegeRequest { target, ask });
    let mut told = frames(world, who.0);
    told.retain(|(opcode, _)| *opcode == 0xB05E);
    told
}

pub(super) fn refused(ask: u8, error_code: u16) -> [Answer; 1] {
    [wire(SiegeResponse::Refused { ask, error_code })]
}

/// The character has this post in its guild.
pub(super) fn is(world: &mut World, uid: u32, post: u8) {
    let character = world.player(uid).unwrap().character.id;
    let guild = world.guild_of(uid).unwrap();
    world.set_siege_post(guild, character, post);
}

fn state(world: &World, uid: u32) -> u16 {
    world.monster(uid).unwrap().structure.unwrap().state
}

#[test]
fn the_guild_of_a_fortress_opens_and_shuts_its_gate_at_the_winch() {
    let (mut world, [hero, kiro, ..]) = war_in(with_winch(fortress()));
    let gate = structure(&world, GATE);
    for state_now in [STRUCTURE_OPEN, SHUT] {
        let done = SiegeDone::GateSet {
            fortress_id: 1,
            place: GATE_PLACE,
            state: state_now,
        };
        let told = asks(&mut world, hero, 1, state_now);
        assert_eq!(told, [wire(SiegeResponse::Done(done))]);
        assert_eq!(state(&world, gate), state_now);
        assert_eq!(asks(&mut world, hero, 1, state_now), [], "it is so already");
    }
    let mut why = |who, fortress, state| asks(&mut world, who, fortress, state);
    assert_eq!(why(hero, 1, STRUCTURE_DESTROYED), refused(21, 3));
    assert_eq!(why(hero, 6, STRUCTURE_OPEN), refused(21, 0x2829));
    assert_eq!(why(kiro, 1, STRUCTURE_OPEN), refused(21, 0x282C));
    is(&mut world, hero.1, ENGINEER);
    assert_eq!(asks(&mut world, hero, 1, 2), refused(21, 0x282F));
    is(&mut world, hero.1, MASTER);
    turn(&mut world, gate, STRUCTURE_DESTROYED);
    assert_eq!(asks(&mut world, hero, 1, 2), refused(21, 0x283C));
    assert_eq!(state(&world, gate), STRUCTURE_DESTROYED);
}

/// The client has its rows for the gate by the state in this answer.
#[test]
fn the_winch_says_how_its_gate_is() {
    let (mut world, [hero, ..]) = war_in(with_winch(fortress()));
    let (gate, winch) = (structure(&world, GATE), npc(&world, WINCH));
    for state in [SHUT, STRUCTURE_OPEN, STRUCTURE_DESTROYED] {
        turn(&mut world, gate, state);
        world.take_frames(hero.0);
        select(&mut world, hero.0, winch);
        let told = frames(&mut world, hero.0);
        let head = [&[1][..], &winch.to_le_bytes(), &[0, 1, 0x1F]].concat();
        let body = [&head[..], &state.to_le_bytes(), &[0]].concat();
        assert_eq!(told, [(0xB045, body)]);
    }
}

#[test]
fn a_guild_takes_down_its_own_barricade() {
    let (mut world, [hero, kiro, ..]) = war_in(with_items(fortress()));
    builds(&mut world, hero, BARS, (1, BARS_PLACE));
    let [bars, heart] = [BARRICADE, HEART].map(|id| structure(&world, id));
    let mut asks = |who, target, fortress_id| {
        let ask = SiegeAsk::RemoveBarricade { fortress_id };
        says(&mut world, who, target, ask)
    };
    assert_eq!(asks(hero, heart, 1), refused(23, 0x282B));
    assert_eq!(asks(kiro, bars, 1), refused(23, 0x282C));
    assert_eq!(asks(hero, bars, 6), refused(23, 3));
    let done = SiegeDone::BarricadeRemoved { place: BARS_PLACE };
    assert_eq!(asks(hero, bars, 1), [wire(SiegeResponse::Done(done))]);
    assert_eq!(asks(hero, bars, 1), refused(23, 0x282B));
    assert_eq!(stands(&world, BARS_PLACE), None);
    builds(&mut world, hero, BARS, (1, BARS_PLACE));
    assert!(stands(&world, BARS_PLACE).is_some());
}
