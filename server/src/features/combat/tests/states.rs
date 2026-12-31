//! The states of the Europeans that take from what one can do: the first row of each family of
//! skills that brings one, for 0 MP and with its state at every cast instead of 80 in 100.

use packets::agent::ingame::{Ailment, SkillEvent};
use packets::agent::prelude::{MovementRequest, SelectEntityRequest};

use super::super::ailment::{bring, cure, helpless, lives};
use super::super::blow::strike;
use super::super::target::{exposed, own_hp};
use super::ailing::foes;
use super::foes::{heard, hp, refused};
use super::kill::novice;
use super::skill::cast;
use crate::features::testing::fight::{against, attack, lair, learn, learn_for, MANGNYANG};
use crate::features::testing::{record, send, steps, teleport, wire, REGION};
use crate::refdata::{AttackSkill, Cure};
use crate::store::{Character, Position};
use crate::values::{self, heal, maxima};
use crate::walk::{in_world, Point};
use crate::world::World;

/// SKILL_EU_WARLOCK_SOULA_MEZ_A_01.
const SLEEP: &str = "11119 713 1 2 0 1166 10000 0 0 se 20000 100 2 tant 155";
/// SKILL_EU_WIZARD_EARTHA_ABNORMAL_A_01.
pub(super) const ROOT: &str = "10033 641 1 2 834 1500 15000 0 0 rt 10000 100 2 tant 155";
/// SKILL_EU_WIZARD_PSYCHICA_UNTOUCH_A_01.
const FEAR: &str = "10553 668 1 2 834 1500 20000 0 0 fe 10000 100 2 tant 155";
/// SKILL_EU_WARLOCK_CONFUSIONA_RANGE_A_01.
const MYOPIA: &str = "10994 701 1 2 0 500 5000 0 0 my 30000 100 3 50 tant 244";
/// SKILL_EU_WARLOCK_CONFUSIONA_HEAL_A_01.
const PANIC: &str = "11135 715 1 2 0 500 5000 0 0 cshp 15000 100 3 0 50 0 tant 244";
/// SKILL_EU_BARD_FORGETA_TARGET_A_01.
const CONFUSION: &str = "11358 738 1 2 0 2000 40000 0 0 ca 30000 100 3";
/// SKILL_EU_WIZARD_COLDA_MANADRY_A_01.
const COMBUSTION: &str = "10153 650 1 2 0 1500 15000 0 0 csmp 30000 100 2 50 50 5 tant 155";

/// The disease of SKILL_EU_WARLOCK_BLOODA_LIFEDRAIN_A_01, with 100 percent more for the chance
/// of any other instead of 20.
const DISEASE: &str = "11046 706 1 2 668 1166 5000 0 0 ds 20000 100 2 100 tant 155";
/// The darkness of MSKILL_TQ_QINSHITRAP6_ATTACK01.
const DARKNESS: &str = "12306 900 1 2 0 1000 5000 0 0 dn 30000 100 9 50 tant 1";

/// SKILL_EU_WARLOCK_BLOODA_EXPLOSION_A_01 with a time of 2 s alone and 60 HP.
const BOMB: &str = "10966 697 1 2 0 1166 5000 0 0 tb 512 100 5 60";

/// Whether `uid` walks.
fn goes(world: &World, uid: u32) -> bool {
    world.player(uid).unwrap().walk.is_some()
}

/// Blue and a Mangnyang sleep for 20 s, Blue in a motion of its own, or until the first hit
/// [F OpenVSRO, e404152d5].
#[test]
fn any_hit_wakes_who_sleeps() {
    let (mut world, [(red, a), (_, b)], sleep) = foes(SLEEP);
    let mob = world.monsters().next().unwrap().0;
    world.monster_mut(mob).unwrap().hp = 99_999;
    for sleeper in [b, mob] {
        bring(&mut world, a, sleeper, sleep, 1);
        steps(&mut world, 599);
        assert!(helpless(&world, sleeper));
        steps(&mut world, 1);
        assert!(!helpless(&world, sleeper));

        bring(&mut world, a, sleeper, sleep, 1);
        send(&mut world, red, attack(sleeper));
        steps(&mut world, 120);
        assert!(!helpless(&world, sleeper));
    }
    bring(&mut world, a, b, sleep, 1);
    teleport(&mut world, red, 969.0, 1419.0);
    assert_eq!(record(&mut world, red, b).state.unwrap().motion_state, 19);
}

