//! What the special traders pay for trade goods: the window "Trade Export Details", which each
//! of them opens.
//!
//! Its size and its title are from `resinfo/ginterface.txt`, its controls from
//! `resinfo/iftradeinfo.txt`, and the rows of its second list from
//! `resinfo/iftradeinfoquotationslot.txt` [F OpenVSRO, e404152d5: `CIFTradeInfoWnd`].
//!
//! The first list has the traders. "Refresh" asks what the picked one pays (0x74D4) and rests
//! for 5 seconds. The answer (0xB4D4) fills the second list: a good, the trader who sells it,
//! and how many percent of its price the picked one pays.
//!
//! **Two stated deviations (ADR 0009).** An answer without a rate empties the second list; the
//! original leaves the rates of the trader before. And the window stays when the store of the
//! NPC opens.

use std::collections::HashMap;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button};
use packets::agent::market::{GoodsRate, GoodsRatesRequest, GoodsRatesResponse};

use super::guild::AtNpc;
use super::model::NpcDialogState;
use crate::assets::resinfo::interface_text::{Element, InterfaceTextAsset, Value};
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::hud::community::page::{
    caption, small_font, spawn_row, spawn_tree, ROW_PITCH, SMALL_FONT,
};
use crate::plugins::hud::game_window::{spawn_game_window_with, GameWindowStyle, WindowGeometry};
use crate::plugins::hud::layout::{art_of, Art, HudLayouts};
use crate::plugins::hud::modal_dialog::Area;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::scroll_bar::spawn_scroll_list;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::textdata::{item_name, Tables};
use crate::scenes::SceneState;

/// The title, and the line of the NPC that opens the window.
pub const TITLE: (&str, &str) = (
    "UIIT_PAG_SPECIAL_PRICE_CONDITION_INFO",
    "Trade Export Details",
);

const WINDOW_FILE: &str = "iftradeinfo.txt";
const ROW_FILE: &str = "iftradeinfoquotationslot.txt";

const SIZE: (f32, f32) = (638.0, 388.0);

/// The two lists and their bars. The tree has a list as the 11 rows that fit into it.
const TRADERS: Area = (22.0, 73.0, 181.0, 254.0);
const TRADERS_BAR: Area = (203.0, 88.0, 16.0, 209.0);
const RATES: Area = (231.0, 73.0, 371.0, 254.0);
const RATES_BAR: Area = (602.0, 88.0, 16.0, 209.0);
const ROWS: usize = 11;

/// The `ID`s of the button, of the two caps over the bars, and of the cells of a rate.
const REFRESH: i32 = 41;
const CAPS: [i32; 2] = [37, 38];
const GOOD: i32 = 11;
const SELLER: i32 = 12;
const PERCENT: i32 = 13;

const REST_SECS: f32 = 5.0;

/// The player picked the line for the window.
#[derive(Message)]
pub struct OpenTradeInfo;

/// The first list; its children are the rows.
#[derive(Component, Default)]
pub struct TraderList {
    /// The row of the picked trader in the characterdata.
    picked: Option<u32>,
}

/// The second list, with the last answer; its children are the rows.
#[derive(Component, Default)]
pub struct RateList(Vec<GoodsRate>);

/// On the row of the trader with this id.
#[derive(Component)]
struct TraderRow(u32);

/// On the button until it can be pressed again.
#[derive(Component)]
pub struct Rests(Timer);

struct Trader<'a> {
    id: u32,
    code: &'a str,
    title: &'a str,
}

/// The special traders by their id: the NPCs of `specialnpcdata.txt` that have a title.
fn traders(tables: &Tables) -> Vec<Trader<'_>> {
    let all = tables.character_data.data().into_iter();
    let mut traders: Vec<_> = all
        .flat_map(|data| &data.0)
        .filter(|(_, row)| row.code_name().contains("SPECIAL"))
        .filter_map(|(id, row)| {
            let title = tables.text_names.name(&format!("{}_T", row.name_key()?))?;
            Some(Trader {
                id: *id as u32,
                code: row.code_name(),
                title,
            })
        })
        .collect();
    traders.sort_unstable_by_key(|trader| trader.id);
    traders
}

