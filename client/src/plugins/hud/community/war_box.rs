//! The box that declares a war on another guild: its terms first, then whether to declare it on
//! them. The master of the other guild is asked in the same box
//! `[F OpenVSRO, e404152d5: CIFRequestGuildWar]`.
//!
//! Each of the three has a file of its own. The goals stand in the original's order, the war
//! without one last, but the server is told their places in its own list, where that is the
//! first. The original sends the place in the box, and its Combat page then shows another goal
//! than the one that was picked.
//!
//! **Stated deviations (ADR 0009).** The gold is typed into the box itself and not into another
//! one. Who closes the question says no. And the question goes when the server stops waiting for
//! the answer, for what is pressed later could answer another one.

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::guild_war::{
    GuildWarStartRequest, GuildWarTerms, GUILD_WAR_ENDLESS, GUILD_WAR_GOALS, GUILD_WAR_MAX_STAKE,
};
use packets::agent::ingame::{InvitePetition, InviteResponse, PETITION_GUILD_WAR};

use crate::assets::resinfo::interface_text::Element;
use crate::net::out::NetOut;
use crate::plugins::error_text::Shown;
use crate::plugins::hud::combo_box::{ComboBox, EntryPicked};
use crate::plugins::hud::gold_amount::{format_thousands, gold_color};
use crate::plugins::hud::message_box::{read_number, MessageBoxes};
use crate::plugins::hud::npc_dialog::guild_name::may_be_a_name;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::guild::{GuildAction, GuildRoster};
use crate::plugins::net::inventory::Inventory;
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::player::Player;
use crate::scenes::SceneState;

const TERMS_FILE: &str = "media://resinfo/ifguildwarrequest.txt";
const CONFIRM_FILE: &str = "media://resinfo/ifguildwarconfirm.txt";
const AGREE_FILE: &str = "media://resinfo/ifguildwaragree.txt";
const TERMS_SIZE: (f32, f32) = (350.0, 257.0);
const QUESTION_SIZE: (f32, f32) = (350.0, 222.0);

// The controls, by their `ID`. Every box draws a ground of its own.
const GROUND: i32 = 1;
const OK: i32 = 5;
const CANCEL: i32 = 6;
const WORDS: i32 = 10;
const GOLD: i32 = 40;
// Those of the terms alone, and those of the two questions.
const GOLD_BUTTON: i32 = 28;
const NAME: i32 = 55;
const GOAL: i32 = 31;
const PERIOD: i32 = 32;

/// How long the server waits for the answer.
const WAITS_SECS: f32 = 30.0;
const LONGEST_NAME: usize = 12;

pub(super) const UNLIMITED: (&str, &str) = ("UIIT_CTL_GUILDWAR_UNLIMITED", "Unlimited");
const DECLARE_IT: (&str, &str) = (
    "UIIT_MSG_GUILDWAR_SANCTIONWAR_01",
    "Proclaim war against [%s]guild.",
);
const TAKE_IT_ON: (&str, &str) = (
    "UIIT_MSG_GUILDWAR_CONSENTWAR_01",
    "[%s]guild has proclaimed war.",
);
const NO_NAME: Row = Row(
    Shown::Both,
    "UIIT_MSG_GUILDWAR_HGN_INPUT",
    "Type the name of the guild on which you want to proclaim war.",
);
const OWN_NAME: Row = Row(
    Shown::Both,
    "UIIT_MSG_GUILDWARERR_SELFWAR",
    "You can't request a war against your own guild.",
);
const NAME_LENGTH: Row = Row(
    Shown::Both,
    "UIIT_MSG_GUILDERR_INVALID_GUILDNAME_LEN",
    "Guild name must consist of 2~12 English letters.",
);
const NOT_A_NAME: Row = Row(
    Shown::Both,
    "UIIT_MSG_GUILDWARERR_ERRINPUT",
    "Invalid guild name",
);
/// What a master reads that says no: the own guild refused.
const REFUSED: Row = Row(
    Shown::Both,
    "UIIT_MSG_GUILDWAR_WARREFUSAL",
    "[%s]guild refused to participate in the war.",
);

