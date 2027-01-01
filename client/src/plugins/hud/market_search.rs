//! What a search among the goods of other players is made of: the three fields in which a kind of
//! item, its part and its grade are picked, and the pages of what was found. The window of the
//! consignment merchant and that of the stall network both have them `[F OpenVSRO, e404152d5:
//! CNIFOpenMarketSearchWnd::OnBindControls, CNIFStallNetwork::OnBindControls]`.

use std::collections::BTreeMap;
use std::marker::PhantomData;

use bevy::prelude::*;
use sro_textdata::itemkinds::ItemKindRow;

use crate::plugins::hud::combo_box::{spawn_combo_box, ComboBox};
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::textdata::{ClientUiStrings, Tables};

/// The original asks again only after so many seconds.
pub const SEARCH_REST: u64 = 10;

/// What the player hears when no kind of item is picked. The original says so at the consignment
/// merchant `[F OpenVSRO, e404152d5: CNIFOpenMarketSearchWnd::OnSearchClicked]`.
const NOTHING_PICKED: (&str, &str) = (
    "UIIT_STT_OPEN_MARKET_FIND_ERROR",
    "Invalid search criteria.  Cannot search items.",
);
/// And when a search finds nothing. The original leaves the list empty without a word, though its
/// files have this line.
const NOTHING_FOUND: (&str, &str) = ("UIIT_MSG_PARTYMATCH_LISTSEARCH_NORESULT", "No lists found.");

/// How wide the fields for the kind of item, its part and its grade are.
const WIDTHS: [f32; 3] = [160.0, 120.0, 90.0];
const HEIGHT: f32 = 20.0;

/// One of the three fields in the window `W`, by its place among them.
#[derive(Component)]
pub struct Field<W> {
    place: usize,
    window: PhantomData<W>,
}

impl<W> Field<W> {
    fn at(place: usize) -> Self {
        Self {
            place,
            window: PhantomData,
        }
    }
}

/// Put the field with this `place` into a control of the window.
pub fn spawn_field<W: Send + Sync + 'static>(
    commands: &mut Commands,
    asset_server: &AssetServer,
    font: TextFont,
    control: Entity,
    place: usize,
) {
    commands.entity(control).insert(Field::<W>::at(place));
    let size = (WIDTHS[place], HEIGHT);
    spawn_combo_box(commands, asset_server, font, control, size);
}

/// What the player has picked, as places in the lists of the three fields. The first place there
/// asks to pick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Picked([usize; 3]);

impl Picked {
    pub fn of<'a, W: 'static>(fields: impl Iterator<Item = (&'a Field<W>, &'a ComboBox)>) -> Self {
        let mut picked = Self::default();
        for (field, of) in fields {
            picked.0[field.place] = of.chosen;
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

    /// The kind and the grade to search for, once all is picked that there is to pick.
    pub fn wanted(&self, tables: &Tables) -> Option<(u32, u8)> {
        let part = self.part(tables)?;
        let grade = u8::try_from(self.0[2]).ok()?;
        (part.grades == 0 || grade > 0).then_some((part.number, grade))
    }
}

/// Another kind takes back the part and the grade, and another part the grade.
pub fn offer_choices<W: Send + Sync + 'static>(
    tables: Res<Tables>,
    mut fields: Query<(&Field<W>, &mut ComboBox)>,
    mut last: Local<Picked>,
) {
    let mut picked = Picked::of(fields.iter());
    let new = fields.iter().any(|(_, field)| field.entries.is_empty());
    if picked == *last && !new {
        return;
    }
    if let Some(changed) = (0..3).find(|&place| picked.0[place] != last.0[place]) {
        picked.0[changed + 1..].fill(0);
    }
    *last = picked;
    let offers = picked.offers(&tables);
    for (field, mut of) in &mut fields {
        of.entries.clone_from(&offers[field.place]);
        of.chosen = picked.0[field.place];
    }
}

/// Whether a question starts a search, or asks for another page of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    First,
    /// Another search in the same window.
    Again,
    Page,
}

/// What to ask the server for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inquiry {
    pub step: Step,
    pub page: u8,
    pub kind: u32,
    pub grade: u8,
}

/// What the player searches for, and what was found of it.
pub struct Search<G> {
    /// The kind and the grade to search for next.
    wanted: Option<(u32, u8)>,
    kind: u32,
    grade: u8,
    /// The page that the next answer brings. An answer does not say which it is, so one is asked
    /// for at a time.
    asked: Option<u8>,
    repeated: bool,
    /// The page that shows, from 0.
    pub page: u8,
    pub pages: u8,
    found: BTreeMap<u8, Vec<G>>,
}

impl<G> Default for Search<G> {
    fn default() -> Self {
        Self {
            wanted: None,
            kind: 0,
            grade: 0,
            asked: None,
            repeated: false,
            page: 0,
            pages: 0,
            found: BTreeMap::new(),
        }
    }
}

impl<G> Search<G> {
    pub fn look_for(&mut self, kind: u32, grade: u8) {
        self.wanted = Some((kind, grade));
    }

    pub fn shown(&self) -> &[G] {
        self.found.get(&self.page).map_or(&[], Vec::as_slice)
    }

