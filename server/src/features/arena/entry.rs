//! Who may register for a round and come into an arena.

use packets::agent::barena::{ArenaKind, ArenaNotice, ArenaRegistration, ArenaRequest};
use packets::agent::pet::CosKind;

use super::{notify, rounds};
use crate::features::capes::api::is_caped;
use crate::features::guild::api::is_at_war;
use crate::outfit::in_suit;
use crate::world::{Phase, Reason, SessionId, World};

/// The highest level that a character ever had has to be this.
const LEVEL: u8 = 20;

/// 0x74D3: the character registers, or takes that back.
pub(super) fn request(
    world: &mut World,
    session: SessionId,
    request: ArenaRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let c = &world
        .player(uid)
        .expect("who asks is in the game")
        .character;
    let (id, level) = (c.id, c.max_level);
    let ArenaRequest::Register { kind, game, .. } = request else {
        let notice = match rounds::withdraw(world, id) {
            Some(kind) => ArenaNotice::Registration {
                change: ArenaRegistration::Canceled { kind },
            },
            None => ArenaNotice::Refused,
        };
        notify(world, uid, notice);
        return Ok(());
    };
    let refused = if rounds::is_registered(world, id) {
        Err(ArenaNotice::AlreadyRegistered)
    } else if level < LEVEL {
        Err(ArenaNotice::LevelTooLow)
    } else if !rounds::is_open(world, kind, game) {
        Err(ArenaNotice::Shut)
    } else {
        may_come(world, uid, kind)
    };
    let notice = match refused {
        Ok(()) => {
            rounds::enter(world, id, kind, game);
            ArenaNotice::Registration {
                change: ArenaRegistration::Registered { kind },
            }
        }
        Err(notice) => notice,
    };
    notify(world, uid, notice);
    Ok(())
}

/// Whether the character `uid` may come into an arena for a round of `kind`, or why not: it is
/// in a town, alive, and at nothing else, and wears the suit of its job there and only there
/// where jobs meet.
pub(super) fn may_come(world: &World, uid: u32, kind: ArenaKind) -> Result<(), ArenaNotice> {
    /// It trades, or is at a stall.
    const TRADES: [u8; 4] = [2, 4, 6, 7];
    let player = world.player(uid).ok_or(ArenaNotice::Busy)?;
    let region = player.character.position.region;
    let in_game = matches!(world.phase(player.session), Some(Phase::Game { .. }));
    let busy = player.dead
        || !in_game
        || is_caped(world, uid)
        || TRADES.contains(&world.occupation(uid))
        || world
            .guild_of(uid)
            .is_some_and(|guild| is_at_war(world, guild))
        || world.refdata().is_battlefield(region);
    let suited = in_suit(&player.character);
    let drives = || {
        world
            .companions_of(uid)
            .any(|(_, pet)| pet.kind == CosKind::Transport)
    };
    if busy {
        Err(ArenaNotice::Busy)
    } else if suited != (kind == ArenaKind::Job) {
        Err(ArenaNotice::WrongSuit)
    } else if world.rides(uid) || drives() {
        Err(ArenaNotice::Busy)
    } else {
        Ok(())
    }
}
