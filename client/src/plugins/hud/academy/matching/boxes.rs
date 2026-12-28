//! The boxes of the board: in one the leader of an academy writes an entry, and the other asks
//! whether somebody may join. Their places are those of `Section = MentorMatchRegister` in
//! `resinfo/ifmessagebox.txt`, and of the question about joining a party
//! [F OpenVSRO, e404152d5].
//!
//! **Three stated deviations (ADR 0009).** To change an entry starts with what it says; the original
//! has the leader write it again. The two whom an entry can look for stand one below the other,
//! since their texts are too wide to stand side by side. And a question that nobody answered closes
//! without a word; the original says no then, which our server does by itself.

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::academy_match::{
    AcademyMatchCreationRequest, AcademyMatchEditedRequest, AcademyMatchForm,
    AcademyMatchJoinNotify, AcademyMatchJoinResponse, ACADEMY_SEEKS_APPRENTICES,
    ACADEMY_SEEKS_GUARDIANS,
};

use super::model::{has_room, Entry, ANSWER_TIME};
use crate::net::out::NetOut;
use crate::plugins::error_text::Shown;
use crate::plugins::hud::community::page::is_european;
use crate::plugins::hud::game_window::spawn_nine_slice;
use crate::plugins::hud::modal_dialog::{plate_node, Area, BoxBuilder, BoxButton, BoxPlan};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::net::academy::AcademyRoster;
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::textdata::{plain_text, Tables};

const ENTRY: BoxPlan = BoxPlan {
    size: (360.0, 215.0),
    title: (10.0, 11.0, 339.0, 12.0),
    title_text: ("UIIT_CTL_TC_MACHING_ENTER", "Registration"),
    confirm: (100.0, 174.0, 76.0, 24.0),
    cancel: Some((188.0, 174.0, 76.0, 24.0)),
};
/// The two whom an entry can look for: the circle to press, and the words after it.
const SOUGHT: [(u8, Area, Area, &str, &str); 2] = [
    (
        ACADEMY_SEEKS_APPRENTICES,
        (74.0, 66.0, 16.0, 16.0),
        (96.0, 69.0, 228.0, 16.0),
        "UIIT_STT_TC_STUDENT_INVITATION",
        "Apprentice Recruitment",
    ),
    (
        ACADEMY_SEEKS_GUARDIANS,
        (74.0, 97.0, 16.0, 16.0),
        (96.0, 100.0, 228.0, 16.0),
        "UIIT_STT_TC_SECOND_GUARDIAN_INVITATION",
        "Asst. Guardian Recruitment",
    ),
];
const SOUGHT_GROUND: Area = (57.0, 52.0, 271.0, 75.0);
const LABELS: [(Area, &str, &str); 2] = [
    (
        (2.0, 85.0, 51.0, 16.0),
        "UIIT_STT_TC_INVITATION",
        "Recruitment",
    ),
    ((2.0, 151.0, 51.0, 16.0), "UIIT_STT_LETTER_TITLE", "Title"),
];
const TITLE_FRAME: Area = (57.0, 145.0, 273.0, 25.0);
const FRAME_CORNER: f32 = 8.0;
const TITLE_GROUND: Area = (61.0, 149.0, 265.0, 17.0);
const TITLE: Area = (63.0, 151.0, 261.0, 14.0);
const LONGEST_TITLE: usize = 50;

const FRAME_DIR: &str = "media://interface/frame/frame_msg_";
const GROUND_DDJ: &str = "media://interface/ifcommon/bg_tile/com_bg_tile_e.ddj";
const CIRCLE_DDJ: &str = "media://interface/ifcommon/com_radiobutton_off.ddj";
const PICKED_DDJ: &str = "media://interface/ifcommon/com_radiobutton_on.ddj";

const JOIN: BoxPlan = BoxPlan {
    size: (360.0, 215.0),
    title: (10.0, 11.0, 339.0, 12.0),
    title_text: ("UIIT_PAG_PARTYMATCH_JOINREQUEST", "Join request sent"),
    confirm: (101.0, 174.0, 76.0, 24.0),
    cancel: Some((189.0, 174.0, 76.0, 24.0)),
};
const WHO: Area = (14.0, 59.0, 320.0, 32.0);
/// Where the level and the race stand, each after its name.
const LEVEL: [Area; 2] = [(15.0, 125.0, 78.0, 12.0), (98.0, 121.0, 58.0, 20.0)];
const RACE: [Area; 2] = [(181.0, 125.0, 78.0, 12.0), (264.0, 121.0, 58.0, 20.0)];

