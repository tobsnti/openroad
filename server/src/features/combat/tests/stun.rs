//! A stun: who has it does nothing, until it ends or a blow wakes who has it.

use packets::agent::ingame::{ObjectActionUpdate, BARS_SOURCE_DAMAGE};
use packets::agent::prelude::SelectEntityRequest;
use packets::Packet;

use super::super::ailment::{bring, helpless};
use super::super::attack::tell_hp;
use super::ailment::bars;
use super::kill::novice;
use crate::features::testing::fight::{against, attack, lair, learn, over, MANGNYANG};
use crate::features::testing::send;

/// SKILL_CH_SPEAR_STUN_A_01, with a stun in every hit instead of 20 in 100.
pub(super) const STUN: &str =
    "50 205 1 2 1128 1372 4000 402653184 92 att 5 250 37 48 250 st 5000 100 2";

/// A stun of level 2 lasts 5 s on who is of level 20 at most, and less on one above. A
/// monster may keep it off [F OpenVSRO, e404152d5].
#[test]
fn a_stun_ends_sooner_on_who_is_of_a_higher_level() {
    for (level, keeps_off, lasts) in [(20, 0, 150), (32, 0, 105), (20, 100, 0)] {
        let mut refdata = lair(MANGNYANG, "0");
        let stun = learn(&mut refdata, STUN)[0];
        let (mut world, _, hero, mob) = against(refdata, novice());
        let monster = &mut world.monster_mut(mob).unwrap().data;
        monster.level = level;
        monster.resists.stun = keeps_off;
        bring(&mut world, hero, mob, stun, 10);
        let stunned = |_: &u32| {
            world.step();
            helpless(&world, mob)
        };
        let steps = (0..200).take_while(stunned).count();
        assert_eq!(steps + usize::from(lasts > 0), lasts, "{level} {keeps_off}");
    }
}

/// Hero and a Mangnyang strike each other. Who of them is stunned strikes no more, and a
/// blow of the other wakes it, as one in four does, blocked or not. It is told with its level
/// [F OpenVSRO, e404152d5].
#[test]
fn a_blow_wakes_who_is_stunned() {
    for (on_monster, block) in [(true, 0), (true, 100), (false, 0)] {
        let mut refdata = lair(MANGNYANG, "0");
        let stun = learn(&mut refdata, &STUN.replace("5000", "60000"))[0];
        let (mut world, session, hero, mob) = against(refdata, novice());
        world.monster_mut(mob).unwrap().hp = 99_999;
        world.player_mut(hero).unwrap().character.hp = 9_999;
        send(&mut world, session, SelectEntityRequest { unique_id: mob });
        send(&mut world, session, attack(mob));
        let blow = |seen: &[(u64, Packet)], of: u32| {
            let by = |(_, packet): &&(u64, Packet)| match packet {
                Packet::ObjectActionUpdate(ObjectActionUpdate::Success { source, .. }) => {
                    *source == of
                }
                _ => false,
            };
            seen.iter().find(by).map(|(step, _)| *step)
        };
        while blow(&over(&mut world, session, 1), mob).is_none() {}

        world.monster_mut(mob).unwrap().data.block = block;
        let stunned = if on_monster { mob } else { hero };
        bring(&mut world, hero, stunned, stun, 1);
        tell_hp(&mut world, stunned, BARS_SOURCE_DAMAGE);
        let seen = over(&mut world, session, 900);
        let mut told = bars(&seen);
        told.retain(|(_, bars)| bars.unique_id == stunned && bars.bad_status.is_some());
        let first = &told[0].1;
        let state = (first.bad_status, &first.bad_status_levels[..]);
        assert_eq!(state, (Some(0x4000), &[2][..]));
        let woke = told.iter().find(|(_, bars)| bars.bad_status == Some(0));
        let (woke, _) = woke.expect("a blow wakes it");
        let next = blow(&seen, stunned);
        assert!(next.is_none_or(|next| next >= *woke), "{next:?} {woke}");
        assert_eq!(next.is_some(), on_monster);
    }
}
