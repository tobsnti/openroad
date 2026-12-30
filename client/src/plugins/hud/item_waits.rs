//! For how long an item cannot be used again: a potion after another, a scroll after one of its
//! group. The quickslots and the bag draw it as a clock ([`super::cooldown`]), and most items are
//! not sent before it is over ([`super::underbar::cast`]).
//!
//! The original client counts by itself, from the server's answer to a use. What a login finds
//! still waiting it reads from 0x3077, and the two scrolls of a guild master wait as long as
//! their penalties (0x320C) `[F OpenVSRO, e404152d5: CItemReuseDelayManager]`.

use std::collections::HashMap;
use std::time::Duration;

use bevy::prelude::*;

use packets::agent::prelude::{BadStatus, CharacterFinished, ItemUseResponse};
use packets::agent::wait::WaitUpdate;
use sro_textdata::itemdata::Waiting;

use crate::assets::textdata::itemdata::ItemDataRow;
use crate::plugins::hud::community::guild_scroll::RECALL;
use crate::plugins::hud::inventory::model::on_item_consumed;
use crate::plugins::hud::skill_window::model::SkillTreeRace;
use crate::plugins::net::entities::EntityAilments;
use crate::plugins::net::inventory::Inventory;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The scroll that calls a guild's mercenaries.
const MERCENARIES: (u32, u32, u32, u32) = (3, 3, 12, 1);

/// How long the scrolls of a guild master wait.
const RECALL_WAIT: Duration = Duration::from_secs(3_600);
const MERCENARY_WAIT: Duration = Duration::from_secs(1_200);

/// The ailment that slows the HP potions, "Panic" (`PARAM_CURSE_HP`).
const PANIC: u32 = 1 << 21;

/// The ailment that slows the MP potions, "Combustion" (`PARAM_CURSIE_MP`).
const COMBUSTION: u32 = 1 << 22;

/// Everything that waits, of all items.
#[derive(Resource, Default)]
pub struct ItemWaits(HashMap<Waiting, Wait>);

#[derive(Clone, Copy)]
struct Wait {
    whole: Duration,
    /// When it is over, on the clock of [`Time::elapsed`].
    over: Duration,
}

impl ItemWaits {
    /// From `now` on `what` waits for the `left` part of the `whole`.
    pub fn begin(&mut self, what: Waiting, whole: Duration, left: Duration, now: Duration) {
        let over = now + left;
        self.0.insert(what, Wait { whole, over });
    }

    /// What is left of the wait of `what`, and of how much.
    fn left(&self, what: Waiting, now: Duration) -> Option<(Duration, Duration)> {
        let wait = self.0.get(&what)?;
        let left = wait.over.checked_sub(now).filter(|left| !left.is_zero())?;
        Some((left, wait.whole))
    }

    /// What the clock on an item shows: how much is left, and of how much.
    pub fn on(&self, row: &ItemDataRow, now: Duration) -> Option<(Duration, Duration)> {
        self.left(shown_on(row)?, now)
    }

    /// Whether the client itself keeps the item from being used. A magic scroll (3/3/13) and
    /// what waits only a second or by a penalty it leaves to the server
    /// `[F OpenVSRO, e404152d5: CGInterface::UseItem]`.
    pub fn keep_back(&self, row: &ItemDataRow, now: Duration) -> bool {
        let what = match row.type_ids() {
            Some((3, 3, 1 | 2, _)) => shown_on(row),
            Some((3, 3, 13, _)) => None,
            _ => row.reuse_delay().map(|(what, _)| what),
        };
        what.is_some_and(|what| self.left(what, now).is_some())
    }

    /// The seconds that the bubble of an item names: what is left of its wait, and how long it
    /// waits when it does not. Only three kinds of items tell it
    /// `[F OpenVSRO, e404152d5: CIFSlotWithHelp::AppendItemCooldown]`.
    pub fn told(&self, row: &ItemDataRow, now: Duration) -> Option<u64> {
        let ((3, 3, 1, 10) | (3, 3, 6, 2) | (3, 3, 12, 7)) = row.type_ids()? else {
            return None;
        };
        let (what, whole) = row.reuse_delay()?;
        let left = self.left(what, now).map_or(whole, |(left, _)| left);
        Some(left.as_secs())
    }
}

