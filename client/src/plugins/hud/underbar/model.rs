//! Underbar state: quickslot assignments and the player's progression numbers.
//!
//! Idea: both resources are session-local mirrors of CHARACTER_DATA (0x3013)
//! fields, re-seeded on every join. The server keeps the quickslots (the
//! `hotkeys` list inside 0x3013's extras block), and [`super::kept`] tells it
//! every change.

use bevy::prelude::*;

use packets::agent::prelude::{CharacterPointsUpdate, ClientSettingsSave, ReceiveExperience};

use super::kept::{Kept, MARK};
use crate::net::out::NetOut;
use crate::plugins::hud::action::{
    ACTION_COMMAND_AUTO_ATTACK, ACTION_COMMAND_AUTO_GET, ACTION_COMMAND_EXCHANGE,
    ACTION_COMMAND_PARTY_MATCHING,
};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::system_message::lines;
use crate::plugins::hud::system_message::model::{format_template, SystemMessageLog};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::player::Player;
use crate::plugins::textdata::{ClientLevelData, Tables};

/// Number of quickslot pages and visible slots per page. Vanilla has 4 pages:
/// `ifunderbar.txt`'s `TMPQS_1..40` occupy exactly 10 distinct rects
/// (x 289..613, pitch 36, y 11, 32x32), four IDs deep per position
/// (20-29 / 30-39 / 40-49 / 50-59).
///
/// The original has **three** distinct quickslot mechanisms and only the
/// first two live in this tree (`docs/re/ui/ext-quickslot-widget.md`):
/// ① this bar plus its banked pages, ② `ifunderbar.txt`'s separate
/// `AdditionalQuickSlot` section (`TMPQS_41..50`) — **not** a fifth page, see
/// [`QuickSlots::space`] — and ③ `GDR_EXT_QUICK_SLOT`, a standalone
/// position-persisted 10-slot window (IDs 100-109) with its own option
/// dialog, which we do not implement at all (#358).
///
/// The `UIIT_STT_ADD_QUICKSLOT_*` string family belongs to ③, not to ②: it
/// occurs 5 times in 2 files (`ifextquickslot.txt`, `ifextquickslotoption.txt`)
/// and **zero** times in `ifunderbar.txt`, whose controls all carry `Text=""`.
/// The name "Additional Quick Slot" pointing at ② is the boundary error this
/// comment used to inherit.
pub const PAGES: u8 = 4;
pub const SLOTS_PER_PAGE: u8 = 10;

/// The slots of the pages and, after them, those of the space bar.
pub const SLOTS: usize = ((PAGES + 1) * SLOTS_PER_PAGE) as usize;

/// What a quickslot triggers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SlotAction {
    Skill {
        ref_id: u32,
    },
    Item {
        ref_id: u32,
    },
    /// What a slot of the action window does, by its command id.
    Action {
        command: u32,
    },
    /// What a cell of the bar of the summons does, by its number (`CommandSlot::command` in
    /// `hud::cos_command`). The slot has no summon of its own: it is for the one that is out.
    Companion {
        command: u8,
    },
}

/// The quickslot bar: 4 pages x 10 slots, 10 more for the space bar, plus the
/// special leftmost "M" slot.
#[derive(Resource, Debug)]
pub struct QuickSlots {
    /// Absolute slot index = page * 10 + column.
    pub slots: [Option<SlotAction>; SLOTS],
    /// The special slot left of the bar, the mouse's own: `UIIT_STT_MOUSE_RIGHT_BUTTON`
    /// (textuisystem L916) reads "Mouse quickslot". What uses it is in
    /// `super::keys`.
    pub special: Option<SlotAction>,
    /// The page chosen, 0-based.
    pub page: u8,
    /// The space bar is held: a digit uses the slots 41 to 50 [F OpenVSRO,
    /// e404152d5]. That the bar shows them meanwhile is **ours**. The data only
    /// puts them on the places of the ten that show.
    pub space: bool,
    /// Absolute index of the armed slot (the arrow indicator), if any.
    ///
    /// Arming expires — see [`QuickSlots::arm`] and `ui::fade_armed_slot`.
    pub armed: Option<u8>,
    /// When [`Self::armed`] was last set, on the `Time::elapsed_secs_f64`
    /// clock. `None` whenever `armed` is `None`; keep the two in step by
    /// arming through [`Self::arm`] rather than assigning the field.
    pub armed_at: Option<f64>,
    /// Slot pressed while already armed — the activation fires on the
    /// matching `Click` (release without drag), so a press-and-drag lifts
    /// the slot content instead of casting.
    pub pending_activate: Option<u8>,
}

