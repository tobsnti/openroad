//! What Hero, the master of the Reds, writes on the fortress of Jangan, which they hold, and what
//! the manager tells them of their points.

use packets::agent::guild::GuildDonateRequest;
use packets::agent::guild_leadership::GP_FOR_HELPERS;
use packets::agent::siege_request::{SiegeAsk, SiegeDone, SiegeResponse};

use super::applications::{answered, asks, joins, refused};
use super::taxes::town;
use super::*;
use crate::features::siege::api::forbid_greeting;
use crate::features::siege::status;

fn writes(fortress_id: u32, text: &str) -> SiegeAsk {
    let text = text.to_owned();
    SiegeAsk::SetGreeting { fortress_id, text }
}

fn on_map(world: &World) -> String {
    status(world, 1).greeting
}

#[test]
fn the_guild_reads_the_greeting_and_a_new_holder_has_none() {
    let (mut world, [hero, kiro, zoe]) = town();
    joins(&mut world, hero.0, zoe);
    drop_frames(&mut world, &[hero, kiro, zoe]);
    let done = |done| [answered(SiegeResponse::Done(done))];
    let told = asks(&mut world, hero.0, MANAGER, writes(1, "Welcome!"));
    assert_eq!(told, done(SiegeDone::GreetingSet));
    assert_eq!(on_map(&world), "Welcome!");
    // Nothing is new, so nothing is said.
    let told = asks(&mut world, hero.0, MANAGER, writes(1, "Welcome!"));
    assert_eq!(told, []);
    let reads = SiegeAsk::Greeting { fortress_id: 1 };
    let told = asks(&mut world, zoe.0, MANAGER, reads);
    let greeting = SiegeDone::Greeting {
        fortress_id: 1,
        text: "Welcome!".to_owned(),
    };
    assert_eq!(told, done(greeting));

    assert!(give(&mut world, 1, kiro.1));
    assert_eq!(on_map(&world), "");
}

/// Each step clears away what the one before was refused for, in the original's order
/// [F OpenVSRO, e404152d5]. Zoe is one of the Reds, whose union Kiro is in.
#[test]
fn a_greeting_is_refused_for_the_first_thing_that_is_wrong() {
    let (mut world, [hero, kiro, zoe]) = town();
    joins(&mut world, hero.0, zoe);
    drop_frames(&mut world, &[hero, kiro, zoe]);
    let long = "a".repeat(121);
    assert!(forbid_greeting(&mut world, 1, true));
    let mut why = |world: &mut World, who: SessionId, ask| asks(world, who, MANAGER, ask);
    assert_eq!(why(&mut world, kiro.0, writes(3, &long)), refused(26, 3));
    let told = why(&mut world, kiro.0, writes(1, &long));
    assert_eq!(told, refused(26, 0x2806));
    let told = why(&mut world, zoe.0, writes(1, &long));
    assert_eq!(told, refused(26, 0x2807));
    let told = why(&mut world, hero.0, writes(1, &long));
    assert_eq!(told, refused(26, 0x284C));
    assert!(forbid_greeting(&mut world, 1, false));
    let told = why(&mut world, hero.0, writes(1, &long));
    assert_eq!(told, refused(26, 0x283F));
    let told = why(&mut world, hero.0, writes(1, &long[1..]));
    let done = SiegeResponse::Done(SiegeDone::GreetingSet);
    assert_eq!(told, [answered(done)]);
    assert_eq!(on_map(&world), long[1..]);

    // Whoever runs the server takes it away with the right to write another.
    assert!(forbid_greeting(&mut world, 1, true));
    assert_eq!(on_map(&world), "");
    assert!(!forbid_greeting(&mut world, 9, true));
}

/// The union of the guild comes to its manager too, but neither is its business.
#[test]
fn only_the_guild_itself_sees_its_greeting_and_what_its_points_went_for() {
    let (mut world, [hero, kiro, zoe]) = town();
    joins(&mut world, hero.0, zoe);
    let guild = world.guild_of(hero.1).unwrap();
    let before = world.spent_guild_points(guild).len();
    world.player_mut(hero.1).unwrap().character.skill_points = 3_000;
    send(&mut world, hero.0, GuildDonateRequest { amount: 3_000 });
    world.spend_guild_points(guild, hero.1, 3_000, GP_FOR_HELPERS);
    drop_frames(&mut world, &[hero, kiro, zoe]);
    for (kind, asked) in [
        (
            25,
            (|fortress_id| SiegeAsk::Greeting { fortress_id }) as fn(u32) -> SiegeAsk,
        ),
        (27, |fortress_id| SiegeAsk::PointHistory { fortress_id }),
    ] {
        let told = asks(&mut world, kiro.0, MANAGER, asked(3));
        assert_eq!(told, refused(kind, 3));
        let told = asks(&mut world, kiro.0, MANAGER, asked(1));
        assert_eq!(told, refused(kind, 0x2806));
    }
    let asked = SiegeAsk::PointHistory { fortress_id: 1 };
    let told = asks(&mut world, zoe.0, MANAGER, asked);
    let rows = world.spent_guild_points(guild);
    assert_eq!(rows.len(), before + 1);
    let last = &rows[0];
    let named = (last.member_name.as_str(), last.gp, last.reason);
    assert_eq!(named, ("Hero", 3_000, GP_FOR_HELPERS));
    let history = SiegeResponse::Done(SiegeDone::PointHistory { rows });
    assert_eq!(told, [answered(history)]);
}
