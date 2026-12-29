//! The crests of guilds and unions [F OpenVSRO, e404152d5]. The master of a guild registers one
//! with an item, whose request brings the picture, and deletes it with another. For a union the
//! master of its master guild does so, and the crest is kept with that guild.
//!
//! Everybody in the game gets the picture, for a crest stands by the names of all members. How
//! it comes is ours ([`packets::agent::guild_crest`]).

use std::collections::BTreeSet;

use packets::agent::guild_crest::{CrestPicture, CrestUpdate};
use packets::agent::inventory::ItemUseRequest;
use packets::Packet;

use super::codes::*;
use super::roster::{guild, guild_mut, guild_of, here, player, Guilds};
use super::union;
use crate::registrar::Registrar;
use crate::world::{SessionId, World};

pub(super) fn register(r: &mut Registrar) {
    r.state::<Shown>();
    r.item_with((3, 3, 12, 2), may_use, change);
    r.on_enter(enters);
    r.on_leave(leaves);
}

/// The level a guild needs for a crest, and its union's master guild for that of the union.
const FROM_LEVEL: u8 = 4;
const UNION_FROM_LEVEL: u8 = 5;

/// The crest of a guild, or of the union that it is the master guild of.
#[derive(Clone, Default)]
pub(super) struct Crest {
    /// The revision of the last one. The next gets another, also after a deletion.
    pub last: u32,
    pub picture: Option<Box<CrestPicture>>,
}

impl Crest {
    /// The revision of the crest there is, or 0.
    pub fn revision(&self) -> u32 {
        self.picture.as_ref().map_or(0, |_| self.last)
    }
}

/// The revision of the crest of the union that the guild `number` is in, or 0.
pub(super) fn of_union(world: &World, number: u32) -> u32 {
    let union = guild(world, number).union;
    union.map_or(0, |union| guild(world, union).union_crest.revision())
}

/// The sessions whose clients have the picture of every crest.
#[derive(Default)]
struct Shown(BTreeSet<SessionId>);

/// Whether the item is for the crest of a union, and whether it deletes: the first two
/// parameters of its row, 1 for no and 2 for yes.
fn purpose(world: &World, ref_id: u32) -> Option<(bool, bool)> {
    let row = world.refdata().item(ref_id)?;
    let is = |n| match row.param(n)? {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    };
    Some((is(1)?, is(2)?))
}

fn may_use(world: &World, uid: u32, ref_id: u32, request: &ItemUseRequest) -> Result<(), u16> {
    let (of_union, deletes) = purpose(world, ref_id).ok_or(CREST_STAYS)?;
    let (number, place) = guild_of(world, uid).ok_or(NO_GUILD_FOR_CREST)?;
    let guild = guild(world, number);
    let (crest, from_level) = match of_union {
        true => (&guild.union_crest, UNION_FROM_LEVEL),
        false => (&guild.crest, FROM_LEVEL),
    };
    if guild.level < from_level {
        return Err(TOO_LOW_FOR_CREST);
    }
    if !guild.is_master(place) {
        return Err(NOT_QUALIFIED);
    }
    if of_union && guild.union.ok_or(NO_UNION_FOR_CREST)? != number {
        return Err(NOT_QUALIFIED);
    }
    let brings_one = matches!(request, ItemUseRequest::WithCrest { .. });
    match crest.picture.is_some() == deletes && brings_one != deletes {
        true => Ok(()),
        false => Err(CREST_STAYS),
    }
}

/// Everybody gets the picture first. Then the members hear of the crest, and who sees one.
fn change(world: &mut World, uid: u32, ref_id: u32, request: ItemUseRequest) {
    let asked = "it was asked whether the character may";
    let (of_union, _) = purpose(world, ref_id).expect(asked);
    let (number, _) = guild_of(world, uid).expect(asked);
    let guild = guild_mut(world, number);
    let crest = match of_union {
        true => &mut guild.union_crest,
        false => &mut guild.crest,
    };
    crest.picture = match request {
        ItemUseRequest::WithCrest { picture, .. } => {
            crest.last += 1;
            Some(picture)
        }
        _ => None,
    };
    let revision = crest.revision();
    if let Some(picture) = picture(number, of_union, crest) {
        let all: Vec<_> = world.players().map(|(_, p)| p.session).collect();
        world.broadcast(&all, picture);
        // Who loads a place now takes no frame, and gets every picture when it is back.
        world.state_mut::<Shown>().0 = all.into_iter().collect();
    }
    let guilds = match of_union {
        true => union::guilds(world, number),
        false => vec![number],
    };
    tell(world, &guilds, number, of_union, revision);
}

/// The crest of the guild `number`, or of its union with these guilds, has this revision now.
fn tell(world: &mut World, guilds: &[u32], number: u32, of_union: bool, revision: u32) {
    let mut names = guilds.iter().map(|n| guild(world, *n).name.clone());
    let update = match of_union {
        true => CrestUpdate::Union {
            union_id: number,
            guild_names: names.collect(),
            revision,
        },
        false => CrestUpdate::Guild {
            guild_id: number,
            guild_name: names.next().expect("it is one guild"),
            revision,
        },
    };
    let mut hearers = BTreeSet::new();
    for (uid, member) in guilds.iter().flat_map(|n| here(world, *n)) {
        hearers.insert(member.session);
        hearers.extend(world.observers(uid));
    }
    let hearers = Vec::from_iter(hearers);
    world.broadcast(&hearers, Packet::CrestUpdate(update));
}

/// What the crest of the guild `number` looks like, or that of its union.
fn picture(number: u32, of_union: bool, crest: &Crest) -> Option<Packet> {
    let picture = **crest.picture.as_ref()?;
    Some(Packet::CrestUpdate(match of_union {
        true => CrestUpdate::UnionPicture {
            union_id: number,
            picture,
        },
        false => CrestUpdate::GuildPicture {
            guild_id: number,
            picture,
        },
    }))
}

/// The client gets every picture after its login, and after a teleport during which there
/// was a new one.
fn enters(world: &mut World, uid: u32) {
    let session = player(world, uid).session;
    if !world.state_mut::<Shown>().0.insert(session) {
        return;
    }
    let open = world.state::<Guilds>().open.iter();
    let pictures = open.flat_map(|(number, guild)| {
        let crests = [(false, &guild.crest), (true, &guild.union_crest)];
        crests.map(|(of_union, crest)| picture(number, of_union, crest))
    });
    for picture in pictures.flatten().collect::<Vec<_>>() {
        world.send(session, picture);
    }
}

fn leaves(world: &mut World, uid: u32) {
    if world.session_of(uid).is_none() {
        let session = player(world, uid).session;
        world.state_mut::<Shown>().0.remove(&session);
    }
}