impl Default for QuickSlots {
    fn default() -> Self {
        Self {
            slots: [None; SLOTS],
            special: None,
            page: 0,
            space: false,
            armed: None,
            armed_at: None,
            pending_activate: None,
        }
    }
}

impl QuickSlots {
    /// The slot that shows in the given column.
    pub fn slot_at(&self, column: u8) -> u8 {
        let page = if self.space { PAGES } else { self.page };
        page * SLOTS_PER_PAGE + column
    }

    /// The column `slot` shows in, if it does.
    pub fn column_of(&self, slot: u8) -> Option<u8> {
        slot.checked_sub(self.slot_at(0))
            .filter(|column| *column < SLOTS_PER_PAGE)
    }

    /// The action that shows in the given column.
    pub fn visible(&self, column: u8) -> Option<SlotAction> {
        self.slots[usize::from(self.slot_at(column))]
    }

    /// Puts `action` on a slot, `None` being the mouse slot. What lies there moves to
    /// the slot `action` was lifted `from`: the two change places, as in the original.
    pub fn put(&mut self, slot: Option<u8>, action: SlotAction, from: Option<u8>) {
        let slot = match slot {
            Some(slot) => &mut self.slots[usize::from(slot)],
            None => &mut self.special,
        };
        let other = slot.replace(action);
        if let (Some(from), Some(_)) = (from, other) {
            self.slots[usize::from(from)] = other;
        }
    }

    /// Arm `index`, stamping the moment so the indicator can expire.
    ///
    /// The single writer for both fields: arming is what the ring draws *and*
    /// what a second mouse press casts from, so a stamp that drifted from
    /// `armed` would leave a slot that fires with no ring to say so.
    pub fn arm(&mut self, index: u8, now: f64) {
        self.armed = Some(index);
        self.armed_at = Some(now);
    }

    /// Drop the arming. The ring disappears with it, and the next press on
    /// that slot arms again instead of casting.
    pub fn disarm(&mut self) {
        self.armed = None;
        self.armed_at = None;
    }

    /// How far through the hold-then-fade window the current arming is:
    /// `0.0` while held, ramping to `1.0` at the end of the fade. `None` when
    /// nothing is armed.
    pub fn arm_fade(&self, now: f64, hold: f32, fade: f32) -> Option<f32> {
        let armed_at = self.armed_at?;
        self.armed?;
        // A zero/negative fade means "vanish at the end of the hold" rather
        // than dividing by zero into NaN.
        if fade <= 0.0 {
            return Some(if (now - armed_at) as f32 >= hold {
                1.0
            } else {
                0.0
            });
        }
        let elapsed = (now - armed_at) as f32;
        Some(((elapsed - hold) / fade).clamp(0.0, 1.0))
    }
}

/// The player's progression numbers for the EXP/SP bars, seeded from
/// CHARACTER_DATA and kept live by 0x304E (SP). No live EXP packet is modeled
/// yet, so `exp_offset` is static between joins.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct PlayerProgress {
    pub level: u8,
    /// Exp gathered within the current level (same semantics as the lobby's
    /// per-character exp shown at char-select).
    pub exp_offset: u64,
    /// Skill exp gathered toward the next skill point — the server sends the
    /// within-point offset directly (0x3013 dump-verified).
    pub skill_exp: u32,
    pub skill_points: u32,
}

/// Skill exp needed per skill point (dump-verified: 0x3013 carries
/// `skill_exp` as a 0..400 offset).
pub const SKILL_EXP_PER_SP: u32 = 400;

/// Copy level/exp/SP from the `CharacterInfo` the game scene inserts once
/// CHARACTER_DATA resolves.
pub fn seed_progress_from_character_info(
    added: Query<&CharacterInfo, (With<Player>, Added<CharacterInfo>)>,
    mut progress: ResMut<PlayerProgress>,
) {
    for info in added.iter() {
        let Some(stats) = &info.stats else {
            continue;
        };
        *progress = PlayerProgress {
            level: stats.level,
            exp_offset: stats.exp,
            skill_exp: stats.skill_exp,
            skill_points: stats.skill_points,
        };
        debug!(
            "underbar: seeded progress (level {} exp {} skill_exp {} sp {})",
            stats.level, stats.exp, stats.skill_exp, stats.skill_points
        );
    }
}

