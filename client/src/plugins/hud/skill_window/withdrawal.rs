//! The window of a potion that takes skills back: the page of the skill window again, whose
//! buttons take levels back here, with the potion at its lower end. The potion of the herb dealers
//! opens it while one talks to them (0x3204), any other one when it is used.
//!
//! Its box asks how many levels go, laid out by the player's own
//! `resinfo/ifskillremovalbox.txt` `[F OpenVSRO, e404152d5: CIFSkillWithdrawal,
//! CIFSkillRemovalBox]`.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use packets::agent::ingame::{
    MasteryLevelDownRequest, SkillLevelDownRequest, SkillWithdrawalOffer,
};
use sro_textdata::levelgold::Restoration;

use super::model::{mastery_name, SkillPage};
use super::ui::{spawn_page, CONTENT_W, PAGE_TOP};
use crate::assets::resinfo::interface_text::Value;
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::hud::game_window::spawn_game_window;
use crate::plugins::hud::gold_amount::format_thousands;
use crate::plugins::hud::layout::LayoutEntities;
use crate::plugins::hud::message_box::{change, place, MessageBoxes};
use crate::plugins::hud::npc_dialog::model::{end_talk, NpcDialogState};
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::underbar::cast::UseItemRequest;
use crate::plugins::hud::underbar::model::PlayerProgress;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::net::inventory::{stack_count, Inventory};
use crate::plugins::player::Player;
use crate::plugins::skills::book::{
    free_mastery_levels, free_skill_levels, SkillBook, SkillGroupIndex,
};
use crate::plugins::textdata::Tables;

/// The page with the potion below: `GDR_SKILL_BOTTOM_BOX` of `ifskill.txt` ends here.
const PAGE_H: f32 = 363.0;

const BOX_FILE: &str = "media://resinfo/ifskillremovalbox.txt";
const SECTION: &str = "Create";
/// How high the box is, and where its buttons stand, by what the potion takes. The original's
/// code says so.
const WIDTH: f32 = 300.0;
const PAID_HEIGHT: f32 = 244.0;
const FREE_HEIGHT: f32 = 208.0;
const FREE_BUTTONS: [(i32, [i32; 4]); 2] = [(OK, [77, 167, 76, 24]), (CANCEL, [158, 167, 76, 24])];

// The controls of the box that the code works with, by their `ID`.
const GROUND: i32 = 5;
const POINTS: i32 = 11;
const COST: i32 = 12;
const GOLD: i32 = 13;
const LEVEL: i32 = 14;
const NEW_LEVEL: i32 = 15;
const COUNT: i32 = 16;
const POTION: i32 = 17;
const ICON: i32 = 18;
const NAME: i32 = 19;
const MORE: i32 = 20;
const FEWER: i32 = 21;
const OK: i32 = 22;
const CANCEL: i32 = 23;
const NEEDED: [i32; 13] = [
    POINTS, COST, GOLD, LEVEL, NEW_LEVEL, COUNT, POTION, ICON, NAME, MORE, FEWER, OK, CANCEL,
];
/// By its name, for the caption of [`COUNT`] has the same `ID`.
const POTION_ICON: &str = "GDR_SKLRB_WITHDRAWICON";
/// Shown where the potion takes gold: the two amounts with their captions and units.
const OF_GOLD: [i32; 6] = [COST, GOLD, 32, 33, 34, 35];

// The controls for the potion at the lower end of the page (`ifskill.txt`, `Withdrawal`).
const PAGE_ICON: i32 = 25;
const PAGE_NAME: i32 = 26;
const PAGE_COUNT: i32 = 27;

/// The window, while a potion has it open, and what its box asks about.
#[derive(Resource, Default)]
pub struct Withdrawal {
    potion: Option<Potion>,
    asked: Option<Descent>,
}

#[derive(Clone, Copy)]
struct Potion {
    ref_id: u32,
    kind: Restoration,
}

/// A skill by its group, or a mastery.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Learned {
    Skill(i32),
    Mastery(u32),
}

/// What is to go down, and by how many levels.
#[derive(Clone, Copy)]
struct Descent {
    of: Learned,
    levels: u8,
}

impl Withdrawal {
    /// Ask how many levels go.
    pub fn ask(&mut self, of: Learned) {
        self.asked = Some(Descent { of, levels: 0 });
    }

