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
//! loaded the world, the character lives again. Option 2, on the spot,
//! is for who never rose above level 10, and who fell in free battle stands up
//! there whatever it chose [F OpenVSRO, e404152d5]; else the vSRO server left it
//! unanswered (5 of 5) [V capture, peer vSRO], and so does this server. Another
//! character's skill raises the dead there too, if they say yes ([`offer`]); and a
//! scroll from the bag does without anyone ([`read`]).
//!
//! Who stands up is untouchable at first (body state 2), and so is whoever comes into the world,
//! into the game or by a teleport: nobody strikes it, and it neither strikes nor casts
//! ([`crate::filter`]). Only time ends that ([`spare_at_first`]) [F OpenVSRO, e404152d5].

use std::collections::{BTreeMap, BTreeSet};

use packets::agent::ingame::{
    CharacterDied, EntityBarsUpdate, EntityStateUpdate, GetUpRequest, InvitePetition,
    ObjectActionResponse, StateBoard, BARS_FLAG_HP, BARS_SOURCE_DAMAGE, BODY_STATE_GM_INVINCIBLE,
    BODY_STATE_GM_INVISIBLE, BODY_STATE_NONE, BODY_STATE_UNTOUCHABLE, LIFE_STATE_ALIVE,
    LIFE_STATE_DEAD, PETITION_REBIRTH, PETITION_RESURRECTION, STATE_KIND_BODY, STATE_KIND_LIFE,
};
use packets::agent::pet::CosKind;
use packets::Packet;

use super::{attack, knockdown, penalty, recovery, stance};
use crate::features::buff::api as buff;
use crate::features::travel::api as travel;
use crate::gameworld::HALL;
use crate::outfit::is_robbed_by;
use crate::question::{self, End, Question};
use crate::refdata::Revival;
use crate::registrar::{Phases, Registrar};
use crate::store::Position;
use crate::tick::{Stage, STEPS_PER_SECOND};
use crate::values;
use crate::world::{Phase, Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.state::<Risen>();
    r.handle(get_up, Phases::GAME);
    r.item_use((3, 3, 13, 6), may_read, read);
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
    /// What each of the dead was asked to stand up with ([`offer`]), by uid.
    offered: BTreeMap<u32, Offer>,
    /// The last death of each, by uid.
    deaths: BTreeMap<u32, Death>,
}

struct Death {
    /// As 0x3011 names it.
    kind: u8,
    /// The step it died in.
    at: u64,
}

/// What a dead character gets when it stands up where it lies.
#[derive(Clone, Copy)]
struct Offer {
    hp: u32,
    mp: u32,
    exp: u32,
    /// The buff it takes on then.
    then: Option<u32>,
}

/// What a character gets of its maximum HP and MP that stands up on the spot by the death
/// window, in percent [F OpenVSRO, e404152d5].
const ON_THE_SPOT: u32 = 40;

/// The 0x3057 source of the HP a character stands up with where it died (3 of 3)
/// [V capture, peer vSRO].
const SOURCE_RISEN: u16 = 0x0108;

/// How long a character is untouchable that has come into the world or stood up: as long as after
/// the vSRO server's three revivals on the spot, which was 6.13 to 6.29 s [V capture, peer vSRO];
/// in the war for a fortress [F OpenVSRO, e404152d5]; and in the hall in front of the shrines
/// [V PK2, gameworldconfigdata.txt, GROUP_TEMPLE_DEFAULT].
const UNTOUCHABLE_STEPS: u64 = 62 * STEPS_PER_SECOND / 10;
const UNTOUCHABLE_IN_WAR: u64 = 11 * STEPS_PER_SECOND;
const UNTOUCHABLE_IN_THE_HALL: u64 = 15 * STEPS_PER_SECOND;

/// In the war for a fortress the death window does nothing for the first 15 s, and 180 s after its
/// death a character comes back by itself [F OpenVSRO, e404152d5].
const LIES_IN_WAR: u64 = 15 * STEPS_PER_SECOND;
const WAITS_IN_WAR: u64 = 180 * STEPS_PER_SECOND;

pub(super) fn state(uid: u32, kind: u8, value: u8) -> Packet {
    Packet::EntityStateUpdate(EntityStateUpdate {
        unique_id: uid,
        kind,
        value,
        unk_u8_00: None,
    })
}

