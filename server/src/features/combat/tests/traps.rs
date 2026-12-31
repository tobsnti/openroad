//! The traps of the wizards: what lies in wait for an enemy.

use packets::agent::ingame::{LinkAdd, SkillEvent};
use packets::Packet;

use super::super::target;
use super::curse::outside;
use super::foes::{crowd, BLUE, RED};
use super::kill::novice;
use crate::features::testing::fight::{self, against, arena, learn_one, over, refused, MANGNYANG};
use crate::features::testing::{pet_is_out, pet_rows, send, steps};
use crate::refdata::RefData;
use crate::sight;
use crate::skill_object::LOOKS;
use crate::store::{Character, Item, Position};
use crate::world::{SessionId, World};

/// SKILL_EU_WIZARD_FIREA_TRAP_A_01 and _02, for 0 MP, at once, without a rest and with a heavier
/// hit that is always the same.
const TRAPS: [&str; 2] = [
    "10283 659 1 2 0 0 0 0 0 dura 120000 lnks 14 300 1 1 trap efr 3 1 50 1 0 24 \
     att 8 100 10000 10000 0 efr 1 1 70 5 35 24 bu 40 30 10 hide 4 1 50 getv WIMD getv WIRU \
     getv FIAT",
    "10284 659 2 2 0 0 0 0 0 dura 120000 lnks 14 300 1 1 trap efr 3 1 50 1 0 24 \
     att 8 100 10000 10000 0 efr 1 1 70 5 35 24 bu 48 30 14 hide 4 1 50 getv WIMD getv WIRU \
     getv FIAT",
];

/// The Mangnyang 60 units away from Hero.
const FAR: &str = "1933\t25000\t1029.0\t0.0\t1419.0\r\n";

/// Hero, who learned [`TRAPS`], in the world of `refdata`: that, its session, its uid and that
/// of the Mangnyang.
fn wizard(mut refdata: RefData) -> (World, SessionId, u32, u32) {
    let skills = TRAPS
        .map(|line| learn_one(&mut refdata, line, false))
        .into();
    against(refdata, Character { skills, ..novice() })
}

/// Hero lays the first of [`TRAPS`]: the link to it.
fn laid(world: &mut World, session: SessionId) -> LinkAdd {
    send(world, session, fight::cast(10283));
    let told = over(world, session, 12).into_iter();
    let mut links = told.filter_map(|(_, packet)| match packet {
        Packet::LinkAdd(link) => Some(link),
        _ => None,
    });
    links.next().expect("it is laid")
}

fn is_blast(packet: &Packet) -> bool {
    matches!(packet, Packet::SkillEvent(SkillEvent::Object { .. }))
}

/// It waits for an enemy within 50 units, who takes its hit; the next within 70 takes 65 % of
/// that. Then it is gone, and the link by which its caster knows it [F OpenVSRO, e404152d5].
#[test]
fn a_trap_goes_off_under_who_comes_near() {
    let (mut world, a, uid, beside) = wizard(outside(FAR));
    let link = laid(&mut world, a);
    let trap = world.skill_objects().next().unwrap().0;
    assert_eq!((link.partner, &*link.partner_name), (trap, ""));
    let quiet = over(&mut world, a, 30);
    assert!(!quiet.iter().any(|(_, packet)| is_blast(packet)));

    let here = world.player(uid).unwrap().character.position;
    let position = Position {
        x: here.x + 40.0,
        ..here
    };
    let steps_on_it = world.place_monster(1933, position).unwrap();
    for mob in [beside, steps_on_it] {
        world.monster_mut(mob).unwrap().hp = 1_000_000;
    }
    let mut told = over(&mut world, a, 20)
        .into_iter()
        .map(|(_, packet)| packet);
    let blast = told.find(is_blast);
    let Some(Packet::SkillEvent(SkillEvent::Object { object, damage })) = &blast else {
        panic!("the trap tells what it hit");
    };
    assert_eq!(*object, trap);
    let whole = damage.entities[0].hits[0].value().unwrap().amount as f32;
    let hits = damage.entities.iter().map(|hit| {
        let amount = hit.hits[0].value().unwrap().amount as f32;
        (hit.target, (amount * 100.0 / whole).round() as u32)
    });
    let hits: Vec<_> = hits.collect();
    assert_eq!(hits, [(steps_on_it, 100), (beside, 65)]);
    let gone = told.any(|packet| match packet {
        Packet::BuffRemove(gone) => gone.buff_instance_ids == [link.buff_instance_id],
        _ => false,
    });
    assert!(gone);
    assert_eq!(world.skill_objects().count(), 0);
}

/// Whenever it is laid under an enemy, clients see it before it goes off, or they would not be
/// told of that.
#[test]
fn a_trap_under_an_enemy_is_seen_to_go_off() {
    for wait in 0..LOOKS {
        let (mut world, a, ..) = wizard(outside(MANGNYANG));
        steps(&mut world, wait);
        send(&mut world, a, fight::cast(10283));
        let told = over(&mut world, a, 30);
        assert!(told.iter().any(|(_, packet)| is_blast(packet)), "{wait}");
    }
}

/// Nobody lays one in a town (0x3018), a second one (0x3029) or one of another level beside it
/// (0x300C). It is gone once its caster is more than 300 units away [F OpenVSRO, e404152d5].
#[test]
fn a_wizard_has_one_trap_near_him() {
    let (mut world, a, ..) = wizard(arena(FAR));
    let lays = |world: &mut World, skill| refused(world, a, fight::cast(skill));
    assert_eq!(lays(&mut world, 10283), Some(0x3018));

    let (mut world, a, uid, _) = wizard(outside(FAR));
    laid(&mut world, a);
    let lays = |world: &mut World, skill| refused(world, a, fight::cast(skill));
    assert_eq!(
        [10283, 10284].map(|skill| lays(&mut world, skill)),
        [Some(0x3029), Some(0x300C)]
    );
    for (away, left) in [(299.0, 1), (2.0, 0)] {
        world.player_mut(uid).unwrap().character.position.x += away;
        steps(&mut world, 10);
        assert_eq!(world.skill_objects().count(), left, "{away}");
    }
    assert_eq!(lays(&mut world, 10284), None);
}

/// A trap of Red finds Blue and his wolf, each once.
#[test]
fn a_trap_finds_a_pet_like_its_owner() {
    let mut refdata = arena("");
    refdata.add_characters(&pet_rows()).unwrap();
    let trap = learn_one(&mut refdata, TRAPS[0], false);
    let (mut world, cast) = crowd(refdata, &[trap], &[RED, BLUE]);
    let [red, blue] = [cast[0].1, cast[1].1];
    let owner = &mut world.player_mut(blue).unwrap().character;
    owner.bag.push(Item::new(13, 1, 1));
    let here = owner.position;
    pet_is_out(&mut world, blue, 13);
    let wolf = world.companions().next().unwrap().0;
    sight::put(&mut world, wolf, here);
    let mut found: Vec<u32> = target::near(&world, red, trap, here, 50.0).collect();
    found.sort_unstable();
    let mut both = [blue, wolf];
    both.sort_unstable();
    assert_eq!(found, both);
}
