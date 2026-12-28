//! The page with the goods of all players, the original's `CNIFOpenMarketSearchWnd` `[F OpenVSRO,
//! e404152d5: CNIFOpenMarketSearchWnd::OnBindControls, ::OnSearchClicked, ::OnPageChanged]`.

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;
use sro_textdata::itemkinds::ItemKindRow;

use super::boxes::Question;
use super::model::Consignment;
use super::ui::{button, enable, shown_if, ConsignmentWindow, Rest, SMALL_FONT_SIZE};
use crate::plugins::hud::chat::input::prefill_whisper_input;
use crate::plugins::hud::chat::model::ChatState;
use crate::plugins::hud::chat::ui::ChatInputBox;
use crate::plugins::hud::combo_box::{spawn_combo_box, ComboBox};
use crate::plugins::hud::page_strip::{PageStrip, TurnTo};
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::textdata::Tables;

/// The field for a name. The original has it, but never shows it.
pub const NAME_FIELD: [i32; 3] = [191, 5, 70];
/// The fields for the kind of item, its part and its grade: their numbers and widths.
const FIELDS: [(i32, f32); 3] = [(80, 160.0), (81, 120.0), (82, 90.0)];
const FIELD_HEIGHT: f32 = 20.0;
/// The original asks again only after so long.
const SEARCH_REST: u64 = 10;

/// One of [`FIELDS`].
#[derive(Component)]
pub struct Field(usize);

#[derive(Component)]
pub struct FoundPages;

/// The buttons for a chosen good.
#[derive(Component)]
pub struct ForChosen;

#[derive(Component)]
pub struct AboutSeller;

#[derive(Component)]
pub struct SellerName;

/// Tell the control at `path`, which counts from the window inward, what it does.
pub fn bind(
    commands: &mut Commands,
    asset_server: &AssetServer,
    font: &TextFont,
    path: &[i32],
    control: Entity,
    text: Option<Entity>,
) {
    let mut entity = commands.entity(control);
    match *path {
        [191, 17] => {
            entity.insert((ForChosen, button())).observe(on_whisper);
        }
        [191, 18] => {
            entity.insert((ForChosen, button())).observe(on_buy);
        }
        [191, 60] => {
            entity
                .insert((FoundPages, PageStrip::default()))
                .observe(on_turn);
        }
        [191, 5, 50] => {
            entity.insert(button()).observe(on_search);
        }
        [191, 5, 23] => {
            entity.insert((AboutSeller, Visibility::Hidden));
        }
        [191, 5, 24] => {
            entity.insert((AboutSeller, Visibility::Hidden));
            if let Some(text) = text {
                commands.entity(text).insert(SellerName);
            }
        }
        [191, 5, number] => {
            let field = FIELDS.iter().position(|field| field.0 == number);
            if let Some(field) = field {
                entity.insert(Field(field));
                let size = (FIELDS[field].1, FIELD_HEIGHT);
                let font = TextFont {
                    font_size: FontSize::Px(text_px(SMALL_FONT_SIZE, hud_scale())),
                    ..font.clone()
                };
                spawn_combo_box(commands, asset_server, font, control, size);
            }
        }
        _ => {}
    }
}

/// What the player has picked, as places in the lists of the three fields. The first place there
/// asks to pick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Picked([usize; 3]);

impl Picked {
    fn of<'a>(fields: impl Iterator<Item = (&'a Field, &'a ComboBox)>) -> Self {
        let mut picked = Self::default();
        for (field, of) in fields {
            picked.0[field.0] = of.chosen;
        }
        picked
    }

    fn kind<'a>(&self, tables: &'a Tables) -> Option<&'a ItemKindRow> {
        tables.item_kinds.kinds().nth(self.0[0].checked_sub(1)?)
    }

    fn part<'a>(&self, tables: &'a Tables) -> Option<&'a ItemKindRow> {
        let kind = self.kind(tables)?;
        let mut parts = tables.item_kinds.parts(&kind.key);
        parts.nth(self.0[1].checked_sub(1)?)
    }

    /// What the three fields offer now.
    fn offers(&self, tables: &Tables) -> [Vec<String>; 3] {
        let text = |key: &str, english: &str| tables.ui_strings.get_or(key, english).to_owned();
        let named = |row: &ItemKindRow| text(&row.name_key, &row.name_key);
        let kinds = &tables.item_kinds;
        let parts = self.kind(tables).map(|kind| kinds.parts(&kind.key));
        let grades = self.part(tables).map_or(0, |part| part.grades);
        let grade = text("UIIT_STT_CLASS", "Degree");
        let lists = [
            kinds.kinds().map(named).collect(),
            parts.into_iter().flatten().map(named).collect(),
            (1..=grades).map(|n| format!("{n} {grade}")).collect(),
        ];
        lists.map(|mut entries: Vec<String>| {
            let (key, english) = match entries.is_empty() {
                true => ("UIIT_CTL_WARENETWORK_SCAN_END", "None"),
                false => ("UIIT_CTL_WARENETWORK_SCAN_SELECT", "Choose"),
            };
            entries.insert(0, text(key, english));
            entries
        })
    }

    /// The kind and the grade for the merchant, once all is picked that there is to pick.
    fn wanted(&self, tables: &Tables) -> Option<(u32, u8)> {
        let part = self.part(tables)?;
        let grade = u8::try_from(self.0[2]).ok()?;
        (part.grades == 0 || grade > 0).then_some((part.number, grade))
    }
}