    /// The question for a new search, or for the page that shows, if it is not there yet.
    pub fn next_inquiry(&mut self) -> Option<Inquiry> {
        if self.asked.is_some() {
            return None;
        }
        let step = match self.wanted.take() {
            Some((kind, grade)) => {
                let step = match self.repeated {
                    true => Step::Again,
                    false => Step::First,
                };
                *self = Self {
                    kind,
                    grade,
                    repeated: true,
                    ..default()
                };
                step
            }
            None if self.page < self.pages && !self.found.contains_key(&self.page) => Step::Page,
            None => return None,
        };
        self.asked = Some(self.page);
        Some(Inquiry {
            step,
            page: self.page,
            kind: self.kind,
            grade: self.grade,
        })
    }

    /// A page that the server refuses stays empty, or it would be asked for again and again.
    pub fn answered(&mut self, pages: Option<u8>, goods: Vec<G>) {
        if let Some(page) = self.asked.take() {
            self.pages = pages.unwrap_or(self.pages);
            self.found.insert(page, goods);
        }
    }

    /// Tell the player when there is nothing at all of what was looked for. A search that
    /// was given up before its answer has no page and says nothing.
    pub fn tell_if_empty(&self, log: &mut SystemMessageLog, strings: &ClientUiStrings) {
        if !self.found.is_empty() && self.found.values().all(Vec::is_empty) {
            log.tell(strings.get_or(NOTHING_FOUND.0, NOTHING_FOUND.1));
        }
    }

    /// What was found goes. The next search is still not the first.
    pub fn clear(&mut self) {
        *self = Self {
            repeated: self.repeated,
            ..default()
        };
    }

    /// Some goods are gone from the pages that are here.
    pub fn retain(&mut self, stays: impl Fn(&G) -> bool) {
        for page in self.found.values_mut() {
            page.retain(&stays);
        }
    }
}

/// Tell the player that nothing is picked to look for.
pub fn tell_nothing_picked(log: &mut SystemMessageLog, strings: &ClientUiStrings) {
    log.tell(strings.get_or(NOTHING_PICKED.0, NOTHING_PICKED.1));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Window;

    /// `[F OpenVSRO, e404152d5: CNIFOpenMarketSearchWnd::OnCategoryChanged,
    /// ::OnSubcategoryChanged]`
    #[test]
    fn another_kind_takes_back_what_was_picked_of_it() {
        let mut app = App::new();
        app.init_resource::<Tables>()
            .add_systems(Update, offer_choices::<Window>);
        let fields = [0, 1, 2].map(|place| {
            let field = (Field::<Window>::at(place), ComboBox::default());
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

    #[test]
    fn a_search_asks_for_one_page_at_a_time() {
        let mut search = Search::default();
        let inquiry = |step, page, kind, grade| {
            Some(Inquiry {
                step,
                page,
                kind,
                grade,
            })
        };
        assert_eq!(search.next_inquiry(), None);
        search.look_for(33, 7);
        assert_eq!(search.next_inquiry(), inquiry(Step::First, 0, 33, 7));
        search.answered(Some(3), vec!["first"]);
        assert_eq!(search.shown(), ["first"]);

        // the player turns two pages before the first answer is here
        search.page = 1;
        assert_eq!(search.next_inquiry(), inquiry(Step::Page, 1, 33, 7));
        search.page = 2;
        assert_eq!(search.next_inquiry(), None);
        search.answered(Some(3), vec!["second"]);
        assert_eq!(search.next_inquiry(), inquiry(Step::Page, 2, 33, 7));
        search.answered(Some(3), vec!["third"]);
        assert_eq!(search.shown(), ["third"]);

        search.page = 1;
        assert_eq!(search.next_inquiry(), None, "this page is here already");
        search.look_for(34, 0);
        assert_eq!(search.next_inquiry(), inquiry(Step::Again, 0, 34, 0));
        assert!(search.shown().is_empty());
    }

    #[test]
    fn a_search_says_when_it_found_nothing() {
        let mut search = Search::default();
        let mut log = SystemMessageLog::default();
        let mut lines = |page, goods| {
            match page {
                0 => search.look_for(33, 7),
                _ => search.page = page,
            }
            search.next_inquiry().expect("a question");
            search.answered(Some(2), goods);
            search.tell_if_empty(&mut log, &ClientUiStrings::default());
            log.len()
        };
        assert_eq!(lines(0, vec!["first"]), 0);
        assert_eq!(lines(1, vec![]), 0, "only this page is empty");
        assert_eq!(lines(0, vec![]), 1);
    }

    #[test]
    fn a_search_that_was_given_up_says_nothing() {
        let mut search = Search::default();
        let mut log = SystemMessageLog::default();
        search.look_for(33, 7);
        search.next_inquiry().expect("a question");
        search.clear();
        search.answered(Some(1), vec!["found too late"]);
        search.tell_if_empty(&mut log, &ClientUiStrings::default());
        assert_eq!(log.len(), 0);
    }

    #[test]
    fn a_refused_page_is_not_asked_for_again() {
        let mut search = Search::<()> {
            pages: 2,
            page: 1,
            ..default()
        };
        assert!(search.next_inquiry().is_some());
        search.answered(None, Vec::new());
        assert_eq!(search.next_inquiry(), None);
        assert_eq!(search.pages, 2);
    }
}