    /// Whether the window stands in for that of the NPC the player talks to.
    pub fn is_in_talk(&self) -> bool {
        self.potion
            .is_some_and(|potion| potion.kind == Restoration::Paid)
    }
}

#[derive(Component)]
pub struct WithdrawalWindow;

/// On the box, with what it asks about.
#[derive(Component)]
pub struct RemovalBox(Learned);

/// A number on the box that goes with how many levels are to go.
#[derive(Component, Clone, Copy)]
pub enum Reckoned {
    Points,
    Cost,
    NewLevel,
    Count,
}

/// An arrow of the box: one level more goes, or one fewer.
#[derive(Component, Clone, Copy, PartialEq)]
pub enum Arrow {
    More,
    Fewer,
}

/// What the page says of the potion.
#[derive(Component, Clone, Copy)]
pub enum PotionText {
    Name,
    Count,
}

#[derive(Component)]
pub struct PotionIcon;

/// Whether an item with this code name opens the window when it is used, and is not sent.
pub fn is_used_here(code_name: &str) -> bool {
    Restoration::of(code_name) == Some(Restoration::Free)
}

/// 0x3204: the dealer lets the player use the potion it has.
pub fn open_in_talk(
    mut offers: MessageReader<SkillWithdrawalOffer>,
    tables: Res<Tables>,
    mut state: ResMut<Withdrawal>,
) {
    if offers.read().count() == 0 {
        return;
    }
    let potion = tables.item_index.id(Restoration::PAID);
    state.potion = potion.map(|ref_id| Potion {
        ref_id: ref_id as u32,
        kind: Restoration::Paid,
    });
}

pub fn open_by_use(
    mut uses: MessageReader<UseItemRequest>,
    tables: Res<Tables>,
    mut state: ResMut<Withdrawal>,
) {
    for used in uses.read() {
        let row = tables.item_data.get(&(used.ref_id as i32));
        if row.is_some_and(|row| is_used_here(row.code_name())) {
            state.potion = Some(Potion {
                ref_id: used.ref_id,
                kind: Restoration::Free,
            });
        }
    }
}

/// What a dealer opened goes with the talk.
pub fn close_with_dialog(dialog: Res<NpcDialogState>, mut state: ResMut<Withdrawal>) {
    if dialog.is_changed() && dialog.npc().is_none() && state.is_in_talk() {
        *state = Withdrawal::default();
    }
}

/// Have the window on the screen as long as a potion has it open.
pub fn sync_withdrawal_window(
    state: Res<Withdrawal>,
    windows: Query<Entity, With<WithdrawalWindow>>,
    cameras: Query<Entity, With<Camera2d>>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let open = windows.iter().next();
    if state.potion.is_some() == open.is_some() {
        return;
    }
    if let Some(window) = open {
        commands.entity(window).despawn();
        return;
    }
    let Ok(camera) = cameras.single() else {
        return;
    };
    let title = ("UIIT_STT_CIRCULATION_SYSTEM", "Cyclical Growth System");
    let window = spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        tables.ui_strings.get_or(title.0, title.1),
        (CONTENT_W, PAGE_TOP + PAGE_H),
        default(),
        hud_scale(),
    );
    let mut root = commands.entity(window.root);
    root.insert((WithdrawalWindow, Stand::Middle));
    let cross = window.expect_close_button();
    commands.entity(cross).observe(on_close);
    let page = SkillPage {
        withdraws: true,
        ..default()
    };
    spawn_page(&mut commands, window.content, page, PAGE_H);
}

fn on_close(
    _: On<Activate>,
    out: NetOut,
    ids: Query<&NetworkId>,
    mut dialog: ResMut<NpcDialogState>,
    mut state: ResMut<Withdrawal>,
) {
    if state.is_in_talk() {
        end_talk(&out, &ids, &mut dialog);
    }
    *state = Withdrawal::default();
}

/// Mark what the page says of the potion.
pub(super) fn bind_potion(commands: &mut Commands, page: &LayoutEntities) {
    for (id, text) in [
        (PAGE_NAME, PotionText::Name),
        (PAGE_COUNT, PotionText::Count),
    ] {
        if let Some(&line) = page.text_by_id.get(&id) {
            commands.entity(line).insert(text);
        }
    }
    if let Some(&icon) = page.by_id.get(&PAGE_ICON) {
        let icon_parts = (PotionIcon, ImageNode::default());
        commands.entity(icon).insert(icon_parts);
    }
}

