//! Death and the death window (studio decision 0028 E8, E9).
//!
//! A character dies of a monster's blow ([`super::blow`]) or by the admin's
//! `kill`. Its client is told as the vSRO server told it at each of six
//! captured deaths [V capture, peer vSRO], and the original client then shows
//! its death window. The dead are marked ([`crate::world::Player::dead`]):
//! HP 0 alone is no death, for the original lets a character enter the world
//! alive with HP 0 (atlas 8.12b) [V original server].
//!
//! Of the window's options the server takes 1, the return point: a teleport
//! there with HP and MP full [F aegiscore, 076c63663]. Once its client has
//! loaded the world, the character lives again and stands untouchable (body
//! state 2) for 6.2 s, as after the vSRO server's three revivals on the spot,
//! which lasted 6.13 to 6.29 s [V capture, peer vSRO]. Option 2, on the spot,
//! the vSRO server left unanswered without an item (5 of 5), and so does this
//! server.

use std::collections::{BTreeMap, BTreeSet};

use packets::agent::ingame::{
    CharacterDied, EntityBarsUpdate, EntityStateUpdate, GetUpRequest, ObjectActionResponse,
    StateBoard, BARS_FLAG_HP, BARS_SOURCE_DAMAGE, BODY_STATE_GM_INVINCIBLE,
    BODY_STATE_GM_INVISIBLE, BODY_STATE_NONE, BODY_STATE_UNTOUCHABLE, LIFE_STATE_ALIVE,
    LIFE_STATE_DEAD, STATE_KIND_BODY, STATE_KIND_LIFE,
};
use packets::Packet;

use super::{attack, recovery, stance};
use crate::features::buff::api as buff;
use crate::features::travel::api as travel;
use crate::registrar::{Phases, Registrar};
use crate::store::Position;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::values;
use crate::world::{Phase, Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Risen>();
    r.handle(get_up, Phases::GAME);
    r.on_enter(arrived);
    r.timer(Stage::World, tend);
    r.on_leave(left);
    r.dimension("life", |world, uid| match world.player(uid) {
        Some(player) if player.dead => LIFE_STATE_DEAD,
        _ => LIFE_STATE_ALIVE,
    });
    r.dimension("body", |world, uid| {
        let untouchable = world.state::<Risen>().untouchable.contains_key(&uid);
        if untouchable {
            BODY_STATE_UNTOUCHABLE
        } else {
            BODY_STATE_NONE
        }
    });
}

/// Who came back from death.
#[derive(Default)]
struct Risen {
    /// The characters on their way to the return point, by `id`, which a
    /// teleport leaves them; each lives again once its client has loaded the
    /// world.
    under_way: BTreeSet<u32>,
    /// The step the untouchability of each ends, by uid.
    untouchable: BTreeMap<u32, u64>,
}

/// The cause the vSRO server named at all six captured deaths; what the byte
/// means is [U].
const CAUSE: u8 = 4;

/// How long a risen character stays untouchable: 6.2 s.
const UNTOUCHABLE_STEPS: u64 = 62 * STEPS_PER_SECOND / 10;

pub(super) fn state(uid: u32, kind: u8, value: u8) -> Packet {
    Packet::EntityStateUpdate(EntityStateUpdate {
        unique_id: uid,
        kind,
        value,
        unk_u8_00: None,
    })
}

/// Whether a monster may attack character `uid`: it is in the game, alive and
/// neither untouchable nor an invincible or invisible game master [F OpenVSRO,
/// e404152d5].
pub(crate) fn attackable(world: &World, uid: u32) -> bool {
    let player = world.player(uid).filter(|p| !p.dead);
    let phase = player.and_then(|p| world.phase(p.session));
    let spared = matches!(
        world.body_state(uid),
        BODY_STATE_UNTOUCHABLE | BODY_STATE_GM_INVINCIBLE | BODY_STATE_GM_INVISIBLE
    );
    matches!(phase, Some(Phase::Game { .. })) && !spared
}

