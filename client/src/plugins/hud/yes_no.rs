//! The one question with a yes and a no, for whoever asks: `MsgBoxSimple` of the player's own
//! `resinfo/ifmessagebox.txt`, drawn through [`MessageBoxes`].
//!
//! Idea: a caller asks with its [`Asker`] and the rows of its words, and reads [`Answered`] for
//! that asker; what a yes does stays with the caller. The box is the file's: the ground of `Create`
//! gives the plate, `MsgBoxSimple` the words and the two buttons. The words break at the width of
//! the file's one line and the box grows down by the lines they take. How many that is only the
//! text layout knows, so a box shows once its words are laid out, a frame after it is asked.
//!
//! One box at a time: a question asked while another is up waits until that one is answered or
//! taken back. Some questions come from outside, as the call of a party leader does, and must not
//! take the place of one that its asker still waits for.

use std::collections::VecDeque;

use bevy::prelude::*;
use bevy::text::{LineHeight, TextLayoutInfo};
use bevy::ui_widgets::Activate;
use sro_ui::fade::FadeOut;
use sro_ui::windows::popup_closes;

use crate::assets::resinfo::interface_text::{Element, Value};
use crate::plugins::hud::message_box::{place, MessageBoxes};
use crate::plugins::hud::modal_dialog::{text_size, MODAL_BOTTOM, MODAL_SIDE};
use crate::plugins::hud::system_message::model::format_template;
use crate::scenes::SceneState;

/// `(key, English)` of a row of words. The English is ours, for a player without the row.
pub type UiText = (&'static str, &'static str);

const GROUND_SECTION: &str = "Create";
const SECTION: &str = "MsgBoxSimple";
// The controls, by their `ID`: the ground in `Create`, the words and the buttons in `MsgBoxSimple`.
const GROUND: i32 = 0;
const WORDS: i32 = 251;
const YES: i32 = 252;
const NO: i32 = 253;
/// In the order of [`Rects::plan`].
const SHOWN: [i32; 3] = [WORDS, YES, NO];
const TITLE: UiText = ("UIIT_STT_CONFIRM_BOX", "Confirmation window");
const BUTTON: &str = "ifcommon/com_button";

/// Who asks, so that the answer goes back to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asker {
    /// [`super::store::for_good`]: a sale that no store takes back.
    SaleForGood,
    /// [`super::store::closing`]: leaving the store that sells its bargain goods.
    LeavingSale,
    /// `features::arena`: registering for a round.
    Arena,
    /// [`super::cos::unsummon_confirm`]: letting a transport go, which drops its goods.
    UnsummonTransport,
    /// `features::forgotten_world`: coming when the leader of the party calls.
    PartyCall,
    /// [`super::npc_dialog::return_point`]: making a gate the return point.
    ReturnPoint,
}

impl Asker {
    /// The title of its box. The original calls the questions of the transport and of the return
    /// point an agreement (`textuisystem.txt` L1056) [F OpenVSRO, e404152d5].
    fn title(self) -> UiText {
        match self {
            Self::UnsummonTransport | Self::ReturnPoint => {
                ("UIIT_STT_AGREEMENT_BOX", "Agreement window")
            }
            _ => TITLE,
        }
    }
}

/// The player's answer to the question of `asker`.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answered {
    pub asker: Asker,
    pub yes: bool,
}

/// The question that is up, and behind it those that wait, at most one of each asker.
#[derive(Resource, Default)]
pub struct YesNo {
    asked: VecDeque<Question>,
    /// How many were ever asked.
    count: u32,
}

struct Question {
    /// Tells its box from the box of another question, which may still fade out.
    number: u32,
    asker: Asker,
    rows: &'static [UiText],
    /// What the words name, in the order of their `%s`.
    names: Vec<String>,
    /// How many lines its words take in the box, once they are laid out.
    lines: Option<usize>,
}

impl YesNo {
    /// Ask the question in `rows`, a line of the box for each; the answer goes to `asker`. It
    /// takes the place of the one that `asker` has asked before, if that has no answer yet.
    pub fn ask(&mut self, asker: Asker, rows: &'static [UiText]) {
        self.ask_about(asker, rows, Vec::new());
    }