/// What the window and its box reckon with.
#[derive(SystemParam)]
pub struct Reckoner<'w, 's> {
    tables: Res<'w, Tables>,
    index: Res<'w, SkillGroupIndex>,
    book: Res<'w, SkillBook>,
    progress: Res<'w, PlayerProgress>,
    players: Query<'w, 's, (&'static Inventory, &'static CharacterInfo), With<Player>>,
}

impl Reckoner<'_, '_> {
    /// How many of the item the player has.
    fn held(&self, ref_id: u32) -> u32 {
        let bag = self.players.iter().flat_map(|(bag, _)| &bag.slots);
        let held = bag.flatten().filter(|item| item.ref_id == ref_id);
        held.map(|item| u32::from(stack_count(item).unwrap_or(1)))
            .sum()
    }

    /// The name of the potion.
    fn name(&self, potion: Potion) -> String {
        let row = self.tables.item_data.get(&(potion.ref_id as i32));
        let name = row.and_then(|row| self.tables.text_names.name(row.name_key()?));
        name.unwrap_or_default().to_string()
    }

    /// How many the player has, and of one that takes gold how many make a stack.
    fn count(&self, potion: Potion) -> String {
        let held = self.held(potion.ref_id);
        let unit = self.tables.ui_strings.get_or("UIIT_STT_UNIT", "Unit");
        let row = self.tables.item_data.get(&(potion.ref_id as i32));
        match (potion.kind, row.and_then(|row| row.max_stack())) {
            (Restoration::Paid, Some(stack)) => format!("{held} / {stack} {unit}"),
            _ => format!("{held} {unit}"),
        }
    }

    fn icon(&self, potion: Potion) -> Option<String> {
        let row = self.tables.item_data.get(&(potion.ref_id as i32));
        row?.icon_path()
    }

    fn level(&self, of: Learned) -> u8 {
        match of {
            Learned::Skill(group) => self.book.learned_level(group),
            Learned::Mastery(id) => self.book.mastery_level(id) as u8,
        }
    }

    fn level_line(&self, level: u8) -> String {
        let caption = self.tables.ui_strings.get_or("UIIT_STT_LEVEL_LV", "Lv");
        format!("{caption} {level}")
    }

    /// How many levels can go: those that nothing else asks for, and one for each potion.
    fn most(&self, of: Learned, potion: Potion) -> u8 {
        let Some(data) = self.tables.skill_data.data() else {
            return 0;
        };
        let free = match of {
            Learned::Skill(group) => free_skill_levels(&self.book, data, group),
            Learned::Mastery(id) => free_mastery_levels(&self.book, data, id) as u8,
        };
        self.held(potion.ref_id).min(free.into()) as u8
    }

    /// The skill points that come back, and the gold it takes, as the server reckons them.
    fn price(&self, Descent { of, levels }: Descent, kind: Restoration) -> (u32, u64) {
        let level = self.level(of);
        // of each level its skill points, and the grade by which it takes gold
        let lost = |at: u8| -> Option<(u32, u32)> {
            match of {
                Learned::Skill(group) => {
                    let ladder = self.index.ladders.get(&group)?;
                    let row = self
                        .tables
                        .skill_data
                        .get(ladder.get(usize::from(at) - 1)?)?;
                    Some((row.sp_cost(), row.mastery_req().map_or(0, |of| of.1)))
                }
                Learned::Mastery(_) => {
                    let cost = self.tables.level_data.mastery_sp_cost(at - 1);
                    Some((cost.unwrap_or(0), u32::from(at - 1)))
                }
            }
        };
        let lost = (level - levels + 1..=level).filter_map(lost);
        let (costs, grades): (Vec<u32>, Vec<u32>) = lost.unzip();
        let record = self.players.iter().find_map(|(_, info)| info.stats);
        let highest = record.map_or(0, |stats| stats.max_level);
        let highest = highest.max(self.progress.level);
        let least = self.tables.trade_scale.least_gold(highest).unwrap_or(0);
        let gold = grades.into_iter().map(|grade| kind.gold(least, grade));
        (kind.points(costs.into_iter().sum()), gold.sum())
    }
}