const NO_TITLE: Row = Row(
    Shown::Line,
    "UIIT_STT_TC_MACHING_TITLE_ERROR",
    "Title of Academy registration has not been entered.",
);
const APPRENTICES_FULL: Row = Row(
    Shown::Notice,
    "UIIT_MSG_TC_ERROR_STUDENT_COUNT_OVER",
    "You have exceeded maximum number of Apprentice.",
);
const GUARDIANS_FULL: Row = Row(
    Shown::Notice,
    "UIIT_MSG_TC_ERROR_SECOND_GUARDIAN_COUNT_OVER",
    "You have exceeded maximum number of Assistants Guardian.",
);

/// On the box in which the leader writes.
#[derive(Component)]
pub struct EntryBox {
    /// The entry to change, none for a new one.
    number: Option<u32>,
    seeks: u8,
}

/// On the circle of those whom the entry can look for.
#[derive(Component)]
pub struct Circle(pub(super) u8);

#[derive(Component)]
pub struct TitleField;

/// On the box that asks the leader.
#[derive(Component)]
pub struct JoinBox {
    request_id: u32,
    join_id: u32,
    ends: Timer,
}

/// Has the leader write a new entry, or change its `own`.
pub fn open_entry_box(own: Option<&Entry>, boxes: &BoxBuilder, commands: &mut Commands) {
    let root = EntryBox {
        number: own.map(|own| own.number),
        seeks: own.map_or(ACADEMY_SEEKS_APPRENTICES, |own| own.seeks),
    };
    boxes.open(commands, root, &ENTRY, on_entry_button, |plate| {
        plate.spawn((plate_node(SOUGHT_GROUND), BackgroundColor(Color::BLACK)));
        for (seeks, circle, words, key, english) in SOUGHT {
            let art = boxes.art(circle, CIRCLE_DDJ);
            plate
                .spawn((Circle(seeks), art))
                .insert((Button, Hovered::default(), Pickable::default()))
                .observe(on_circle);
            let text = boxes.text(key, english);
            plate.spawn(boxes.label(words, text, Color::WHITE, Justify::Left));
        }
        for (area, key, english) in LABELS {
            let text = boxes.text(key, english);
            plate.spawn(boxes.label(area, text, Color::WHITE, Justify::Right));
        }
        plate.spawn(boxes.art(TITLE_GROUND, GROUND_DDJ));
        let server = &boxes.asset_server;
        let s = hud_scale();
        spawn_nine_slice(plate, server, FRAME_DIR, TITLE_FRAME, FRAME_CORNER, s);
        let field = boxes.field(TITLE, LONGEST_TITLE, Justify::Left);
        let mut field = plate.spawn((TitleField, field));
        if let Some(own) = own {
            field.insert(EditableText {
                visible_lines: Some(1.0),
                allow_newlines: false,
                max_characters: Some(LONGEST_TITLE),
                ..EditableText::new(own.title.clone())
            });
        }
    });
}

fn on_circle(press: On<Activate>, circles: Query<&Circle>, mut entries: Query<&mut EntryBox>) {
    if let (Ok(circle), Ok(mut entry)) = (circles.get(press.entity), entries.single_mut()) {
        entry.seeks = circle.0;
    }
}

/// Fills the circle of those whom the entry looks for.
pub fn mark_circle(
    entries: Query<&EntryBox, Changed<EntryBox>>,
    mut circles: Query<(&Circle, &mut ImageNode)>,
    asset_server: Res<AssetServer>,
) {
    let Ok(entry) = entries.single() else {
        return;
    };
    for (circle, mut art) in &mut circles {
        let is_picked = entry.seeks == circle.0;
        art.image = asset_server.load(if is_picked { PICKED_DDJ } else { CIRCLE_DDJ });
    }
}

