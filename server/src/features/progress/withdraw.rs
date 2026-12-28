//! What a potion takes back: levels of a skill (0x7202) or of a mastery (0x7203), a potion for
//! each. It gives back the skill points they cost, or 80 percent of them where it takes gold as
//! well. That one is used at a herb dealer. All of it [F OpenVSRO, e404152d5].

use packets::agent::ingame::{
    MasteryLevelDownRequest, MasteryLevelDownResponse, MasterySkillLevelDownResponse,
    SkillLevelDownRequest, SkillWithdrawalOffer,
};
use packets::Packet;

use super::level::gain_skill_points;
use crate::features::inventory::api::{held, take, tell_gold, tell_left};
use crate::refdata::RefData;
use crate::registrar::{Phases, Registrar};
use crate::store::Character;
use crate::talk::{self, Entry};
use crate::values;
use crate::world::{Reason, SessionId, World};

pub(crate) fn register(r: &mut Registrar) {
    r.topics(topics);
    r.handle(withdraw_skill, Phases::GAME);
    r.handle(withdraw_mastery, Phases::GAME);
}

/// The herb dealers, and the number of what each says to who has no potion.
const DEALERS: [(&str, u32); 5] = [
    ("NPC_CH_POTION", 5),
    ("NPC_WC_POTION", 5),
    ("NPC_KT_POTION", 17),
    ("NPC_EU_POTION", 22),
    ("NPC_CA_POTION", 22),
];

/// The level from which they talk about it.
const FROM_LEVEL: u8 = 20;

fn topics(world: &World, uid: u32, npc: u32) -> Vec<Entry> {
    let level = world.player(uid).map_or(0, |player| player.character.level);
    let npc = world.npc(npc);
    let name = npc.and_then(|npc| world.refdata().code_name(npc.ref_id));
    let mut dealers = DEALERS.into_iter().filter(|_| level >= FROM_LEVEL);
    let dealer = dealers.find(|(dealer, _)| name == Some(*dealer));
    let entry = |(_, refusal)| Entry::new("SN_QSP_ALL_POTION_1", explain, refusal);
    dealer.map(entry).into_iter().collect()
}

/// The dealer says what the potion does.
fn explain(world: &mut World, uid: u32, refusal: u32) {
    let entries = vec![Entry::new("SN_TALK_QSP_ALL_POTION_1_07", offer, refusal)];
    let text = "SN_TALK_QSP_ALL_POTION_1_00".to_owned();
    talk::say(world, uid, text, entries);
}

/// The client of who has such a potion opens its window for it. To anyone else the dealer says
/// the text with the number `refusal`.
fn offer(world: &mut World, uid: u32, refusal: u32) {
    let Some(player) = world.player(uid) else {
        return;
    };
    let session = player.session;
    let mut bag = player.character.bag.iter();
    if bag.any(|item| is_paid(world.refdata(), item.ref_id) == Some(true)) {
        let offer = Packet::SkillWithdrawalOffer(SkillWithdrawalOffer);
        world.send(session, offer);
        return;
    }
    let entries = vec![Entry::new("SN_TALK_COMMON_OK", explain, refusal)];
    let text = format!("SN_TALK_QSP_ALL_POTION_1_{refusal:02}");
    talk::say(world, uid, text, entries);
}

/// The potions by their code names, and whether one takes gold as well: that of the herb
/// dealers does, that of the item mall and that of a quest do not.
const POTIONS: [(&str, bool); 3] = [
    ("ITEM_QSP_ALL_POTION_1_01", true),
    ("ITEM_MALL_SKILL_RESTORATION_POTION", false),
    ("ITEM_QNO_RM_OLDWOMAN_2_02", false),
];

/// The percent of the skill points that stay away where gold is taken as well.
const KEPT: u32 = 20;

/// Why a potion is gone, as 0xB034 tells it.
const WITHDRAWN: u8 = 3;

const NOT_LEARNED: u16 = 0x7801;
const NOT_LOWER: u16 = 0x7802;
const IMPOSSIBLE: u16 = 0x7803;
const GOLD_SHORT: u16 = 0x7804;
const POTIONS_SHORT: u16 = 0x7805;
const STILL_NEEDED: u16 = 0x7806;