/// Lays out the quickslots of a character that came into the game, as the server
/// kept them ([`Kept`]). Runs on a fresh `CharacterInfo` and again when the
/// skilldata table streams in, which usually is after the join.
pub fn seed_quickslots_from_character_info(
    players: Query<(Entity, &CharacterInfo), With<Player>>,
    added: Query<(), (With<Player>, Added<CharacterInfo>)>,
    tables: Res<Tables>,
    out: NetOut,
    mut quickslots: ResMut<QuickSlots>,
    mut kept: ResMut<Kept>,
    mut seeded: Local<bool>,
) {
    if !added.is_empty() {
        *seeded = false;
    }
    if *seeded || !tables.skill_data.is_loaded() {
        return;
    }
    let Ok((player, info)) = players.single() else {
        return;
    };
    quickslots.special = None;
    match &info.extras {
        Some(extras) if extras.settings_mark == MARK => {
            let (of_server, actions) =
                Kept::hotkeys(player, &extras.hotkeys, &info.inventory, &tables);
            *kept = of_server;
            quickslots.special = actions[0];
            quickslots.slots.copy_from_slice(&actions[1..]);
        }
        Some(_) => {
            out.send(ClientSettingsSave::Reset { mark: MARK });
            *kept = Kept::nothing(player);
            quickslots.slots = first_bar();
        }
        // Without the end of the record nobody knows what the server has.
        None => {
            *kept = Kept::default();
            quickslots.slots = first_bar();
        }
    }
    *seeded = true;
    debug!(
        "underbar: seeded {} quickslots from CHARACTER_DATA",
        quickslots.slots.iter().flatten().count()
    );
}

/// The bar of a character the server has none of, as the original lays it out:
/// attack, pick up, exchange and party matching [F OpenVSRO, e404152d5].
fn first_bar() -> [Option<SlotAction>; SLOTS] {
    let mut slots = [None; SLOTS];
    let commands = [
        ACTION_COMMAND_AUTO_ATTACK,
        ACTION_COMMAND_AUTO_GET,
        ACTION_COMMAND_EXCHANGE,
        ACTION_COMMAND_PARTY_MATCHING,
    ];
    for (slot, command) in slots.iter_mut().zip(commands) {
        *slot = Some(SlotAction::Action { command });
    }
    slots
}

/// The level/exp result of one 0x3056 gain, given whether the packet flagged a
/// level-up and the media threshold for the level being left.
///
/// The level advances **only** on `leveled_up` — the server's own signal, which
/// is the presence of the packet's trailing stat-point field. It is deliberately
/// not derived from the client's leveldata curve: that only matched because the
/// reference server ships the retail curve, and it drifts on any custom-rate
/// server (#209). The trailing field's *value* is not a level anchor either — it
/// is the *unspent* stat-point wallet (assigned absolutely in
/// `character_info::model::on_experience_stat_points`, seeded from 0x3013 and
/// refreshed by 0x304E), so `points / 3 + 1` holds only until a point is spent.
///
/// The threshold is consumed best-effort so the bar restarts near zero; on a
/// custom-rate server the real requirement was lower, so it floors at 0 rather
/// than wrapping.
///
/// One signal may be several levels: the original goes on for as long as what is
/// left is enough for the next [F OpenVSRO, e404152d5].
fn apply_exp_gain(
    level: u8,
    exp_offset: u64,
    leveled_up: bool,
    threshold: impl Fn(u8) -> Option<u64>,
) -> (u8, u64) {
    if !leveled_up {
        return (level, exp_offset);
    }
    let mut left = exp_offset.saturating_sub(threshold(level).unwrap_or(0));
    let mut level = level.saturating_add(1);
    while let Some(need) = threshold(level).filter(|need| (1..=left).contains(need)) {
        if level == u8::MAX {
            break;
        }
        (level, left) = (level + 1, left - need);
    }
    (level, left)
}