/// The page says how many potions are left.
pub fn show_potion(
    state: Res<Withdrawal>,
    reckoner: Reckoner,
    asset_server: Res<AssetServer>,
    mut lines: Query<(&PotionText, &mut Text)>,
    mut icons: Query<&mut ImageNode, With<PotionIcon>>,
) {
    let Some(potion) = state.potion else {
        return;
    };
    for (line, mut text) in &mut lines {
        text.set_if_neq(Text(match line {
            PotionText::Name => reckoner.name(potion),
            PotionText::Count => reckoner.count(potion),
        }));
    }
    for mut icon in &mut icons {
        let image = reckoner.icon(potion).map(|path| asset_server.load(path));
        let image = image.unwrap_or_default();
        if icon.image != image {
            icon.image = image;
        }
    }
}

/// Have the box on the screen that the page asks for. While the file of its layout is loading it
/// is tried again each frame.
pub fn sync_removal_box(
    state: Res<Withdrawal>,
    reckoner: Reckoner,
    existing: Query<(Entity, &RemovalBox)>,
    mut boxes: MessageBoxes,
) {
    let asked = state.asked.map(|asked| asked.of);
    for (entity, shown) in &existing {
        if asked == Some(shown.0) {
            return;
        }
        boxes.commands.entity(entity).despawn();
    }
    let (Some(of), Some(potion)) = (asked, state.potion) else {
        return;
    };
    let Some(mut controls) = boxes.controls_in(BOX_FILE, SECTION, &NEEDED) else {
        return;
    };
    let is_paid = potion.kind == Restoration::Paid;
    if !is_paid {
        for (button, rect) in FREE_BUTTONS {
            place(&mut controls, button, rect);
        }
    }
    // a control with a picture gets a text only if it has one from the start
    for amount in [POINTS, COST, GOLD] {
        change(&mut controls, amount, "Text", Value::Str("0".into()));
    }
    let (title, icon, name) = match of {
        Learned::Skill(group) => {
            let learned = reckoner.book.learned.get(&group);
            let row = learned.and_then(|learned| reckoner.tables.skill_data.get(&learned.skill_id));
            let name = row.and_then(|row| reckoner.tables.text_names.name(row.name_key()?));
            (
                ("UIIT_STT_CIRCULATION_WITHDRAW_SKILL_WND", "Skill Window"),
                row.and_then(|row| row.icon_path()),
                name.unwrap_or_default(),
            )
        }
        Learned::Mastery(id) => {
            let row = reckoner.tables.mastery_data.get(id);
            let strings = &reckoner.tables.ui_strings;
            (
                (
                    "UIIT_STT_CIRCULATION_WITHDRAW_MASTERY_WND",
                    "Mastery Window",
                ),
                row.and_then(|row| row.icon.clone()),
                mastery_name(id, &reckoner.tables.mastery_data, strings),
            )
        }
    };
    let height = if is_paid { PAID_HEIGHT } else { FREE_HEIGHT };
    let root = (RemovalBox(of), Name::from("Removal Box"));
    let Some(asked) = boxes.open(root, (WIDTH, height), title) else {
        return;
    };
    let drawn = boxes.draw(&asked, 0.0, &controls, |id| {
        id != GROUND && (is_paid || !OF_GOLD.contains(&id))
    });

    let gold = reckoner.players.iter().map(|(bag, _)| bag.gold).sum();
    let held = format!("{} {}", reckoner.name(potion), reckoner.count(potion));
    for (id, text) in [
        (NAME, name.to_string()),
        (LEVEL, reckoner.level_line(reckoner.level(of))),
        (POTION, held),
        (GOLD, format_thousands(gold)),
    ] {
        boxes.write(&drawn, id, text);
    }
    let pictures = [
        (drawn.by_id.get(&ICON), icon),
        (drawn.by_name.get(POTION_ICON), reckoner.icon(potion)),
    ];
    for picture in pictures {
        if let (Some(&control), Some(icon)) = picture {
            boxes.picture(control, icon);
        }
    }
    for (id, number) in [
        (POINTS, Reckoned::Points),
        (COST, Reckoned::Cost),
        (NEW_LEVEL, Reckoned::NewLevel),
        (COUNT, Reckoned::Count),
    ] {
        if let Some(&text) = drawn.text_by_id.get(&id) {
            boxes.commands.entity(text).insert(number);
        }
    }
    for (id, arrow) in [(MORE, Arrow::More), (FEWER, Arrow::Fewer)] {
        let mut button = boxes.commands.entity(drawn.by_id[&id]);
        button.insert(arrow).observe(on_arrow);
    }
    let [ok, cancel] = [OK, CANCEL].map(|id| drawn.by_id[&id]);
    boxes.button(ok, "ifcommon/com_button").observe(on_ok);
    boxes
        .button(cancel, "ifcommon/com_button")
        .observe(on_cancel);
    boxes.answers(&asked, ok, cancel);
}