/// Who sells each good, by the code name of the good. Of two traders it is the later one.
fn sellers<'a>(traders: &[Trader<'a>], tables: &'a Tables) -> HashMap<&'a str, &'a str> {
    let mut sellers = HashMap::new();
    for trader in traders {
        let store = tables.shops.shop_for_npc(trader.code);
        let tabs = store.into_iter().flat_map(|store| &store.pages);
        for good in tabs.flat_map(|page| &page.tabs).flat_map(|tab| &tab.goods) {
            sellers.insert(good.item_codename.as_str(), trader.title);
        }
    }
    sellers
}

pub fn request_layouts(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    for file in [WINDOW_FILE, ROW_FILE] {
        layouts.request(&asset_server, file);
    }
}

/// Whether the tree has this control for a row or a bar. The lists make their own.
fn is_of_a_list(control: &Element) -> bool {
    let id = control.entries.get("ID");
    matches!(id, Some(Value::Integer(21..=31 | 35 | 36 | 51..=61)))
}

pub fn open_trade_info(
    mut asked: MessageReader<OpenTradeInfo>,
    (dialog, ids): (Res<NpcDialogState>, Query<&NetworkId>),
    open: Query<(), With<TraderList>>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    cameras: Query<Entity, With<Camera2d>>,
    mut commands: Commands,
) {
    if asked.read().count() == 0 || !open.is_empty() {
        return;
    }
    let npc = dialog.npc().and_then(|npc| ids.get(npc).ok());
    let trees = [WINDOW_FILE, ROW_FILE].map(|file| layouts.get(file, &files));
    let (Some(npc), [Some(tree), Some(_)], Ok(camera)) = (npc, trees, cameras.single()) else {
        return;
    };
    let s = hud_scale();
    let window = spawn_game_window_with(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        tables.ui_strings.get_or(TITLE.0, TITLE.1),
        WindowGeometry {
            outer: SIZE,
            content_at: (0.0, 0.0),
        },
        None,
        (0.0, 0.0),
        s,
        GameWindowStyle::default(),
    );
    let root = window.root;
    commands.entity(root).insert((
        AtNpc(npc.0),
        DespawnOnExit(SceneState::GameWorld),
        Stand::Middle,
    ));
    commands.entity(window.expect_close_button()).observe(
        move |_: On<Activate>, mut commands: Commands| {
            commands.entity(root).despawn();
        },
    );

    let controls = tree.0.iter().flat_map(|section| &section.structs);
    let parts = spawn_tree(
        &mut commands,
        &asset_server,
        &tables.ui_strings,
        &small_font(&fonts),
        controls.filter(|control| !is_of_a_list(control)),
        window.content,
        s,
    );
    // Their `Text` is the key of nothing, and the original draws nothing for it.
    for text in CAPS.iter().filter_map(|id| parts.text_by_id.get(id)) {
        commands.entity(*text).despawn();
    }
    if let Some(refresh) = parts.by_id.get(&REFRESH) {
        commands
            .entity(*refresh)
            .insert((Button, Hovered::default(), Pickable::default()))
            .observe(on_refresh);
    }
    commands.entity(window.content).with_children(|content| {
        spawn_scroll_list(content, &asset_server, TRADERS, TRADERS_BAR, ROW_PITCH, s)
            .insert(TraderList::default());
        spawn_scroll_list(content, &asset_server, RATES, RATES_BAR, ROW_PITCH, s)
            .insert(RateList::default());
    });
}