/// A bolt of one hit, or a blow.
fn hit(magical: bool) -> AttackSkill {
    AttackSkill {
        hits: 1,
        percent: 100,
        adds: (60.0, 60.0),
        magical,
        ..AttackSkill::default()
    }
}

/// Who is rooted goes nowhere for 10 s, or until magic takes HP off it, but it strikes who is
/// in its reach [F OpenVSRO, e404152d5].
#[test]
fn a_root_holds_until_a_magical_hit() {
    let (mut world, [(_, a), (blue, b)], root) = foes(ROOT);
    let mob = world.monsters().next().unwrap().0;
    let away = || MovementRequest::ToLocation {
        region: REGION,
        x: 1069,
        y: 0,
        z: 1419,
    };
    send(&mut world, blue, away());
    for magical in [false, true] {
        bring(&mut world, a, b, root, 1);
        assert!(!goes(&world, b));
        send(&mut world, blue, away());
        assert!(!goes(&world, b));
        world.player_mut(b).unwrap().character.hp = 200;
        strike(&mut world, mob, b, hit(magical));
        world.step();
        send(&mut world, blue, away());
        assert_eq!(goes(&world, b), magical);
    }
    bring(&mut world, a, b, root, 1);
    assert_eq!(refused(&mut world, blue, attack(a)), None);
    steps(&mut world, 300);
    send(&mut world, blue, away());
    assert!(goes(&world, b));

    let there = Point {
        x: 1000.0,
        ..in_world(world.monster(mob).unwrap().position)
    };
    assert!(world.walk_monster(mob, there, 10.0));
    bring(&mut world, a, mob, root, 1);
    assert!(world.monster(mob).unwrap().walk.is_none());
    assert!(!world.walk_monster(mob, there, 10.0));
}

/// Who fears another neither picks nor attacks it for 10 s, and a monster lets it go
/// [F OpenVSRO, e404152d5].
#[test]
fn nobody_goes_for_whom_it_fears() {
    let (mut world, [(_, a), (blue, b)], fear) = foes(FEAR);
    let mob = world.monsters().next().unwrap().0;
    for uid in [b, mob] {
        bring(&mut world, a, uid, fear, 1);
        assert!(exposed(&world, uid, a).is_none());
    }
    assert!(exposed(&world, mob, b).is_some());
    heard(&mut world, blue);
    let picks = SelectEntityRequest { unique_id: a };
    send(&mut world, blue, picks.clone());
    assert_eq!(heard(&mut world, blue), [(0xB045, vec![2, 3, 0])]);
    assert_eq!(refused(&mut world, blue, attack(a)), Some(0x3006));
    steps(&mut world, 300);
    heard(&mut world, blue);
    send(&mut world, blue, picks);
    assert_eq!(heard(&mut world, blue)[0].1[0], 1);
    assert_eq!(refused(&mut world, blue, attack(a)), None);
}

/// A bolt that reaches 40 units reaches the Mangnyang 40 units away, but only 20 with a
/// myopia: Hero has to go nearer then [F OpenVSRO, e404152d5].
#[test]
fn who_is_short_sighted_casts_from_nearer() {
    for short in [false, true] {
        let mut refdata = lair(MANGNYANG, "0");
        let myopia = learn(&mut refdata, MYOPIA)[0];
        let bolt = "60 210 1 2 1000 1000 3000 0 0 att 8 100 16 26 100";
        let bolt = learn_for(&mut refdata, bolt, &[(21, "40"), (22, "1")]);
        let hero = Character {
            skills: vec![bolt],
            ..novice()
        };
        let (mut world, session, _, mob) = against(refdata, hero);
        let hero = teleport(&mut world, session, 939.0, 1419.0);
        world.monster_mut(mob).unwrap().still_until = 9_999;
        if short {
            bring(&mut world, mob, hero, myopia, 1);
        }
        send(&mut world, session, cast(bolt, mob));
        world.step();
        assert_eq!(goes(&world, hero), short);
    }
}