    /// The same for words that name something: `names` go where they have a `%s`.
    pub fn ask_about(&mut self, asker: Asker, rows: &'static [UiText], names: Vec<String>) {
        self.count += 1;
        let question = Question {
            number: self.count,
            asker,
            rows,
            names,
            lines: None,
        };
        let mut asked = self.asked.iter_mut();
        match asked.find(|asked| asked.asker == asker) {
            Some(before) => *before = question,
            None => self.asked.push_back(question),
        }
    }

    /// Take back the question of `asker`, whether it is up or waits.
    pub fn withdraw(&mut self, asker: Asker) {
        self.asked.retain(|asked| asked.asker != asker);
    }
}

/// The box of the question with this `number`, drawn for this many `lines`.
#[derive(Component, Clone, Copy, PartialEq)]
struct YesNoBox {
    number: u32,
    lines: Option<usize>,
}

/// The words of the box, with the height of one of their lines.
#[derive(Component)]
struct Words {
    number: u32,
    line: f32,
}

/// The four controls the box is drawn from.
struct Rects {
    ground: [i32; 4],
    words: [i32; 4],
    yes: [i32; 4],
    no: [i32; 4],
}

impl Rects {
    fn read(ground: &[Element], simple: &[Element]) -> Option<Self> {
        Some(Self {
            ground: rect(ground, GROUND)?,
            words: rect(simple, WORDS)?,
            yes: rect(simple, YES)?,
            no: rect(simple, NO)?,
        })
    }

    /// The plate, and the words and the two buttons on it, for words of `lines` lines: all below
    /// the first line comes down by the lines after it. The file puts the words at x 0 and the
    /// buttons beside the middle, in a box whose width it does not give; both are centred.
    fn plan(&self, lines: usize) -> ((f32, f32), [[i32; 4]; 3]) {
        let lines = lines.max(1) as i32;
        let [_, ground_y, ground_w, ground_h] = self.ground;
        let [_, words_y, words_w, line] = self.words;
        let lower = line * (lines - 1);
        let width = ground_w + 2 * MODAL_SIDE as i32;
        let height = ground_y + ground_h + lower + MODAL_BOTTOM as i32;
        let words = [(width - words_w) / 2, words_y, words_w, line * lines];
        let pair = self.no[0] + self.no[2] - self.yes[0];
        let shift = (width - pair) / 2 - self.yes[0];
        let button = |[x, y, w, h]: [i32; 4]| [x + shift, y + lower, w, h];
        let size = (width as f32, height as f32);
        (size, [words, button(self.yes), button(self.no)])
    }
}

/// The `Rect` of the control with this `ID`.
fn rect(controls: &[Element], id: i32) -> Option<[i32; 4]> {
    let mut controls = controls.iter();
    let control =
        controls.find(|control| control.entries.get("ID") == Some(&Value::Integer(id)))?;
    match control.entries.get("Rect") {
        Some(&Value::Rect {
            x,
            y,
            width,
            height,
        }) => Some([x, y, width, height]),
        _ => None,
    }
}

/// How many lines laid-out words cover: [`LineHeight::Px`] pins each to `line`. The layout
/// measures in physical pixels, `line` is in logical ones.
fn lines(laid_out: &TextLayoutInfo, line: f32) -> usize {
    let height = laid_out.size.y / laid_out.scale_factor;
    ((height / line).round() as usize).max(1)
}

/// Count the lines of the words of a box that is not measured yet; it comes again that high.
fn measure(words: Query<(&TextLayoutInfo, &Words)>, mut question: ResMut<YesNo>) {
    let Some(asked) = question.asked.front_mut() else {
        return;
    };
    if asked.lines.is_some() {
        return;
    }
    for (laid_out, &Words { number, line }) in &words {
        if number == asked.number && laid_out.size.y > 0.0 {
            asked.lines = Some(lines(laid_out, line));
        }
    }
}