/// Whether `uid` can be struck, by whomever: a monster that lives; a growth pet or a
/// transport that lives, is not new ([`Companion::spared_until`]) and whose owner is not
/// spared, never a grab pet; a character in the game, alive and neither untouchable nor an
/// invincible or invisible game master [F OpenVSRO, e404152d5].
///
/// [`Companion::spared_until`]: crate::companion::Companion::spared_until
pub(crate) fn attackable(world: &World, uid: u32) -> bool {
    if let Some(monster) = world.monster(uid) {
        return monster.hp > 0 && !monster.untouchable;
    }
    let spared = matches!(
        world.body_state(world.master(uid)),
        BODY_STATE_UNTOUCHABLE | BODY_STATE_GM_INVINCIBLE | BODY_STATE_GM_INVISIBLE
    );
    if let Some(pet) = world.companion(uid) {
        let new = pet.spared_until > world.steps();
        return pet.kind != CosKind::GrabPet && pet.hp > 0 && !new && !spared;
    }
    let player = world.player(uid).filter(|p| !p.dead);
    let phase = player.and_then(|p| world.phase(p.session));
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
    die(world, uid, CharacterDied::MONSTER)
}

/// What the character `uid` dies of by a blow of `by`, as 0x3011 calls it: of nobody if `by` is
/// gone, whose state goes on; of the war for a fortress in one, and of free battle in a match of
/// an arena ([`World::in_match`]), whoever strikes; of a robber that is a foe of its job, or of
/// any other monster; of a character by what makes the two foes, or just of a character if
/// nothing does [F OpenVSRO, e404152d5].
pub(super) fn cause(world: &World, uid: u32, by: u32) -> u8 {
    let monster = world.monster(by);
    if monster.is_none() && world.player(by).is_none() {
        return CharacterDied::NOBODY;
    }
    if world.in_war(uid) {
        return CharacterDied::FORTRESS_WAR;
    }
    if world.in_match(uid).is_some() {
        return CharacterDied::FREE_BATTLE;
    }
    let Some(monster) = monster else {
        let foes_by = world.foes_by(uid, by);
        return foes_by.unwrap_or(CharacterDied::CHARACTER);
    };
    let own = world.player(uid).expect("who dies is a character");
    let is_foe = |side| is_robbed_by(world.refdata(), &own.character, side);
    if monster.data.side.is_some_and(is_foe) {
        CharacterDied::JOB
    } else {
        CharacterDied::MONSTER
    }
}

/// [`kill`] by what 0x3011 calls `cause`: 4 at all six captured deaths, the admin's too.
pub(super) fn die(world: &mut World, uid: u32, cause: u8) -> bool {
    let alive = world.player(uid).filter(|p| !p.dead);
    let Some((session, layer)) = alive.map(|p| (p.session, p.character.position.layer)) else {
        return false;
    };
    if !matches!(world.phase(session), Some(Phase::Game { .. })) {
        return false;
    }
    let in_arena = world.refdata().is_arena(layer);
    let player = world.player_mut(uid).expect("checked above");
    player.character.hp = 0;
    player.dead = true;
    player.walk = None;
    // Who dies in an arena still goes back to where it died before [F OpenVSRO, e404152d5].
    if !in_arena {
        let at = player.character.lasting_place();
        player.character.died_at = Some(at.facing(0));
    }
    let acting = attack::actions(world, uid) > 0;
    attack::stop(world, uid);
    recovery::stop(world, uid);
    knockdown::rise(world, uid);
    world.interrupt(uid);
    let death = Death {
        kind: cause,
        at: world.steps(),
    };
    world.state_mut::<Risen>().deaths.insert(uid, death);
    let died = CharacterDied { death_cause: cause };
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

/// 0x3053, the death window: the dead character stands up on the spot, if it fell in free
/// battle or may choose that, and else option 1 has it come back ([`comes_back`]). Who is in a
/// match of an arena gets up as that has it ([`World::raises`]). Anything else is not acted on.
fn get_up(world: &mut World, session: SessionId, request: GetUpRequest) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    if world.raises(uid) {
        return Ok(());
    }
    let player = world.player(uid).filter(|player| player.dead);
    let death = world.state::<Risen>().deaths.get(&uid);
    let (Some(player), Some(death)) = (player, death) else {
        return Err(Reason::NotHandled);
    };
    if world.in_war(uid) && world.steps() < death.at + LIES_IN_WAR {
        return Err(Reason::NotHandled);
    }
    let c = &player.character;
    let may_choose = c.max_level <= GetUpRequest::PRESENT_POINT_UP_TO;
    let here = death.kind == CharacterDied::FREE_BATTLE
        || (may_choose && request.option == GetUpRequest::PRESENT_POINT);
    if here {
        let (max_hp, max_mp) = values::maxima(c, &world.boosts(uid));
        let [hp, mp] = [max_hp, max_mp].map(|max| max * ON_THE_SPOT / 100);
        stand_up(
            world,
            uid,
            Offer {
                hp,
                mp,
                exp: 0,
                then: None,
            },
        );
        return Ok(());
    }
    if request.option != GetUpRequest::RETURN_TO_TOWN || !comes_back(world, uid) {
        return Err(Reason::NotHandled);
    }
    Ok(())
}

