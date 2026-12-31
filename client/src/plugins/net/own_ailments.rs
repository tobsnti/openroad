//! What ails the player's own character, and for how long (0x30D2).
//!
//! Idea: of everybody in sight a client is told what ails it and no more (0x3057, `EntityAilments`).
//! Of its own character it is also told how long each ailment lasts and how strong it is, always of
//! all of them at once. So one that the next telling leaves out is over, and the player reads of
//! each that began or ended [F OpenVSRO, e404152d5].

use std::time::Duration;

use bevy::prelude::*;

use packets::agent::prelude::{Ailment, StateBoard, StateSlot, BAD_STATUS_LEVELED};

use crate::plugins::hud::system_message::model::{
    SystemMessageClass, SystemMessageLine, SystemMessageLog,
};
use crate::plugins::hud::toast::{ShowToast, ToastKind};
use crate::plugins::textdata::{ClientUiStrings, Tables};
use crate::scenes::SceneState;

pub struct OwnAilmentsPlugin;

impl Plugin for OwnAilmentsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<OwnAilments>()
            .init_resource::<SystemMessageLog>()
            .add_message::<ShowToast>()
            .add_systems(OnExit(SceneState::GameWorld), |mut commands: Commands| {
                commands.insert_resource(OwnAilments::default());
            })
            .add_systems(Update, on_state_board.run_if(resource_exists::<Tables>));
    }
}

/// What the server told last.
#[derive(Resource, Default, Debug)]
pub struct OwnAilments(Vec<OwnAilment>);