/// A skill or a mastery that is to go down from `level` to `new`.
struct Descent {
    level: u8,
    new: u8,
    /// Of each level it loses the skill points that it cost, and its grade, by which it takes
    /// gold: the mastery level that a skill asks for, or the level that a mastery had before.
    lost: Vec<(u32, u32)>,
    /// Whether a skill of the character asks for more than `new`.
    needed: bool,
}

/// What a descent takes, and the skill points that come back.
struct Price {
    potion: u32,
    levels: u8,
    gold: u64,
    points: u32,
}

/// 0x7202: the skill goes down to a lower level, or is forgotten at level 0. What it had
/// running ends, and the client hears `01` with the skill of the new level, or with the old one
/// if it is forgotten.
fn withdraw_skill(
    world: &mut World,
    session: SessionId,
    request: SkillLevelDownRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let (potion, old) = (request.ref_item_id, request.ref_skill_id);
    let (c, refdata) = (character(world, uid), world.refdata());
    let paid = is_paid(refdata, potion).ok_or(Reason::NotHandled)?;
    let lowered = lowered_skill(c, refdata, old, request.new_level);
    let priced = lowered.and_then(|(descent, new)| {
        let price = price(c, refdata, potion, paid, &descent)?;
        match new {
            None if descent.new > 0 => Err(IMPOSSIBLE),
            new => Ok((price, new)),
        }
    });
    match priced {
        Ok((price, new)) => {
            let c = &mut world.player_mut(uid).expect("in the game").character;
            c.skills.retain(|skill| *skill != old);
            c.skills.extend(new);
            world.unlearned(uid, old);
            let new_skill_id = new.unwrap_or(old);
            let done = MasterySkillLevelDownResponse::Success { new_skill_id };
            settle(
                world,
                uid,
                price,
                Packet::MasterySkillLevelDownResponse(done),
            );
        }
        Err(code) => {
            let refused = MasterySkillLevelDownResponse::Failure(code);
            world.send(session, Packet::MasterySkillLevelDownResponse(refused));
        }
    }
    Ok(())
}

/// 0x7203: the same for a mastery.
fn withdraw_mastery(
    world: &mut World,
    session: SessionId,
    request: MasteryLevelDownRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let (potion, id, new) = (request.ref_item_id, request.mastery_id, request.new_level);
    let (c, refdata) = (character(world, uid), world.refdata());
    let paid = is_paid(refdata, potion).ok_or(Reason::NotHandled)?;
    let lowered = lowered_mastery(c, refdata, id, new);
    match lowered.and_then(|descent| price(c, refdata, potion, paid, &descent)) {
        Ok(price) => {
            let c = &mut world.player_mut(uid).expect("in the game").character;
            let mut masteries = c.masteries.iter_mut();
            masteries
                .find(|(own, _)| *own == id)
                .expect("it goes down")
                .1 = new;
            let done = MasteryLevelDownResponse::Success {
                mastery_id: id,
                new_level: new,
            };
            settle(world, uid, price, Packet::MasteryLevelDownResponse(done));
        }
        Err(code) => {
            let refused = MasteryLevelDownResponse::Failure(code);
            world.send(session, Packet::MasteryLevelDownResponse(refused));
        }
    }
    Ok(())
}

fn character(world: &World, uid: u32) -> &Character {
    &world.player(uid).expect("in the game").character
}

/// Whether the potion `ref_id` takes gold as well, `None` for any other item, to which the
/// original does not answer.
fn is_paid(refdata: &RefData, ref_id: u32) -> Option<bool> {
    let name = refdata.item(ref_id)?.code_name();
    let mut potions = POTIONS.into_iter();
    potions.find_map(|(potion, paid)| (name == potion).then_some(paid))
}