/// The dead character `uid` comes back at its return point, or where its side does in the war
/// for a fortress ([`World::war_return`]). Whether there is such a place.
fn comes_back(world: &mut World, uid: u32) -> bool {
    let to = world.war_return(uid).or_else(|| {
        let c = &world.player(uid)?.character;
        travel::return_point(world.refdata().teleports(), c)
    });
    if let Some(to) = to {
        rise_at(world, uid, to);
    }
    to.is_some()
}

/// The dead character `uid` rises at another place, with HP and MP full.
pub(crate) fn rise_at(world: &mut World, uid: u32, to: Position) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let full = values::maxima(&player.character, &world.boosts(uid));
    let player = world.player_mut(uid).expect("just seen");
    (player.character.hp, player.character.mp) = full;
    let id = player.character.id;
    world.state_mut::<Risen>().under_way.insert(id);
    travel::start_teleport(world, uid, to);
}

/// The character `by` offers to raise the character `uid`, if that is dead: its client is
/// asked (0x3080 4, or 8 if it is to stand up with a buff), and `by` is told nothing, nor asks
/// it who is asked something else. What `uid` is to get is reckoned here already
/// [F OpenVSRO, e404152d5].
pub(super) fn offer(world: &mut World, by: u32, uid: u32, revival: &Revival) {
    if !world.player(uid).is_some_and(|player| player.dead) {
        return;
    }
    let offer = Offer {
        then: revival.then,
        ..gives(world, uid, revival.fixed, revival.of_max, revival.exp)
    };
    let kind = match revival.then {
        Some(_) => PETITION_REBIRTH,
        None => PETITION_RESURRECTION,
    };
    let petition = InvitePetition::new(kind, by);
    if question::ask(world, uid, petition, answered).is_ok() {
        world.state_mut::<Risen>().offered.insert(uid, offer);
    }
}

/// The end of an [`offer`]: who says yes stands up.
fn answered(world: &mut World, question: Question, end: End) {
    let uid = question.target;
    let offer = world.state_mut::<Risen>().offered.remove(&uid);
    if let (Some(offer), End::Answer(1)) = (offer, end) {
        stand_up(world, uid, offer);
    }
}

/// What the dead character `uid` stands up with, if it is given `fixed` HP and MP, `of_max`
/// percent of its maxima, and `exp` percent of the EXP its death took.
fn gives(world: &World, uid: u32, fixed: [u32; 2], of_max: [u32; 2], exp: u32) -> Offer {
    let player = world.player(uid).expect("who stands up is a player");
    let (max_hp, max_mp) = values::maxima(&player.character, &world.boosts(uid));
    let give = |n: usize, max: u32| fixed[n] + max * of_max[n] / 100;
    Offer {
        hp: give(0, max_hp),
        mp: give(1, max_mp),
        exp: penalty::part(world, uid, exp),
        then: None,
    }
}

/// The refusal of the scroll that raises the dead, for a character that lives
/// [F OpenVSRO, e404152d5].
const NOT_DEAD: u16 = 0x1887;

/// Only the dead read the scroll that raises them (TypeIDs 3/3/13/6), and `inventory`
/// lets them use no other item.
fn may_read(world: &World, uid: u32, _: u32) -> Result<(), u16> {
    let dead = world.player(uid).is_some_and(|player| player.dead);
    dead.then_some(()).ok_or(NOT_DEAD)
}

/// The dead character `uid` read the scroll `ref_id` and stands up where it lies. The scroll
/// gives HP and MP, `Param1` of each or, if that is 0, `Param2` percent of the maxima, and
/// `Param3` percent of the EXP its death took [F OpenVSRO, e404152d5]. In the user's data
/// all of them have `Param1` 0 and 100 percent, and give back 0 to 100 percent of the EXP.
fn read(world: &mut World, uid: u32, ref_id: u32) {
    let item = world.refdata().item(ref_id);
    let param = |n| {
        let value = item.and_then(|item| item.param(n));
        value
            .and_then(|value| u32::try_from(value).ok())
            .unwrap_or(0)
    };
    let [amount, percent, exp] = [1, 2, 3].map(param);
    let (fixed, of_max) = if amount == 0 {
        ([0; 2], [percent; 2])
    } else {
        ([amount; 2], [0; 2])
    };
    let gets = gives(world, uid, fixed, of_max, exp);
    stand_up(world, uid, gets);
}

