//! Drinks by itself what the player has set.
//!
//! Idea: when the server says something about the player's bars (0x3057), each of
//! the three potions is looked at. One that is needed is asked for as a pressed
//! slot would, and is looked at again after the delay of the settings, until it is
//! not needed any more [F OpenVSRO, e404152d5].

use std::time::Duration;

use bevy::prelude::*;

use packets::agent::prelude::{Ailment, EntityBarsUpdate};

use super::model::{AutoPotionSettings, Potion};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::underbar::cast::UseItemRequest;
use crate::plugins::hud::underbar::model::{QuickSlots, SlotAction};
use crate::plugins::net::entities::{EntityAilments, NetworkId};
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientItemData, Tables};

/// Asks for every potion that is needed and whose delay is over.
pub fn drink(
    mut bars: MessageReader<EntityBarsUpdate>,
    players: Query<(&NetworkId, Option<&EntityAilments>), With<Player>>,
    vitals: Res<PlayerVitals>,
    settings: Res<AutoPotionSettings>,
    quickslots: Res<QuickSlots>,
    tables: Res<Tables>,
    time: Res<Time>,
    mut clocks: Local<[Option<Duration>; 3]>,
    mut uses: MessageWriter<UseItemRequest>,
) {
    let Ok((id, ailments)) = players.single() else {
        return;
    };
    if settings.is_changed() {
        *clocks = default();
    }
    // Counted to the end, so that none is left for the next frame.
    let told = bars.read().filter(|bars| bars.unique_id == id.0).count() > 0;
    let ailments = ailments.map(|ailments| ailments.0).unwrap_or_default();
    let now = time.elapsed();
    let kinds = [Potion::Hp, Potion::Mp, Potion::Cure].into_iter();
    for ((kind, potion), clock) in kinds.zip(settings.potions).zip(clocks.iter_mut()) {
        if !clock.map_or(told, |over| over <= now) {
            continue;
        }
        let (low, of_no_use) = match kind {
            Potion::Hp => (
                at_or_below(potion.percent, vitals.hp, vitals.max_hp),
                ailments.has(Ailment::Zombie),
            ),
            Potion::Mp => (at_or_below(potion.percent, vitals.mp, vitals.max_mp), false),
            Potion::Cure => (!ailments.is_empty(), ailments.has(Ailment::Stun)),
        };
        let needed = potion.on && low && vitals.hp > 0;
        *clock = needed.then(|| now + settings.interval());
        if !needed || of_no_use {
            continue;
        }
        let slot = quickslots.slots[usize::from(potion.slot)];
        if let Some(ref_id) = drinkable(slot, &tables.item_data) {
            uses.write(UseItemRequest {
                ref_id,
                slot: None,
                target_slot: None,
            });
        }
    }
}

/// Whether `points` are this share of `max` or less. Without a `max` nobody knows.
fn at_or_below(percent: u8, points: u32, max: Option<u32>) -> bool {
    max.is_some_and(|max| u64::from(points) <= u64::from(max) * u64::from(percent) / 100)
}

/// What `slot` holds, if it is a potion or a cure. Which of them it is stays the
/// player's business, as in the original.
fn drinkable(slot: Option<SlotAction>, items: &ClientItemData) -> Option<u32> {
    let Some(SlotAction::Item { ref_id }) = slot else {
        return None;
    };
    let type_ids = items.get(&(ref_id as i32))?.type_ids()?;
    matches!(type_ids, (3, 3, 1 | 2, _)).then_some(ref_id)
}

#[cfg(test)]
mod tests {
    use packets::agent::prelude::BadStatus;

    use super::super::model::AutoPotion;
    use super::*;
    use crate::assets::textdata::itemdata::ItemData;

    const ME: u32 = 7;
    const HERB: u32 = 5;
    const MANA: u32 = 12;
    const PILL: u32 = 55;
    const SWORD: u32 = 71;