/// What the box shows.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub enum WarBox {
    #[default]
    Closed,
    Terms,
    /// Whether to declare this war.
    Declare(GuildWarStartRequest),
    /// Whether to take on the one that this guild has declared.
    TakeOn(GuildWarStartRequest),
}

#[derive(Component)]
pub struct WarBoxRoot;

/// On a question that the server waits for: how much longer.
#[derive(Component)]
pub struct Waits(Timer);

/// The lists of the terms.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermList {
    Goal,
    Days,
    Hours,
    Minutes,
}

/// The lists by the `ID` of their controls, with their sizes and what is picked at first.
const LISTS: [(i32, TermList, (f32, f32), usize); 4] = [
    (23, TermList::Goal, (97.0, 20.0), 2),
    (24, TermList::Days, (77.0, 20.0), 1),
    (25, TermList::Hours, (77.0, 20.0), 0),
    (26, TermList::Minutes, (77.0, 20.0), 0),
];

/// The points that win a war, by their place in the server's list, or `None` for a war that
/// is not won by points.
pub(super) fn goal(place: u8) -> Option<u32> {
    let goal = GUILD_WAR_GOALS.get(usize::from(place)).copied();
    goal.filter(|points| *points > 0)
}

impl TermList {
    /// The last entry of every list is the one without a limit.
    fn entries(self, boxes: &MessageBoxes) -> Vec<String> {
        let count = |numbers: Vec<u32>, unit| {
            let unit = boxes.word(unit);
            let numbers = numbers.into_iter();
            Vec::from_iter(numbers.map(|number| format!("{number:02}{unit}")))
        };
        let mut entries = match self {
            Self::Goal => Vec::from_iter(GUILD_WAR_GOALS[1..].iter().map(u32::to_string)),
            Self::Days => count(Vec::from_iter(0..=30), ("PARAM_DAY", "Day")),
            Self::Hours => count(Vec::from_iter(0..=23), ("PARAM_HOUR", "Hour")),
            Self::Minutes => {
                let tens = (0..=50).step_by(10);
                count(Vec::from_iter(tens), ("PARAM_MINUTE", "Minute"))
            }
        };
        entries.push(boxes.word(UNLIMITED));
        entries
    }
}

/// The picked entry of a list, or `None` for the one without a limit.
fn limit(of: TermList, lists: &Query<(&TermList, &ComboBox)>) -> Option<u32> {
    let mut lists = lists.iter();
    let (_, list) = lists.find(|(list, _)| **list == of)?;
    let limited = list.chosen + 1 < list.entries.len();
    limited.then_some(list.chosen as u32)
}

/// What the lists say, for each side to lay down `stake`.
fn terms(lists: &Query<(&TermList, &ComboBox)>, stake: u32) -> GuildWarTerms {
    let limit = |of| limit(of, lists);
    let days_and_hours = limit(TermList::Days).zip(limit(TermList::Hours));
    let period = days_and_hours.zip(limit(TermList::Minutes));
    GuildWarTerms {
        kind: 0,
        period: period.map_or(GUILD_WAR_ENDLESS, |((days, hours), tens)| {
            GuildWarTerms::lasting(days, hours, 10 * tens)
        }),
        goal: limit(TermList::Goal).map_or(0, |goal| goal as u8 + 1),
        stake,
    }
}

#[derive(Component)]
pub struct EnemyName;

/// The field for the gold that both sides lay down.
#[derive(Component)]
pub struct Stake;

/// The button that is locked as long as the war would last no time.
#[derive(Component)]
pub struct TermsGiven;

/// The gold the player carries.
type Purse<'w, 's> = Query<'w, 's, &'static Inventory, With<Player>>;

fn most(purse: &Purse) -> u64 {
    let gold = purse.single().map_or(0, |bag| bag.gold);
    gold.min(GUILD_WAR_MAX_STAKE.into())
}