/// Whose wait the clock on an item shows. The original draws none on two of them, although they
/// wait `[F OpenVSRO, e404152d5: CIFSlotWithHelp::GetReuseDelayRatio]`.
fn shown_on(row: &ItemDataRow) -> Option<Waiting> {
    let kind = row.type_ids()?;
    let own = row.reuse_delay().map(|(what, _)| what);
    match kind {
        (3, 3, 1, 8) | (3, 3, 6, 2) => None,
        // A pill has a group as well.
        (3, 3, 2, 1) => Some(Waiting::Kind(kind)),
        _ => Some(own.unwrap_or(Waiting::Kind(kind))),
    }
}

/// What waits after the use of an item, and for how long: what its row says, and besides the
/// kinds that the client knows by heart
/// `[F OpenVSRO, e404152d5: CNetProcessIn::OnItemUseResult]`.
fn waits_after(
    row: &ItemDataRow,
    race: SkillTreeRace,
    ailments: BadStatus,
) -> impl Iterator<Item = (Waiting, Duration)> {
    let own = row.reuse_delay();
    let seconds = match row.type_ids() {
        Some((3, 3, 1, 3) | (3, 3, 13, _)) if own.is_some() => None,
        Some((3, 3, 1, kind @ 1..=3)) => {
            // The HP and the MP it restores in percent.
            let in_percent = [2, 4].map(|n| row.param(n).unwrap_or(0)) != [0, 0];
            let usual = match race {
                _ if in_percent => 4,
                SkillTreeRace::Chinese => 1,
                SkillTreeRace::European => 15,
            };
            let slowed = match kind {
                1 => ailments.0 & PANIC != 0,
                2 => ailments.0 & COMBUSTION != 0,
                _ => false,
            };
            Some(usual + if slowed { 4 } else { 0 })
        }
        Some((3, 3, 1, 4 | 5 | 7 | 9) | (3, 3, 2, 6 | 7) | (3, 3, 6, _)) => Some(1),
        Some((3, 3, 13, 1..=3 | 6..=11)) => Some(1),
        Some((3, 3, 2, 1)) => Some(20),
        Some(RECALL) => Some(RECALL_WAIT.as_secs()),
        _ => None,
    };
    let kind = row.type_ids().map(Waiting::Kind);
    own.into_iter()
        .chain(kind.zip(seconds.map(Duration::from_secs)))
}

/// A wait starts with the server's answer. The item is looked up by its slot, before the last
/// piece of it leaves the bag.
pub fn wait_after_use(
    mut answers: MessageReader<ItemUseResponse>,
    players: Query<(&Inventory, Option<&EntityAilments>), With<Player>>,
    race: Res<SkillTreeRace>,
    tables: Res<Tables>,
    time: Res<Time>,
    mut waits: ResMut<ItemWaits>,
) {
    for answer in answers.read() {
        let ItemUseResponse::Success { slot, .. } = answer else {
            continue;
        };
        let Ok((inventory, ailments)) = players.single() else {
            continue;
        };
        let item = inventory.get(*slot);
        let Some(row) = item.and_then(|item| tables.item_data.get(&(item.ref_id as i32))) else {
            continue;
        };
        let ailments = ailments.map(|ailments| ailments.0).unwrap_or_default();
        for (what, whole) in waits_after(row, *race, ailments) {
            waits.begin(what, whole, whole, time.elapsed());
        }
    }
}