/// The dead character `uid` stands up where it lies, with 1 HP, and then gets the EXP of
/// `gets` back, its HP and MP, and its buff [F OpenVSRO, e404152d5]. What another character
/// offered it is void then.
fn stand_up(world: &mut World, uid: u32, gets: Offer) {
    world.player_mut(uid).expect("it is dead").dead = false;
    world.state_mut::<Risen>().offered.remove(&uid);
    lives(world, uid);
    spare_at_first(world, uid);
    penalty::settle(world, uid, gets.exp);
    values::heal(world, uid, (1 + gets.hp, gets.mp), SOURCE_RISEN);
    if let Some(buff) = gets.then.and_then(|skill| world.refdata().buff(skill)) {
        buff::take_on(world, uid, &buff);
    }
}

/// The client of the character `uid` has loaded the world (0x3012). If it rose at another place,
/// it lives.
fn arrived(world: &mut World, uid: u32) {
    let id = world.player(uid).expect("it has come").character.id;
    if world.state_mut::<Risen>().under_way.remove(&id) {
        lives(world, uid);
    }
    spare_at_first(world, uid);
}

/// Whoever sees the character `uid` is told that it lives (life state 1).
fn lives(world: &mut World, uid: u32) {
    let observers = world.observers(uid);
    world.broadcast(&observers, state(uid, STATE_KIND_LIFE, LIFE_STATE_ALIVE));
}

/// The character `uid`, which has just come to where it is or stood up there, is untouchable for as
/// long as that place gives it.
fn spare_at_first(world: &mut World, uid: u32) {
    let at = world.player(uid).expect("it is there").character.position;
    let time = if world.in_war(uid) {
        UNTOUCHABLE_IN_WAR
    } else if at.region == HALL {
        UNTOUCHABLE_IN_THE_HALL
    } else {
        UNTOUCHABLE_STEPS
    };
    spare(world, uid, time);
}

/// The character `uid` is untouchable (body state 2) for `time` steps from now, or as long as it
/// is already if that is longer. A game master's body has a state of its own and keeps it.
pub(crate) fn spare(world: &mut World, uid: u32, time: u64) {
    let until = world.steps() + time;
    if let Some(ends) = world.state_mut::<Risen>().untouchable.get_mut(&uid) {
        *ends = until.max(*ends);
        return;
    }
    if world.body_state(uid) != BODY_STATE_NONE {
        return;
    }
    world.state_mut::<Risen>().untouchable.insert(uid, until);
    let observers = world.observers(uid);
    world.broadcast(
        &observers,
        state(uid, STATE_KIND_BODY, BODY_STATE_UNTOUCHABLE),
    );
}

/// The character `uid` can be struck and can strike at once, and nobody is told: for the tests of
/// what else happens to a character that has just come.
#[cfg(test)]
pub(crate) fn unspare(world: &mut World, uid: u32) {
    world.state_mut::<Risen>().untouchable.remove(&uid);
}

/// Ends each untouchability whose time is up (body state 0, or that of who hides), and has
/// whoever has lain long enough in the war for a fortress come back.
fn tend(world: &mut World) {
    let now = world.steps();
    let deaths = world.state::<Risen>().deaths.iter();
    let waited = deaths.filter(|(_, death)| death.at + WAITS_IN_WAR == now);
    let waited: Vec<u32> = waited.map(|(uid, _)| *uid).collect();
    for uid in waited {
        let lies = world.player(uid).is_some_and(|player| player.dead);
        if lies && world.in_war(uid) {
            comes_back(world, uid);
        }
    }
    let untouchable = &world.state::<Risen>().untouchable;
    let ended = untouchable.iter().filter(|(_, until)| **until <= now);
    let ended: Vec<u32> = ended.map(|(uid, _)| *uid).collect();
    for uid in ended {
        world.state_mut::<Risen>().untouchable.remove(&uid);
        let observers = world.observers(uid);
        let left = world.body_state(uid);
        world.broadcast(&observers, state(uid, STATE_KIND_BODY, left));
    }
}

/// A character leaves the world: its untouchability ends with its unique id,
/// and one whose session ends does not rise any more. If that one is dead, or in the war for a
/// fortress, it is at its return point when it comes back [F OpenVSRO, e404152d5].
fn left(world: &mut World, uid: u32) {
    let gone = world.session_of(uid).is_none();
    let id = world.player(uid).map(|p| p.character.id);
    let back = gone && (world.in_war(uid) || world.player(uid).is_some_and(|player| player.dead));
    let to = world
        .player(uid)
        .filter(|_| back)
        .and_then(|player| travel::return_point(world.refdata().teleports(), &player.character));
    if let Some(to) = to {
        let player = world.player_mut(uid).expect("just seen");
        player.character.go_to(to);
    }
    let risen = world.state_mut::<Risen>();
    risen.untouchable.remove(&uid);
    risen.offered.remove(&uid);
    risen.deaths.remove(&uid);
    if let Some(id) = id.filter(|_| gone) {
        risen.under_way.remove(&id);
    }
}