/// Who sees nothing hits half as well [F OpenVSRO, e404152d5].
#[test]
fn who_is_in_the_dark_hits_worse() {
    let (mut world, [(_, a), (_, b)], darkness) = foes(DARKNESS);
    let hit = |world: &World| values::now(world, b).hit;
    let usual = hit(&world);
    bring(&mut world, a, b, darkness, 1);
    assert_eq!(hit(&world), usual / 2);
    steps(&mut world, 900);
    assert_eq!(hit(&world), usual);
}

/// A stun that never comes does with a disease, and of who is 12 levels above it it lasts as
/// long as if it had one level more [F OpenVSRO, e404152d5].
#[test]
fn a_disease_brings_the_other_states() {
    let mut refdata = lair(MANGNYANG, "0");
    let stun = "50 205 1 2 1128 1372 4000 0 0 st 5000 0 2 tant 1";
    let skills = learn(&mut refdata, &format!("{DISEASE}\n{stun}"));
    let (mut world, _, hero, mob) = against(refdata, novice());
    world.monster_mut(mob).unwrap().data.level = 32;
    bring(&mut world, hero, mob, skills[1], 9);
    assert!(!helpless(&world, mob));
    for skill in [skills[0], skills[1]] {
        bring(&mut world, hero, mob, skill, 9);
    }
    let stunned = |_: &u32| {
        world.step();
        helpless(&world, mob)
    };
    assert_eq!((0..200).take_while(stunned).count() + 1, 143);
}

/// In panic half of what heals Blue is lost, and what it regains of MP is not
/// [F OpenVSRO, e404152d5].
#[test]
fn a_panic_halves_what_heals() {
    let (mut world, [(_, a), (_, b)], panic) = foes(PANIC);
    bring(&mut world, a, b, panic, 1);
    let c = &mut world.player_mut(b).unwrap().character;
    (c.hp, c.mp) = (100, 100);
    heal(&mut world, b, (50, 50), 1);
    let c = &world.player(b).unwrap().character;
    assert_eq!((c.hp, c.mp), (125, 150));
}

/// The panic of MSKILL_TQ_QINSHITRAP1_ATTACK01 takes a tenth of the most HP of a character
/// and of a monster every 2.1 s, but never the last [F OpenVSRO, e404152d5].
#[test]
fn a_panic_of_a_trap_takes_hp() {
    let panic = PANIC.replace("15000 100 3 0 50 0", "30000 100 9 0 50 10");
    let (mut world, [(_, a), (_, b)], panic) = foes(&panic);
    let mob = world.monsters().next().unwrap().0;
    let most = world.monster(mob).unwrap().data.max_hp;
    let part = maxima(&world.player(b).unwrap().character, &world.boosts(b)).0 / 10;
    world.player_mut(b).unwrap().character.hp = 2 * part + 1;
    for uid in [b, mob] {
        bring(&mut world, a, uid, panic, 1);
    }
    world.step();
    assert_eq!(hp(&world, b), part + 1);
    assert_eq!(*own_hp(&mut world, mob), most - most / 10);
    steps(&mut world, 126);
    assert_eq!(hp(&world, b), 1);
}

/// With a combustion Blue can have half its MP, and loses a twentieth of those every 2.1 s
/// [F OpenVSRO, e404152d5].
#[test]
fn a_combustion_takes_mp() {
    let (mut world, [(_, a), (_, b)], combustion) = foes(COMBUSTION);
    let most = |world: &World| maxima(&world.player(b).unwrap().character, &world.boosts(b)).1;
    let mp = |world: &World| world.player(b).unwrap().character.mp;
    let usual = most(&world);
    world.player_mut(b).unwrap().character.mp = usual;
    bring(&mut world, a, b, combustion, 1);
    assert_eq!(most(&world), usual / 2);
    world.step();
    assert_eq!(mp(&world), usual / 2);
    steps(&mut world, 63);
    assert_eq!(mp(&world), usual / 2 - usual / 2 / 20);
    steps(&mut world, 900);
    assert_eq!(most(&world), usual);
}

