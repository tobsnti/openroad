//! The box that asks before a skill is learned or a mastery raised, laid out by the player's own
//! `resinfo/ifskillpracticebox.txt` `[F OpenVSRO, e404152d5: CIFSkillPracticeBox]`.

use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui::ScrollPosition;
use bevy::ui_widgets::Activate;

use packets::agent::ingame::{MasteryLearnRequest, SkillLearnRequest};

use super::model::{mastery_name, PracticeAction, SkillWindowState};
use super::ui::scroll_by_wheel;
use crate::assets::resinfo::interface_text::font_index_px;
use crate::net::out::NetOut;
use crate::plugins::hud::message_box::MessageBoxes;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::hud::underbar::model::PlayerProgress;
use crate::plugins::skills::book::{self, SkillBook, SkillGroupIndex};
use crate::plugins::skills::LocalCombat;
use crate::plugins::textdata::{ClientLevelData, Tables};

const PRACTICE_BOX_FILE: &str = "media://resinfo/ifskillpracticebox.txt";
const SECTION: &str = "Create";
/// What the original makes of the 320x310 of `ginterface.txt`, in which the ground of this box has
/// no room `[F OpenVSRO, e404152d5: CGInterface::CreatePracticeBox]`.
const SIZE: (f32, f32) = (320.0, 334.0);

// The controls of the section that are shown, by their `ID`.
const SQUARE: i32 = 7;
const SQUARE_GROUND: i32 = 8;
const COST_PLATE: i32 = 9;
const ICON_FRAME: i32 = 11;
const ICON: i32 = 12;
const SKILL_NAME: i32 = 13;
const LEVEL_CAPTION: i32 = 14;
const LEVEL: i32 = 15;
const MASTERY_PLATE: i32 = 16;
const MASTERY_NAME: i32 = 17;
const DESCRIPTION: i32 = 18;
const OK: i32 = 19;
const CANCEL: i32 = 20;
const QUESTION: i32 = 21;
const COST_CAPTION: i32 = 22;
const COST: i32 = 23;
const SHOWN: [i32; 16] = [
    SQUARE,
    SQUARE_GROUND,
    COST_PLATE,
    ICON_FRAME,
    ICON,
    SKILL_NAME,
    LEVEL_CAPTION,
    LEVEL,
    MASTERY_PLATE,
    MASTERY_NAME,
    DESCRIPTION,
    OK,
    CANCEL,
    QUESTION,
    COST_CAPTION,
    COST,
];
/// Shown for a skill alone, and for a mastery alone.
const OF_SKILL: [i32; 5] = [ICON_FRAME, ICON, SKILL_NAME, LEVEL_CAPTION, LEVEL];
const OF_MASTERY: [i32; 2] = [MASTERY_PLATE, MASTERY_NAME];

/// The original's code gives the square this ground, and keeps the description off the place of
/// its scroll bar.
const SQUARE_COLOR: Color = Color::srgb_u8(15, 15, 15);
const SCROLL_BAR_W: f32 = 20.0;
/// The original sets its lines five units apart `[F OpenVSRO, e404152d5: CGFontTexture, CIFEdit]`.
const LINE: f32 = font_index_px(0) + 5.0;

/// On the box, with what it asks for.
#[derive(Component)]
pub struct PracticeBoxRoot(PracticeAction);

/// What the box says.
struct Practice {
    name: String,
    icon: Option<String>,
    /// Of a skill only.
    level: Option<u8>,
    description: String,
    question: String,
    cost: u32,
}