/// The level and its EXP after a death took `lost` of it. With less than that
/// the character falls to the level below, and the rest comes off that one's
/// EXP. The packet does not name the fall: the original finds it in its own
/// leveldata as well [F OpenVSRO, e404152d5].
fn apply_exp_loss(level: u8, exp_offset: u64, lost: u64, levels: &ClientLevelData) -> (u8, u64) {
    let (mut level, mut left, mut lost) = (level, exp_offset, lost);
    while lost > left {
        let Some(below) = level.checked_sub(1).and_then(|level| levels.max_exp(level)) else {
            return (level, 0);
        };
        lost -= left;
        (level, left) = (level - 1, below);
    }
    (level, left - lost)
}

/// Apply 0x3056: the signed EXP/SP-exp delta — a per-kill gain, or the
/// negative EXP penalty charged on death ([`apply_exp_loss`], #306). EXP
/// accumulates within the level; **the level only rises when the packet flags a
/// level-up** (its trailing stat-point field is present) — never from
/// client-side leveldata thresholds, because private servers run custom (much
/// lower) requirements the client cannot know (#209). On a level-up the
/// completed level's media threshold is consumed best-effort (floors at 0 when
/// the server's real threshold was lower). SP-exp counts up to the next skill
/// point. The point itself comes by 0x304E, which the server sends just before
/// [V capture, peer vSRO: `0x304e.log`, 5 of 5]. Any
/// [`PlayerProgress`] change re-renders the underbar gauges. Both kinds are told in the
/// system messages, a new level shows over the world.
pub fn on_experience_gain(
    mut reader: MessageReader<ReceiveExperience>,
    mut progress: ResMut<PlayerProgress>,
    mut vitals: ResMut<PlayerVitals>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
    mut toasts: MessageWriter<ShowToast>,
) {
    let ui = &tables.ui_strings;
    let level_data = &tables.level_data;
    for msg in reader.read() {
        if msg.experience != 0 {
            log.push(lines::exp_changed(msg.experience, &ui));
        }
        if msg.sp_exp > 0 {
            log.push(lines::skill_exp_gained(msg.sp_exp, &ui));
        }
        let progress = &mut *progress;
        let (level, exp_offset) = if msg.experience < 0 {
            let lost = msg.experience.unsigned_abs();
            apply_exp_loss(progress.level, progress.exp_offset, lost, &level_data)
        } else {
            // Saturating: a large/bogus server EXP value must never panic the
            // client (debug overflow-checks) — the display just clamps. See #218.
            apply_exp_gain(
                progress.level,
                progress.exp_offset.saturating_add_signed(msg.experience),
                msg.stat_points.is_some(),
                |level| level_data.max_exp(level),
            )
        };
        if level != progress.level {
            info!("underbar: level {} is now {level}", progress.level);
        }
        if level > progress.level {
            let template = ui.get_or("UIIT_MSG_STRGERR_LEVEL", "You have advanced to level [%d].");
            let text = format_template(template, &[&level.to_string()]);
            toasts.write(ShowToast::new(ToastKind::Warning, text));
        }
        progress.level = level;
        progress.exp_offset = exp_offset;
        if vitals.level != progress.level {
            vitals.level = progress.level;
        }

        let skill_exp = progress.skill_exp.saturating_add(msg.sp_exp as u32);
        progress.skill_exp = skill_exp % SKILL_EXP_PER_SP;
        debug!(
            "underbar: +{} exp (offset {}), +{} sp-exp (offset {}, {} SP)",
            msg.experience,
            progress.exp_offset,
            msg.sp_exp,
            progress.skill_exp,
            progress.skill_points
        );
    }
}