/// How the skill `id` of `c` goes down to the level `new`, and the skill it is then, if it has
/// that level.
fn lowered_skill(
    c: &Character,
    refdata: &RefData,
    id: u32,
    new: u8,
) -> Result<(Descent, Option<u32>), u16> {
    let row = refdata.skill(id).filter(|_| c.skills.contains(&id));
    let row = row.ok_or(NOT_LEARNED)?;
    let (group, level) = (row.group_id(), row.basic_level());
    let levels = refdata.skill_levels(group);
    let lost = levels.range(..=level).filter(|(at, _)| **at > new);
    let lost = lost.map(|(_, row)| (row.sp_cost(), row.mastery_req().map_or(0, |of| of.1)));
    let others = c.skills.iter().filter(|other| **other != id);
    let mut asked = others
        .filter_map(|other| refdata.skill(*other))
        .flat_map(|row| row.skill_prereqs());
    let descent = Descent {
        level,
        new,
        lost: lost.collect(),
        needed: asked.any(|(of, at)| of == group && (new == 0 || at > new)),
    };
    Ok((descent, levels.get(&new).map(|row| row.id())))
}

/// How the mastery `id` of `c` goes down to the level `new`.
fn lowered_mastery(c: &Character, refdata: &RefData, id: u32, new: u8) -> Result<Descent, u16> {
    let mastery = c.masteries.iter().find(|(own, _)| *own == id);
    let (_, level) = *mastery.ok_or(NOT_LEARNED)?;
    let cost = |level| refdata.levels().mastery_sp_cost(level).unwrap_or(0);
    let rows = c.skills.iter().filter_map(|skill| refdata.skill(*skill));
    let mut asked = rows.filter_map(|row| row.mastery_req());
    Ok(Descent {
        level,
        new,
        lost: (new..level).map(|at| (cost(at), at.into())).collect(),
        needed: asked.any(|(of, at)| of == id && at > u32::from(new)),
    })
}

/// What `descent` takes of `c`, or why it cannot be, in the order that the original checks. Only
/// a first level may give nothing back: that of a mastery is free.
fn price(
    c: &Character,
    refdata: &RefData,
    potion: u32,
    paid: bool,
    descent: &Descent,
) -> Result<Price, u16> {
    let Descent { level, new, .. } = *descent;
    if new > 0 && level <= new {
        return Err(NOT_LOWER);
    }
    let levels = level - new;
    let points: u32 = descent.lost.iter().map(|(points, _)| points).sum();
    let grades = descent.lost.iter().map(|(_, grade)| *grade);
    let price = match paid {
        true => Price {
            potion,
            levels,
            gold: grades.map(|grade| gold_for(c, refdata, grade)).sum(),
            points: points - points * KEPT / 100,
        },
        false => Price {
            potion,
            levels,
            gold: 0,
            points,
        },
    };
    let nothing = price.points == 0 && level > 1;
    if levels == 0 || paid && price.gold == 0 {
        Err(IMPOSSIBLE)
    } else if price.gold > c.gold {
        Err(GOLD_SHORT)
    } else if held(&c.bag, potion) < u32::from(levels) {
        Err(POTIONS_SHORT)
    } else if descent.needed {
        Err(STILL_NEEDED)
    } else if nothing {
        Err(IMPOSSIBLE)
    } else {
        Ok(price)
    }
}

/// The gold that a level of this `grade` takes of `c`: by the least that a monster of the
/// highest level it had drops.
fn gold_for(c: &Character, refdata: &RefData, grade: u32) -> u64 {
    let drops = refdata.gold_at(c.max_level).map_or(0, |gold| *gold.start());
    let base = f64::from(drops) / 0.8 * 80.0;
    ((f64::from(grade) / 10.0 + 1.0) * base + 0.5) as u64
}

/// `uid` pays `price` and gets its points back, and its client hears of it with the `answer`,
/// which its values follow (0x303D).
fn settle(world: &mut World, uid: u32, price: Price, answer: Packet) {
    let session = world.player(uid).expect("in the game").session;
    let left = take(world, uid, price.potion, price.levels.into());
    let (fewer, gone): (Vec<_>, Vec<_>) = left.into_iter().partition(|left| left.count > 0);
    for left in &fewer {
        tell_left(world, session, left, WITHDRAWN);
    }
    if price.gold > 0 {
        let c = &mut world.player_mut(uid).expect("in the game").character;
        c.gold -= price.gold;
        tell_gold(world, uid, 0);
    }
    if price.points > 0 {
        gain_skill_points(world, uid, price.points, 1);
    }
    world.send(session, answer);
    values::tell(world, uid);
    for left in &gone {
        tell_left(world, session, left, WITHDRAWN);
    }
}