/// What still waits of the uses before this login (0x3077). The skills in the same packet belong
/// to `skills::cast::apply_cooldown_replay`.
fn wait_since_before(
    mut joins: MessageReader<CharacterFinished>,
    tables: Res<Tables>,
    time: Res<Time>,
    mut waits: ResMut<ItemWaits>,
) {
    for entry in joins.read().flat_map(|join| &join.item_cooldowns) {
        let row = tables.item_data.get(&(entry.ref_id as i32));
        if let Some((what, whole)) = row.and_then(|row| row.reuse_delay()) {
            let left = Duration::from_millis(entry.cooldown.into()).min(whole);
            waits.begin(what, whole, left, time.elapsed());
        }
    }
}

/// The scrolls of a guild master wait for a penalty to be over (0x320C).
fn wait_for_penalty(
    mut updates: MessageReader<WaitUpdate>,
    time: Res<Time>,
    mut waits: ResMut<ItemWaits>,
) {
    for update in updates.read() {
        let WaitUpdate::Penalty { penalty, seconds } = *update else {
            continue;
        };
        let (kind, whole) = match penalty {
            WaitUpdate::RECALL => (RECALL, RECALL_WAIT),
            WaitUpdate::MERCENARIES => (MERCENARIES, MERCENARY_WAIT),
            _ => continue,
        };
        let left = Duration::from_secs(seconds.max(0) as u64).min(whole);
        waits.begin(Waiting::Kind(kind), whole, left, time.elapsed());
    }
}

/// The next character has waits of its own.
fn forget(mut waits: ResMut<ItemWaits>) {
    waits.0.clear();
}

pub struct ItemWaitsPlugin;

impl Plugin for ItemWaitsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ItemWaits>()
            .add_systems(
                Update,
                (
                    wait_after_use.before(on_item_consumed),
                    wait_since_before,
                    wait_for_penalty,
                )
                    .run_if(super::hud_scenes),
            )
            .add_systems(OnExit(SceneState::GameWorld), forget);
    }
}

#[cfg(test)]
mod tests {
    use packets::agent::prelude::Cooldown;

    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::test_row;
    use crate::plugins::textdata::ClientItemData;

    /// The item 3/3/`tid3`/`tid4` with these first four params.
    fn item(tid3: u32, tid4: u32, params: [u32; 4]) -> ItemDataRow {
        test_row(fields(tid3, tid4, params))
    }

    /// As [`item`], and it waits for so many seconds with `group`.
    fn slow(tid3: u32, tid4: u32, seconds: u32, group: u8) -> ItemDataRow {
        let mut fields = fields(tid3, tid4, [0, 0, 0, seconds * 1000]);
        fields[1] = String::from("7");
        fields[125] = format!("COOLTIME:{group:#010X}");
        test_row(fields)
    }

    fn fields(tid3: u32, tid4: u32, params: [u32; 4]) -> Vec<String> {
        let mut fields = vec![String::from("0"); 161];
        for (field, id) in (9..).zip([3, 3, tid3, tid4]) {
            fields[field] = id.to_string();
        }
        for (field, param) in (118..).step_by(2).zip(params) {
            fields[field] = param.to_string();
        }
        fields
    }

    /// So many seconds are left, of the whole.
    fn left_of(left: u64, whole: u64) -> Option<(Duration, Duration)> {
        Some((Duration::from_secs(left), Duration::from_secs(whole)))
    }

    #[test]
    fn how_long_the_next_potion_waits() {
        use SkillTreeRace::{Chinese, European};
        let [herb, mana, vigor] = [1, 2, 3].map(|kind| item(1, kind, [120, 0, 120, 0]));
        let [grain, share] = [[0, 25, 0, 0], [0, 0, 0, 25]].map(|of| item(1, 1, of));
        let kinds = [(2, 6), (2, 7), (2, 1), (1, 6)];
        let [pill, for_pets, cure, grass] = kinds.map(|(a, b)| item(a, b, [0; 4]));
        for (row, race, ailments, seconds) in [
            (&herb, Chinese, 0, Some(1)),
            (&herb, European, 0, Some(15)),
            (&herb, Chinese, PANIC, Some(5)),
            (&herb, Chinese, COMBUSTION, Some(1)),
            (&mana, Chinese, COMBUSTION, Some(5)),
            (&mana, European, PANIC, Some(15)),
            (&vigor, Chinese, PANIC | COMBUSTION, Some(1)),
            (&grain, European, 0, Some(4)),
            (&share, Chinese, PANIC, Some(8)),
            (&pill, European, 0, Some(1)),
            (&for_pets, European, 0, Some(1)),
            (&cure, Chinese, 0, Some(20)),
            (&grass, Chinese, 0, None),
        ] {
            let kind = Waiting::Kind(row.type_ids().unwrap());
            let expected = seconds.map(|seconds| (kind, Duration::from_secs(seconds)));
            let waits = waits_after(row, race, BadStatus(ailments));
            assert_eq!(Vec::from_iter(waits), Vec::from_iter(expected), "{kind:?}");
        }
    }