/// Make the rows of the traders anew when the window opens and when another one is picked.
pub fn fill_traders(
    lists: Query<(Entity, &TraderList), Changed<TraderList>>,
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let Ok((list, TraderList { picked })) = lists.single() else {
        return;
    };
    let s = hud_scale();
    let font = TextFont {
        font_size: FontSize::Px(text_px(SMALL_FONT, s)),
        ..small_font(&fonts)
    };
    let traders = traders(&tables);
    commands.entity(list).despawn_related::<Children>();
    for row in 0..traders.len().max(ROWS) {
        let trader = traders.get(row);
        let picked = trader.is_some_and(|trader| *picked == Some(trader.id));
        let list = (list, TRADERS.2);
        let mut plate = spawn_row(&mut commands, &asset_server, list, row, picked, s);
        if let Some(trader) = trader {
            plate
                .insert((TraderRow(trader.id), Button, Hovered::default()))
                .observe(on_trader)
                .with_child(caption(trader.title, &font, Color::WHITE, s));
        }
    }
}

pub fn read_rates(mut answers: MessageReader<GoodsRatesResponse>, mut lists: Query<&mut RateList>) {
    for answer in answers.read() {
        if let Ok(mut list) = lists.single_mut() {
            list.0.clone_from(&answer.rates);
        }
    }
}

/// Make the rows of the rates anew when the window opens and when an answer came.
pub fn fill_rates(
    lists: Query<(Entity, &RateList), Changed<RateList>>,
    (layouts, files): (Res<HudLayouts>, Res<Assets<InterfaceTextAsset>>),
    (asset_server, fonts, tables): (Res<AssetServer>, Res<FontAssets>, Res<Tables>),
    mut commands: Commands,
) {
    let (Ok((list, RateList(rates))), Some(tree)) = (lists.single(), layouts.get(ROW_FILE, &files))
    else {
        return;
    };
    let s = hud_scale();
    let font = small_font(&fonts);
    let traders = traders(&tables);
    let sellers = sellers(&traders, &tables);
    let cells = tree.0.iter().flat_map(|section| &section.structs);
    let cells = cells.filter(|cell| art_of(cell) == Art::None);
    commands.entity(list).despawn_related::<Children>();
    for row in 0..rates.len().max(ROWS) {
        let list = (list, RATES.2);
        let plate = spawn_row(&mut commands, &asset_server, list, row, false, s).id();
        let cells = spawn_tree(
            &mut commands,
            &asset_server,
            &tables.ui_strings,
            &font,
            cells.clone(),
            plate,
            s,
        );
        let Some(rate) = rates.get(row) else {
            continue;
        };
        let good = tables.item_data.get(&(rate.item as i32));
        let seller = good.and_then(|good| sellers.get(good.code_name().as_str()));
        let name = item_name(&tables.item_data, &tables.text_names, rate.item);
        for (id, text) in [
            (GOOD, name),
            (SELLER, seller.copied().unwrap_or_default().to_string()),
            (PERCENT, format!("{}%", rate.percent)),
        ] {
            if let Some(cell) = cells.text_by_id.get(&id) {
                let text = (Text::new(text), TextLayout::no_wrap());
                commands.entity(*cell).insert(text);
            }
        }
    }
}

fn on_trader(press: On<Activate>, rows: Query<&TraderRow>, mut lists: Query<&mut TraderList>) {
    if let (Ok(row), Ok(mut list)) = (rows.get(press.entity), lists.single_mut()) {
        list.picked = Some(row.0);
    }
}

fn on_refresh(press: On<Activate>, lists: Query<&TraderList>, out: NetOut, mut commands: Commands) {
    let Some(trader) = lists.single().ok().and_then(|list| list.picked) else {
        return;
    };
    out.send(GoodsRatesRequest { trader });
    let rest = Rests(Timer::from_seconds(REST_SECS, TimerMode::Once));
    commands
        .entity(press.entity)
        .insert((InteractionDisabled, rest));
}