/// 0x3080 of the kind 10: a guild has declared war on the player's.
pub fn on_war_declared(mut reader: MessageReader<InvitePetition>, mut war_box: ResMut<WarBox>) {
    let of_war = |petition: &&InvitePetition| petition.petition == PETITION_GUILD_WAR;
    for petition in reader.read().filter(of_war) {
        if let Some(declared) = &petition.war {
            *war_box = WarBox::TakeOn(declared.clone());
        }
    }
}

/// The box that showed something else goes. The systems that draw it come behind, one for each
/// file.
pub fn clear_war_box(
    war_box: Res<WarBox>,
    drawn: Query<Entity, With<WarBoxRoot>>,
    mut commands: Commands,
) {
    if war_box.is_changed() {
        for old in &drawn {
            commands.entity(old).despawn();
        }
    }
}

fn root(name: &'static str) -> impl Bundle {
    let gone_with = DespawnOnExit(SceneState::GameWorld);
    (WarBoxRoot, gone_with, Name::from(name))
}

/// The controls of these sections, which have the ones the code works with.
fn controls(
    boxes: &mut MessageBoxes,
    file: &str,
    sections: &[(&str, &[i32])],
) -> Option<Vec<Element>> {
    let mut controls = Vec::new();
    for (section, needed) in sections {
        controls.extend(boxes.controls_in(file, section, needed)?);
    }
    Some(controls)
}

pub fn draw_terms(
    war_box: Res<WarBox>,
    open: Query<(), With<WarBoxRoot>>,
    purse: Purse,
    mut boxes: MessageBoxes,
    mut focus: ResMut<InputFocus>,
) {
    if *war_box != WarBox::Terms || !open.is_empty() {
        return;
    }
    let [goals, days, hours, minutes] = LISTS.map(|(id, ..)| id);
    let sections: [(&str, &[i32]); 4] = [
        ("Create", &[OK, CANCEL]),
        ("Message", &[]),
        (
            "Condition",
            &[goals, days, hours, minutes, GOLD, GOLD_BUTTON],
        ),
        ("InputGuild", &[NAME]),
    ];
    let Some(controls) = controls(&mut boxes, TERMS_FILE, &sections) else {
        return;
    };
    let title = ("UIIT_STT_INPUT_BOX", "Input window");
    let Some(asked) = boxes.open(root("Guild War Terms"), TERMS_SIZE, title) else {
        return;
    };
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| id != GROUND);

    for (id, list, size, chosen) in LISTS {
        let entries = list.entries(&boxes);
        let mut combo = boxes.combo_box(drawn.by_id[&id], size, entries.clone());
        combo.insert((list, ComboBox { entries, chosen }));
        if list != TermList::Goal {
            combo.observe(on_period_picked);
        }
    }
    let mut stake = boxes.number_field(drawn.by_id[&GOLD], 0, most(&purse));
    let stake = stake.insert(Stake).id();
    let name = drawn.by_id[&NAME];
    let mut name = boxes.field(name, "", LONGEST_NAME, Justify::Left);
    focus.set(name.insert(EnemyName).id(), FocusCause::Navigated);

    let button = || (Button, Hovered::default(), Pickable::default());
    let [ok, cancel, gold] = [OK, CANCEL, GOLD_BUTTON].map(|id| drawn.by_id[&id]);
    let commands = &mut boxes.commands;
    commands
        .entity(ok)
        .insert((TermsGiven, button()))
        .observe(on_terms_given);
    commands.entity(cancel).insert(button()).observe(on_cancel);
    commands.entity(gold).insert(button()).observe(
        move |_: On<Activate>, mut focus: ResMut<InputFocus>| {
            focus.set(stake, FocusCause::Navigated);
        },
    );
    boxes.answers(&asked, None::<Entity>, cancel);
}