/// The box says what so many levels give back and take.
pub fn reckon(
    state: Res<Withdrawal>,
    reckoner: Reckoner,
    mut numbers: Query<(&Reckoned, &mut Text)>,
    arrows: Query<(Entity, &Arrow, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    let (Some(asked), Some(potion)) = (state.asked, state.potion) else {
        return;
    };
    let (points, cost) = reckoner.price(asked, potion.kind);
    for (number, mut text) in &mut numbers {
        text.set_if_neq(Text(match number {
            Reckoned::Points => points.to_string(),
            Reckoned::Cost => format_thousands(cost),
            Reckoned::NewLevel => reckoner.level_line(reckoner.level(asked.of) - asked.levels),
            Reckoned::Count => asked.levels.to_string(),
        }));
    }
    let most = reckoner.most(asked.of, potion);
    for (entity, arrow, is_off) in &arrows {
        let can = match arrow {
            Arrow::More => asked.levels < most,
            Arrow::Fewer => asked.levels > 0,
        };
        if can && is_off {
            commands.entity(entity).remove::<InteractionDisabled>();
        } else if !can && !is_off {
            commands.entity(entity).insert(InteractionDisabled);
        }
    }
}

fn on_arrow(
    activate: On<Activate>,
    arrows: Query<&Arrow>,
    reckoner: Reckoner,
    mut state: ResMut<Withdrawal>,
) {
    let Some(potion) = state.potion else {
        return;
    };
    let (Ok(arrow), Some(asked)) = (arrows.get(activate.entity), &mut state.asked) else {
        return;
    };
    asked.levels = match arrow {
        Arrow::More => (asked.levels + 1).min(reckoner.most(asked.of, potion)),
        Arrow::Fewer => asked.levels.saturating_sub(1),
    };
}

/// Ask the server for it. Without a level to take back the box stays.
fn on_ok(_: On<Activate>, reckoner: Reckoner, mut state: ResMut<Withdrawal>, out: NetOut) {
    let (Some(potion), Some(asked)) = (state.potion, state.asked) else {
        return;
    };
    if asked.levels == 0 {
        return;
    }
    state.asked = None;
    let ref_item_id = potion.ref_id;
    let new_level = reckoner.level(asked.of) - asked.levels;
    match asked.of {
        Learned::Skill(group) => {
            if let Some(learned) = reckoner.book.learned.get(&group) {
                out.send(SkillLevelDownRequest {
                    ref_item_id,
                    ref_skill_id: learned.skill_id as u32,
                    new_level,
                });
            }
        }
        Learned::Mastery(mastery_id) => {
            out.send(MasteryLevelDownRequest {
                ref_item_id,
                mastery_id,
                new_level,
            });
        }
    }
}

fn on_cancel(_: On<Activate>, mut state: ResMut<Withdrawal>) {
    state.asked = None;
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::textdata::itemdata::ItemData;
    use crate::assets::textdata::leveldata::LevelData;
    use crate::assets::textdata::test_row;
    use crate::assets::textdata::tradescale::TradeScale;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::sent_by;
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes_in, text_on};
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::hud::store::ui::testing::stack;
    use crate::plugins::skills::book::LearnedSkill;
    use crate::plugins::textdata::{
        ClientItemData, ClientItemIndex, ClientLevelData, ClientSkillData, ClientTradeScale,
    };

    /// The potion of the herb dealers, which takes gold as well, and that of the item mall.
    const DEALER: u32 = 3673;
    const MALL: u32 = 3828;
    const SKILL: Learned = Learned::Skill(174);

    /// A row of a table: `cells` at their columns, 0 elsewhere.
    fn row(width: usize, cells: &[(usize, &str)]) -> Vec<String> {
        let mut columns = vec!["0".to_string(); width];
        for (at, cell) in cells {
            columns[*at] = cell.to_string();
        }
        columns
    }

    /// SMASH_A at its first three levels, which cost 2, 5 and 7 SP and ask for the mastery 257
    /// at 5, 7 and 9. A monster of level 10 drops 60 gold at least.
    fn tables() -> Tables {
        let skill = |id: i32, level: &str, sp: &str, mastery: &str| {
            let id = id.to_string();
            let cells = [(1, &*id), (2, "174"), (7, level), (46, sp)];
            let asks = [(34, "257"), (36, mastery)];
            test_row(row(119, &[&cells[..], &asks[..]].concat()))
        };
        let item = |id: u32, name: &str| {
            let id = id.to_string();
            row(161, &[(1, &*id), (2, name), (57, "50")]).join("\t")
        };
        let potions = [
            item(DEALER, Restoration::PAID),
            item(MALL, "ITEM_MALL_SKILL_RESTORATION_POTION"),
        ];
        let items = ItemData::parse_shard(&potions.join("\n")).expect("two items");
        let levels = LevelData::parse("7\t9048\t5\r\n8\t13160\t6\r\n").expect("two levels");
        Tables {
            skill_data: ClientSkillData::from_rows([
                (3, skill(3, "1", "2", "5")),
                (291, skill(291, "2", "5", "7")),
                (292, skill(292, "3", "7", "9")),
            ]),
            item_data: ClientItemData::from_data(items),
            item_index: ClientItemIndex::from_pairs([(Restoration::PAID.into(), DEALER as i32)]),
            level_data: ClientLevelData::from_data(levels),
            trade_scale: ClientTradeScale::from_data(
                TradeScale::parse("0\r\n", "10\t60\t125\r\n").expect("one level"),
            ),
            ..default()
        }
    }

    /// The box about `of`: the player has the mastery 257 at 9 and SMASH_A at 3, two potions of
    /// each kind and 50,000 gold.
    fn asked(potion: u32, kind: Restoration, of: Learned) -> App {
        let mut app = box_app();
        let mut book = SkillBook::default();
        book.masteries.insert(257, 9);
        let (skill_id, level) = (292, 3);
        book.learned.insert(174, LearnedSkill { skill_id, level });
        let mut index = SkillGroupIndex::default();
        index.ladders.insert(174, vec![3, 291, 292]);
        let mut withdrawal = Withdrawal {
            potion: Some(Potion {
                ref_id: potion,
                kind,
            }),
            ..default()
        };
        withdrawal.ask(of);
        app.insert_resource(tables())
            .insert_resource(book)
            .insert_resource(index)
            .insert_resource(withdrawal)
            .insert_resource(PlayerProgress {
                level: 10,
                ..default()
            })
            .add_systems(Update, (sync_removal_box, reckon).chain());
        let bag = Inventory {
            slots: vec![Some(stack(DEALER, 2)), Some(stack(MALL, 2))],
            gold: 50_000,
            ..default()
        };
        app.world_mut()
            .spawn((Player, bag, CharacterInfo::default()));
        app.update();
        file_comes_in(
            &mut app,
            BOX_FILE,
            SECTION,
            NEEDED.into_iter().chain(32..=35),
        );
        app.update();
        app
    }

    fn press(app: &mut App, button: i32, times: usize) {
        for _ in 0..times {
            let world = app.world_mut();
            let entity = control(world, button).expect("the box is drawn");
            world.trigger(Activate { entity });
            app.update();
        }
    }

    /// The skill points, the gold, the level that is left and how many go.
    fn says(app: &mut App) -> [Option<String>; 4] {
        [POINTS, COST, NEW_LEVEL, COUNT].map(|id| text_on(app.world_mut(), id))
    }

    fn lines(lines: [&str; 4]) -> [Option<String>; 4] {
        lines.map(|line| Some(line.to_string()))
    }

    /// There are two potions, so of three levels two can go. The mastery cannot go below what
    /// the skill asks for, which is all it has.
    #[test]
    fn as_many_levels_go_as_there_are_potions_and_nothing_else_asks_for() {
        let mut app = asked(DEALER, Restoration::Paid, SKILL);
        assert_eq!(says(&mut app), lines(["0", "0", "Lv 3", "0"]));
        press(&mut app, MORE, 1);
        assert_eq!(says(&mut app), lines(["6", "11,400", "Lv 2", "1"]));
        press(&mut app, MORE, 2);
        assert_eq!(says(&mut app), lines(["10", "21,600", "Lv 1", "2"]));
        press(&mut app, FEWER, 1);
        assert_eq!(says(&mut app), lines(["6", "11,400", "Lv 2", "1"]));

        let mut app = asked(DEALER, Restoration::Paid, Learned::Mastery(257));
        press(&mut app, MORE, 1);
        assert_eq!(says(&mut app), lines(["0", "0", "Lv 9", "0"]));
        app.world_mut().resource_mut::<SkillBook>().learned.clear();
        press(&mut app, MORE, 2);
        assert_eq!(says(&mut app), lines(["9", "21,000", "Lv 7", "2"]));
    }

    #[test]
    fn a_potion_of_the_mall_takes_no_gold_and_says_nothing_of_it() {
        let mut app = asked(MALL, Restoration::Free, SKILL);
        press(&mut app, MORE, 2);
        let points = text_on(app.world_mut(), POINTS);
        assert_eq!(points.as_deref(), Some("12"));
        for id in OF_GOLD {
            assert!(control(app.world_mut(), id).is_none(), "{id}");
        }
    }

    /// OK does nothing as long as no level is to go.
    #[test]
    fn ok_asks_the_server_for_it() {
        let skill = sent_by(|out: NetOut| {
            out.send(SkillLevelDownRequest {
                ref_item_id: DEALER,
                ref_skill_id: 292,
                new_level: 2,
            });
        });
        let mastery = sent_by(|out: NetOut| {
            out.send(MasteryLevelDownRequest {
                ref_item_id: DEALER,
                mastery_id: 257,
                new_level: 8,
            });
        });
        for (of, want) in [(SKILL, skill), (Learned::Mastery(257), mastery)] {
            let mut app = asked(DEALER, Restoration::Paid, of);
            if of != SKILL {
                app.world_mut().resource_mut::<SkillBook>().learned.clear();
            }
            let (connection, _peer) = SilkroadConnection::loopback();
            app.world_mut().spawn((connection, AgentConnection));
            press(&mut app, OK, 1);
            assert!(app.world().resource::<Withdrawal>().asked.is_some());
            press(&mut app, MORE, 1);
            press(&mut app, OK, 1);
            let world = app.world_mut();
            let mut servers = world.query::<&SilkroadConnection>();
            assert_eq!(servers.single(world).expect("one server").queued(), want);
            assert!(control(world, OK).is_none(), "still on the screen");
        }
    }

    /// The window of the dealer's potion goes with the talk, the other one stays.
    #[test]
    fn a_potion_opens_its_window() {
        let mut app = App::new();
        app.insert_resource(tables())
            .init_resource::<Withdrawal>()
            .init_resource::<NpcDialogState>()
            .add_message::<SkillWithdrawalOffer>()
            .add_message::<UseItemRequest>()
            .add_systems(
                Update,
                (open_in_talk, open_by_use, close_with_dialog).chain(),
            );
        let open = |app: &mut App| {
            app.update();
            let potion = app.world().resource::<Withdrawal>().potion;
            potion.map(|potion| (potion.ref_id, potion.kind))
        };
        let npc = app.world_mut().spawn_empty().id();
        app.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        });
        app.world_mut().write_message(SkillWithdrawalOffer);
        assert_eq!(open(&mut app), Some((DEALER, Restoration::Paid)));
        app.insert_resource(NpcDialogState::Closed);
        assert_eq!(open(&mut app), None);

        for (ref_id, want) in [(DEALER, None), (MALL, Some((MALL, Restoration::Free)))] {
            app.world_mut().write_message(UseItemRequest {
                ref_id,
                slot: None,
                target_slot: None,
            });
            assert_eq!(open(&mut app), want);
        }
        app.insert_resource(NpcDialogState::Closed);
        assert_eq!(open(&mut app), Some((MALL, Restoration::Free)));
    }
}