    /// One scroll of a group stops the others of it, and one of group 0 only itself.
    #[test]
    fn a_group_waits_together() {
        let [scroll, sibling] = [1200, 600].map(|seconds| slow(3, 6, seconds, 0xF0));
        let [alone, stranger] = [0, 0xF1].map(|group| slow(3, 9, 300, group));
        let mut waits = ItemWaits::default();
        let now = Duration::from_secs(100);
        let race = SkillTreeRace::Chinese;
        for (what, whole) in waits_after(&scroll, race, BadStatus(0)) {
            waits.begin(what, whole, whole, now);
        }
        let [soon, late] = [
            now + Duration::from_secs(300),
            now + Duration::from_secs(1200),
        ];
        assert_eq!(waits.on(&sibling, soon), left_of(900, 1200));
        assert!(waits.keep_back(&sibling, soon) && !waits.keep_back(&sibling, late));
        for other in [&alone, &stranger] {
            assert_eq!(waits.on(other, soon), None);
        }
    }

    /// The magic scrolls and the berserk potion are sent all the same, for the server to refuse;
    /// the potion shows nothing of it either.
    #[test]
    fn the_server_refuses_what_the_client_does_not() {
        let [magic, berserk] = [(13, 1), (1, 8)].map(|(a, b)| slow(a, b, 60, 0));
        let mut waits = ItemWaits::default();
        let minute = Duration::from_secs(60);
        waits.begin(Waiting::Item(7), minute, minute, Duration::ZERO);
        assert_eq!(waits.on(&magic, Duration::ZERO), Some((minute, minute)));
        assert_eq!(waits.on(&berserk, Duration::ZERO), None);
        for row in [&magic, &berserk] {
            assert!(!waits.keep_back(row, Duration::ZERO));
        }
    }

    /// What a login brings back: a scroll with four minutes left of its five, and the penalty of
    /// a guild master.
    #[test]
    fn a_login_brings_the_waits_back() {
        let scroll = slow(3, 9, 300, 0xF1);
        let recall = item(12, 3, [0; 4]);
        let rows = [(7, scroll.clone())].into();
        let mut app = App::new();
        app.insert_resource(Tables {
            item_data: ClientItemData::from_data(ItemData(rows)),
            ..default()
        })
        .init_resource::<Time>()
        .init_resource::<ItemWaits>()
        .add_message::<CharacterFinished>()
        .add_message::<WaitUpdate>()
        .add_systems(Update, (wait_since_before, wait_for_penalty));
        app.world_mut().write_message(CharacterFinished {
            item_cooldown_count: 1,
            item_cooldowns: vec![Cooldown {
                ref_id: 7,
                cooldown: 240_000,
            }],
            skill_cooldown_count: 0,
            skill_cooldowns: Vec::new(),
        });
        app.world_mut().write_message(WaitUpdate::Penalty {
            penalty: WaitUpdate::RECALL,
            seconds: 60,
        });
        app.update();

        let waits = app.world().resource::<ItemWaits>();
        assert_eq!(waits.on(&scroll, Duration::ZERO), left_of(240, 300));
        assert_eq!(waits.on(&recall, Duration::ZERO), left_of(60, 3_600));
    }
}