/// A war without an end has none in any of the three lists.
fn on_period_picked(picked: On<EntryPicked>, mut lists: Query<(Entity, &TermList, &mut ComboBox)>) {
    let last = |list: &ComboBox| list.entries.len().saturating_sub(1);
    let picked_list = lists.get(picked.entity);
    let endless = picked_list.is_ok_and(|(.., list)| picked.index == last(list));
    for (entity, list, mut combo) in &mut lists {
        if entity == picked.entity || *list == TermList::Goal {
            continue;
        }
        if endless {
            combo.chosen = last(&combo);
        } else if combo.chosen == last(&combo) {
            combo.chosen = 0;
        }
    }
}

pub fn lock_terms(
    lists: Query<(&TermList, &ComboBox)>,
    buttons: Query<(Entity, Has<InteractionDisabled>), With<TermsGiven>>,
    mut commands: Commands,
) {
    for (button, locked) in &buttons {
        let lasts = terms(&lists, 0).seconds() != Some(0);
        if lasts == locked {
            let mut button = commands.entity(button);
            if lasts {
                button.remove::<InteractionDisabled>();
            } else {
                button.insert(InteractionDisabled);
            }
        }
    }
}

/// More gold than the player has becomes what it has.
pub fn watch_stake(purse: Purse, mut fields: Query<&mut EditableText, With<Stake>>) {
    for field in &mut fields {
        read_number(field, most(&purse));
    }
}