/// A bomb goes off after one of the times in its row, here 2 s, and takes its HP from who has it
/// whatever its defense, which all who see that are told (0xB0BC). Until then no hit wakes who
/// sleeps, but the bomb does. One that is cured does nothing [F OpenVSRO, e404152d5].
#[test]
fn a_bomb_goes_off_when_its_time_is_up() {
    let (mut world, [(red, a), (_, b)], skill) = foes(&format!("{BOMB} se 20000 100 2"));
    let mob = world.monsters().next().unwrap().0;
    let bursts = |world: &mut World| {
        let mut seen = heard(world, red);
        seen.retain(|(opcode, _)| *opcode == 0xB0BC);
        seen
    };
    let burst = |target: u32, killing_blow: bool| {
        let burst = SkillEvent::Explosion {
            killing_blow,
            target,
            damage: 60,
        };
        [wire(burst)]
    };
    world.player_mut(b).unwrap().character.hp = 200;
    bring(&mut world, a, b, skill, 1);
    strike(&mut world, mob, b, hit(false));
    let had = hp(&world, b);
    steps(&mut world, 59);
    assert!(helpless(&world, b));
    assert_eq!((hp(&world, b), bursts(&mut world)), (had, vec![]));
    steps(&mut world, 1);
    assert_eq!(bursts(&mut world), burst(b, false));
    assert_eq!(hp(&world, b), had - 60);
    world.step();
    assert!(!helpless(&world, b));

    *own_hp(&mut world, mob) = 60;
    bring(&mut world, a, mob, skill, 1);
    steps(&mut world, 60);
    assert_eq!(bursts(&mut world), burst(mob, true));
    assert!(!lives(&world, mob));

    bring(&mut world, a, b, skill, 1);
    let all = Cure {
        points: [0; 6],
        ends: Ailment::TimeBomb.bit(),
        level: 9,
        percent: 100,
        most: 1,
    };
    cure(&mut world, b, &all);
    steps(&mut world, 90);
    assert!(bursts(&mut world).is_empty());
}

/// A Mangnyang that is confused lets go of the hero and goes for the next one. That strikes back
/// until the first is confused no more. What the first deals counts for the hero, what the other
/// one does for nobody. A champion is not to be confused [F OpenVSRO, e404152d5].
#[test]
fn a_confused_monster_goes_for_another_one() {
    let mut refdata = lair(MANGNYANG, "0");
    let skill = learn_for(&mut refdata, CONFUSION, &[(21, "150"), (22, "1")]);
    let hero = Character {
        skills: vec![skill],
        ..novice()
    };
    let (mut world, session, hero, mob) = against(refdata, hero);
    let (ref_id, at) = world.monster(mob).map(|m| (m.ref_id, m.position)).unwrap();
    let there = Position {
        x: at.x + 40.0,
        ..at
    };
    let other = world.place_monster(ref_id, there).unwrap();
    let foes = |world: &World| [mob, other].map(|uid| world.foe_of(uid));
    let hurt_by = |world: &World, uid| {
        let all = world.monster(uid).unwrap().hurt_by.iter();
        all.map(|(by, _)| *by).collect::<Vec<_>>()
    };
    for uid in [mob, other] {
        let monster = world.monster_mut(uid).unwrap();
        (monster.hp, monster.tactics.sight) = (99_999, 100.0);
    }
    world.monster_mut(mob).unwrap().data.rarity = 1;
    assert_eq!(refused(&mut world, session, cast(skill, mob)), Some(0x3033));
    world.monster_mut(mob).unwrap().data.rarity = 0;

    world.hurt(hero, mob, 10);
    assert_eq!(foes(&world), [Some(hero), None]);
    assert_eq!(refused(&mut world, session, cast(skill, mob)), None);
    steps(&mut world, 600);
    assert_eq!(foes(&world), [Some(other), Some(mob)]);
    assert_eq!(
        (hurt_by(&world, other), hurt_by(&world, mob)),
        (vec![hero], vec![0])
    );
    steps(&mut world, 400);
    assert_eq!(foes(&world), [None, None]);
}
