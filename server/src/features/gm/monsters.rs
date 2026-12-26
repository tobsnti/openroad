//! The monsters a game master calls (0x06, 0x0C) and kills (0x0C, 0x14), and the
//! items it makes (0x07) [F OpenVSRO, e404152d5].

use crate::placed::{Dropped, GroundItem};
use crate::sight;
use crate::store::{Item, Position};
use crate::tick::STEPS_PER_SECOND;
use crate::world::World;

/// The most monsters one command calls.
const MOST: u8 = 250;

/// The most a game master's item is strengthened to.
const MOST_PLUS: u8 = 12;

/// `count` monsters of the model `ref_id`, one at least, come up where the
/// character `uid` stands, each facing another way; their unique ids. `None` if
/// that is no monster's model. The vSRO server put three on one spot 121 of 121
/// times [V capture, peer vSRO].
pub(super) fn call(
    world: &mut World,
    uid: u32,
    (ref_id, rarity): (u32, u8),
    count: u8,
) -> Option<Vec<u32>> {
    let at = world.player(uid)?.character.position;
    let own = world.refdata().monster(ref_id)?.rarity;
    let data = world.refdata().monster_as(ref_id, granted(rarity, own))?;
    let mut called = Vec::new();
    for _ in 0..count.clamp(1, MOST) {
        let heading = world.chance().u16(..);
        let mob = world.place_monster(ref_id, Position { heading, ..at })?;
        let monster = world.monster_mut(mob)?;
        (monster.data, monster.hp) = (data, data.max_hp);
        sight::monster_returned(world, mob);
        world.appeared(mob);
        called.push(mob);
    }
    Some(called)
}

/// What a monster gets of the rarity `asked` for it, of which the lower half
/// counts: a party's monster is not to be had. An ordinary monster, a champion,
/// a giant and a strong one can be had of any model; any other class is the
/// model's `own`. A unique monster and a boss stay what they are.
pub(super) fn granted(asked: u8, own: u8) -> u8 {
    match asked & 0xf {
        class @ (0 | 1 | 4 | 7) if !matches!(own, 3 | 8) => class,
        _ => own,
    }
}

/// Item `ref_id` lies where the character `uid` stands, for anybody to pick up:
/// a piece of equipment at +`value`, of anything else so many, one at least and
/// at most a stack. `None` if there is no such item. The vSRO server named
/// nobody as who dropped it, 4 of 4 times [V capture, peer vSRO].
pub(super) fn make(world: &mut World, uid: u32, ref_id: u32, value: u8) -> Option<()> {
    let at = world.player(uid)?.character.position;
    let refdata = world.refdata();
    let row = refdata.item(ref_id)?;
    let stack = u16::try_from(refdata.max_stack(ref_id)).unwrap_or(u16::MAX);
    let what = if row.is_gold() {
        let amount = value.into();
        Dropped::Gold { ref_id, amount }
    } else if row.is_equipment() {
        let plus = value.min(MOST_PLUS);
        Dropped::Item(Item {
            plus,
            ..Item::one(0, ref_id)
        })
    } else {
        Dropped::Item(Item::new(0, ref_id, u16::from(value).min(stack).max(1)))
    };
    let lies = u64::from(refdata.decay_ms(ref_id)) * STEPS_PER_SECOND / 1000;
    let heading = world.chance().u16(..);
    let item = GroundItem {
        what,
        position: Position { heading, ..at },
        owner: None,
        dropper: 0,
        decays: world.steps() + lies,
    };
    let item = world.place_ground_item(item);
    sight::item_dropped(world, item);
    Some(())
}