    /// A player with half of the HP and of the MP, and all three potions on: at
    /// half, from the first three slots, every 500 ms.
    fn wounded() -> App {
        let rows = [
            (HERB, [3, 3, 1, 1]),
            (MANA, [3, 3, 1, 2]),
            (PILL, [3, 3, 2, 6]),
            (SWORD, [3, 1, 6, 2]),
        ];
        let rows = rows.map(|(ref_id, type_ids)| {
            let mut fields = vec![String::from("0"); 161];
            for (field, id) in (9..).zip(type_ids) {
                fields[field] = id.to_string();
            }
            (ref_id as i32, crate::assets::textdata::test_row(fields))
        });
        let mut quickslots = QuickSlots::default();
        for (slot, ref_id) in [HERB, MANA, PILL].into_iter().enumerate() {
            quickslots.slots[slot] = Some(SlotAction::Item { ref_id });
        }
        let potions = [0, 1, 2].map(|slot| AutoPotion {
            on: true,
            percent: 50,
            slot,
        });
        let mut app = App::new();
        app.insert_resource(Tables {
            item_data: ClientItemData::from_data(ItemData(rows.into())),
            ..default()
        })
        .insert_resource(quickslots)
        .insert_resource(AutoPotionSettings {
            potions,
            own_delay: false,
            delay: 5,
        })
        .insert_resource(PlayerVitals {
            hp: 100,
            max_hp: Some(200),
            mp: 100,
            max_mp: Some(200),
            ..default()
        })
        .init_resource::<Time>()
        .add_message::<EntityBarsUpdate>()
        .add_message::<UseItemRequest>()
        .add_systems(Update, drink);
        app.world_mut().spawn((Player, NetworkId(ME)));
        app
    }

    /// The server says something about the bars of `whom`.
    fn tell(app: &mut App, whom: u32) {
        app.world_mut().write_message(EntityBarsUpdate {
            unique_id: whom,
            source: 0,
            flag: 0,
            hp: None,
            mp: None,
            unknown16: None,
            bad_status: None,
            bad_status_levels: Vec::new(),
        });
    }

    /// What is asked for in the frame after so many milliseconds.
    fn drunk_after(app: &mut App, millis: u64) -> Vec<u32> {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_millis(millis));
        app.update();
        let mut uses = app.world_mut().resource_mut::<Messages<UseItemRequest>>();
        uses.drain().map(|asked| asked.ref_id).collect()
    }

    fn vitals(app: &mut App) -> Mut<'_, PlayerVitals> {
        app.world_mut().resource_mut::<PlayerVitals>()
    }

    #[test]
    fn what_is_low_is_drunk_until_it_is_not() {
        let mut app = wounded();
        tell(&mut app, ME + 1);
        assert!(drunk_after(&mut app, 0).is_empty());
        tell(&mut app, ME);
        assert_eq!(drunk_after(&mut app, 0), [HERB, MANA]);

        tell(&mut app, ME);
        assert!(drunk_after(&mut app, 499).is_empty());
        assert_eq!(drunk_after(&mut app, 1), [HERB, MANA]);

        vitals(&mut app).mp = 101;
        assert_eq!(drunk_after(&mut app, 500), [HERB]);
        vitals(&mut app).mp = 100;
        assert!(drunk_after(&mut app, 499).is_empty());
        tell(&mut app, ME);
        assert_eq!(drunk_after(&mut app, 0), [MANA]);
    }

    #[test]
    fn new_settings_start_over() {
        let mut app = wounded();
        tell(&mut app, ME);
        assert_eq!(drunk_after(&mut app, 0), [HERB, MANA]);
        let mut settings = app.world_mut().resource_mut::<AutoPotionSettings>();
        settings.potions[1].on = false;
        tell(&mut app, ME);
        assert_eq!(drunk_after(&mut app, 0), [HERB]);
    }

    /// A zombie takes no HP potion and the stunned take no cure, until it is over.
    #[test]
    fn an_ailment_asks_for_the_cure() {
        for (ailment, drunk) in [
            (Ailment::Burn, &[HERB, MANA, PILL][..]),
            (Ailment::Zombie, &[MANA, PILL]),
            (Ailment::Stun, &[HERB, MANA]),
        ] {
            let mut app = wounded();
            let mut players = app.world_mut().query_filtered::<Entity, With<Player>>();
            let me = players.single(app.world()).unwrap();
            let suffer = |app: &mut App, status| {
                let mut me = app.world_mut().entity_mut(me);
                me.insert(EntityAilments(BadStatus(status)));
            };
            suffer(&mut app, ailment.bit());
            tell(&mut app, ME);
            assert_eq!(drunk_after(&mut app, 0), drunk, "{ailment:?}");
            suffer(&mut app, 0);
            assert_eq!(drunk_after(&mut app, 500), [HERB, MANA], "{ailment:?}");
        }
    }

    #[test]
    fn nothing_but_a_potion_is_drunk() {
        let mut app = wounded();
        let mut quickslots = app.world_mut().resource_mut::<QuickSlots>();
        quickslots.slots[0] = Some(SlotAction::Skill { ref_id: HERB });
        quickslots.slots[1] = Some(SlotAction::Item { ref_id: SWORD });
        tell(&mut app, ME);
        assert!(drunk_after(&mut app, 0).is_empty());
    }

    #[test]
    fn the_dead_drink_nothing() {
        let mut app = wounded();
        vitals(&mut app).hp = 0;
        tell(&mut app, ME);
        assert!(drunk_after(&mut app, 0).is_empty());
    }
}
