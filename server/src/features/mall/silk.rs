//! The silk of the accounts: what each has, and what it was granted.

use packets::agent::ingame::SilkUpdate;
use packets::agent::mall::{SilkKind, SilkNotice};
use packets::Packet;

use crate::clock::unix_now;
use crate::persist::Kept;
use crate::registrar::Registrar;
use crate::world::World;

pub(super) fn register(r: &mut Registrar) {
    r.persist::<Silk>("mall", &[include_str!("migrations/0001_silk.sql")]);
    r.on_enter(tell);
}

pub(super) struct Silk {
    /// By the accounts' ids. One that was never granted any has no entry.
    pub purses: Kept<Purse>,
    /// By their numbers, the oldest first.
    pub grants: Kept<Grant>,
}

/// How much of each [`SilkKind`] an account has.
#[derive(Clone, Copy, Default)]
pub(super) struct Purse(pub [u32; 3]);

#[derive(Clone)]
pub(super) struct Grant {
    pub account: u32,
    /// A [`SilkKind`].
    pub kind: u8,
    pub amount: u32,
    /// In seconds since 1970.
    pub at: u64,
}

/// What the client says of a grant, by its [`SilkKind`].
const REASONS: [u8; 3] = [SilkNotice::GIFT, SilkNotice::ACTIVITY, SilkNotice::POINTS];

/// The original's refusal of who has too little silk [F OpenVSRO, e404152d5].
const NOT_ENOUGH_SILK: u16 = 0x1880;

fn purse(world: &World, account: u32) -> Purse {
    let purse = world.state::<Silk>().purses.get(account);
    purse.copied().unwrap_or_default()
}

/// The client of the character `uid` is told what its account has (0x3153), as it
/// comes into the game and after every change [F OpenVSRO, e404152d5].
fn tell(world: &mut World, uid: u32) {
    let (Some(account), Some(session)) = (world.jid(uid), world.session_of(uid)) else {
        return;
    };
    let Purse([own, gift, point]) = purse(world, account);
    world.send(session, Packet::SilkUpdate(SilkUpdate { own, gift, point }));
}

/// The account that plays the character `uid` pays `price` with its own silk. A
/// price in silk takes neither gift silk nor points [F OpenVSRO, e404152d5], and
/// none of the user's data is in those.
pub(super) fn pay(world: &mut World, uid: u32, price: u64) -> Result<(), u16> {
    let account = world.jid(uid).ok_or(NOT_ENOUGH_SILK)?;
    let mut purse = purse(world, account);
    let own = &mut purse.0[SilkKind::Own as usize];
    let price = u32::try_from(price).map_err(|_| NOT_ENOUGH_SILK)?;
    *own = own.checked_sub(price).ok_or(NOT_ENOUGH_SILK)?;
    world.state_mut::<Silk>().purses.insert(account, purse);
    tell(world, uid);
    Ok(())
}

/// The account that plays the character `uid` gets as much of each [`SilkKind`] as
/// `silk` says. Its client is told of each, and then what the account has now.
/// Whether there is such a character in the game.
pub fn grant(world: &mut World, uid: u32, silk: [u32; 3]) -> bool {
    let (Some(account), Some(session)) = (world.jid(uid), world.session_of(uid)) else {
        return false;
    };
    let mut purse = purse(world, account);
    for (kind, amount) in (0_u8..).zip(silk).filter(|(_, amount)| *amount > 0) {
        let held = &mut purse.0[usize::from(kind)];
        *held = held.saturating_add(amount);
        let number = world.next_number("mall");
        let grant = Grant {
            account,
            kind,
            amount,
            at: unix_now(),
        };
        world.state_mut::<Silk>().grants.insert(number, grant);
        let notice = SilkNotice {
            reason: REASONS[usize::from(kind)],
            kind,
            amount,
        };
        world.send(session, Packet::SilkNotice(notice));
    }
    world.state_mut::<Silk>().purses.insert(account, purse);
    tell(world, uid);
    true
}