/// Player `uid`, in the game and alive, dies. It keeps where it died
/// (kind 5 of 0x705A): the original writes that point [V original server];
/// that the death does it, before 0x3011, is [U]. Its client is sent 0x3011,
/// whoever sees the character the end of its fight and life state 2, and its
/// client the end of what it did (0xB074 `02 00`), HP 0 (0x3057) and the empty
/// state board, in the vSRO server's order
/// (2026-08-12 13:58:23; the board came 0.05 to 0.22 s after the rest, 7 of
/// 7). Its buffs end before its fight does; a talk with an NPC ends with it too
/// (0xB04B `01`) [F OpenVSRO, e404152d5], and so does a trade; that these two
/// end first is [U]. Whether there was such a player.
pub fn kill(world: &mut World, uid: u32) -> bool {
    let alive = world.player(uid).filter(|p| !p.dead);
    let Some(session) = alive.map(|p| p.session) else {
        return false;
    };
    if !matches!(world.phase(session), Some(Phase::Game { .. })) {
        return false;
    }
    let player = world.player_mut(uid).expect("checked above");
    player.character.hp = 0;
    player.dead = true;
    player.walk = None;
    let at = player.character.position;
    player.character.died_at = Some(Position { heading: 0, ..at });
    let acting = attack::actions(world, uid) > 0;
    attack::stop(world, uid);
    recovery::stop(world, uid);
    world.interrupt(uid);
    let died = CharacterDied { death_cause: CAUSE };
    world.send(session, Packet::CharacterDied(died));
    buff::died(world, uid);
    stance::end(world, uid);
    let observers = world.observers(uid);
    world.broadcast(&observers, state(uid, STATE_KIND_LIFE, LIFE_STATE_DEAD));
    if acting {
        let ended = ObjectActionResponse::Ended { queue_len: 0 };
        world.send(session, Packet::ObjectActionResponse(ended));
    }
    let bars = EntityBarsUpdate {
        unique_id: uid,
        source: BARS_SOURCE_DAMAGE,
        flag: BARS_FLAG_HP,
        hp: Some(0),
        mp: None,
        unknown16: None,
        bad_status: None,
        bad_status_levels: Vec::new(),
    };
    world.send(session, Packet::EntityBarsUpdate(bars));
    world.send(session, Packet::StateBoard(StateBoard::default()));
    true
}

/// 0x3053, the death window: option 1 takes the dead character to its return
/// point with HP and MP full. Anything else is not acted on.
fn get_up(world: &mut World, session: SessionId, request: GetUpRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let player = world
        .player(uid)
        .expect("a character in the game has a player");
    let to = travel::return_point(world.refdata().teleports(), &player.character);
    let (true, GetUpRequest::RETURN_TO_TOWN, Some(to)) = (player.dead, request.option, to) else {
        return Err(Reason::NotHandled);
    };
    let boosts = world.boosts(uid);
    let player = world.player_mut(uid).expect("checked above");
    (player.character.hp, player.character.mp) = values::maxima(&player.character, &boosts);
    let id = player.character.id;
    world.state_mut::<Risen>().under_way.insert(id);
    travel::start_teleport(world, uid, to);
    Ok(())
}

/// The client of a risen character has loaded the world (0x3012): whoever
/// sees the character is told it lives (life state 1) and is untouchable
/// (body state 2). A game master's body has a state of its own by then and
/// keeps it.
fn arrived(world: &mut World, uid: u32) {
    let id = world.player(uid).expect("it has come").character.id;
    if !world.state_mut::<Risen>().under_way.remove(&id) {
        return;
    }
    let observers = world.observers(uid);
    world.broadcast(&observers, state(uid, STATE_KIND_LIFE, LIFE_STATE_ALIVE));
    if world.body_state(uid) != BODY_STATE_NONE {
        return;
    }
    let until = world.steps() + UNTOUCHABLE_STEPS;
    let untouchable = &mut world.state_mut::<Risen>().untouchable;
    untouchable.insert(uid, until);
    world.broadcast(
        &observers,
        state(uid, STATE_KIND_BODY, BODY_STATE_UNTOUCHABLE),
    );
}

/// Ends each untouchability whose time is up (body state 0).
fn tend(world: &mut World) {
    let now = world.steps();
    let untouchable = &world.state::<Risen>().untouchable;
    let ended = untouchable.iter().filter(|(_, until)| **until <= now);
    let ended: Vec<u32> = ended.map(|(uid, _)| *uid).collect();
    for uid in ended {
        world.state_mut::<Risen>().untouchable.remove(&uid);
        let observers = world.observers(uid);
        world.broadcast(&observers, state(uid, STATE_KIND_BODY, BODY_STATE_NONE));
    }
}

/// A character leaves the world: its untouchability ends with its unique id,
/// and one whose session ends does not rise any more.
fn left(world: &mut World, uid: u32) {
    let gone = world.session_of(uid).is_none();
    let id = world.player(uid).map(|p| p.character.id);
    let risen = world.state_mut::<Risen>();
    risen.untouchable.remove(&uid);
    if let Some(id) = id.filter(|_| gone) {
        risen.under_way.remove(&id);
    }
}