/// A box that is answered, taken back or asked anew fades out, and its controls with it: a second
/// Enter or click in that time answers nothing.
fn draw(
    question: Res<YesNo>,
    drawn: Query<(Entity, &YesNoBox), Without<FadeOut>>,
    mut boxes: MessageBoxes,
) {
    let asked = question.asked.front();
    let wanted = asked.map(|&Question { number, lines, .. }| YesNoBox { number, lines });
    let mut is_drawn = false;
    for (entity, &drawn) in &drawn {
        if Some(drawn) == wanted {
            is_drawn = true;
        } else {
            boxes.commands.entity(entity).queue(popup_closes);
        }
    }
    let (Some(asked), Some(wanted), false) = (asked, wanted, is_drawn) else {
        return;
    };
    let ground = boxes.controls(GROUND_SECTION, &[GROUND]);
    let (Some(ground), Some(mut controls)) = (ground, boxes.controls(SECTION, &SHOWN)) else {
        return;
    };
    let Some(rects) = Rects::read(&ground, &controls) else {
        error_once!("yes/no box: a control of {SECTION} or {GROUND_SECTION} has no Rect");
        return;
    };
    let number = asked.number;
    let (size, placed) = rects.plan(asked.lines.unwrap_or(1));
    for (id, rect) in SHOWN.into_iter().zip(placed) {
        place(&mut controls, id, rect);
    }

    let shown = match asked.lines {
        Some(_) => Visibility::Inherited,
        None => Visibility::Hidden,
    };
    let gone_with = DespawnOnExit(SceneState::GameWorld);
    let root = (wanted, shown, gone_with, Name::from("Yes No Box"));
    let Some(on) = boxes.open(root, size, asked.asker.title()) else {
        return;
    };
    let drawn = boxes.draw(&on, 0.0, &controls, |id| SHOWN.contains(&id));
    let words: Vec<String> = asked.rows.iter().map(|&row| boxes.word(row)).collect();
    let names: Vec<&str> = asked.names.iter().map(String::as_str).collect();
    boxes.write(&drawn, WORDS, format_template(&words.join("\n"), &names));
    if let Some(&text) = drawn.text_by_id.get(&WORDS) {
        let line = text_size();
        let look = (TextLayout::justify(Justify::Center), LineHeight::Px(line));
        boxes
            .commands
            .entity(text)
            .insert((look, Words { number, line }));
    }
    for (id, yes) in [(YES, true), (NO, false)] {
        let answer = move |_: On<Activate>,
                           mut question: ResMut<YesNo>,
                           mut answers: MessageWriter<Answered>| {
            let answered = question.asked.pop_front_if(|asked| asked.number == number);
            if let Some(Question { asker, .. }) = answered {
                answers.write(Answered { asker, yes });
            }
        };
        boxes.button(drawn.by_id[&id], BUTTON).observe(answer);
    }
    boxes.answers(&on, drawn.by_id[&YES], drawn.by_id[&NO]);
}

fn forget(mut question: ResMut<YesNo>) {
    question.asked.clear();
}

pub struct YesNoPlugin;

