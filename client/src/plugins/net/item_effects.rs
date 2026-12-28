//! What an item sets for a time, such as a scroll of experience (0x325F, 0x3261).
//!
//! Idea: the server says when such a parameter starts, with the seconds left, and when it ends.
//! The original client says nothing of it in words. It shows a sign on the board of the magic
//! states: the picture of the item, which runs down over the seconds of the item's `Param1`. An
//! item whose `Param4` is not 1 has none, nor has one that starts with no time left
//! [F OpenVSRO, e404152d5]. The original takes the sign off when the server ends `urep` or
//! `ursp`, and leaves that of `ures` to run out; here whatever the server ends is gone.

use std::time::Duration;

use bevy::prelude::*;

use packets::agent::item_param::{ItemParamEnded, ItemParamStarted};

use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

pub struct ItemEffectsPlugin;

impl Plugin for ItemEffectsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ItemEffects>()
            .add_systems(OnExit(SceneState::GameWorld), |mut commands: Commands| {
                commands.insert_resource(ItemEffects::default());
            })
            .add_systems(
                Update,
                (on_started, on_ended)
                    .chain()
                    .run_if(resource_exists::<Tables>),
            );
    }
}

/// The effects on the player's own character that ask for a sign.
#[derive(Resource, Default, Debug)]
pub struct ItemEffects(Vec<ItemEffect>);

impl ItemEffects {
    /// The effect of the item `item` begins, or goes on with another time: it lasts `lasts` in
    /// all, `left` of that is left at `now`.
    pub fn begin(&mut self, item: u32, lasts: Duration, left: Duration, now: Duration) {
        self.end(item);
        self.0.push(ItemEffect {
            item,
            lasts,
            ends: now + left,
        });
    }

    pub fn end(&mut self, item: u32) {
        self.0.retain(|one| one.item != item);
    }

    pub fn get(&self, item: u32) -> Option<&ItemEffect> {
        self.0.iter().find(|one| one.item == item)
    }

    /// The items whose effects still run at `now`.
    pub fn running(&self, now: Duration) -> impl Iterator<Item = u32> + '_ {
        let running = self.0.iter().filter(move |one| !one.left(now).is_zero());
        running.map(|one| one.item)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemEffect {
    pub item: u32,
    lasts: Duration,
    /// By the time of the app.
    ends: Duration,
}

impl ItemEffect {
    pub fn left(&self, now: Duration) -> Duration {
        self.ends.saturating_sub(now)
    }

    /// What part of its time is left: 1 when it begins, 0 at its end.
    pub fn part_left(&self, now: Duration) -> f32 {
        let whole = self.lasts.max(Duration::from_millis(1));
        self.left(now).div_duration_f32(whole).min(1.0)
    }
}

/// 0x325F.
fn on_started(
    mut started: MessageReader<ItemParamStarted>,
    time: Res<Time>,
    tables: Res<Tables>,
    mut effects: ResMut<ItemEffects>,
) {
    for one in started.read() {
        let left = u64::try_from(one.seconds).unwrap_or(0);
        let row = tables.item_data.get(&(one.ref_id as i32));
        if left == 0 || !row.is_some_and(|row| row.param(4) == Some(1)) {
            continue;
        }
        let lasts = row.and_then(|row| u64::try_from(row.param(1)?).ok());
        let (lasts, left) = (lasts.unwrap_or(left), Duration::from_secs(left));
        effects.begin(one.ref_id, Duration::from_secs(lasts), left, time.elapsed());
    }
}

/// 0x3261.
fn on_ended(mut ended: MessageReader<ItemParamEnded>, mut effects: ResMut<ItemEffects>) {
    for one in ended.read() {
        effects.end(one.ref_id);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::ClientItemData;

    /// ITEM_ETC_INTERNAL_100EXP_SCROLL of the user's data, which runs for an hour and asks for a
    /// sign, and a row of the same kind that asks for none.
    const SCROLL: u32 = 24169;
    const SILENT: u32 = 24170;

    fn app() -> App {
        let row = |sign: &str| {
            let mut fields = vec![String::from("0"); 161];
            fields[118] = "3600".into();
            fields[124] = sign.into();
            test_row(fields)
        };
        let rows = HashMap::from([(SCROLL as i32, row("1")), (SILENT as i32, row("0"))]);
        let item_data = ClientItemData::from_data(ItemData(rows));
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<ItemEffects>()
            .insert_resource(Tables {
                item_data,
                ..default()
            })
            .add_message::<ItemParamStarted>()
            .add_message::<ItemParamEnded>()
            .add_systems(Update, (on_started, on_ended).chain());
        app
    }

    fn start(app: &mut App, ref_id: u32, seconds: i32) {
        app.world_mut().write_message(ItemParamStarted {
            unique_id: 5,
            ref_id,
            code: 0,
            value: 100,
            seconds,
        });
        app.update();
    }

    fn effects(app: &App) -> &ItemEffects {
        app.world().resource::<ItemEffects>()
    }

    #[test]
    fn a_sign_runs_down_over_the_time_of_its_item_and_goes_when_it_ends() {
        let mut app = app();
        start(&mut app, SCROLL, 1800);
        let one = *effects(&app).get(SCROLL).expect("a sign");
        let at = |seconds| {
            let now = Duration::from_secs(seconds);
            (one.left(now).as_secs(), one.part_left(now))
        };
        assert_eq!(at(0), (1800, 0.5));
        assert_eq!(at(900), (900, 0.25));
        assert_eq!(at(2000), (0, 0.0));
        let running = |seconds| effects(&app).running(Duration::from_secs(seconds)).count();
        assert_eq!((running(0), running(2000)), (1, 0));

        let ended = ItemParamEnded {
            unique_id: 5,
            ref_id: SCROLL,
            code: 0,
        };
        app.world_mut().write_message(ended);
        app.update();
        assert!(effects(&app).get(SCROLL).is_none());
    }

    #[test]
    fn an_item_that_asks_for_no_sign_has_none_nor_has_one_with_no_time_left() {
        let mut app = app();
        start(&mut app, SILENT, 600);
        start(&mut app, SCROLL, 0);
        start(&mut app, 99, 600);
        assert_eq!(effects(&app).running(Duration::ZERO).count(), 0);
    }
}
