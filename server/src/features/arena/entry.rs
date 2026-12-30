//! Who may register for a round and come into an arena.

use packets::agent::barena::{ArenaKind, ArenaNotice, ArenaRegistration, ArenaRequest};
use packets::agent::pet::CosKind;

use super::rounds::{self, Entry};
use super::{notify, uid_of};
use crate::features::capes::api::is_caped;
use crate::features::guild::api::is_at_war;
use crate::features::party::api::leads;
use crate::outfit::in_suit;
use crate::placed::{options, ARENA};
use crate::registrar::Group;
use crate::world::{Phase, Reason, SessionId, World};

/// The highest level that a character ever had has to be this.
const LEVEL: u8 = 20;
/// The fewest members of a party, and the fewest that come of a guild.
const PARTY: usize = 5;
const GUILD: usize = 10;

/// 0x74D3: the character registers itself, its party or its guild, or takes that back.
pub(super) fn request(
    world: &mut World,
    session: SessionId,
    request: ArenaRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let id = world
        .player(uid)
        .expect("who asks is in the game")
        .character
        .id;
    let notice = match request {
        ArenaRequest::Register {
            kind,
            game,
            members,
        } => {
            let entry = Entry {
                by: id,
                game,
                named: members,
            };
            match may_register(world, uid, kind, &entry) {
                Ok(()) => {
                    rounds::enter(world, kind, entry);
                    ArenaNotice::Registration {
                        change: ArenaRegistration::Registered { kind },
                    }
                }
                Err(notice) => notice,
            }
        }
        ArenaRequest::Cancel => match rounds::withdraw(world, id) {
            Some(kind) => ArenaNotice::Registration {
                change: ArenaRegistration::Canceled { kind },
            },
            None => ArenaNotice::Refused,
        },
    };
    notify(world, uid, notice);
    Ok(())
}

/// What the character `uid` hears of the rounds as it selects the manager of the arena
/// [F OpenVSRO, e404152d5].
pub(super) fn greeting(world: &World, uid: u32, npc: u32) -> Vec<u8> {
    let manager = world.npc(npc).filter(|npc| {
        let options = options(world.refdata(), npc.ref_id);
        options.contains(&ARENA)
    });
    let who = manager.and(world.player(uid));
    let offer = who.map(|player| rounds::offer(world, player.character.id));
    offer.map_or(vec![], |offer| offer.word().to_le_bytes().to_vec())
}

/// Whether the character `uid` may register for a round of `kind`, or why not. The order is
/// the original's [F OpenVSRO, e404152d5].
fn may_register(
    world: &World,
    uid: u32,
    kind: ArenaKind,
    entry: &Entry,
) -> Result<(), ArenaNotice> {
    let c = &world.player(uid).ok_or(ArenaNotice::Busy)?.character;
    let is_master = || world.member_class(Group::Guild, entry.by) == 2;
    let refusal = if rounds::is_registered(world, entry.by) {
        ArenaNotice::AlreadyRegistered
    } else if c.max_level < LEVEL {
        ArenaNotice::LevelTooLow
    } else if !rounds::is_open(world, kind, entry.game) {
        ArenaNotice::Shut
    } else if kind == ArenaKind::Party && !leads(world, uid) {
        ArenaNotice::NoLeader
    } else if kind == ArenaKind::Guild && !is_master() {
        ArenaNotice::NoMaster
    } else if let Err(notice) = may_come(world, uid, kind) {
        notice
    } else if kind == ArenaKind::Party && world.comrades(uid).len() < PARTY {
        ArenaNotice::PartyTooSmall
    } else if kind == ArenaKind::Guild && entry.named.len() < GUILD {
        ArenaNotice::GuildTooSmall
    } else {
        return Ok(());
    };
    Err(refusal)
}

/// The unique ids of those that `entry` brings into a round of `kind` and that are in the game:
/// the party in which who registered it is now, or who it named, as far as they are of its guild.
pub(super) fn crew(world: &World, kind: ArenaKind, entry: &Entry) -> Vec<u32> {
    let Some(uid) = uid_of(world, entry.by) else {
        return vec![];
    };
    match kind {
        ArenaKind::Random | ArenaKind::Job => vec![uid],
        ArenaKind::Party => world.comrades(uid),
        ArenaKind::Guild => {
            let guild = world.guild_of(uid);
            let named = entry.named.iter().filter_map(|id| uid_of(world, *id));
            let its = named.filter(|uid| guild.is_some() && world.guild_of(*uid) == guild);
            its.collect()
        }
    }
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