impl Plugin for YesNoPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<YesNo>()
            .add_message::<Answered>()
            .add_systems(OnExit(SceneState::GameWorld), forget)
            .add_systems(Update, (measure, draw).chain().run_if(super::hud_scenes));
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use crate::assets::resinfo::interface_text::InterfaceTextAsset;
    use crate::plugins::hud::message_box::MESSAGE_BOX_FILE;

    pub(crate) const WORDS: i32 = super::WORDS;
    pub(crate) const YES: i32 = super::YES;
    pub(crate) const NO: i32 = super::NO;

    /// What the player's `ifmessagebox.txt` states for the four controls (`:15`, `:76`, `:57`,
    /// `:38`).
    pub(crate) const GROUND_RECT: [i32; 4] = [16, 40, 284, 122];
    pub(crate) const WORDS_RECT: [i32; 4] = [0, 52, 240, 14];
    pub(crate) const YES_RECT: [i32; 4] = [72, 99, 76, 24];
    pub(crate) const NO_RECT: [i32; 4] = [152, 99, 76, 24];

    /// The box's resource, message and systems, without the scenes they run in.
    pub(crate) fn the_box(app: &mut App) {
        app.init_resource::<YesNo>()
            .add_message::<Answered>()
            .add_systems(Update, (measure, draw).chain());
    }

    /// The file has come that the box asks for once it has a question: the four controls with
    /// their rects, named by their `ID` as `message_box::testing` finds them.
    pub(crate) fn file_comes(app: &mut App) {
        app.update();
        let control = |id: i32, [x, y, w, h]: [i32; 4]| {
            [
                format!("CONTROL_{id}:CIFStatic"),
                String::from("{"),
                format!("ID=INTEGER,\"{id}\""),
                format!("Rect=RECT,\"{x},{y},{w},{h}\""),
                String::from("}"),
            ]
        };
        let section = |name: &str| [format!("Section = {name},\"0,0,0,0\",\"0\""), "{".into()];
        let mut file = Vec::from(section(GROUND_SECTION));
        file.extend(control(GROUND, GROUND_RECT));
        file.push("}".into());
        file.extend(section(SECTION));
        for (id, rect) in [(WORDS, WORDS_RECT), (YES, YES_RECT), (NO, NO_RECT)] {
            file.extend(control(id, rect));
        }
        file.push("}".into());
        let handle = app
            .world()
            .resource::<AssetServer>()
            .get_handle::<InterfaceTextAsset>(MESSAGE_BOX_FILE.to_owned())
            .expect("the box asks for its file");
        app.world_mut()
            .resource_mut::<Assets<InterfaceTextAsset>>()
            .insert(&handle, InterfaceTextAsset(file.into()))
            .expect("the file is there");
        app.update();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::state::app::StatesPlugin;
    use sro_ui::fade::FadePlugin;
    use sro_ui::focus::{confirm_focused_dialog_on_enter, EnterConsumed};
    use sro_ui::windows::WindowFades;

    use super::testing::{file_comes, the_box, GROUND_RECT, NO_RECT, WORDS_RECT, YES_RECT};
    use super::*;
    use crate::plugins::hud::message_box::testing::{box_app, control, text_on};

    const ROWS: &[UiText] = &[
        ("UIIT_MSG_ROW_1", "The first row."),
        ("UIIT_MSG_ROW_2", "And the second."),
    ];

    fn asked() -> App {
        let mut app = box_app();
        the_box(&mut app);
        app.world_mut()
            .resource_mut::<YesNo>()
            .ask(Asker::SaleForGood, ROWS);
        file_comes(&mut app);
        app
    }

    fn shown(app: &mut App) -> Visibility {
        let mut boxes = app
            .world_mut()
            .query_filtered::<&Visibility, With<YesNoBox>>();
        *boxes.single(app.world()).expect("one box")
    }

    #[test]
    fn the_box_is_the_files_and_grows_down_by_its_lines() {
        let rects = Rects {
            ground: GROUND_RECT,
            words: WORDS_RECT,
            yes: YES_RECT,
            no: NO_RECT,
        };
        let one = [[38, 52, 240, 14], [80, 99, 76, 24], [160, 99, 76, 24]];
        assert_eq!(rects.plan(1), ((316.0, 178.0), one));
        let three = [[38, 52, 240, 42], [80, 127, 76, 24], [160, 127, 76, 24]];
        assert_eq!(rects.plan(3), ((316.0, 206.0), three));
    }

    #[test]
    fn the_answer_goes_to_who_asked_and_the_box_with_it() {
        for (button, yes) in [(YES, true), (NO, false)] {
            let mut app = asked();
            let words = text_on(app.world_mut(), WORDS).expect("the words");
            assert_eq!(words, "The first row.\nAnd the second.");
            let entity = control(app.world_mut(), button).expect("the box is drawn");
            app.world_mut().trigger(Activate { entity });
            app.update();
            let answers: Vec<Answered> = app
                .world_mut()
                .resource_mut::<Messages<Answered>>()
                .drain()
                .collect();
            let asker = Asker::SaleForGood;
            assert_eq!(answers, [Answered { asker, yes }]);
            assert_eq!(control(app.world_mut(), button), None, "the box is gone");
        }
    }

    #[test]
    fn a_question_taken_back_takes_its_box_with_it() {
        let mut app = asked();
        app.world_mut()
            .resource_mut::<YesNo>()
            .withdraw(Asker::LeavingSale);
        app.update();
        let is_up = control(app.world_mut(), YES).is_some();
        assert!(is_up, "another asker cannot take it back");
        app.world_mut()
            .resource_mut::<YesNo>()
            .withdraw(Asker::SaleForGood);
        app.update();
        assert_eq!(control(app.world_mut(), YES), None, "the box is gone");
        let answers = app.world().resource::<Messages<Answered>>();
        assert!(answers.is_empty(), "nobody has answered");
    }

    const ONE: &[UiText] = &[("UIIT_MSG_ONE", "One.")];
    const TWO: &[UiText] = &[("UIIT_MSG_TWO", "Two.")];

    fn ask(app: &mut App, asker: Asker, rows: &'static [UiText]) {
        app.world_mut().resource_mut::<YesNo>().ask(asker, rows);
        app.update();
    }

    fn withdraw(app: &mut App, asker: Asker) {
        app.world_mut().resource_mut::<YesNo>().withdraw(asker);
        app.update();
    }

    fn words(app: &mut App) -> Option<String> {
        text_on(app.world_mut(), WORDS)
    }

    #[test]
    fn a_question_waits_until_the_one_before_it_is_answered() {
        for button in [YES, NO] {
            let mut app = asked();
            let first = words(&mut app);
            let first_box = control(app.world_mut(), button).expect("the box is drawn");
            ask(&mut app, Asker::PartyCall, ONE);
            ask(&mut app, Asker::Arena, TWO);
            assert_eq!(words(&mut app), first);
            let same_box = control(app.world_mut(), button);
            assert_eq!(same_box, Some(first_box), "it is not drawn anew");
            let mut askers = Vec::new();
            for next in [Some("One."), Some("Two."), None] {
                let entity = control(app.world_mut(), button).expect("the box is drawn");
                app.world_mut().trigger(Activate { entity });
                app.update();
                assert_eq!(words(&mut app).as_deref(), next);
                let mut answers = app.world_mut().resource_mut::<Messages<Answered>>();
                askers.extend(answers.drain().map(|answer| answer.asker));
            }
            assert_eq!(askers, [Asker::SaleForGood, Asker::PartyCall, Asker::Arena]);
        }
    }

    #[test]
    fn a_question_that_waits_can_be_taken_back() {
        let mut app = asked();
        ask(&mut app, Asker::PartyCall, ONE);
        ask(&mut app, Asker::Arena, TWO);
        withdraw(&mut app, Asker::PartyCall);
        withdraw(&mut app, Asker::SaleForGood);
        assert_eq!(words(&mut app).as_deref(), Some("Two."));
        withdraw(&mut app, Asker::Arena);
        assert_eq!(words(&mut app), None);
    }

    /// Its new question comes where the old one was, up or waiting.
    #[test]
    fn who_asks_again_replaces_its_own_question() {
        let mut app = asked();
        ask(&mut app, Asker::PartyCall, ONE);
        ask(&mut app, Asker::Arena, TWO);
        ask(&mut app, Asker::SaleForGood, TWO);
        assert_eq!(words(&mut app).as_deref(), Some("Two."));
        ask(&mut app, Asker::PartyCall, ROWS);
        withdraw(&mut app, Asker::SaleForGood);
        let replaced = words(&mut app).expect("the call");
        assert!(replaced.starts_with("The first row."), "{replaced}");
        withdraw(&mut app, Asker::PartyCall);
        withdraw(&mut app, Asker::Arena);
        assert_eq!(words(&mut app), None, "each has asked once");
    }

    #[test]
    fn no_question_outlives_the_world() {
        let mut app = box_app();
        app.add_plugins((StatesPlugin, YesNoPlugin))
            .insert_state(SceneState::GameWorld);
        ask(&mut app, Asker::SaleForGood, ROWS);
        file_comes(&mut app);
        ask(&mut app, Asker::PartyCall, ONE);
        assert!(words(&mut app).is_some());
        // A scene that draws the box as well.
        app.world_mut()
            .resource_mut::<NextState<SceneState>>()
            .set(SceneState::UiTesting);
        app.update();
        app.update();
        assert_eq!(words(&mut app), None);
    }

    fn yes_at(app: &mut App) -> Option<Val> {
        let yes = control(app.world_mut(), YES)?;
        app.world().get::<Node>(yes).map(|node| node.top)
    }

    /// The words of the box come out `lines` lines high, and it is drawn again.
    fn lay_out(app: &mut App, lines: f32) {
        let mut words = app.world_mut().query::<(Entity, &Words)>();
        let (words, &Words { line, .. }) = words.single(app.world()).expect("the words");
        let size = Vec2::new(200.0, lines * line);
        let laid_out = TextLayoutInfo { size, ..default() };
        app.world_mut().entity_mut(words).insert(laid_out);
        app.update();
    }

    /// Hidden while its words are not laid out, then drawn again as high as they are.
    #[test]
    fn the_box_shows_once_its_words_are_laid_out() {
        let mut app = asked();
        assert_eq!(shown(&mut app), Visibility::Hidden);
        let one_line = yes_at(&mut app);
        lay_out(&mut app, 3.0);
        assert_eq!(app.world().resource::<YesNo>().asked[0].lines, Some(3));
        assert_eq!(shown(&mut app), Visibility::Inherited);
        assert_ne!(yes_at(&mut app), one_line, "the buttons come down");
    }

    /// With fades on, an answered box fades out: a second Enter finds no box to confirm, a click
    /// lands on the cover above its buttons, and the answer goes once.
    #[test]
    fn a_box_that_fades_out_answers_once() {
        #[derive(Resource, Default)]
        struct Pressed(usize);

        let mut app = asked();
        app.insert_resource(WindowFades(true))
            .init_resource::<Time>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<EnterConsumed>()
            .init_resource::<Pressed>()
            .add_plugins(FadePlugin)
            .add_systems(Update, confirm_focused_dialog_on_enter.before(measure))
            .add_observer(|_: On<Activate>, mut pressed: ResMut<Pressed>| pressed.0 += 1);
        lay_out(&mut app, 1.0);
        let pass = |app: &mut App, secs: f32| {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_secs_f32(secs));
            app.update();
        };
        pass(&mut app, 1.0);
        // no time passes from here, so the box stands while it fades out
        pass(&mut app, 0.0);
        let mut answers = Vec::new();
        let mut enter = |app: &mut App| {
            // a frame of its own, as the client clears the claim each frame
            app.world_mut().resource_mut::<EnterConsumed>().0 = false;
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.press(KeyCode::Enter);
            app.update();
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.release(KeyCode::Enter);
            keys.clear();
            app.update();
            let mut sent = app.world_mut().resource_mut::<Messages<Answered>>();
            answers.extend(sent.drain());
        };
        enter(&mut app);
        let mut boxes = app.world_mut().query_filtered::<Entity, With<YesNoBox>>();
        let fading = boxes.single(app.world()).expect("the box fades out");
        assert!(app.world().get::<FadeOut>(fading).is_some());
        let cover = *app.world().get::<Children>(fading).unwrap().last().unwrap();
        assert_eq!(app.world().get::<ZIndex>(cover), Some(&ZIndex(i32::MAX)));
        assert!(app.world().get::<Pickable>(cover).is_none());

        enter(&mut app);
        assert_eq!(app.world().resource::<Pressed>().0, 1, "Enter finds no box");
        let yes = control(app.world_mut(), YES).expect("its button fades with it");
        app.world_mut().trigger(Activate { entity: yes });
        app.update();
        let mut sent = app.world_mut().resource_mut::<Messages<Answered>>();
        answers.extend(sent.drain());
        let asker = Asker::SaleForGood;
        assert_eq!(answers, [Answered { asker, yes: true }]);

        pass(&mut app, 1.0);
        assert!(app.world().get_entity(fading).is_err());
    }
}
