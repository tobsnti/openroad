//! Death and the death window (studio decision 0028 E8, E9).
//!
//! A character dies only by the admin's `kill` for now; monsters strike back
//! with arc 2b. Its client is told as the vSRO server told it at each of six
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

use packets::agent::ingame::{
    CharacterDied, EntityBarsUpdate, EntityStateUpdate, GetUpRequest, StateBoard, BARS_FLAG_HP,
    BARS_SOURCE_DAMAGE, BODY_STATE_NONE, BODY_STATE_UNTOUCHABLE, LIFE_STATE_ALIVE, LIFE_STATE_DEAD,
    STATE_KIND_BODY, STATE_KIND_COMBAT, STATE_KIND_LIFE,
};
use packets::Packet;

use crate::registrar::{Phases, Registrar};
use crate::store::Position;
use crate::tick::STEPS_PER_SECOND;
use crate::world::{Phase, Reason, SessionId, World};
use crate::{npc, progress, teleport};

pub(crate) fn register(r: &mut Registrar) {
    r.handle(get_up, Phases::GAME);
    r.dimension("life", |world, uid| match world.player(uid) {
        Some(player) if player.dead => LIFE_STATE_DEAD,
        _ => LIFE_STATE_ALIVE,
    });
    r.dimension("body", |world, uid| match world.player(uid) {
        Some(player) if player.untouchable_until.is_some() => BODY_STATE_UNTOUCHABLE,
        _ => BODY_STATE_NONE,
    });
}

/// The cause the vSRO server named at all six captured deaths; what the byte
/// means is [U].
const CAUSE: u8 = 4;

/// How long a risen character stays untouchable: 6.2 s.
const UNTOUCHABLE_STEPS: u64 = 62 * STEPS_PER_SECOND / 10;

fn state(uid: u32, kind: u8, value: u8) -> Packet {
    Packet::EntityStateUpdate(EntityStateUpdate {
        unique_id: uid,
        kind,
        value,
        unk_u8_00: None,
    })
}

/// Player `uid`, in the game and alive, dies (the admin's `kill`), without
/// an EXP penalty: its formula comes with arc 2b. It keeps where it died
/// (kind 5 of 0x705A): the original writes that point [V original server];
/// that the death does it, before 0x3011, is [U]. Its client is sent 0x3011,
/// whoever sees the character its combat state 0 and life state 2, and its
/// client HP 0 (0x3057) and the empty state board, in the vSRO server's order
/// (2026-08-12 13:58:23; the board came 0.05 to 0.22 s after the rest, 7 of
/// 7). A talk with an NPC ends with it (0xB04B `01`) [F OpenVSRO, e404152d5];
/// that it ends first is [U]. Whether there was such a player.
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
    (player.walk, player.attack, player.queued, player.pickup) = (None, None, None, None);
    player.scroll_due = None;
    player.cures.clear();
    let at = player.character.position;
    player.character.died_at = Some(Position { heading: 0, ..at });
    if world.talk(session).is_some() {
        npc::end_talk(world, session);
    }
    let died = CharacterDied { death_cause: CAUSE };
    world.send(session, Packet::CharacterDied(died));
    let observers = world.observers(uid);
    world.broadcast(&observers, state(uid, STATE_KIND_COMBAT, 0));
    world.broadcast(&observers, state(uid, STATE_KIND_LIFE, LIFE_STATE_DEAD));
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
    let to = teleport::return_point(world.refdata().teleports(), &player.character);
    let (true, GetUpRequest::RETURN_TO_TOWN, Some(to)) = (player.dead, request.option, to) else {
        return Err(Reason::NotHandled);
    };
    let player = world.player_mut(uid).expect("checked above");
    (player.character.hp, player.character.mp) = progress::maxima(&player.character);
    player.rising = true;
    teleport::start(world, uid, to);
    Ok(())
}

/// The client of a risen character has loaded the world (0x3012): whoever
/// sees the character is told it lives (life state 1) and is untouchable
/// (body state 2).
pub(crate) fn arrived(world: &mut World, uid: u32) {
    let until = world.steps() + UNTOUCHABLE_STEPS;
    let Some(player) = world.player_mut(uid).filter(|p| p.rising) else {
        return;
    };
    player.rising = false;
    player.untouchable_until = Some(until);
    let observers = world.observers(uid);
    world.broadcast(&observers, state(uid, STATE_KIND_LIFE, LIFE_STATE_ALIVE));
    world.broadcast(
        &observers,
        state(uid, STATE_KIND_BODY, BODY_STATE_UNTOUCHABLE),
    );
}

/// Ends each untouchability whose time is up (body state 0).
pub(crate) fn tend(world: &mut World) {
    let now = world.steps();
    let ended: Vec<u32> = world
        .players()
        .filter(|(_, p)| p.untouchable_until.is_some_and(|until| until <= now))
        .map(|(uid, _)| uid)
        .collect();
    for uid in ended {
        world
            .player_mut(uid)
            .expect("listed above")
            .untouchable_until = None;
        let observers = world.observers(uid);
        world.broadcast(&observers, state(uid, STATE_KIND_BODY, BODY_STATE_NONE));
    }
}