/// Another kind takes back the part and the grade, and another part the grade.
pub fn offer_choices(
    tables: Res<Tables>,
    mut fields: Query<(&Field, &mut ComboBox)>,
    mut last: Local<Picked>,
) {
    let mut picked = Picked::of(fields.iter());
    let new = fields.iter().any(|(_, field)| field.entries.is_empty());
    if picked == *last && !new {
        return;
    }
    if let Some(changed) = (0..3).find(|&field| picked.0[field] != last.0[field]) {
        picked.0[changed + 1..].fill(0);
    }
    *last = picked;
    let offers = picked.offers(&tables);
    for (&Field(field), mut of) in &mut fields {
        of.entries.clone_from(&offers[field]);
        of.chosen = picked.0[field];
    }
}

fn on_search(
    activate: On<Activate>,
    fields: Query<(&Field, &ComboBox)>,
    tables: Res<Tables>,
    mut state: ResMut<Consignment>,
    mut log: ResMut<SystemMessageLog>,
    mut commands: Commands,
) {
    if let Some((kind, grade)) = Picked::of(fields.iter()).wanted(&tables) {
        state.search.look_for(kind, grade);
        state.chosen = None;
        let rest = Rest::seconds(SEARCH_REST);
        commands.entity(activate.entity).insert(rest);
    } else {
        log.tell(tables.ui_strings.get_or(
            "UIIT_STT_OPEN_MARKET_FIND_ERROR",
            "Invalid search criteria.  Cannot search items.",
        ));
    }
}

fn on_turn(turn: On<TurnTo>, mut state: ResMut<Consignment>) {
    state.search.page = turn.page;
    state.chosen = None;
}

fn on_whisper(
    _: On<Activate>,
    state: Res<Consignment>,
    mut focus: ResMut<InputFocus>,
    mut chat: ResMut<ChatState>,
    mut input: Query<(Entity, &mut EditableText), With<ChatInputBox>>,
) {
    if let Some(good) = state.found_good() {
        prefill_whisper_input(&good.seller, &mut focus, &mut chat, &mut input);
    }
}

fn on_buy(_: On<Activate>, state: Res<Consignment>, mut question: ResMut<Question>) {
    if let Some(good) = state.found_good() {
        *question = Question::Buy(good.clone());
    }
}

/// The pages of what was found, and what there is to do with a chosen good.
pub fn show_search(
    state: Res<Consignment>,
    windows: Query<(), Added<ConsignmentWindow>>,
    mut strips: Query<&mut PageStrip, With<FoundPages>>,
    buttons: Query<Entity, With<ForChosen>>,
    mut about_seller: Query<&mut Visibility, With<AboutSeller>>,
    mut names: Query<&mut Text, With<SellerName>>,
    mut commands: Commands,
) {
    if !state.is_changed() && windows.is_empty() {
        return;
    }
    let (pages, page) = (state.search.pages, state.search.page);
    for mut strip in &mut strips {
        strip.set_if_neq(PageStrip { pages, page });
    }
    let good = state.found_good();
    for button in &buttons {
        enable(&mut commands, button, good.is_some());
    }
    for mut visibility in &mut about_seller {
        visibility.set_if_neq(shown_if(good.is_some()));
    }
    for mut name in &mut names {
        name.0 = good.map(|good| good.seller.clone()).unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `[F OpenVSRO, e404152d5: CNIFOpenMarketSearchWnd::OnCategoryChanged, ::OnSubcategoryChanged]`
    #[test]
    fn another_kind_takes_back_what_was_picked_of_it() {
        let mut app = App::new();
        app.init_resource::<Tables>()
            .add_systems(Update, offer_choices);
        let fields = [0, 1, 2].map(|field| {
            let field = (Field(field), ComboBox::default());
            app.world_mut().spawn(field).id()
        });
        for (field, place, want) in [
            (0, 1, [1, 0, 0]),
            (1, 2, [1, 2, 0]),
            (2, 3, [1, 2, 3]),
            (1, 1, [1, 1, 0]),
            (0, 2, [2, 0, 0]),
        ] {
            let world = app.world_mut();
            let mut picked = world.get_mut::<ComboBox>(fields[field]).expect("a field");
            picked.chosen = place;
            app.update();
            let chosen = |field| app.world().get::<ComboBox>(field).map(|of| of.chosen);
            assert_eq!(fields.map(chosen), want.map(Some));
        }
    }
}