impl OwnAilments {
    pub fn get(&self, ailment: Ailment) -> Option<&OwnAilment> {
        self.0.iter().find(|own| own.ailment == ailment)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnAilment {
    ailment: Ailment,
    strength: u16,
    lasts: Duration,
    /// By the time of the app.
    ends: Duration,
}

impl OwnAilment {
    fn told(slot: &StateSlot, now: Duration) -> Option<Self> {
        let tenths = |count: u32| Duration::from_millis(u64::from(count) * 100);
        let lasts = tenths(slot.lasts);
        Some(Self {
            ailment: Ailment::ALL
                .into_iter()
                .find(|ailment| ailment.bit().trailing_zeros() == u32::from(slot.index))?,
            strength: slot.strength,
            lasts,
            ends: now + lasts.saturating_sub(tenths(slot.elapsed.into())),
        })
    }

    pub fn left(&self, now: Duration) -> Duration {
        self.ends.saturating_sub(now)
    }

    /// What part of its time is left: 1 when it begins, 0 at its end.
    pub fn part_left(&self, now: Duration) -> f32 {
        let whole = self.lasts.max(Duration::from_millis(1));
        self.left(now).div_duration_f32(whole)
    }
}

/// 0x30D2.
fn on_state_board(
    mut boards: MessageReader<StateBoard>,
    time: Res<Time>,
    tables: Res<Tables>,
    mut own: ResMut<OwnAilments>,
    mut log: ResMut<SystemMessageLog>,
    mut toasts: MessageWriter<ShowToast>,
) {
    for board in boards.read() {
        let slots = board.slots.iter();
        let told = slots.filter_map(|slot| OwnAilment::told(slot, time.elapsed()));
        let before = std::mem::replace(&mut *own, OwnAilments(told.collect()));
        let missing = |from: &OwnAilments, all: &OwnAilments| -> Vec<Ailment> {
            let ailments = all.0.iter().map(|own| own.ailment);
            ailments.filter(|one| from.get(*one).is_none()).collect()
        };
        let begun = missing(&before, &own);
        let over = missing(&own, &before);
        let begun = begun.into_iter().map(|one| (BEGUN, one));
        for (what, ailment) in begun.chain(over.into_iter().map(|one| (OVER, one))) {
            let key = format!("{what}{}", key_part(ailment));
            let Some(text) = tables.ui_strings.get(&key) else {
                continue;
            };
            log.push(SystemMessageLine {
                class: Some(SystemMessageClass::Status),
                text: text.to_owned(),
            });
            toasts.write(ShowToast::new(ToastKind::Warning, text));
        }
    }
}

// The keys of the player's `textuisystem.txt`, each with what [`key_part`] gives behind it.
const BEGUN: &str = "UIIT_MSG_STATE_SKILL_CURSING_";
const OVER: &str = "UIIT_MSG_STATE_SKILL_CURSING_RELEASE_";
const NAME: &str = "PARAM_";
const EFFECT: &str = "DE_UIIT_MSG_STATE_SKILL_CURSING_";

/// How `textuisystem.txt` and `skilleffect.txt` call an ailment [F OpenVSRO, e404152d5].
pub(crate) fn key_part(ailment: Ailment) -> &'static str {
    match ailment {
        Ailment::Freezing => "FZ",
        Ailment::Frostbite => "FB",
        Ailment::ElectricShock => "ES",
        Ailment::Burn => "BU",
        Ailment::Poison => "PS",
        Ailment::Zombie => "ZB",
        Ailment::Sleep => "SLEEP",
        Ailment::Bind => "ROOT",
        Ailment::Dull => "SLOW",
        Ailment::Fear => "FEAR",
        Ailment::ShortSight => "MYOPIA",
        Ailment::Bleed => "BLOOD",
        Ailment::Petrify => "STONE",
        Ailment::Darkness => "DN",
        Ailment::Stun => "STUN",
        Ailment::Disease => "DISEASE",
        Ailment::Confusion => "CHAOS",
        Ailment::Decay => "CURSE_PD",
        Ailment::Weaken => "CURSE_MD",
        Ailment::Impotent => "CURSE_STR",
        Ailment::Division => "CURSE_INT",
        Ailment::Panic => "CURSE_HP",
        Ailment::Combustion => "CURSIE_MP",
        Ailment::TimeBomb => "TIME_BOMB",
    }
}

/// What the player reads of an ailment that its pointer is on.
pub struct AilmentTip {
    pub title: String,
    pub effect: String,
    /// How strong it is, where that is no grade in the title.
    pub power: Option<String>,
}

/// The name of `ailment` with its grade, and what it does [F OpenVSRO, e404152d5].
pub fn tip(ailment: Ailment, own: Option<&OwnAilment>, ui: &ClientUiStrings) -> AilmentTip {
    let text = |prefix: &str| {
        let key = format!("{prefix}{}", key_part(ailment));
        ui.get(&key).map(str::to_owned)
    };
    let mut title = text(NAME).unwrap_or_else(|| format!("{ailment:?}"));
    let strength = own.map_or(0, |own| own.strength);
    let graded = ailment.bit() & BAD_STATUS_LEVELED != 0;
    if graded && strength > 0 {
        let grade = ui.get_or("UIIT_STT_GRADE", "Level");
        title = format!("{title} {strength} {grade}");
    }
    let power = ui.get_or("PARAM_POWER", "Effect");
    AilmentTip {
        title,
        effect: text(EFFECT).unwrap_or_default(),
        power: (!graded && strength > 0).then(|| format!("{power} {strength}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BURN: u8 = 3;
    const STUN: u8 = 14;

    fn slot(index: u8, strength: u16) -> StateSlot {
        StateSlot {
            index,
            lasts: 100,
            elapsed: 25,
            strength,
        }
    }

    fn app() -> App {
        let ui_strings = ClientUiStrings::from_rows(&[
            ("UIIT_MSG_STATE_SKILL_CURSING_BU", "You burn."),
            (
                "UIIT_MSG_STATE_SKILL_CURSING_RELEASE_BU",
                "The fire is out.",
            ),
            ("UIIT_MSG_STATE_SKILL_CURSING_STUN", "You faint."),
        ]);
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<OwnAilments>()
            .init_resource::<SystemMessageLog>()
            .insert_resource(Tables {
                ui_strings,
                ..default()
            })
            .add_message::<StateBoard>()
            .add_message::<ShowToast>()
            .add_systems(Update, on_state_board);
        app
    }

    /// What the player reads of a board with `slots`.
    fn read(app: &mut App, slots: Vec<StateSlot>) -> Vec<String> {
        app.world_mut().write_message(StateBoard { slots });
        app.update();
        let mut log = app.world_mut().resource_mut::<SystemMessageLog>();
        let lines = log.iter().map(|line| line.text.clone()).collect();
        log.clear();
        lines
    }

    #[test]
    fn the_player_reads_of_each_ailment_that_begins_or_ends() {
        let mut app = app();
        assert_eq!(read(&mut app, vec![slot(BURN, 50)]), ["You burn."]);
        let both = vec![slot(BURN, 50), slot(STUN, 2)];
        assert_eq!(read(&mut app, both), ["You faint."]);
        assert_eq!(read(&mut app, vec![slot(STUN, 2)]), ["The fire is out."]);
    }

    #[test]
    fn an_ailment_runs_out() {
        let mut app = app();
        read(&mut app, vec![slot(BURN, 50)]);
        let burn = *app
            .world()
            .resource::<OwnAilments>()
            .get(Ailment::Burn)
            .unwrap();
        let after = |millis| {
            let now = Duration::from_millis(millis);
            (burn.left(now).as_millis(), burn.part_left(now))
        };
        assert_eq!(after(0), (7_500, 0.75));
        assert_eq!(after(2_500), (5_000, 0.5));
        assert_eq!(after(9_000), (0, 0.0));
    }

    #[test]
    fn a_grade_is_in_the_title_and_a_power_is_not() {
        let ui = ClientUiStrings::from_rows(&[("PARAM_BU", "Burn"), ("PARAM_STUN", "Stun")]);
        let tip = |index| {
            let own = OwnAilment::told(&slot(index, 3), Duration::ZERO).unwrap();
            let tip = tip(own.ailment, Some(&own), &ui);
            (tip.title, tip.power)
        };
        assert_eq!(tip(BURN), ("Burn".into(), Some("Effect 3".into())));
        assert_eq!(tip(STUN), ("Stun 3 Level".into(), None));
    }
}