impl Practice {
    /// `None` for what the tables do not know.
    fn of(action: PracticeAction, book: &SkillBook, tables: &Tables) -> Option<Self> {
        let (names, strings) = (&tables.text_names, &tables.ui_strings);
        let learn = strings.get_or("UIIT_STT_SKILL_LEARN", "Learn [%s]skill.");
        match action {
            PracticeAction::LearnSkill { skill_id, .. } => {
                let row = tables.skill_data.get(&skill_id)?;
                let text = |key: Option<&str>| key.and_then(|key| names.name(key));
                let name = text(row.name_key()).unwrap_or(row.code_name());
                let level = row.basic_level();
                let question = match level {
                    1 => learn,
                    _ => strings.get_or(
                        "UIIT_STT_SKILL_REINFORCEMENT_MSG",
                        "reinforce [%s]skill upto level [%d].",
                    ),
                };
                Some(Self {
                    name: name.to_string(),
                    icon: row.icon_path(),
                    level: Some(level),
                    description: text(row.study_key()).unwrap_or_default().to_string(),
                    question: format_template(question, &[name, &level.to_string()]),
                    cost: row.sp_cost(),
                })
            }
            PracticeAction::RaiseMastery { mastery } => {
                let level = book.mastery_level(mastery);
                let name = mastery_name(mastery, &tables.mastery_data, strings);
                let row = tables.mastery_data.get(mastery);
                let description = row.and_then(|row| strings.get(&row.tooltip_key));
                Some(Self {
                    name: name.to_string(),
                    icon: None,
                    level: None,
                    description: description.unwrap_or_default().to_string(),
                    question: format_template(learn, &[name, &(level + 1).to_string()]),
                    cost: raise_cost(&tables.level_data, level)?,
                })
            }
        }
    }
}

/// SP cost of raising a mastery that is at `level`
/// `[F OpenVSRO, e404152d5: CIFSkillPracticeBox::SetPracticeData]`.
fn raise_cost(levels: &ClientLevelData, level: u32) -> Option<u32> {
    levels.mastery_sp_cost(u8::try_from(level).ok()?)
}

/// The cost of raising a mastery that is at `level`, if the character's level and SP let it: only
/// then is its button there `[F OpenVSRO, e404152d5: CIFSkillBoard::RefreshMasteryControls]`.
pub fn payable_raise(
    level: u32,
    levels: &ClientLevelData,
    progress: &PlayerProgress,
) -> Option<u32> {
    let cost = raise_cost(levels, level)?;
    let raised = level < u32::from(progress.level) && cost <= progress.skill_points;
    raised.then_some(cost)
}

/// Have the box on the screen that the window asks for. While the file of its layout is loading it
/// is tried again each frame.
pub fn sync_practice_box(
    state: Res<SkillWindowState>,
    book: Res<SkillBook>,
    existing: Query<(Entity, &PracticeBoxRoot)>,
    mut boxes: MessageBoxes,
) {
    for (entity, asked) in existing.iter() {
        if state.prompt == Some(asked.0) {
            return;
        }
        boxes.commands.entity(entity).despawn();
    }
    let Some(action) = state.prompt else {
        return;
    };
    let Some(controls) = boxes.controls_in(PRACTICE_BOX_FILE, SECTION, &SHOWN) else {
        return;
    };
    let Some(practice) = Practice::of(action, &book, &boxes.tables) else {
        return;
    };
    let (title, name, not_shown) = match action {
        PracticeAction::LearnSkill { .. } => (
            ("UIIT_STT_CIRCULATION_PRACTICE_SKILL_WND", "Skill Window"),
            SKILL_NAME,
            OF_MASTERY.as_slice(),
        ),
        PracticeAction::RaiseMastery { .. } => (
            (
                "UIIT_STT_CIRCULATION_PRACTICE_MASTERY_WND",
                "Mastery Window",
            ),
            MASTERY_NAME,
            OF_SKILL.as_slice(),
        ),
    };
    let root = (PracticeBoxRoot(action), Name::from("Practice Box"));
    let Some(asked) = boxes.open(root, SIZE, title) else {
        return;
    };
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| {
        SHOWN.contains(&id) && !not_shown.contains(&id)
    });

    let level = practice.level.map(|level| level.to_string());
    for (id, text) in [
        (name, practice.name),
        (LEVEL, level.unwrap_or_default()),
        (DESCRIPTION, practice.description),
        (QUESTION, practice.question),
        (COST, practice.cost.to_string()),
    ] {
        boxes.write(&drawn, id, text);
    }
    if let Some(icon) = practice.icon {
        boxes.picture(drawn.by_id[&ICON], icon);
    }
    let ground = drawn.by_id[&SQUARE_GROUND];
    let ground_color = BackgroundColor(SQUARE_COLOR);
    boxes.commands.entity(ground).insert(ground_color);

    let s = hud_scale();
    boxes
        .commands
        .entity(drawn.by_id[&DESCRIPTION])
        .insert((ScrollPosition::default(), Pickable::default()))
        .observe(scroll_by_wheel(LINE * s))
        .entry::<Node>()
        .and_modify(move |mut node| {
            node.overflow = Overflow::scroll_y();
            node.padding.right = Val::Px(SCROLL_BAR_W * s);
        });
    if let Some(&text) = drawn.text_by_id.get(&DESCRIPTION) {
        let lines = (LineHeight::Px(text_px(LINE, s)), TextLayout::default());
        boxes.commands.entity(text).insert(lines);
    }

    let [ok, cancel] = [OK, CANCEL].map(|id| drawn.by_id[&id]);
    boxes.button(ok, "ifcommon/com_button").observe(on_ok);
    boxes
        .button(cancel, "ifcommon/com_button")
        .observe(on_cancel);
    boxes.answers(&asked, ok, cancel);
}