/// Apply 0x304E: the SP amount (the berserk variant feeds the mini info). What came in or
/// went is told when the server asks for it, as for the reward of a quest
/// [F OpenVSRO, e404152d5].
pub fn on_sp_update(
    mut reader: MessageReader<CharacterPointsUpdate>,
    mut progress: ResMut<PlayerProgress>,
    tables: Res<Tables>,
    mut log: ResMut<SystemMessageLog>,
) {
    for msg in reader.read() {
        if let CharacterPointsUpdate::Sp { amount, display } = msg {
            debug!("underbar: skill points now {}", amount);
            let change = i64::from(*amount) - i64::from(progress.skill_points);
            if *display != 0 && change != 0 {
                log.tell(lines::skill_points_changed(change, &tables.ui_strings));
            }
            if progress.skill_points != *amount {
                progress.skill_points = *amount;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_slots_change_places() {
        let skill = SlotAction::Skill { ref_id: 1 };
        let [herb, pill] = [2, 3].map(|ref_id| SlotAction::Item { ref_id });
        let mut bar = QuickSlots::default();
        bar.slots[0] = Some(skill);
        bar.slots[39] = Some(pill);

        // the herb was lifted from slot 12, which is empty since
        bar.put(Some(0), herb, Some(12));
        assert_eq!((bar.slots[0], bar.slots[12]), (Some(herb), Some(skill)));

        // back on its own slot
        let lifted = bar.slots[39].take().unwrap();
        bar.put(Some(39), lifted, Some(39));
        assert_eq!(bar.slots[39], Some(pill));

        // the mouse slot takes part
        bar.special = Some(skill);
        let lifted = bar.slots[39].take().unwrap();
        bar.put(None, lifted, Some(39));
        assert_eq!((bar.special, bar.slots[39]), (Some(pill), Some(skill)));

        // nothing to change places with: it comes from the skill window
        bar.put(Some(0), skill, None);
        assert_eq!(bar.slots[0], Some(skill));
        assert!(!bar.slots.contains(&Some(herb)));
    }

    /// Nothing armed means nothing to age out — the ring is already hidden.
    #[test]
    fn an_unarmed_bar_has_no_fade() {
        let slots = QuickSlots::default();
        assert_eq!(slots.arm_fade(10.0, 2.5, 0.5), None);
    }

    /// The ring holds at full opacity for the whole hold, then ramps to fully
    /// faded exactly at hold + fade. Before this the arming never expired at
    /// all, leaving the last-used slot framed for the rest of the session.
    #[test]
    fn the_ring_holds_then_ramps_to_gone() {
        let mut slots = QuickSlots::default();
        slots.arm(3, 100.0);
        assert_eq!(slots.arm_fade(100.0, 2.5, 0.5), Some(0.0), "just armed");
        assert_eq!(slots.arm_fade(102.5, 2.5, 0.5), Some(0.0), "end of hold");
        assert_eq!(slots.arm_fade(102.75, 2.5, 0.5), Some(0.5), "mid fade");
        assert_eq!(slots.arm_fade(103.0, 2.5, 0.5), Some(1.0), "fade complete");
        // and it stays expired rather than wrapping past 1.0
        assert_eq!(slots.arm_fade(500.0, 2.5, 0.5), Some(1.0));
    }

    /// Re-arming restamps, so holding a rotation keeps the ring lit instead of
    /// letting it fade under the player's own keypresses.
    #[test]
    fn re_arming_restarts_the_hold() {
        let mut slots = QuickSlots::default();
        slots.arm(3, 100.0);
        let mid = slots.arm_fade(102.9, 2.5, 0.5).expect("armed");
        assert!((mid - 0.8).abs() < 1e-4, "part-faded, got {mid}");
        slots.arm(3, 102.9);
        assert_eq!(slots.arm_fade(102.9, 2.5, 0.5), Some(0.0));
    }

    /// A zero fade must vanish at the end of the hold, not divide by zero.
    #[test]
    fn a_zero_fade_snaps_off_without_producing_nan() {
        let mut slots = QuickSlots::default();
        slots.arm(0, 0.0);
        assert_eq!(slots.arm_fade(2.4, 2.5, 0.0), Some(0.0));
        assert_eq!(slots.arm_fade(2.5, 2.5, 0.0), Some(1.0));
    }

    /// Disarming clears both halves — a stamp left behind would age a slot
    /// that is no longer armed.
    #[test]
    fn disarming_clears_the_stamp_too() {
        let mut slots = QuickSlots::default();
        slots.arm(7, 100.0);
        slots.disarm();
        assert_eq!(slots.armed, None);
        assert_eq!(slots.armed_at, None);
        assert_eq!(slots.arm_fade(100.0, 2.5, 0.5), None);
    }

    /// The regression #209 names: a custom-rate server grants far more exp than
    /// the client's leveldata curve expects, and the level must NOT advance off
    /// that curve — only when the packet flags a level-up.
    #[test]
    fn exp_past_the_media_threshold_does_not_level_without_the_server_signal() {
        // 10x the media requirement, no level-up flag on the packet
        let (level, exp) = apply_exp_gain(5, 1_180, false, |_| Some(118));
        assert_eq!(level, 5, "level must come from the server, not the curve");
        assert_eq!(exp, 1_180, "exp keeps accumulating within the level");
    }

    /// And the converse: a custom-rate server can level the character on far
    /// less exp than the curve wants. The signal still wins.
    #[test]
    fn level_advances_on_the_signal_even_below_the_media_threshold() {
        let (level, exp) = apply_exp_gain(5, 10, true, |_| Some(118));
        assert_eq!(level, 6);
        // the threshold was higher than what was actually earned -> floor at 0,
        // never wrap around
        assert_eq!(exp, 0);
    }

    /// The retail case this used to rely on still behaves: threshold consumed,
    /// remainder carried into the new level.
    #[test]
    fn retail_curve_carries_the_remainder_into_the_new_level() {
        let (level, exp) = apply_exp_gain(1, 130, true, |_| Some(118));
        assert_eq!(level, 2);
        assert_eq!(exp, 12);
    }

    /// The reward of a quest may be worth three levels at once.
    #[test]
    fn one_signal_goes_up_as_far_as_the_exp_does() {
        let curve = |level| Some(100 * u64::from(level));
        assert_eq!(apply_exp_gain(1, 650, true, curve), (4, 50));
        assert_eq!(apply_exp_gain(1, 600, true, curve), (4, 0));
    }

    /// Past the end of the leveldata table (max level) there is no threshold to
    /// consume, and the exp offset must survive.
    #[test]
    fn a_missing_threshold_still_levels_and_keeps_the_offset() {
        let (level, exp) = apply_exp_gain(140, 500, true, |_| None);
        assert_eq!(level, 141);
        assert_eq!(exp, 500);
    }

    /// Bogus server values must never panic the client in debug builds (#218).
    #[test]
    fn saturates_instead_of_overflowing() {
        let (level, exp) = apply_exp_gain(u8::MAX, u64::MAX, true, |_| Some(1));
        assert_eq!(level, u8::MAX);
        assert_eq!(exp, u64::MAX - 1);
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::textdata::leveldata::LevelData;
    use std::collections::HashMap;

    /// Both captured deaths happened at level 17; leveldata.txt col 1 for 16,
    /// 17 and 18 is 127840, 161798 and 198810.
    fn app_at_level_17(exp_offset: u64) -> App {
        let mut app = App::new();
        app.add_message::<ReceiveExperience>()
            .add_message::<CharacterPointsUpdate>()
            .add_message::<ShowToast>()
            .init_resource::<PlayerVitals>()
            .init_resource::<SystemMessageLog>()
            .insert_resource(PlayerProgress {
                level: 17,
                exp_offset,
                ..Default::default()
            })
            .insert_resource(crate::plugins::textdata::Tables {
                level_data: ClientLevelData::from_data(LevelData {
                    exp: HashMap::from([(16, 127_840), (17, 161_798), (18, 198_810)]),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .add_systems(Update, (on_experience_gain, on_sp_update));
        app
    }

    /// The captured 0x3056 of a death (`packet_dump/0x3056.log`,
    /// 09:45:51.937Z): -3235, which is 2% of the level-17 requirement, charged
    /// on the player's own uid.
    fn death() -> ReceiveExperience {
        ReceiveExperience {
            exp_origin: 0x1AB80,
            experience: -3235,
            sp_exp: 0,
            flags: 0,
            cumulated: None,
            accumulated: None,
            stat_points: None,
        }
    }

    /// The 0x3056 death penalty is a negative i64. Read as u64 it was
    /// 18446744073709548381, so `exp_offset` saturated and the level-up loop
    /// walked the whole leveldata curve — the underbar jumped to the table
    /// maximum on every death (#306).
    #[test]
    fn death_exp_penalty_drains_the_level_and_never_levels_up() {
        let mut app = app_at_level_17(89_890);
        app.world_mut().write_message(death());
        app.update();

        let progress = app.world().resource::<PlayerProgress>();
        assert_eq!(progress.exp_offset, 86_655);
        assert_eq!(progress.level, 17);
        assert_eq!(app.world().resource::<PlayerVitals>().level, 17);
    }

    /// Dying with less EXP than a death costs takes the level, with the numbers
    /// of the server (`combat/penalty.rs`): the rest comes off what level 16
    /// takes.
    #[test]
    fn a_death_that_costs_more_than_the_level_holds_takes_the_level() {
        let mut app = app_at_level_17(35);
        app.world_mut().write_message(death());
        app.update();

        let progress = app.world().resource::<PlayerProgress>();
        assert_eq!((progress.level, progress.exp_offset), (16, 124_640));
        assert_eq!(app.world().resource::<PlayerVitals>().level, 16);
    }

    /// A kill tells both kinds of EXP, a death what it took.
    #[test]
    fn exp_that_comes_and_goes_is_told() {
        let mut app = app_at_level_17(89_890);
        app.world_mut().write_message(ReceiveExperience {
            experience: 120,
            sp_exp: 23,
            ..death()
        });
        app.world_mut().write_message(death());
        app.update();

        let log = app.world().resource::<SystemMessageLog>();
        let told: Vec<&str> = log.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(
            told,
            [
                "[120]Experience Points gained.",
                "[23]skill experience point gained.",
                "[3235]Experience Points lost.",
            ]
        );
    }

    /// The points that experience made come without a word, the reward of a quest
    /// with one, and so go those that a murderer loses.
    #[test]
    fn given_skill_points_are_told() {
        let mut app = app_at_level_17(0);
        for (amount, display) in [(3, 0), (1603, 1), (1543, 1)] {
            let points = CharacterPointsUpdate::Sp { amount, display };
            app.world_mut().write_message(points);
        }
        app.update();

        let log = app.world().resource::<SystemMessageLog>();
        let told: Vec<&str> = log.iter().map(|line| line.text.as_str()).collect();
        let expected = ["[1600]skill point(s) gained.", "[60]of Skill Exp. is lost."];
        assert_eq!(told, expected);
        assert_eq!(app.world().resource::<PlayerProgress>().skill_points, 1543);
    }

    /// A new level shows over the world, a lost one shows nothing.
    #[test]
    fn a_new_level_is_announced() {
        let mut app = app_at_level_17(161_000);
        app.world_mut().write_message(ReceiveExperience {
            experience: 1_000,
            stat_points: Some(51),
            ..death()
        });
        app.world_mut().write_message(death());
        app.update();

        assert_eq!(app.world().resource::<PlayerProgress>().level, 17);
        let mut toasts = app.world_mut().resource_mut::<Messages<ShowToast>>();
        let shown: Vec<_> = toasts
            .drain()
            .map(|toast| (toast.kind, toast.text))
            .collect();
        let text = String::from("You have advanced to level [18].");
        assert_eq!(shown, [(ToastKind::Warning, text)]);
    }

    /// Without the leveldata of the level below nothing says how far the
    /// character falls, so it stays where it is.
    #[test]
    fn a_loss_below_the_known_levels_floors_at_zero() {
        let levels = ClientLevelData::default();
        assert_eq!(apply_exp_loss(17, 1_000, 3_235, &levels), (17, 0));
        assert_eq!(apply_exp_loss(1, 0, 5, &levels), (1, 0));
    }

    /// A kill still levels the character up against the leveldata curve.
    #[test]
    fn kill_exp_still_levels_up() {
        let mut app = app_at_level_17(161_000);
        // A real level-up always carries the trailing stat-point field, and
        // since #209 that field — not the client's leveldata curve — is what
        // advances the level. 3*(18-1) = 51 unspent points at the new level.
        app.world_mut().write_message(ReceiveExperience {
            exp_origin: 0x1AB9C,
            experience: 1_000,
            sp_exp: 23,
            flags: 0,
            cumulated: None,
            accumulated: None,
            stat_points: Some(51),
        });
        app.update();

        let progress = app.world().resource::<PlayerProgress>();
        assert_eq!(progress.level, 18);
        assert_eq!(progress.exp_offset, 202);
        assert_eq!(progress.skill_exp, 23);
    }

    /// The server tells the new number of skill points and then the kill that
    /// completed one. It was counted twice.
    #[test]
    fn a_skill_point_counts_once() {
        let mut app = app_at_level_17(0);
        app.world_mut().resource_mut::<PlayerProgress>().skill_exp = 390;
        app.world_mut().write_message(CharacterPointsUpdate::Sp {
            amount: 1,
            display: 0,
        });
        app.update();
        app.world_mut().write_message(ReceiveExperience {
            sp_exp: 119,
            ..death()
        });
        app.update();

        let progress = app.world().resource::<PlayerProgress>();
        assert_eq!((progress.skill_points, progress.skill_exp), (1, 109));
    }
}