/// The button can be pressed again.
pub fn end_rest(time: Res<Time>, mut buttons: Query<(Entity, &mut Rests)>, mut commands: Commands) {
    for (button, mut rest) in &mut buttons {
        if rest.0.tick(time.delta()).is_finished() {
            commands
                .entity(button)
                .remove::<(Rests, InteractionDisabled)>();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;

    use super::super::model::{DialogPage, TRADE};
    use super::super::ui::DialogLine;
    use super::*;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};
    use crate::plugins::textdata::{
        ClientCharacterData, ClientItemData, ClientShops, ClientTextNames,
    };
    use sro_textdata::characterdata::CharacterData;
    use sro_textdata::itemdata::ItemData;
    use sro_textdata::names::TextdataNames;
    use sro_textdata::shops::{ShopCurrency, ShopGood, ShopLayout, ShopPage, ShopTab, ShopTable};

    /// A row of the common columns: the code name `code` and the name's key `SN_{code}`.
    fn columns(count: usize, code: &str) -> Vec<String> {
        let mut columns = vec![String::from("0"); count];
        columns[2] = code.to_owned();
        columns[5] = format!("SN_{code}");
        columns
    }

    fn store(goods: &[&str]) -> ShopLayout {
        let goods = goods.iter().zip(0..).map(|(code, slot)| ShopGood {
            slot,
            item_codename: code.to_string(),
            opt_level: 0,
            price: 100,
            currency: ShopCurrency::Gold,
            besides: Vec::new(),
            data: 0,
        });
        let tab = ShopTab {
            name_key: String::new(),
            goods: goods.collect(),
        };
        ShopLayout {
            pages: vec![ShopPage { tabs: vec![tab] }],
        }
    }

    /// Two traders with a title, one without, and a smith; both of the first sell the tea.
    fn fill(tables: &mut Tables) {
        let npcs = [
            (4, "NPC_WC_SPECIAL"),
            (3, "NPC_CH_SPECIAL"),
            (5, "NPC_AM_SPECIAL"),
            (6, "NPC_CH_SMITH"),
        ];
        let npcs = npcs.map(|(id, code)| (id, test_row(columns(105, code))));
        let items = [(1, "ITEM_SILK"), (2, "ITEM_TEA")];
        let items = items.map(|(id, code)| (id, test_row(columns(161, code))));
        let names = [
            ("SN_NPC_CH_SPECIAL_T", "Jangan"),
            ("SN_NPC_WC_SPECIAL_T", "Donwhang"),
            ("SN_NPC_CH_SMITH_T", "Smith"),
            ("SN_ITEM_SILK", "Silk"),
            ("SN_ITEM_TEA", "Tea"),
        ];
        let names = names.map(|(key, name)| (key.to_owned(), name.to_owned()));
        let stores = [
            ("NPC_CH_SPECIAL", store(&["ITEM_SILK", "ITEM_TEA"])),
            ("NPC_WC_SPECIAL", store(&["ITEM_TEA"])),
        ];
        tables.character_data = ClientCharacterData::from_table(CharacterData(npcs.into()));
        tables.item_data = ClientItemData::from_data(ItemData(items.into()));
        tables.text_names = ClientTextNames::from_table(TextdataNames(names.into()));
        tables.shops = ClientShops::from_table(ShopTable {
            by_npc: stores.map(|(npc, store)| (npc.to_owned(), store)).into(),
            ..default()
        });
    }

    /// The window, which the player opened by the line of the NPC.
    fn window() -> (App, TcpStream) {
        let mut app = hud_app();
        plant_tree(&mut app, WINDOW_FILE, &[("REFRESH", REFRESH)]);
        let cells = [("RATE", PERCENT), ("SELLER", SELLER), ("GOOD", GOOD)];
        plant_tree(&mut app, ROW_FILE, &cells);
        let (connection, peer) = SilkroadConnection::loopback();
        let world = app.world_mut();
        fill(&mut world.resource_mut::<Tables>());
        world.spawn((connection, AgentConnection));
        let npc = world.spawn(NetworkId(7)).id();
        world.insert_resource(SelectedEntity(Some(npc)));
        world.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: vec![TRADE],
        });
        app.update();
        let world = app.world_mut();
        let mut lines = world.query_filtered::<(Entity, &Text), With<DialogLine>>();
        let mut lines = lines.iter(world);
        let line = lines.find(|(_, text)| text.0.ends_with(TITLE.1));
        let line = line.expect("the line of a trader").0;
        press(&mut app, line);
        (app, peer)
    }

    fn press(app: &mut App, entity: Entity) {
        app.world_mut().trigger(Activate { entity });
        app.update();
    }

    fn the<T: Component>(app: &mut App) -> Entity {
        let world = app.world_mut();
        let mut all = world.query_filtered::<Entity, With<T>>();
        all.single(world).expect("one of them")
    }

    /// What the rows of a list say, from the top.
    fn texts<T: Component>(app: &mut App) -> Vec<String> {
        let list = the::<T>(app);
        let world = app.world_mut();
        let mut children = world.query::<&Children>();
        let children = children.query(world);
        let all = children.iter_descendants_depth_first(list);
        let texts = all.filter_map(|entity| world.get::<Text>(entity));
        let texts = texts.map(|text| text.0.clone());
        texts.filter(|text| !text.is_empty()).collect()
    }

    #[test]
    fn refresh_asks_about_the_picked_trader_and_rests() {
        let (mut app, _peer) = window();
        assert_eq!(texts::<TraderList>(&mut app), ["Jangan", "Donwhang"]);
        let world = app.world_mut();
        let mut named = world.query::<(Entity, &Name)>();
        let mut named = named.iter(world);
        let refresh = named.find(|(_, name)| name.as_str() == "REFRESH");
        let refresh = refresh.expect("the button").0;
        let asked = |app: &mut App| {
            press(app, refresh);
            let world = app.world_mut();
            let mut connections = world.query::<&SilkroadConnection>();
            let queued = connections.single(world).expect("one").queued();
            let asked = queued.into_iter().filter(|(opcode, _)| *opcode == 0x74D4);
            let asked: Vec<_> = asked.map(|(_, body)| body).collect();
            (asked, world.get::<InteractionDisabled>(refresh).is_some())
        };
        assert_eq!(asked(&mut app), (vec![], false), "nobody is picked");

        let world = app.world_mut();
        let mut rows = world.query::<(Entity, &TraderRow)>();
        let row = rows.iter(world).find(|(_, row)| row.0 == 4).unwrap().0;
        press(&mut app, row);
        assert_eq!(asked(&mut app), (vec![vec![4, 0, 0, 0]], true));

        let rest = std::time::Duration::from_secs_f32(REST_SECS);
        app.world_mut()
            .get_mut::<Rests>(refresh)
            .unwrap()
            .0
            .tick(rest);
        app.update();
        assert!(app.world().get::<Rests>(refresh).is_none());
    }

    #[test]
    fn an_answer_shows_what_the_trader_pays_for_each_good() {
        let (mut app, _peer) = window();
        let mut answer = |rates: &[(u32, u16)]| {
            let rates = rates
                .iter()
                .map(|&(item, percent)| GoodsRate { item, percent });
            let rates = rates.collect();
            app.world_mut().write_message(GoodsRatesResponse { rates });
            app.update();
            texts::<RateList>(&mut app)
        };
        assert_eq!(
            answer(&[(1, 97), (2, 110)]),
            ["Silk", "Jangan", "97%", "Tea", "Donwhang", "110%"]
        );
        assert!(answer(&[]).is_empty());
    }

    #[test]
    fn the_window_goes_with_the_talk() {
        let (mut app, _peer) = window();
        the::<TraderList>(&mut app);
        app.insert_resource(NpcDialogState::Closed);
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&TraderList>().iter(world).count(), 0);
    }
}