/// Ask the server for it. Without one, as in the offline Skills scene, it is learned here.
fn on_ok(
    _: On<Activate>,
    mut state: ResMut<SkillWindowState>,
    tables: Res<Tables>,
    index: Res<SkillGroupIndex>,
    (mut book, mut progress): (ResMut<SkillBook>, ResMut<PlayerProgress>),
    offline: Option<Res<LocalCombat>>,
    out: NetOut,
) {
    let Some(action) = state.prompt.take() else {
        return;
    };
    let asked = offline.is_none()
        && match action {
            PracticeAction::LearnSkill { skill_id, .. } => out.send(SkillLearnRequest {
                ref_skill_id: skill_id as u32,
            }),
            PracticeAction::RaiseMastery { mastery } => out.send(MasteryLearnRequest {
                mastery_id: mastery,
                amount: 1,
            }),
        };
    if asked {
        return;
    }
    match action {
        PracticeAction::LearnSkill { group_id, .. } => {
            if let Some(skills) = tables.skill_data.data() {
                book::learn_next(&mut book, &index, skills, &mut progress, group_id);
            }
        }
        PracticeAction::RaiseMastery { mastery } => {
            let level = book.mastery_level(mastery);
            if let Some(cost) = payable_raise(level, &tables.level_data, &progress) {
                progress.skill_points -= cost;
                book.masteries.insert(mastery, level + 1);
            }
        }
    }
}