/// Why the box does not take the name.
fn refusal(name: &str, own: Option<&str>) -> Option<Row> {
    if name.is_empty() {
        Some(NO_NAME)
    } else if own == Some(name) {
        Some(OWN_NAME)
    } else if !(2..=LONGEST_NAME).contains(&name.len()) {
        Some(NAME_LENGTH)
    } else if !may_be_a_name(name) {
        Some(NOT_A_NAME)
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn on_terms_given(
    _: On<Activate>,
    lists: Query<(&TermList, &ComboBox)>,
    names: Query<&EditableText, (With<EnemyName>, Without<Stake>)>,
    mut stakes: Query<&mut EditableText, With<Stake>>,
    purse: Purse,
    roster: Res<GuildRoster>,
    mut war_box: ResMut<WarBox>,
    mut news: NewsTeller,
) {
    let (Ok(name), Ok(stake)) = (names.single(), stakes.single_mut()) else {
        return;
    };
    let guild = name.value().to_string();
    let own = roster.data.as_ref().map(|own| own.name.as_str());
    if let Some(row) = refusal(&guild, own) {
        news.tell(News(row, Vec::new()));
        return;
    }
    let stake = read_number(stake, most(&purse)).unwrap_or_default();
    let terms = terms(&lists, stake as u32);
    *war_box = WarBox::Declare(GuildWarStartRequest { guild, terms });
}

fn on_cancel(_: On<Activate>, mut war_box: ResMut<WarBox>) {
    *war_box = WarBox::Closed;
}

/// A question about the `declared` war, with its two buttons.
fn draw_question(
    boxes: &mut MessageBoxes,
    (name, file, title, words): (&'static str, &str, (&str, &str), (&str, &str)),
    declared: &GuildWarStartRequest,
) -> Option<[Entity; 2]> {
    let sections: [(&str, &[i32]); 3] = [
        ("Create", &[OK, CANCEL]),
        ("Message", &[WORDS]),
        ("Condition", &[GOAL, PERIOD, GOLD]),
    ];
    let controls = controls(boxes, file, &sections)?;
    let asked = boxes.open(root(name), QUESTION_SIZE, title)?;
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| id != GROUND);

    let terms = &declared.terms;
    let goal = goal(terms.goal).map(|points| points.to_string());
    let goal = goal.unwrap_or_else(|| boxes.word(UNLIMITED));
    let words = format_template(&boxes.word(words), &[&declared.guild]);
    let period = period(terms, boxes);
    let gold = u64::from(terms.stake);
    for (id, text) in [
        (WORDS, words),
        (GOAL, goal),
        (PERIOD, period),
        (GOLD, format_thousands(gold)),
    ] {
        boxes.write(&drawn, id, text);
    }
    if let Some(&text) = drawn.text_by_id.get(&GOLD) {
        let color = TextColor(gold_color(gold));
        boxes.commands.entity(text).insert(color);
    }
    let buttons = [OK, CANCEL].map(|id| drawn.by_id[&id]);
    for button in buttons {
        let pressable = (Button, Hovered::default(), Pickable::default());
        boxes.commands.entity(button).insert(pressable);
    }
    boxes.answers(&asked, None::<Entity>, buttons[1]);
    Some(buttons)
}

fn period(terms: &GuildWarTerms, boxes: &MessageBoxes) -> String {
    let Some(seconds) = terms.seconds() else {
        return boxes.word(UNLIMITED);
    };
    let minutes = seconds / 60;
    let parts = [
        (minutes / 1440, ("PARAM_DAY", "Day")),
        (minutes / 60 % 24, ("PARAM_HOUR", "Hour")),
        (minutes % 60, ("PARAM_MINUTE", "Minute")),
    ];
    let parts = parts.map(|(number, unit)| format!("{number:02}{}", boxes.word(unit)));
    parts.join(" ")
}

pub fn draw_declare(
    war_box: Res<WarBox>,
    open: Query<(), With<WarBoxRoot>>,
    mut boxes: MessageBoxes,
) {
    let (WarBox::Declare(declared), true) = (&*war_box, open.is_empty()) else {
        return;
    };
    let title = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
    let look = ("Guild War Declaration", CONFIRM_FILE, title, DECLARE_IT);
    let Some([ok, cancel]) = draw_question(&mut boxes, look, declared) else {
        return;
    };
    boxes.commands.entity(ok).observe(on_declare);
    boxes.commands.entity(cancel).observe(on_cancel);
}

fn on_declare(
    _: On<Activate>,
    mut war_box: ResMut<WarBox>,
    mut actions: MessageWriter<GuildAction>,
) {
    if let WarBox::Declare(declared) = std::mem::take(&mut *war_box) {
        actions.write(GuildAction::DeclareWar(declared));
    }
}

/// Who has not the gold that the other guild lays down can only say no.
pub fn draw_take_on(
    war_box: Res<WarBox>,
    open: Query<(), With<WarBoxRoot>>,
    purse: Purse,
    mut boxes: MessageBoxes,
) {
    let (WarBox::TakeOn(declared), true) = (&*war_box, open.is_empty()) else {
        return;
    };
    let title = ("UIIT_STT_AGREEMENT_BOX", "Agreement window");
    let look = ("Guild War Question", AGREE_FILE, title, TAKE_IT_ON);
    let Some([ok, cancel]) = draw_question(&mut boxes, look, declared) else {
        return;
    };
    let mut ok = boxes.commands.entity(ok);
    let waits = Waits(Timer::from_seconds(WAITS_SECS, TimerMode::Once));
    ok.insert(waits).observe(on_take_on);
    if u64::from(declared.terms.stake) > most(&purse) {
        ok.insert(InteractionDisabled);
    }
    boxes.commands.entity(cancel).observe(on_refuse);
}

fn on_take_on(_: On<Activate>, out: NetOut, mut war_box: ResMut<WarBox>) {
    out.send(InviteResponse::ACCEPT);
    *war_box = WarBox::Closed;
}

fn on_refuse(
    _: On<Activate>,
    out: NetOut,
    roster: Res<GuildRoster>,
    mut war_box: ResMut<WarBox>,
    mut news: NewsTeller,
) {
    out.send(InviteResponse::DECLINE);
    let own = roster.data.as_ref().map(|own| own.name.clone());
    news.tell(News(REFUSED, Vec::from_iter(own)));
    *war_box = WarBox::Closed;
}

pub fn close_unanswered(
    time: Res<Time>,
    mut questions: Query<&mut Waits>,
    mut war_box: ResMut<WarBox>,
) {
    for mut waits in &mut questions {
        if waits.0.tick(time.delta()).just_finished() {
            *war_box = WarBox::Closed;
        }
    }
}

pub fn forget_war_box(mut war_box: ResMut<WarBox>) {
    *war_box = WarBox::Closed;
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};

    /// The lists with these entries picked, of as many as they have in the box.
    fn spawn_lists(world: &mut World, chosen: [usize; 4]) -> [Entity; 4] {
        let lists = [
            (TermList::Goal, 8),
            (TermList::Days, 32),
            (TermList::Hours, 25),
            (TermList::Minutes, 7),
        ];
        let mut chosen = chosen.into_iter();
        lists.map(|(list, count)| {
            let combo = ComboBox {
                entries: vec![String::new(); count],
                chosen: chosen.next().unwrap(),
            };
            world.spawn((list, combo)).id()
        })
    }

    fn said(chosen: [usize; 4]) -> GuildWarTerms {
        let mut world = World::new();
        spawn_lists(&mut world, chosen);
        let read = |lists: Query<(&TermList, &ComboBox)>| terms(&lists, 7);
        world.run_system_once(read).unwrap()
    }

    /// 50,000 points and a day are picked at first.
    #[test]
    fn the_lists_say_the_terms() {
        let day = GuildWarTerms {
            kind: 0,
            period: GuildWarTerms::lasting(1, 0, 0),
            goal: 3,
            stake: 7,
        };
        assert_eq!(said([2, 1, 0, 0]), day);
        let long = said([0, 30, 23, 5]);
        assert_eq!(long.period, GuildWarTerms::lasting(30, 23, 50));
        assert_eq!(goal(long.goal), Some(5_000));
        let endless = said([7, 31, 24, 6]);
        assert_eq!((endless.goal, endless.seconds()), (0, None));
        assert_eq!(said([2, 0, 0, 0]).seconds(), Some(0));
    }

    #[test]
    fn a_war_without_an_end_has_none_in_any_list() {
        let mut world = World::new();
        let lists = spawn_lists(&mut world, [2, 1, 5, 3]);
        for list in &lists[1..] {
            world.entity_mut(*list).observe(on_period_picked);
        }
        let mut pick = |list: usize, index| {
            let entity = lists[list];
            world.get_mut::<ComboBox>(entity).unwrap().chosen = index;
            world.trigger(EntryPicked { entity, index });
            lists.map(|list| world.get::<ComboBox>(list).unwrap().chosen)
        };
        assert_eq!(pick(2, 24), [2, 31, 24, 6]);
        assert_eq!(pick(1, 3), [2, 3, 0, 0]);
    }

    #[test]
    fn a_name_that_no_other_guild_can_have_is_refused() {
        for (name, row) in [
            ("", Some(NO_NAME)),
            ("Roadmen", Some(OWN_NAME)),
            ("A", Some(NAME_LENGTH)),
            ("Thirteen_long", Some(NAME_LENGTH)),
            ("Day Break", Some(NOT_A_NAME)),
            ("Day_Break2", None),
        ] {
            assert_eq!(refusal(name, Some("Roadmen")), row, "{name}");
        }
    }

    #[test]
    fn the_answer_goes_out_and_the_box_closes() {
        let answers = |world: &mut World, button: Entity| {
            let (connection, _peer) = SilkroadConnection::loopback();
            let server = world.spawn((connection, AgentConnection)).id();
            world.trigger(Activate { entity: button });
            let connection = world.get::<SilkroadConnection>(server).unwrap();
            let sent = connection.queued();
            world.despawn(server);
            sent
        };
        let mut world = World::new();
        world.init_resource::<GuildRoster>();
        for (answer, yes) in [(1, true), (0, false)] {
            let declared = GuildWarStartRequest {
                guild: "Wolves".into(),
                terms: said([2, 1, 0, 0]),
            };
            world.insert_resource(WarBox::TakeOn(declared));
            let button = if yes {
                world.spawn_empty().observe(on_take_on).id()
            } else {
                world.spawn_empty().observe(on_refuse).id()
            };
            let sent = answers(&mut world, button);
            assert_eq!(sent, [(0x3080, vec![1, answer])]);
            assert_eq!(*world.resource::<WarBox>(), WarBox::Closed);
        }
    }
}
