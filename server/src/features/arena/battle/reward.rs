//! What a match brings its members [F OpenVSRO, e404152d5].

use packets::agent::barena::{ArenaKind, ArenaNotice, ArenaOutcome, ArenaUpdate};

use super::{notify, tell};
use crate::features::inventory::api::{stow, tell_given, GIVEN};
use crate::features::progress::api::gain;
use crate::store::Item;
use crate::world::World;

/// `ITEM_ETC_ARENA_COIN`, with which characters pay for some things.
const COIN: u32 = 25_834;

/// The character `uid` gets arena coins, as far as its bag has a place for them, and `rate`
/// times the EXP of a monster of its level as SP-EXP. Its client shows all that beside the
/// `outcome`.
pub(super) fn give(
    world: &mut World,
    uid: u32,
    (kind, outcome): (ArenaKind, ArenaOutcome),
    rate: f32,
) {
    let won = outcome == ArenaOutcome::Won;
    let coins = match kind {
        ArenaKind::Random | ArenaKind::Party => [1, 5][usize::from(won)],
        ArenaKind::Guild | ArenaKind::Job => [2, 7][usize::from(won)],
    };
    let player = world.player(uid).expect("who gets it is in the arena");
    let (session, level) = (player.session, player.character.level);
    match stow(world, uid, Item::new(0, COIN, coins), GIVEN) {
        Ok(got) => tell_given(world, session, &got),
        Err(_) => notify(world, uid, ArenaNotice::BagFull),
    }
    let exp = world.refdata().levels().mob_exp(level).unwrap_or(0);
    let skill_exp = (f64::from(rate) * f64::from(exp)) as u32;
    gain(world, uid, uid, 0, skill_exp);
    let coins = coins as u8;
    tell(
        world,
        uid,
        ArenaUpdate::Rewards {
            kind,
            outcome,
            coins,
            skill_exp,
        },
    );
}