/// An entry without a title leaves the box open. One for which there is no room closes it.
fn on_entry_button(
    press: On<Activate>,
    (buttons, entries): (Query<&BoxButton>, Query<&EntryBox>),
    fields: Query<(Entity, &EditableText), With<TitleField>>,
    roster: Res<AcademyRoster>,
    out: NetOut,
    mut news: NewsTeller,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let Ok(&BoxButton { root, confirms }) = buttons.get(press.entity) else {
        return;
    };
    let (entry, field) = (entries.get(root), fields.single());
    if let (true, Ok(entry), Ok((field, typed)), Some(academy)) =
        (confirms, entry, field, &roster.0)
    {
        let title = typed.value().to_string().trim().to_owned();
        if title.is_empty() {
            news.tell(News(NO_TITLE, Vec::new()));
            focus.set(field, FocusCause::Navigated);
            return;
        }
        let form = AcademyMatchForm {
            number: entry.number.unwrap_or_default(),
            academy_id: academy.academy_id,
            seeks: entry.seeks,
            title,
        };
        match (has_room(&roster, entry.seeks), entry.number, entry.seeks) {
            (true, None, _) => {
                out.send(AcademyMatchCreationRequest { entry: form });
            }
            (true, Some(_), _) => {
                out.send(AcademyMatchEditedRequest { entry: form });
            }
            (false, _, ACADEMY_SEEKS_GUARDIANS) => news.tell(News(GUARDIANS_FULL, Vec::new())),
            (false, ..) => news.tell(News(APPRENTICES_FULL, Vec::new())),
        }
    }
    commands.entity(root).despawn();
}

/// 0x747E: somebody asks to join the academy that the player leads.
pub fn ask_leader(
    mut asked: MessageReader<AcademyMatchJoinNotify>,
    tables: Res<Tables>,
    boxes: BoxBuilder,
    mut commands: Commands,
) {
    for who in asked.read() {
        let root = JoinBox {
            request_id: who.request_id,
            join_id: who.join_id,
            ends: Timer::new(ANSWER_TIME, TimerMode::Once),
        };
        let words = boxes.text(
            "UIIT_STT_TC_JOIN_REQUEST",
            "[%s] has requested for Academy registration.<br>Approve?",
        );
        let words = format_template(&plain_text(&words), &[&who.name]);
        let level = format!("{}({})", who.level, who.highest_level);
        let race = match is_european(&tables, who.ref_id) {
            true => boxes.text("UIIT_CTL_PARTYMATCH_AUTOMATCH_RACE_EU", "EUR"),
            false => boxes.text("UIIT_CTL_PARTYMATCH_AUTOMATCH_RACE_CH", "CHN"),
        };
        let level_is = boxes.text("UIIT_CTL_WARENETWORK_RESULT_LEVEL", "Level");
        let race_is = boxes.text("UIIT_CTL_PARTYMATCH_PSEARCH_LIST_RACE", "Race");
        boxes.open(&mut commands, root, &JOIN, on_join_button, |plate| {
            plate.spawn(boxes.label(WHO, words, Color::WHITE, Justify::Center));
            for ([name, ground], is, value) in [(LEVEL, level_is, level), (RACE, race_is, race)] {
                plate.spawn(boxes.label(name, is, Color::WHITE, Justify::Left));
                plate.spawn((plate_node(ground), BackgroundColor(Color::BLACK)));
                let (x, y, width, _) = ground;
                let inside = (x, y + 4.0, width, 12.0);
                plate.spawn(boxes.label(inside, value, Color::WHITE, Justify::Center));
            }
        });
    }
}

fn on_join_button(
    press: On<Activate>,
    (buttons, asked): (Query<&BoxButton>, Query<&JoinBox>),
    out: NetOut,
    mut commands: Commands,
) {
    let Ok(&BoxButton { root, confirms }) = buttons.get(press.entity) else {
        return;
    };
    if let Ok(&JoinBox {
        request_id,
        join_id,
        ..
    }) = asked.get(root)
    {
        out.send(AcademyMatchJoinResponse {
            request_id,
            join_id,
            accept: u8::from(confirms),
        });
    }
    commands.entity(root).despawn();
}

/// The leader has no longer to answer than the server waits.
pub fn close_join_box(
    time: Res<Time>,
    mut asked: Query<(Entity, &mut JoinBox)>,
    mut commands: Commands,
) {
    for (root, mut asked) in &mut asked {
        if asked.ends.tick(time.delta()).is_finished() {
            commands.entity(root).despawn();
        }
    }
}
