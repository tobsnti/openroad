//! What the store has of the guilds, for the next server.

use super::*;
use crate::features::guild::penalty::Penalties;
use crate::features::testing::{choosing, enter, on_store};
use crate::store::AccountId;

/// The next server, after this one ended without a logout.
fn restart(mut world: World) -> World {
    on_store(world.take_store(), refdata(), |_| {})
}

/// The guild is there, and Hero has paid for it once.
#[test]
fn a_guild_outlives_the_server_with_what_it_cost() {
    let mut world = restart(two().0);
    let (hero, hero_uid) = enter(&mut world, "Hero");
    let members = [as_member(1, "Hero", true), as_member(2, "Kiro", true)];
    let mut to_hero = stream(&members).to_vec();
    to_hero.extend([tag(hero_uid, true), there(1, true)]);
    assert_eq!(told(&mut world, hero), to_hero);
    assert_eq!(world.player(hero_uid).unwrap().character.gold, 100_000);
}

/// Kiro is in no guild any more, and has the penalty.
#[test]
fn a_penalty_outlives_the_server() {
    let (mut world, [(hero, _), ..], _) = two();
    expel(&mut world, hero, "Kiro");
    let mut world = restart(world);
    let (hero, _) = enter(&mut world, "Hero");
    let (_, kiro_uid) = enter(&mut world, "Kiro");
    told(&mut world, hero);
    invite(&mut world, hero, kiro_uid);
    assert_eq!(told(&mut world, hero), [(0xB0F3, refusal(0x4C3D))]);
}

/// Its name is free again, its number is not.
#[test]
fn a_disbanded_guild_is_gone_for_good() {
    let (mut world, [(hero, _), ..], npc) = guild();
    disband(&mut world, hero, npc);
    let mut world = restart(world);
    let (kiro, _) = enter(&mut world, "Kiro");
    let npc = general(&world);
    talk(&mut world, kiro, npc);
    world.take_frames(kiro);
    found(&mut world, kiro, npc, "OpenRoad");
    let answer = &told(&mut world, kiro)[1];
    assert_eq!((answer.0, &answer.1[..5]), (0xB0F0, &[1, 2, 0, 0, 0][..]));
}

/// The character `uid` logs out, and is erased as 7 days after its deletion.
fn erase(world: &mut World, session: SessionId, uid: u32) {
    let character = world.player(uid).unwrap().character.clone();
    world.disconnect(session);
    let account = AccountId(character.id);
    world.act(|world| world.erase_character(account, &character));
}

/// Kiro is a member, and Rin was thrown out. The store would refuse to erase
/// them with a row of the guilds left.
#[test]
fn who_is_erased_leaves_no_row() {
    let (mut world, [(hero, _), (kiro, kiro_uid), (rin, rin_uid)], _) = two();
    invite(&mut world, hero, rin_uid);
    answer(&mut world, rin, &[1, 1]);
    expel(&mut world, hero, "Rin");
    world.take_frames(hero);
    erase(&mut world, kiro, kiro_uid);
    let gone = (0x38F5, vec![3, 2, 0, 0, 0, 1]);
    assert_eq!(told(&mut world, hero), [there(2, false), gone]);
    erase(&mut world, rin, rin_uid);

    let mut world = restart(world);
    assert_eq!(world.state::<Penalties>().0.iter().count(), 0);
    let (hero, _) = enter(&mut world, "Hero");
    let alone = stream(&[as_member(1, "Hero", true)]);
    assert_eq!(told(&mut world, hero)[..3], alone);
}

/// It was handed the guild when it was deleted already.
#[test]
fn a_guild_ends_with_its_master() {
    let (mut world, [(hero, hero_uid), (kiro, kiro_uid), _], _) = two();
    erase(&mut world, hero, hero_uid);
    let to_kiro = [there(1, false), (0x38F5, vec![1]), untag(kiro_uid)];
    assert_eq!(told(&mut world, kiro), to_kiro);
}

#[test]
fn the_lobby_does_not_delete_a_master() {
    let (mut world, [(hero, _), ..], _) = guild();
    world.disconnect(hero);
    let hero = choosing(&mut world, "Hero");
    world.take_frames(hero);
    let delete = [&[3][..], &text("Hero")].concat();
    world.receive(hero, 0x7007, Bytes::from(delete));
    let refused = [(0xB007, vec![3, 2, 0x02, 0x04])];
    assert_eq!(testing::frames(&mut world, hero), refused);
}