fn on_cancel(_: On<Activate>, mut state: ResMut<SkillWindowState>) {
    state.prompt = None;
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::textdata::leveldata::LevelData;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::sent_by;
    use crate::plugins::hud::focus::{HudDialog, HudWindow};
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes_in};
    use crate::plugins::textdata::ClientSkillData;

    const LEARN: PracticeAction = PracticeAction::LearnSkill {
        group_id: 0,
        skill_id: 1,
    };
    const RAISE: PracticeAction = PracticeAction::RaiseMastery { mastery: 257 };

    /// Skill 1 is at `level` and has the code name 0; leveldata has its rows 1 and 6.
    fn tables(level: u8) -> Tables {
        let mut columns = vec!["0".to_string(); 119];
        columns[1] = "1".to_string();
        columns[7] = level.to_string();
        let levels = LevelData::parse("1\t118\t1\r\n6\t5640\t4\r\n").unwrap();
        Tables {
            level_data: ClientLevelData::from_data(levels),
            skill_data: ClientSkillData::from_rows([(1, test_row(columns))]),
            ..default()
        }
    }

    fn mastery_at(level: u32) -> SkillBook {
        let mut book = SkillBook::default();
        book.masteries.insert(257, level);
        book
    }

    /// The box for `action`, while mastery 257 is at level 6.
    fn asked(action: PracticeAction) -> App {
        let mut app = box_app();
        app.insert_resource(tables(7))
            .insert_resource(mastery_at(6))
            .insert_resource(SkillWindowState {
                prompt: Some(action),
                ..default()
            })
            .insert_resource(PlayerProgress {
                level: 7,
                skill_points: 5,
                ..default()
            })
            .init_resource::<SkillGroupIndex>()
            .add_systems(Update, sync_practice_box);
        app.update();
        file_comes_in(&mut app, PRACTICE_BOX_FILE, SECTION, SHOWN);
        app
    }

    #[test]
    fn a_skill_is_learned_at_its_first_level_and_reinforced_after() {
        for (action, level, question) in [
            (LEARN, 1, "Learn [0]skill."),
            (LEARN, 7, "reinforce [0]skill upto level [7]."),
            (RAISE, 7, "Learn [Bicheon]skill."),
        ] {
            let practice = Practice::of(action, &mastery_at(6), &tables(level));
            assert_eq!(practice.expect("both are known").question, question);
        }
    }

    #[test]
    fn a_mastery_costs_what_the_level_it_has_says_and_its_first_level_nothing() {
        for (level, cost) in [(0, 0), (1, 1), (6, 4)] {
            let practice = Practice::of(RAISE, &mastery_at(level), &tables(1));
            assert_eq!(practice.expect("the level has a row").cost, cost);
        }
    }

    #[test]
    fn a_mastery_is_raised_up_to_the_level_and_the_sp_of_the_character() {
        let levels = LevelData::parse("5\t2938\t2\r\n6\t5640\t4\r\n").unwrap();
        let levels = ClientLevelData::from_data(levels);
        for (at, level, skill_points, cost) in [
            (5, 6, 2, Some(2)),
            (5, 6, 1, None),
            (5, 5, 2, None),
            (0, 1, 0, Some(0)),
        ] {
            let progress = PlayerProgress {
                level,
                skill_points,
                ..default()
            };
            assert_eq!(
                payable_raise(at, &levels, &progress),
                cost,
                "from {at} at level {level} with {skill_points} SP"
            );
        }
    }

    /// `[F OpenVSRO, e404152d5: CIFSkillPracticeBox::SetMode]`
    #[test]
    fn a_skill_has_its_icon_and_level_and_a_mastery_its_plate() {
        for (action, shown, not_shown) in [
            (LEARN, OF_SKILL.as_slice(), OF_MASTERY.as_slice()),
            (RAISE, OF_MASTERY.as_slice(), OF_SKILL.as_slice()),
        ] {
            let mut app = asked(action);
            let world = app.world_mut();
            for &id in shown {
                assert!(control(world, id).is_some(), "{id}");
            }
            for &id in not_shown {
                assert!(control(world, id).is_none(), "{id}");
            }
        }
    }

    /// Enter is OK and Escape cancels, and the box is gone after either.
    #[test]
    fn only_ok_asks_the_server_for_it() {
        let learn = sent_by(|out: NetOut| {
            out.send(SkillLearnRequest { ref_skill_id: 1 });
        });
        let raise = sent_by(|out: NetOut| {
            let (mastery_id, amount) = (257, 1);
            out.send(MasteryLearnRequest { mastery_id, amount });
        });
        for (action, answer, want) in [
            (LEARN, OK, learn),
            (RAISE, OK, raise),
            (RAISE, CANCEL, Vec::new()),
        ] {
            let mut app = asked(action);
            let (connection, _peer) = SilkroadConnection::loopback();
            let world = app.world_mut();
            world.spawn((connection, AgentConnection));
            let mut boxes = world.query::<(&HudDialog, &HudWindow)>();
            let (enter, escape) = boxes.single(world).expect("one box");
            let entity = match answer {
                OK => enter.confirm_button,
                _ => escape.close_button,
            };
            assert_eq!(control(world, answer), Some(entity));
            world.trigger(Activate { entity });

            let mut servers = world.query::<&SilkroadConnection>();
            let sent = servers.single(world).expect("one server").queued();
            assert_eq!(sent, want);
            app.update();
            let left = boxes.iter(app.world()).count();
            assert_eq!(left, 0, "still on the screen");
        }
    }

    #[test]
    fn without_a_server_a_mastery_is_raised_here() {
        let mut app = asked(RAISE);
        app.init_resource::<LocalCombat>();
        let world = app.world_mut();
        let entity = control(world, OK).expect("the box is drawn");
        world.trigger(Activate { entity });

        assert_eq!(world.resource::<SkillBook>().mastery_level(257), 7);
        assert_eq!(world.resource::<PlayerProgress>().skill_points, 1);
    }
}
