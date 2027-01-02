//! NPC dialog window layout + interaction.
//!
//! Idea: the conversation lives in the shared `game_window` shell (mframe
//! chrome, title band with the NPC's name, close (X) button, drag-to-move)
//! carrying vanilla's nested `npc_conversation_window_` frame: the shell is
//! `GDR_NPCWINDOW` 386x451 and the conversation frame `GDR_NW_NPCTALK`
//! 364x391 sits inside it at 11,48, both straight from the data.
//! Inside it sits vanilla's single scrolling talk box with its matched
//! 16px scrollbar. The box holds a flex column:
//! the wrapped speech (the npcchat greeting out of
//! textquest_speech&name, with an `SN_<codename>_BS` fallback for NPCs
//! without an npcchat row) and the option lines directly beneath it —
//! derived from DATA (shop table / teleporter table), not
//! the spawn record's unreliable option bits (those are only debug-logged).
//! The places a teleporter leads to are such lines too ([`DialogPage::Teleport`]).
//! Only whether there is something to talk about and whether the NPC is one for
//! guilds comes from the server, and with it what the NPC then says and the
//! answers to it ([`DialogPage::Menu`]).
//! The window rebuilds from [`NpcDialogState`] on every state change; a
//! dragged position survives.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui_widgets::{Activate, Button};

use packets::agent::academy::AcademyRankingRequest;
use packets::agent::barena::ArenaRequest;
use packets::agent::flagwar::FlagWarOffer;
use packets::agent::ingame::TeleportRequest;
use packets::agent::job::JOB_REWARD_TAKE;
use packets::agent::party_call::PartyCallListRequest;
use packets::agent::quest::{TalkMenu, TalkMenuAnswer, TALK_FIRST_ENTRY};
use packets::agent::shrine::ShrineWarRequest;
use packets::agent::siege_request::{SiegeAsk, SiegeRequest};
use packets::agent::world_exit::WorldExitRequest;

use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::textdata::teleport::TeleportLink;
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::cursor::interactions::npcs::{request_talk, TalkOption};
use crate::plugins::hud::game_window;
use crate::plugins::hud::npc_dialog::academy::{self, FoundAcademy, KeeperLines};
use crate::plugins::hud::npc_dialog::arena::{self, ArenaLine, ArenaManager, ChooseArena};
use crate::plugins::hud::npc_dialog::blessing;
use crate::plugins::hud::npc_dialog::cave;
use crate::plugins::hud::npc_dialog::flag_war::{self, ChooseFlagWar, FlagWarHost};
use crate::plugins::hud::npc_dialog::guild::GuildLine;
use crate::plugins::hud::npc_dialog::job::{guild_of, reward_text, JobLine};
use crate::plugins::hud::npc_dialog::mercenaries;
use crate::plugins::hud::npc_dialog::model::{
    end_talk, DialogPage, NpcDialogState, OpenStorage, OpenStore, CAVE_EXIT, CONSIGNMENT,
    FORTRESS_AIDE, FORTRESS_MANAGER, FORTRESS_OFFICIAL, FORTRESS_SMITH, FORTRESS_TRAINER, GUILD,
    MAGIC_OPTION, PARTY_CALL, ROBBED_GOODS, TALK, TRADE, WORLD_EXIT,
};
use crate::plugins::hud::npc_dialog::return_point::{ChooseReturnPoint, ReturnPointLine};
use crate::plugins::hud::npc_dialog::staff;
use crate::plugins::hud::npc_dialog::taxes::{with_tax, TownTax, MANAGEMENT};
use crate::plugins::hud::npc_dialog::trade_info::{self, OpenTradeInfo};
use crate::plugins::hud::npc_dialog::ways::{self, GateWays};
use crate::plugins::hud::npc_dialog::winch::{self, WinchGate};
use crate::plugins::hud::petition::{PendingPetition, Question};
use crate::plugins::hud::player_mini_info::PlayerVitals;
use crate::plugins::hud::quest_reward::QuestRewardState;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::scroll_bar::spawn_scroll_list;
use crate::plugins::hud::shrine_war::{self, GateUsers};
use crate::plugins::hud::siege::{greeting, schedule};
use crate::plugins::hud::skill_window::withdrawal::Withdrawal;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::hud::window_positions::Stand;
use crate::plugins::net::academy::AcademyRoster;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::{CharacterRef, DisplayName, Gate, NetworkId, NpcTalkOptions};
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::job::OwnTrade;
use crate::plugins::net::siege::FortressHolders;
use crate::plugins::player::Player;
use crate::plugins::player_place::PlayerPlace;
use crate::plugins::textdata::Tables;

/// Both of vanilla's frames, as authored. The `mframe_wnd_` shell
/// `GDR_NPCWINDOW` is `200,200,386,451` (`ginterface.txt:495`) and it nests a
/// dedicated `npc_conversation_window_` 9-slice `GDR_NW_NPCTALK` at
/// `11,48,364,391` (`if_npcwindow.txt:6-24`).
///
/// Drawing only the shell is what used to leave a published **+2 / -8
/// residual**: deriving the outer size from the 364x391 content through the
/// shell's own `(12,36,12,12)` margins gives 388x443, while the data says
/// 386x451 with margins `(11,48,11,12)`. The 12 px of top inset that the
/// derivation could not account for *was* the missing inner frame, so now both
/// numbers are taken from the data and there is no residual left to publish.
pub const OUTER_SIZE: (f32, f32) = (386.0, 451.0);
const INNER_FRAME_RECT: (f32, f32, f32, f32) = (11.0, 48.0, 364.0, 391.0);
/// The inner frame's 8 pieces are 20x20 corners with 128-long mids.
const INNER_FRAME_CORNER: f32 = 20.0;
const INNER_FRAME_DIR: &str = "media://interface/npc/npc_conversation_window_";
const CONTENT_W: f32 = INNER_FRAME_RECT.2;
const CONTENT_H: f32 = INNER_FRAME_RECT.3;
/// `if_npctalk.txt`, rects local to the 364x391 conversation frame:
/// `GDR_NT_TALKBOX:CIFTextBox` `23,23,302,343` and its matched
/// `GDR_NPCTALK_SCROLL:CIFVerticalScroll` `336,27,16,320`
/// (23 + 302 + 11 = 336).
const TALKBOX: (f32, f32, f32, f32) = (23.0, 23.0, 302.0, 343.0);
const SCROLL_RECT: (f32, f32, f32, f32) = (336.0, 27.0, 16.0, 320.0);
/// How far one line of the box stands below the other, spoken or to choose
/// [F OpenVSRO, e404152d5: `CIF_NPCTalk::OnCreate`; the colours are from the head of its file].
const ROW: f32 = 18.0;
/// One arrow click scrolls two lines.
const SCROLL_STEP: f32 = 2.0 * ROW;

const SPEECH_COLOR: Color = Color::WHITE;
const OPTION_COLOR: Color = Color::srgb_u8(0xEF, 0xDA, 0xA4);
const OPTION_HOVER_COLOR: Color = Color::srgb_u8(0xFF, 0x8A, 0x00);
/// A line this character may not take. A click tells it why.
const OPTION_DISABLED_COLOR: Color = Color::srgb_u8(0xFF, 0x4A, 0x4A);
/// A line that takes no click: the way into a tomb that is not open [F OpenVSRO, e404152d5] and,
/// **ours**, the answers once one is given.
const SHUT_COLOR: Color = Color::srgb_u8(0x96, 0x96, 0x96);
/// What a line above the options tells [F OpenVSRO, e404152d5].
const NOTE_COLOR: Color = Color::srgb_u8(214, 255, 126);
const SAFE_TRADES: (&str, &str) = (
    "UIIT_MSG_SAFETRADE_PROGRESS_NUMBER",
    "Safe trades [%d]/[%d]",
);
/// The line of the aide of a fortress that asks for its structures.
pub const STRUCTURES: (&str, &str) = ("SN_FORTRESS_BATTLEAIDE_STRUCTURE", "Structure management");
/// The line of its smith, who makes wares for the war.
pub const PRODUCTION: (&str, &str) = ("SN_FORTRESS_SMITH_PRODUCT", "Item production");
/// The line of its trainer, who raises beasts of burden.
pub const TRAINING: (&str, &str) = ("UIIT_STT_FORT_ETC_TRAINING", "Training");
/// The line of the official of a fortress that asks for its applications.
const FORTRESS_APPLICATION: (&str, &str) = (
    "SN_FORTRESS_OFFICIAL_WARAPPLY",
    "Sign up for the fortress war or sign off",
);
/// The lines of the two NPCs in a part of the Forgotten World.
const CALL_PARTY: (&str, &str) = ("UIIT_PAG_PARTY_SUMMON", "Summon Party member");
const LEAVE_WORLD: (&str, &str) = ("UIIT_STT_DUNGEON_EXIT", "Exit Dungeon");

#[derive(Component)]
pub struct NpcDialogRoot;

/// The scrolling talk box (`GDR_NT_TALKBOX`).
#[derive(Component)]
pub struct NpcSpeechScroll;

/// What clicking a dialog line does.
#[derive(Component, Clone, PartialEq)]
enum DialogAction {
    Option(TalkOption),
    /// Takes the character to the teleporter with this id.
    Teleport(u32),
    /// Takes the way of a gate with this number, from 0 on.
    Way(u8),
    Guild(GuildLine),
    Job(JobLine),
    Academy,
    HonorRanking,
    TradeInfo,
    /// Asks an NPC of a fortress for something.
    Siege(SiegeAsk),
    /// Does so once the player has said yes, or nothing.
    Hire(Option<staff::Hire>),
    /// Opens the page of the blessings.
    Blessings,
    /// Asks how both sides stand in the war for the shrines.
    ShrineWar,
    ReturnPoint(ReturnPointLine),
    Arena(ArenaLine),
    FlagWar(FlagWarOffer),
    CallParty,
    LeaveWorld,
    /// Answers what the NPC says, by the number of the answer.
    Answer(u8),
    EndConversation,
}

/// Tells a trader how many safe trades it began today.
#[derive(Component)]
struct SafeTradesNote;

/// An interactive dialog text line (hover tint).
#[derive(Component)]
pub struct DialogLine {
    enabled: bool,
    /// While nothing hovers over it.
    color: Color,
}

/// Rebuild the dialog window whenever the session state changes, or the guild, the job or the
/// academy an NPC's menu is about.
#[allow(clippy::too_many_arguments)]
pub fn sync_dialog_window(
    state: Res<NpcDialogState>,
    existing: Query<(Entity, &Node), With<NpcDialogRoot>>,
    npcs: Query<(
        Option<&DisplayName>,
        Option<&CharacterRef>,
        Option<&NpcTalkOptions>,
        Option<&Gate>,
    )>,
    roster: Res<GuildRoster>,
    academy_roster: Res<AcademyRoster>,
    player: Query<Ref<CharacterInfo>, With<Player>>,
    vitals: Res<PlayerVitals>,
    (trade, gates, manager, host): (
        Res<OwnTrade>,
        Res<GateUsers>,
        Res<ArenaManager>,
        Res<FlagWarHost>,
    ),
    (gate, gate_ways, tax, place): (Res<WinchGate>, Res<GateWays>, TownTax, PlayerPlace),
    holders: Res<FortressHolders>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    cam_query: Query<Entity, With<Camera2d>>,
    mut had_lines: Local<KeeperLines>,
    mut commands: Commands,
) {
    let ui_strings = &tables.ui_strings;
    let char_data = &tables.character_data;
    let teleport = &tables.teleport;
    let shops = &tables.shops;
    let speech = &tables.speech_text;
    let npc_chat = &tables.npc_chat;
    let offers = state.listed_offers();
    let guild_changed = roster.is_changed() && offers.contains(&GUILD);
    let own = player.single().ok();
    let job_guild = guild_of(offers);
    let job_changed = job_guild.is_some() && own.as_ref().is_some_and(|own| own.is_changed());
    let keeper_lines = KeeperLines::of(&academy_roster, &vitals);
    let academy_changed = std::mem::replace(&mut *had_lines, keeper_lines) != keeper_lines;
    if !(state.is_changed()
        || guild_changed
        || job_changed
        || academy_changed
        || tax.is_changed()
        || gates.is_changed()
        || gate_ways.is_changed()
        || host.is_changed())
    {
        return;
    }
    let own_job = own.as_ref().and_then(|own| own.job.as_ref());
    let job_lines = job_guild.map_or(Vec::new(), |guild| JobLine::of(guild, own_job));
    // page switches rebuild the window — keep a dragged position
    let mut anchor = None;
    for (entity, node) in existing.iter() {
        anchor = game_window::anchor_of(node).or(anchor);
        commands.entity(entity).despawn();
    }
    let NpcDialogState::Open { npc, page, offers } = &*state else {
        return;
    };
    let npc = *npc;
    let guild_lines = if offers.contains(&GUILD) {
        GuildLine::of(&roster, &vitals.name)
    } else {
        &[]
    };
    let Ok(camera) = cam_query.single() else {
        warn!("npc dialog: no 2d camera to attach to");
        return;
    };
    let s = hud_scale();

    let (display_name, char_ref, talk_options, passage) =
        npcs.get(npc).unwrap_or((None, None, None, None));
    let name = display_name.map(|n| n.0.clone()).unwrap_or_default();
    let row = char_ref.and_then(|r| char_data.get(&(r.0 as i32)));
    // gate buildings have no characterdata row — their codename (the
    // npcchat/speech lookup key, e.g. STORE_CH_GATE) comes from
    // teleportbuilding.txt instead
    let codename: Option<&str> = row
        .map(|row| row.code_name().as_str())
        .or_else(|| char_ref.and_then(|r| teleport.owner_codename(r.0 as i32)));
    let chat_entry = codename.and_then(|code| npc_chat.get(code));
    // NPCs without an npcchat row usually still have a greeting under the
    // conventional SN_<codename>_BS key
    let synthesized = codename.map(|code| format!("SN_{code}_BS"));
    let greeting_text = chat_entry
        .and_then(|entry| speech.get(&entry.greeting_key))
        .or_else(|| synthesized.as_deref().and_then(|key| speech.get(key)))
        .unwrap_or("");
    // A key without a text is shown, so that a gap in the data is seen.
    let speech_text = match page {
        DialogPage::Options | DialogPage::Teleport => greeting_text.to_owned(),
        DialogPage::Menu(menu) => {
            let key = said(menu);
            speech.get(key).unwrap_or(key).to_owned()
        }
        DialogPage::Reward(gold) => reward_text(*gold, &vitals.name, ui_strings),
        DialogPage::Mercenaries => {
            let guild = roster.data.as_ref();
            mercenaries::speech(guild.map_or(0, |guild| guild.mercenary_attr), ui_strings)
        }
        DialogPage::Staff(_) => ui_strings.get_or(staff::WHO.0, staff::WHO.1).to_owned(),
        DialogPage::Cave(cave) => {
            cave::speech(&tables, place.fortress().unwrap_or_default(), *cave)
        }
        DialogPage::Blessings => {
            let (key, fallback) = blessing::WHICH;
            ui_strings.get_or(key, fallback).to_owned()
        }
        DialogPage::Arena(round) => {
            let key = arena::rules(round.kind);
            speech.get(key).unwrap_or(key).to_owned()
        }
    }
    .replace("\\n", "\n");

    // What this NPC actually offers, derived from DATA — the spawn record's
    // option bits proved unreliable (guards advertise trade-ish bits) and are
    // only logged for future reverse-engineering.
    let has_shop = codename
        .and_then(|code| shops.shop_for_npc(code))
        .is_some_and(|layout| !layout.pages.is_empty());
    let teleporter = char_ref.and_then(|r| teleport.destinations(r.0 as i32));
    let is_ferry = teleporter.is_some_and(|(id, _)| {
        teleport
            .info(id)
            .is_some_and(|info| info.codename.contains("FERRY"))
    });
    if let Some(options) = talk_options {
        debug!(
            "npc dialog: spawn option bits {:02x?} vs derived shop={has_shop} teleport={} ",
            options.0,
            teleporter.is_some()
        );
    }

    let font = (
        TextFont {
            font: fonts.two.clone().into(),
            font_size: FontSize::Px(text_px(font_index_px(0), s)),
            ..default()
        },
        LineHeight::Px(text_px(ROW, s)),
    );

    let window = game_window::spawn_game_window_with(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        if name.is_empty() { "NPC" } else { &name },
        game_window::WindowGeometry {
            outer: OUTER_SIZE,
            content_at: (INNER_FRAME_RECT.0, INNER_FRAME_RECT.1),
        },
        Some(game_window::InnerFrame {
            dir: INNER_FRAME_DIR,
            rect: INNER_FRAME_RECT,
            corner: INNER_FRAME_CORNER,
        }),
        anchor.unwrap_or_default(),
        s,
        game_window::GameWindowStyle::default(),
    );
    commands.entity(window.root).insert(NpcDialogRoot);
    if anchor.is_none() {
        commands.entity(window.root).insert(Stand::LeftMiddle);
    }
    commands
        .entity(window.expect_close_button())
        .observe(on_close_button);

    commands.entity(window.content).with_children(|window| {
        // content: vanilla's single CIFTextBox (GDR_NT_TALKBOX 23,23,302,343)
        // holding the wrapped speech and, directly beneath it, the option
        // lines — the resinfo grammar has no list control here, the options
        // live in the same text box (shared class with the chat viewers).
        // The name lives in the shell's title band. Scrolls, with the matched
        // GDR_NPCTALK_SCROLL gutter to its right.
        spawn_scroll_list(window, &asset_server, TALKBOX, SCROLL_RECT, SCROLL_STEP, s)
            .insert(NpcSpeechScroll)
            .entry::<Node>()
            .and_modify(|mut node| node.flex_direction = FlexDirection::Column)
            .entity()
            .with_children(|content| {
                content.spawn((
                    Text::new(speech_text),
                    font.clone(),
                    TextColor(SPEECH_COLOR),
                    Node {
                        width: Val::Percent(100.0),
                        margin: UiRect::bottom(Val::Px(ROW * s)),
                        ..default()
                    },
                    Pickable::IGNORE,
                ));

                let ui = |key: &str, fallback: &str| ui_strings.get_or(key, fallback).to_string();
                let safe_trades = trade.safe_trades.filter(|_| offers.contains(&TRADE));
                if let (DialogPage::Options, Some((begun, most))) = (page, safe_trades) {
                    let (key, fallback) = SAFE_TRADES;
                    let numbers = [begun, most].map(|number| number.to_string());
                    let numbers = numbers.each_ref().map(|number| &number[..]);
                    content.spawn((
                        SafeTradesNote,
                        Text::new(format_template(&ui(key, fallback), &numbers)),
                        font.clone(),
                        TextColor(NOTE_COLOR),
                        Pickable::IGNORE,
                    ));
                }
                let offered = has_shop && *page == DialogPage::Options;
                let tax_note = tax.note(&tables).filter(|_| offered);
                let gate_notes = gates.notes(codename, page, ui_strings);
                let notes = tax_note.into_iter().chain(gate_notes);
                let notes = notes.map(|note| (note, NOTE_COLOR));
                let opened = passage.and_then(|gate| ways::words(gate.opened_with, &tables));
                let opened = opened
                    .into_iter()
                    .flat_map(|[into, advice]| [(into, SPEECH_COLOR), (advice, NOTE_COLOR)]);
                for (note, color) in opened.chain(notes) {
                    content.spawn((
                        Text::new(note),
                        font.clone(),
                        TextColor(color),
                        Node {
                            margin: UiRect::bottom(px(ROW * s)),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ));
                }
                let mut lines: Vec<(String, DialogAction, bool)> = Vec::new();
                match page {
                    DialogPage::Options => {
                        if offers.contains(&TALK) {
                            lines.push((
                                ui(
                                    "UIIT_STT_NPC_CHATTING_WND_TALKSTART",
                                    "Talk to this person.",
                                ),
                                DialogAction::Option(TalkOption::Talk),
                                true,
                            ));
                        }
                        // data-derived options: only offer what the tables
                        // actually back (label always matches the action)
                        // Warehouse keepers follow the NPC_*_WAREHOUSE*
                        // codename convention (same style of gate as the
                        // FERRY test above)
                        let has_storage = codename.is_some_and(|c| c.contains("WAREHOUSE"));
                        // The store of an NPC for guilds is for their members, and a
                        // warehouse keeper's for who leads an academy
                        // [F OpenVSRO, e404152d5].
                        let is_for_player = match has_storage {
                            true => keeper_lines.store,
                            false => !guild_lines.contains(&GuildLine::Found),
                        };
                        if has_shop && is_for_player {
                            let (key, fallback) = match offers.contains(&ROBBED_GOODS) {
                                true => ("UIIT_STT_STOLEN_GOODS_SELL", "Sell stolen items"),
                                false => ("UIIT_STT_NPC_CHATTING_WND_SHOP", "Trade in the shop."),
                            };
                            let action = DialogAction::Option(TalkOption::Store);
                            lines.push((ui(key, fallback), action, true));
                        }
                        for line in ReturnPointLine::of(offers) {
                            let (key, fallback) = line.label();
                            let action = DialogAction::ReturnPoint(line);
                            lines.push((ui(key, fallback), action, true));
                        }
                        if teleporter.is_some() {
                            let label = if is_ferry {
                                ui("UIIT_STT_NPC_CHATTING_WND_SHIP_MOVE", "Cross by ship.")
                            } else {
                                ui("UIIT_CTL_TELEPORT_TARGET", "Select teleport area")
                            };
                            lines.push((label, DialogAction::Option(TalkOption::Teleport), true));
                        }
                        if has_storage {
                            lines.push((
                                ui(
                                    "UIIT_STT_NPC_CHATTING_WND_STOREHOUSE",
                                    "Deposit into storage.",
                                ),
                                DialogAction::Option(TalkOption::Storage),
                                true,
                            ));
                        }
                        if has_storage && keeper_lines.founding {
                            let (key, fallback) = academy::LABEL;
                            lines.push((ui(key, fallback), DialogAction::Academy, true));
                        }
                        if has_storage {
                            let (key, fallback) = academy::HONOR_RANKING;
                            lines.push((ui(key, fallback), DialogAction::HonorRanking, true));
                        }
                        if offers.contains(&MAGIC_OPTION) {
                            let (key, fallback) = (
                                "UIIT_STT_AVATAR_MAGICOPTION_ENCHANT_MAGIC_PARAM",
                                "Put a magic option on an avatar item",
                            );
                            let action = DialogAction::Option(TalkOption::MagicOption);
                            lines.push((ui(key, fallback), action, true));
                        }
                        if offers.contains(&CONSIGNMENT) {
                            let label = speech
                                .get("SN_NPC_OPEN_MARKET_START")
                                .unwrap_or("Access consignment/purchases/settlements.");
                            let action = DialogAction::Option(TalkOption::Consignment);
                            lines.push((label.to_owned(), action, true));
                        }
                        if offers.contains(&FORTRESS_OFFICIAL) {
                            let (key, fallback) = FORTRESS_APPLICATION;
                            let action = DialogAction::Siege(SiegeAsk::Application);
                            lines.push((ui(key, fallback), action, true));
                        }
                        // The manager of a fortress speaks for the one that it stands in, as its
                        // own row names none [F OpenVSRO, e404152d5].
                        let fortress = place.fortress();
                        let managed = fortress.filter(|_| offers.contains(&FORTRESS_MANAGER));
                        let kin = managed.filter(|id| holders.is_held_by_kin(*id, &roster));
                        if let Some(fortress_id) = kin {
                            let (key, fallback) = MANAGEMENT;
                            let action = DialogAction::Siege(SiegeAsk::TaxChest { fortress_id });
                            lines.push((ui(key, fallback), action, true));
                            // The union sees this line, and only the guild itself hires.
                            let (key, fallback) = staff::HIRING;
                            let action = DialogAction::Siege(SiegeAsk::Helpers { fortress_id });
                            let holds = holders.post(fortress_id, &roster, &vitals.name);
                            lines.push((ui(key, fallback), action, holds.is_some()));
                            for ((key, fallback), action) in [
                                (
                                    schedule::LINE,
                                    DialogAction::Siege(SiegeAsk::Schedule { fortress_id }),
                                ),
                                (blessing::BLESSING, DialogAction::Blessings),
                                (
                                    greeting::TITLE,
                                    DialogAction::Siege(SiegeAsk::Greeting { fortress_id }),
                                ),
                                (
                                    GuildLine::History.label(),
                                    DialogAction::Siege(SiegeAsk::PointHistory { fortress_id }),
                                ),
                            ] {
                                lines.push((ui(key, fallback), action, true));
                            }
                            if cave::of(&tables, fortress_id).is_some() {
                                let (key, fallback) = cave::CAVE;
                                let action = DialogAction::Siege(SiegeAsk::Cave { fortress_id });
                                lines.push((ui(key, fallback), action, true));
                            }
                        }
                        if offers.contains(&CAVE_EXIT) {
                            let (key, fallback) = cave::EXIT;
                            let fortress_id = cave::left_by(&tables, &holders, &roster);
                            let action = DialogAction::Siege(SiegeAsk::LeaveCave { fortress_id });
                            lines.push((ui(key, fallback), action, true));
                        }
                        // The union of the guild that holds the fortress does not see these.
                        let post = |id| holders.post(id, &roster, &vitals.name);
                        if let Some(fortress_id) = fortress.filter(|id| post(*id).is_some()) {
                            let own = [
                                (
                                    FORTRESS_AIDE,
                                    STRUCTURES,
                                    SiegeAsk::BuildTimes { fortress_id },
                                ),
                                (FORTRESS_SMITH, PRODUCTION, SiegeAsk::Forge { fortress_id }),
                                (
                                    FORTRESS_TRAINER,
                                    TRAINING,
                                    SiegeAsk::Training { fortress_id },
                                ),
                            ];
                            for (option, (key, fallback), ask) in own {
                                if offers.contains(&option) {
                                    lines.push((ui(key, fallback), DialogAction::Siege(ask), true));
                                }
                            }
                        }
                        let moved = row.and_then(|npc| tables.fortress_places.of_winch(npc));
                        let member = (&*roster, &*vitals.name);
                        let line = moved.and_then(|id| winch::line(&gate, (id, &holders), member));
                        if let Some(((key, fallback), ask, may)) = line {
                            lines.push((ui(key, fallback), DialogAction::Siege(ask), may));
                        }
                        for line in guild_lines {
                            let (key, fallback) = line.label();
                            let is_open = line.is_open_to(&roster);
                            lines.push((ui(key, fallback), DialogAction::Guild(*line), is_open));
                        }
                        for line in &job_lines {
                            let (key, fallback) = line.label();
                            lines.push((ui(&key, &fallback), DialogAction::Job(*line), true));
                        }
                        if shrine_war::is_asked_at(codename) {
                            let (key, fallback) = shrine_war::TITLE;
                            lines.push((ui(key, fallback), DialogAction::ShrineWar, true));
                        }
                        if let Some(line) = ArenaLine::of(&manager) {
                            let (key, fallback) = line.label();
                            lines.push((ui(key, fallback), DialogAction::Arena(line), true));
                        }
                        if offers.contains(&TRADE) {
                            let (key, fallback) = trade_info::TITLE;
                            lines.push((ui(key, fallback), DialogAction::TradeInfo, true));
                        }
                        if let Some(offer) = host.0 {
                            let (key, fallback) = flag_war::label(offer);
                            lines.push((ui(key, fallback), DialogAction::FlagWar(offer), true));
                        }
                        if offers.contains(&PARTY_CALL) {
                            let (key, fallback) = CALL_PARTY;
                            lines.push((ui(key, fallback), DialogAction::CallParty, true));
                        }
                        if offers.contains(&WORLD_EXIT) {
                            let (key, fallback) = LEAVE_WORLD;
                            lines.push((ui(key, fallback), DialogAction::LeaveWorld, true));
                        }
                        for (number, way) in (0..).zip(gate_ways.of(npc)) {
                            let label = ways::label(way, &tables);
                            lines.push((label, DialogAction::Way(number), true));
                        }
                    }
                    DialogPage::Teleport => {
                        let links = teleporter.map(|(_, links)| links).unwrap_or_default();
                        let is_open = |way| gates.is_open(codename, way);
                        lines.extend(destinations(links, &tables, tax.percent(), is_open));
                    }
                    DialogPage::Menu(menu) => {
                        for (answer, key, fallback) in answers(menu) {
                            let label = speech.get(key).map(str::to_owned);
                            let label = label.unwrap_or_else(|| ui(key, fallback));
                            lines.push((label, DialogAction::Answer(answer), true));
                        }
                    }
                    DialogPage::Reward(0) => {}
                    DialogPage::Reward(_) => {
                        let line = JobLine::Reward(JOB_REWARD_TAKE);
                        let (key, fallback) = line.label();
                        lines.push((ui(&key, &fallback), DialogAction::Job(line), true));
                    }
                    DialogPage::Mercenaries => {
                        for line in mercenaries::LINES {
                            let (key, fallback) = line.label();
                            lines.push((ui(key, fallback), DialogAction::Guild(line), true));
                        }
                    }
                    DialogPage::Staff(hired) => {
                        let own = roster.member(&vitals.name);
                        let is_master = own.is_some_and(|own| own.is_master());
                        let fortress_id = place.fortress().unwrap_or_default();
                        for (label, hire) in staff::lines(&tables, fortress_id, *hired, is_master) {
                            let is_open = hire.is_some();
                            lines.push((label, DialogAction::Hire(hire), is_open));
                        }
                    }
                    DialogPage::Cave(cave) => {
                        let fortress_id = place.fortress().unwrap_or_default();
                        let post = holders.battle_post(fortress_id, &roster, &vitals.name);
                        let may_open = post == Some(true);
                        for line in cave::lines(&tables, fortress_id, *cave, may_open) {
                            let action = match line.question {
                                Some(question) => DialogAction::Hire(Some((line.ask, question))),
                                None => DialogAction::Siege(line.ask),
                            };
                            lines.push((line.label, action, line.is_open));
                        }
                    }
                    DialogPage::Blessings => {
                        let fortress_id = place.fortress().unwrap_or_default();
                        for (label, buy) in blessing::lines(&tables, fortress_id) {
                            lines.push((label, DialogAction::Hire(Some(buy)), true));
                        }
                    }
                    DialogPage::Arena(round) => {
                        let line = ArenaLine::Register(*round);
                        let (key, fallback) = line.label();
                        lines.push((ui(key, fallback), DialogAction::Arena(line), true));
                    }
                }
                if !matches!(page, DialogPage::Menu(_)) {
                    lines.push((
                        ui("UIIT_STT_NPC_CHATTING_WND_TALKEND", "End conversation."),
                        DialogAction::EndConversation,
                        true,
                    ));
                }

                for (at, (label, action, is_open)) in lines.into_iter().enumerate() {
                    let enabled = is_open || !matches!(action, DialogAction::Teleport(_));
                    let color = match (is_open, enabled) {
                        (true, _) => OPTION_COLOR,
                        (false, true) => OPTION_DISABLED_COLOR,
                        (false, false) => SHUT_COLOR,
                    };
                    let mut line = content.spawn((
                        DialogLine { enabled, color },
                        action,
                        Button,
                        Hovered::default(),
                        Text::new(format!("{}. {label}", at + 1)),
                        font.clone(),
                        TextColor(color),
                        Node::default(),
                    ));
                    line.observe(on_dialog_line);
                }
            });
    });
}

/// The places a teleporter leads to, what that costs if it costs anything, and whether the way,
/// counted from 0 on, is open [F OpenVSRO, e404152d5: `CIF_NPCTalk::ShowTeleportList`].
fn destinations(
    links: &[TeleportLink],
    tables: &Tables,
    tax: i16,
    is_open: impl Fn(usize) -> bool,
) -> Vec<(String, DialogAction, bool)> {
    let line = |(way, link): (usize, &TeleportLink)| {
        let place = tables.teleport.info(link.destination).map_or_else(
            || format!("Teleporter {}", link.destination),
            |info| {
                let name = tables.text_names.name(&info.name_key);
                name.unwrap_or(&info.codename).to_owned()
            },
        );
        let (key, fallback) = if link.fee > 0 {
            ("UIIT_CTL_TELEPORT_RESULT", "Go to [%s]. [%d] gold")
        } else {
            ("UIIT_CTL_TELEPORT_FREE_RESULT", "Go to [%s].")
        };
        let sentence = tables.ui_strings.get_or(key, fallback);
        let fee = with_tax(link.fee, tax).to_string();
        let label = format_template(sentence, &[&place, &fee]);
        (
            label,
            DialogAction::Teleport(link.destination),
            is_open(way),
        )
    };
    links.iter().enumerate().map(line).collect()
}

/// The key of what the NPC says.
fn said(menu: &TalkMenu) -> &str {
    match menu {
        TalkMenu::Confirm { text }
        | TalkMenu::YesNo { text }
        | TalkMenu::List { text, .. }
        | TalkMenu::ListForItem { text, .. }
        | TalkMenu::Other { text, .. } => text,
    }
}

/// The answers to what the NPC says: the number of each, the key of its text and
/// what to show without one.
fn answers(menu: &TalkMenu) -> Vec<(u8, &str, &str)> {
    match menu {
        TalkMenu::Confirm { .. } => vec![(1, "UIIT_STT_CONFIRM", "Confirm")],
        TalkMenu::YesNo { .. } => {
            vec![(2, "UIIT_STT_YES", "Yes"), (3, "UIIT_STT_NO", "No")]
        }
        TalkMenu::List { entries, .. } | TalkMenu::ListForItem { entries, .. } => {
            let numbered = (TALK_FIRST_ENTRY..=u8::MAX).zip(entries);
            numbered
                .map(|(answer, key)| (answer, key.as_str(), key.as_str()))
                .collect()
        }
        TalkMenu::Other { .. } => Vec::new(),
    }
}

/// The title-band (X) button = "End conversation.".
fn on_close_button(
    _: On<Activate>,
    out: NetOut,
    ids: Query<&NetworkId>,
    mut state: ResMut<NpcDialogState>,
) {
    end_talk(&out, &ids, &mut state);
}

/// Hover tint for the interactive lines.
pub fn tint_dialog_lines(
    mut lines: Query<(&DialogLine, &Hovered, &mut TextColor), Changed<Hovered>>,
) {
    for (line, hovered, mut color) in lines.iter_mut() {
        if !line.enabled {
            continue;
        }
        color.0 = if hovered.get() {
            OPTION_HOVER_COLOR
        } else {
            line.color
        };
    }
}

/// Dispatch a clicked dialog line.
#[allow(clippy::too_many_arguments)]
fn on_dialog_line(
    activate: On<Activate>,
    mut lines: Query<(&DialogAction, &mut DialogLine, &mut TextColor)>,
    out: NetOut,
    ids: Query<&NetworkId>,
    mut state: ResMut<NpcDialogState>,
    mut store: MessageWriter<OpenStore>,
    mut storage: MessageWriter<OpenStorage>,
    mut guild: MessageWriter<GuildLine>,
    mut jobs: MessageWriter<JobLine>,
    mut academy: MessageWriter<FoundAcademy>,
    mut trade_info: MessageWriter<OpenTradeInfo>,
    mut gates: ResMut<GateUsers>,
    mut pending: ResMut<PendingPetition>,
    mut choose_arena: MessageWriter<ChooseArena>,
    mut choose_flag_war: MessageWriter<ChooseFlagWar>,
    mut return_point: MessageWriter<ChooseReturnPoint>,
) {
    let Ok((action, DialogLine { enabled: true, .. }, _)) = lines.get(activate.entity) else {
        return;
    };
    let Some(npc) = state.npc() else {
        return;
    };
    match action.clone() {
        DialogAction::Option(TalkOption::Talk) => {
            if let Ok(id) = ids.get(npc) {
                request_talk(&out, id.0, TALK);
            }
        }
        DialogAction::Option(TalkOption::Store) => {
            // A trader of goods names its prices to who asks for the trade, and its store opens
            // with the answer.
            if state.listed_offers().contains(&TRADE) {
                if let Ok(id) = ids.get(npc) {
                    request_talk(&out, id.0, TRADE);
                }
            } else {
                let bargains = None;
                store.write(OpenStore { npc, bargains });
            }
        }
        DialogAction::Option(TalkOption::Teleport) => {
            if let NpcDialogState::Open { page, .. } = &mut *state {
                *page = DialogPage::Teleport;
            }
        }
        DialogAction::Teleport(destination) => {
            if let Ok(id) = ids.get(npc) {
                out.send(TeleportRequest {
                    npc_unique_id: id.0,
                    kind: 2,
                    destination_id: Some(destination),
                    extra: None,
                });
                gates.way_chosen();
            }
        }
        // The original always says 0, as if there were one way at most.
        DialogAction::Way(number) => {
            if let Ok(id) = ids.get(npc) {
                end_talk(&out, &ids, &mut state);
                out.send(TeleportRequest {
                    npc_unique_id: id.0,
                    kind: 3,
                    destination_id: None,
                    extra: Some(number),
                });
            }
        }
        DialogAction::Option(TalkOption::Storage) => {
            storage.write(OpenStorage { npc });
        }
        DialogAction::Option(TalkOption::Consignment) => {
            if let Ok(id) = ids.get(npc) {
                request_talk(&out, id.0, CONSIGNMENT);
            }
        }
        DialogAction::Option(TalkOption::MagicOption) => {
            if let Ok(id) = ids.get(npc) {
                request_talk(&out, id.0, MAGIC_OPTION);
            }
        }
        DialogAction::Guild(line) => {
            guild.write(line);
        }
        DialogAction::Job(line) => {
            jobs.write(line);
        }
        DialogAction::Academy => {
            academy.write(FoundAcademy);
        }
        DialogAction::HonorRanking => {
            if let Ok(id) = ids.get(npc) {
                out.send(AcademyRankingRequest {
                    npc_unique_id: id.0,
                });
            }
        }
        DialogAction::TradeInfo => {
            trade_info.write(OpenTradeInfo);
        }
        DialogAction::Siege(ask) => {
            if let Ok(id) = ids.get(npc) {
                out.send(SiegeRequest { target: id.0, ask });
            }
        }
        DialogAction::Hire(Some((ask, lines))) => {
            if let Ok(id) = ids.get(npc) {
                let request = SiegeRequest { target: id.0, ask };
                pending.0 = Some(Question::Fortress { request, lines });
            }
        }
        DialogAction::Hire(None) => {}
        DialogAction::Blessings => {
            if let NpcDialogState::Open { page, .. } = &mut *state {
                *page = DialogPage::Blessings;
            }
        }
        DialogAction::ShrineWar => {
            if let Ok(id) = ids.get(npc) {
                out.send(ShrineWarRequest::Npc { unique_id: id.0 });
            }
        }
        DialogAction::ReturnPoint(line) => {
            if let Ok(id) = ids.get(npc) {
                return_point.write(ChooseReturnPoint { gate: id.0, line });
            }
        }
        DialogAction::Arena(ArenaLine::Explain(round)) => {
            if let NpcDialogState::Open { page, .. } = &mut *state {
                *page = DialogPage::Arena(round);
            }
        }
        DialogAction::Arena(ArenaLine::Register(round)) => {
            choose_arena.write(ChooseArena(round));
            end_talk(&out, &ids, &mut state);
        }
        DialogAction::Arena(ArenaLine::Cancel) => {
            out.send(ArenaRequest::Cancel);
            end_talk(&out, &ids, &mut state);
        }
        DialogAction::FlagWar(offer) => {
            choose_flag_war.write(ChooseFlagWar(offer));
            end_talk(&out, &ids, &mut state);
        }
        DialogAction::CallParty => {
            if let Ok(id) = ids.get(npc) {
                out.send(PartyCallListRequest {
                    npc_unique_id: id.0,
                });
            }
        }
        DialogAction::LeaveWorld => {
            if let Ok(id) = ids.get(npc) {
                out.send(WorldExitRequest {
                    npc_unique_id: id.0,
                });
            }
        }
        // The NPC takes one answer to what it says.
        DialogAction::Answer(answer) => {
            out.send(TalkMenuAnswer { answer });
            for (_, mut line, mut color) in &mut lines {
                line.enabled = false;
                color.0 = SHUT_COLOR;
            }
        }
        DialogAction::EndConversation => end_talk(&out, &ids, &mut state),
    }
}

/// Vanilla: a shop, a storage or the reward window swaps IN PLACE OF the dialog. The dialog
/// window is only hidden, never state-closed — those sessions live inside the
/// talk session and `close_*_with_dialog` would end them — so the dialog
/// reappears when the shop/storage closes back into the conversation.
pub fn hide_dialog_while_store_open(
    store: Res<crate::plugins::hud::store::model::StoreState>,
    storage: Res<crate::plugins::hud::storage::model::StorageState>,
    guild_storage: Res<crate::plugins::hud::guild_storage::model::GuildStorageState>,
    consignment: Res<crate::plugins::hud::consignment::model::Consignment>,
    grants: Query<(), With<crate::plugins::hud::alchemy::grant::GrantWindow>>,
    reward: Res<QuestRewardState>,
    withdrawal: Res<Withdrawal>,
    dialog: Res<NpcDialogState>,
    mut dialogs: Query<&mut Visibility, With<NpcDialogRoot>>,
) {
    // Hide the dialog only while the CURRENTLY-OPEN NPC's own shop/storage window
    // is up (it swaps in place of the dialog). A session left over from a
    // different NPC must never hide a freshly opened dialog (#217).
    let open_npc = dialog.npc();
    let hide = store
        .session
        .as_ref()
        .is_some_and(|s| open_npc == Some(s.npc))
        || storage
            .session
            .as_ref()
            .is_some_and(|s| open_npc == Some(s.npc))
        || guild_storage
            .session
            .as_ref()
            .is_some_and(|s| open_npc == Some(s.npc))
        || (consignment.npc.is_some() && consignment.npc == open_npc)
        || !grants.is_empty()
        || reward.quest.is_some()
        || withdrawal.is_in_talk();
    let wanted = if hide {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut visibility in dialogs.iter_mut() {
        visibility.set_if_neq(wanted);
    }
}

/// OnExit cleanup.
pub fn cleanup_npc_dialog(
    mut commands: Commands,
    windows: Query<Entity, With<NpcDialogRoot>>,
    mut state: ResMut<NpcDialogState>,
) {
    for entity in windows.iter() {
        commands.entity(entity).despawn();
    }
    *state = NpcDialogState::Closed;
}

#[cfg(test)]
mod test {
    use packets::agent::siege_request::SiegeDone;
    use sro_textdata::Table;

    use super::*;
    use packets::agent::barena::{ArenaGame, ArenaKind, ArenaOffer};

    use crate::assets::textdata::siegeplaces::FortressPlaces;
    use crate::assets::textdata::teleport::TeleportTable;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::community::guild::test::{member, record};
    use crate::plugins::hud::npc_dialog::arena::ArenaRound;
    use crate::plugins::hud::npc_dialog::blessing::test::blessed;
    use crate::plugins::hud::npc_dialog::taxes::NpcTax;
    use crate::plugins::hud::siege::test::hear;
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::textdata::ClientTeleport;
    use crate::util::region::{region_id, REGION_SIZE};

    /// Both frames now come from the data: the shell is `GDR_NPCWINDOW`'s
    /// `386x451` and the nested conversation frame is `GDR_NW_NPCTALK`'s
    /// `364x391` at `11,48`. The old +2 / -8 residual came from *deriving*
    /// the outer size (388x443) instead of reading it, so this test pins the
    /// authored numbers and the margins they imply — there is no residual.
    #[test]
    fn both_authored_frames_are_modelled_with_no_residual() {
        assert_eq!(OUTER_SIZE, (386.0, 451.0));
        assert_eq!(INNER_FRAME_RECT, (11.0, 48.0, 364.0, 391.0));
        assert_eq!((CONTENT_W, CONTENT_H), (364.0, 391.0));
        // margins the two rects imply: (left, top, right, bottom)
        let (x, y, w, h) = INNER_FRAME_RECT;
        assert_eq!(
            (x, y, OUTER_SIZE.0 - x - w, OUTER_SIZE.1 - y - h),
            (11.0, 48.0, 11.0, 12.0)
        );
        // the derivation this replaces, kept as the reason it was replaced
        assert_eq!(
            game_window::outer_size((CONTENT_W, CONTENT_H)),
            (388.0, 443.0)
        );
        assert_ne!(game_window::outer_size((CONTENT_W, CONTENT_H)), OUTER_SIZE);
    }

    /// The talkbox and the scrollbar clear the nested frame's 20 px border,
    /// which is why the frame can be drawn under them without covering them.
    #[test]
    fn the_talk_box_clears_the_nested_frames_border() {
        assert_eq!(INNER_FRAME_CORNER, 20.0);
        assert!(TALKBOX.0 >= INNER_FRAME_CORNER);
        assert!(TALKBOX.1 >= INNER_FRAME_CORNER);
    }

    /// `if_npctalk.txt` — `GDR_NT_TALKBOX` `23,23,302,343` and
    /// `GDR_NPCTALK_SCROLL` `336,27,16,320` are a matched pair
    /// (23 + 302 + 11 = 336), both inside the 364x391 frame.
    #[test]
    fn talk_box_and_scrollbar_match_if_npctalk_rects() {
        assert_eq!(TALKBOX, (23.0, 23.0, 302.0, 343.0));
        assert_eq!(SCROLL_RECT, (336.0, 27.0, 16.0, 320.0));
        assert_eq!(TALKBOX.0 + TALKBOX.2 + 11.0, SCROLL_RECT.0);
        assert!(SCROLL_RECT.0 + SCROLL_RECT.2 <= CONTENT_W);
        assert!(TALKBOX.1 + TALKBOX.3 <= CONTENT_H);
        assert!(SCROLL_RECT.1 + SCROLL_RECT.3 <= CONTENT_H);
    }

    /// The first entry of a list is the answer 5, and "Yes" is 2
    /// [F OpenVSRO, e404152d5].
    #[test]
    fn an_answer_has_the_number_the_server_knows_it_by() {
        let text = || "SN_TALK".to_owned();
        let entries = vec!["SN_A".to_owned(), "SN_B".to_owned()];
        let list = TalkMenu::List {
            text: text(),
            entries,
        };
        let numbers = |menu: &TalkMenu| answers(menu).iter().map(|a| a.0).collect::<Vec<_>>();
        assert_eq!(answers(&list), [(5, "SN_A", "SN_A"), (6, "SN_B", "SN_B")]);
        assert_eq!(numbers(&TalkMenu::YesNo { text: text() }), [2, 3]);
        assert_eq!(numbers(&TalkMenu::Confirm { text: text() }), [1]);
    }

    /// What the server hears when these of the `lines` of the NPC 7 are clicked, in this order.
    fn heard(
        page: DialogPage,
        offers: Vec<u8>,
        lines: &[DialogAction],
        clicks: &[usize],
    ) -> Vec<(u16, Vec<u8>)> {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.init_resource::<GateUsers>()
            .init_resource::<PendingPetition>()
            .add_message::<OpenStore>()
            .add_message::<OpenStorage>()
            .add_message::<GuildLine>()
            .add_message::<JobLine>()
            .add_message::<FoundAcademy>()
            .add_message::<OpenTradeInfo>()
            .add_message::<ChooseArena>()
            .add_message::<ChooseFlagWar>()
            .add_message::<ChooseReturnPoint>();
        let world = app.world_mut();
        let agent = world.spawn((connection, AgentConnection)).id();
        let npc = world.spawn(NetworkId(7)).id();
        world.insert_resource(NpcDialogState::Open { npc, page, offers });
        let lines = lines.iter().map(|action| {
            let enabled = DialogLine {
                enabled: true,
                color: OPTION_COLOR,
            };
            let line = (action.clone(), enabled, TextColor(OPTION_COLOR));
            world.spawn(line).observe(on_dialog_line).id()
        });
        let lines: Vec<Entity> = lines.collect();
        for &click in clicks {
            let entity = lines[click];
            world.trigger(Activate { entity });
        }
        let connection = world.get::<SilkroadConnection>(agent).unwrap();
        connection.queued()
    }

    /// The server would take a second click for the answer to what the NPC says
    /// next.
    #[test]
    fn what_the_npc_says_is_answered_once() {
        let text = "SN_TALK".to_owned();
        let menu = DialogPage::Menu(TalkMenu::Confirm { text });
        let lines = [2, 3].map(DialogAction::Answer);
        let heard = heard(menu, Vec::new(), &lines, &[0, 0, 1]);
        assert_eq!(heard, [(0x30D4, vec![2])]);
    }

    /// Without the talk about the trade it does not name its prices.
    #[test]
    fn the_store_of_a_trader_comes_with_the_talk_about_the_trade() {
        const STORE: u8 = 1;
        let line = [DialogAction::Option(TalkOption::Store)];
        let hears = |offers| heard(DialogPage::Options, offers, &line, &[0]);
        let talk = (0x7046, vec![7, 0, 0, 0, TRADE]);
        assert_eq!(hears(vec![STORE, TRADE]).last(), Some(&talk));
        assert!(hears(vec![STORE]).is_empty());
    }

    /// Only the NPC that trades between the towns tells it, and above the lines to click.
    #[test]
    fn a_trader_reads_how_many_safe_trades_it_began() {
        let mut app = hud_app();
        let npc = app.world_mut().spawn(NetworkId(7)).id();
        app.insert_resource(SelectedEntity(Some(npc)));
        let mut notes = |offers| {
            let world = app.world_mut();
            world.resource_mut::<OwnTrade>().safe_trades = Some((3, 8));
            world.insert_resource(NpcDialogState::Open {
                npc,
                page: DialogPage::Options,
                offers,
            });
            app.update();
            let world = app.world_mut();
            let mut notes = world.query_filtered::<&Text, With<SafeTradesNote>>();
            let notes = notes.iter(world).map(|text| text.0.clone());
            notes.collect::<Vec<String>>()
        };
        assert_eq!(notes(vec![TRADE]), ["Safe trades [3]/[8]"]);
        assert!(notes(vec![TALK]).is_empty());
    }

    /// The lines to click, and what they read.
    fn lines(app: &mut App) -> (Vec<Entity>, Vec<String>) {
        let world = app.world_mut();
        let mut boxes = world.query_filtered::<&Children, With<NpcSpeechScroll>>();
        let mut texts = world.query_filtered::<&Text, With<DialogLine>>();
        let children = boxes.single(world).expect("one window").iter();
        let lines =
            children.filter_map(|line| Some((line, texts.get(world, line).ok()?.0.clone())));
        lines.unzip()
    }

    /// The manager of the Battle Arena tells the rules of a round first.
    #[test]
    fn the_manager_of_the_arena_leads_to_the_round_that_is_open() {
        let mut app = hud_app();
        let npc = app.world_mut().spawn(NetworkId(7)).id();
        let games = ArenaGame::Score.bit();
        let kind = ArenaKind::Random;
        app.insert_resource(SelectedEntity(Some(npc)))
            .insert_resource(ArenaManager(Some(ArenaOffer::Open { kind, games })))
            .insert_resource(NpcDialogState::Open {
                npc,
                page: DialogPage::Options,
                offers: Vec::new(),
            });
        let mut click_first = || {
            app.update();
            let (entities, words) = lines(&mut app);
            let entity = entities[0];
            app.world_mut().trigger(Activate { entity });
            words[0].clone()
        };
        assert_eq!(click_first(), "1. Random matching Arena");
        assert_eq!(click_first(), "1. Arena Registration");
        let world = app.world_mut();
        assert_eq!(world.resource::<NpcDialogState>().npc(), None);
        let mut chosen = world.resource_mut::<Messages<ChooseArena>>();
        let round = ArenaRound { kind, games };
        assert_eq!(chosen.drain().collect::<Vec<_>>(), [ChooseArena(round)]);
    }

    /// The gate of a town keeps the return point, and that of the Thief Town leads there.
    #[test]
    fn a_gate_has_the_lines_of_its_options_about_the_return_point() {
        for (option, line, label) in [
            (0x07, ReturnPointLine::Keep, "1. Set your return point here"),
            (
                0x09,
                ReturnPointLine::GoThere,
                "1. Teleport to return point.",
            ),
        ] {
            let mut app = hud_app();
            let npc = app.world_mut().spawn(NetworkId(7)).id();
            app.insert_resource(SelectedEntity(Some(npc)))
                .insert_resource(NpcDialogState::Open {
                    npc,
                    page: DialogPage::Options,
                    offers: vec![option],
                });
            app.update();
            let (entities, words) = lines(&mut app);
            assert_eq!(words[0], label);
            let entity = entities[0];
            app.world_mut().trigger(Activate { entity });
            let mut chosen = app
                .world_mut()
                .resource_mut::<Messages<ChooseReturnPoint>>();
            let choice = ChooseReturnPoint { gate: 7, line };
            assert_eq!(chosen.drain().collect::<Vec<_>>(), [choice]);
        }
    }

    #[test]
    fn who_has_registered_for_the_arena_takes_that_back() {
        let line = ArenaLine::of(&ArenaManager(Some(ArenaOffer::Registered)));
        let line = [DialogAction::Arena(line.unwrap())];
        let heard = heard(DialogPage::Options, Vec::new(), &line, &[0]);
        assert_eq!(heard[0], (0x74D3, vec![2]));
    }

    /// The same line of the same NPC, before and after.
    #[test]
    fn who_wants_to_capture_the_flag_registers_and_takes_that_back() {
        let mut app = hud_app();
        let npc = app.world_mut().spawn(NetworkId(7)).id();
        app.insert_resource(SelectedEntity(Some(npc)));
        for (offer, line) in [
            (FlagWarOffer::Register, "1. Sign up for Capture the Flag"),
            (FlagWarOffer::Withdraw, "1. Sign off from Capture the Flag"),
        ] {
            app.insert_resource(FlagWarHost(Some(offer)))
                .insert_resource(NpcDialogState::Open {
                    npc,
                    page: DialogPage::Options,
                    offers: Vec::new(),
                });
            app.update();
            let (entities, words) = lines(&mut app);
            assert_eq!(words, [line, "2. End conversation."]);
            let entity = entities[0];
            let world = app.world_mut();
            world.trigger(Activate { entity });
            assert_eq!(world.resource::<NpcDialogState>().npc(), None);
            let mut chosen = world.resource_mut::<Messages<ChooseFlagWar>>();
            assert_eq!(chosen.drain().collect::<Vec<_>>(), [ChooseFlagWar(offer)]);
        }
    }

    #[test]
    fn a_guild_that_owes_nothing_has_no_line_to_take_it() {
        let mut app = hud_app();
        let npc = app.world_mut().spawn(NetworkId(7)).id();
        app.world_mut().insert_resource(SelectedEntity(Some(npc)));
        let mut listed = |gold| {
            app.world_mut().insert_resource(NpcDialogState::Open {
                npc,
                page: DialogPage::Reward(gold),
                offers: Vec::new(),
            });
            app.update();
            lines(&mut app).1
        };
        let take = "1. Collect this week's outcome";
        assert_eq!(listed(1_234), [take, "2. End conversation."]);
        assert_eq!(listed(0), ["1. End conversation."]);
    }

    /// The places are lines of the window the NPC talks in, and one of them asks the
    /// server for the way there.
    #[test]
    fn a_teleporter_lists_where_it_leads() {
        let teleporter = |id, name, owner| {
            format!("1\t{id}\t{name}\t{owner}\tSN_ZONE\t25000\t0\t0\t0\t0\t0\t0\t1\n")
        };
        let teleporters = [
            teleporter(1, "GATE_CH", 2094),
            teleporter(3, "GATE_WC", 2095),
            teleporter(8, "GATE_TD", 2197),
        ];
        let link = |to, fee| format!("1\t1\t{to}\t{fee}\t0\t0\t0\t2{}\n", "\t0".repeat(15));
        let links = [link(3, 5000), link(8, 0)].concat();
        let table = TeleportTable::parse(&teleporters.concat(), &links, "").expect("rows");

        let mut app = hud_app();
        let (connection, _peer) = SilkroadConnection::loopback();
        let world = app.world_mut();
        world.resource_mut::<Tables>().teleport = ClientTeleport::from_table(table);
        let agent = world.spawn((connection, AgentConnection)).id();
        let npc = world.spawn((NetworkId(7), CharacterRef(2094))).id();
        world.insert_resource(SelectedEntity(Some(npc)));
        world.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        });
        app.update();
        let (options, texts) = lines(&mut app);
        assert_eq!(texts, ["1. Select teleport area", "2. End conversation."]);

        app.world_mut().trigger(Activate { entity: options[0] });
        app.update();
        let (_, texts) = lines(&mut app);
        let expected = [
            "1. Go to [GATE_WC]. [5000] gold",
            "2. Go to [GATE_TD].",
            "3. End conversation.",
        ];
        assert_eq!(texts, expected);

        app.insert_resource(NpcTax(Some((1, 10))));
        app.update();
        let (places, texts) = lines(&mut app);
        assert_eq!(texts[0], "1. Go to [GATE_WC]. [5500] gold");
        assert_eq!(texts[1..], expected[1..]);

        app.world_mut().trigger(Activate { entity: places[1] });
        let connection = app.world().get::<SilkroadConnection>(agent).unwrap();
        let there = (0x705A_u16, vec![7_u8, 0, 0, 0, 2, 8, 0, 0, 0]);
        assert!(connection.queued().contains(&there));
    }

    /// The official of a fortress lists the applications, and the line asks him for them.
    ///
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The NPC and the kind 6.
    #[test]
    fn the_official_of_a_fortress_is_asked_for_its_applications() {
        let mut app = hud_app();
        let (connection, _peer) = SilkroadConnection::loopback();
        let world = app.world_mut();
        let agent = world.spawn((connection, AgentConnection)).id();
        let npc = world.spawn(NetworkId(7)).id();
        world.insert_resource(SelectedEntity(Some(npc)));
        let (page, offers) = (DialogPage::Options, vec![FORTRESS_OFFICIAL]);
        world.insert_resource(NpcDialogState::Open { npc, page, offers });
        app.update();
        let (options, texts) = lines(&mut app);
        let line = format!("1. {}", FORTRESS_APPLICATION.1);
        assert_eq!(texts, [line, "2. End conversation.".to_owned()]);

        app.world_mut().trigger(Activate { entity: options[0] });
        let connection = app.world().get::<SilkroadConnection>(agent).unwrap();
        assert_eq!(connection.queued(), [(0x705E, vec![7, 0, 0, 0, 6])]);
    }

    /// The player in the fortress of Jangan with an NPC of it, whose number is 7.
    fn in_a_fortress() -> (App, Entity) {
        let mut app = hud_app();
        let at = Vec3::new(-168.5, 0.0, 98.5) * REGION_SIZE;
        let world = app.world_mut();
        world.spawn((Player, Transform::from_translation(at)));
        let mut tables = world.resource_mut::<Tables>();
        tables.fortress_places = FortressPlaces::default().with_region(region_id(168, 98), 1);
        let cave = Table::parse("1\t1\t61\t2\t600000\t3000\t");
        tables.fortress_caves = cave.expect("a row of the file");
        world.resource_mut::<GuildRoster>().data = Some(record());
        let npc = world.spawn(NetworkId(7)).id();
        world.insert_resource(SelectedEntity(Some(npc)));
        (app, npc)
    }

    /// The lines of an NPC with this option in the fortress of Jangan, while others hold it and
    /// while the player's guild does, and what this one of the latter sends.
    fn asked_in_a_fortress(option: u8, line: usize) -> ([Vec<String>; 2], Vec<(u16, Vec<u8>)>) {
        let (mut app, npc) = in_a_fortress();
        let (connection, _peer) = SilkroadConnection::loopback();
        let agent = app.world_mut().spawn((connection, AgentConnection)).id();
        let mut offered = |holder: &str| {
            app.insert_resource(FortressHolders::with(1, holder, "Master"));
            let (page, offers) = (DialogPage::Options, vec![option]);
            app.insert_resource(NpcDialogState::Open { npc, page, offers });
            app.update();
            lines(&mut app)
        };
        let (_, to_others) = offered("Others");
        let (options, to_own) = offered(&record().name);
        let entity = options[line];
        app.world_mut().trigger(Activate { entity });
        let connection = app.world().get::<SilkroadConnection>(agent).unwrap();
        ([to_others, to_own], connection.queued())
    }

    /// The guild that holds the fortress in which the manager stands gets to its taxes, to who
    /// works there, to its greeting, to its points and to its cave. Line 4 opens a page of its own
    /// ([`a_blessing_is_asked_for_by_its_price`]).
    ///
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The NPC, the kind 0, 3, 5,
    /// 25, 27 or 29 and the fortress.
    #[test]
    fn the_manager_of_a_fortress_is_asked_for_what_he_does() {
        for (line, kind) in [(0, 0), (1, 3), (2, 5), (4, 25), (5, 27), (6, 29)] {
            let ([to_others, to_own], asked) = asked_in_a_fortress(FORTRESS_MANAGER, line);
            assert_eq!(to_others, ["1. End conversation."]);
            let own = [
                "1. Tax management",
                "2. Employing fortress NPC",
                "3. Jobs for Fortress War",
                "4. Fortress War Blessing Buff",
                "5. About Guild",
                "6. GP Usage History",
                "7. Cave of Discipline (fortress dungeon)",
                "8. End conversation.",
            ];
            assert_eq!(to_own, own);
            assert_eq!(asked, [(0x705E, vec![7, 0, 0, 0, kind, 1, 0, 0, 0])]);
        }
    }

    /// The master of the guild that holds the fortress of Jangan talks to its manager.
    fn at_the_manager() -> App {
        let (mut app, npc) = in_a_fortress();
        let mut guild = record();
        guild.members = vec![member("Master", true)];
        app.insert_resource(FortressHolders::with(1, &guild.name, "Master"));
        app.world_mut().resource_mut::<GuildRoster>().data = Some(guild);
        app.world_mut().resource_mut::<PlayerVitals>().name = "Master".to_owned();
        let (page, offers) = (DialogPage::Options, vec![FORTRESS_MANAGER]);
        app.insert_resource(NpcDialogState::Open { npc, page, offers });
        app
    }

    /// The master opens the cave at once, and is asked for the price before he goes in.
    ///
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The NPC, the kind 30 and
    /// the fortress.
    #[test]
    fn a_cave_is_opened_at_once_and_its_price_is_asked_for() {
        let mut app = at_the_manager();
        let (connection, _server) = SilkroadConnection::loopback();
        let agent = app.world_mut().spawn((connection, AgentConnection)).id();
        let is_shut = SiegeDone::Cave {
            created: 1,
            open: 0,
            counter: None,
            entry: 0,
        };
        hear(&mut app, is_shut);
        let (options, texts) = lines(&mut app);
        let page = [
            "1. Make a Cave of Discipline (fortress dungeon)",
            "2. Go into the Cave of Discipline (fortress dungeon) (0/30)",
            "3. End conversation.",
        ];
        assert_eq!(texts, page);
        app.world_mut().trigger(Activate { entity: options[0] });
        let connection = app.world().get::<SilkroadConnection>(agent).unwrap();
        assert_eq!(
            connection.queued(),
            [(0x705E, vec![7, 0, 0, 0, 30, 1, 0, 0, 0])]
        );

        hear(&mut app, SiegeDone::CaveOpened);
        let (options, _) = lines(&mut app);
        app.world_mut().trigger(Activate { entity: options[1] });
        let asked = app.world_mut().resource_mut::<PendingPetition>().0.take();
        let Some(Question::Fortress { request, lines }) = asked else {
            panic!("the way in asks first");
        };
        let ask = SiegeAsk::EnterCave { fortress_id: 1 };
        assert_eq!(request, SiegeRequest { target: 7, ask });
        let price = "It costs [600,000] gold and [3000] GP.";
        assert_eq!(lines[1], price);
    }

    /// The player is asked for its price first, and who has got it is back at the options.
    ///
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The fortress and the number
    /// of the blessing.
    #[test]
    fn a_blessing_is_asked_for_by_its_price() {
        let mut app = at_the_manager();
        blessed(&mut app.world_mut().resource_mut::<Tables>());
        app.update();
        let (options, offered) = lines(&mut app);
        app.world_mut().trigger(Activate { entity: options[3] });
        app.update();
        let (options, sold) = lines(&mut app);
        let line = "1. Wisdom (700,000 gold, 1800 GP)";
        assert_eq!(sold, [line, "2. End conversation."]);
        app.world_mut().trigger(Activate { entity: options[0] });
        let asked = app.world_mut().resource_mut::<PendingPetition>().0.take();
        let Some(Question::Fortress { request, .. }) = asked else {
            panic!("a blessing asks first");
        };
        let ask = SiegeAsk::BuyBlessing {
            fortress_id: 1,
            blessing: 2,
        };
        assert_eq!(request, SiegeRequest { target: 7, ask });

        hear(&mut app, SiegeDone::BlessingBought);
        assert_eq!(lines(&mut app).1, offered);
    }

    /// The teleporter in a cave takes out whoever is in it, of whatever guild.
    ///
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The NPC, the kind 32 and
    /// the fortress.
    #[test]
    fn the_teleporter_in_a_cave_takes_everybody_out() {
        let ([to_others, to_own], asked) = asked_in_a_fortress(CAVE_EXIT, 0);
        let exit = "1. Exit Fortress Instance Dungeon";
        assert_eq!(to_own, [exit, "2. End conversation."]);
        assert_eq!(to_others, to_own);
        assert_eq!(asked, [(0x705E, vec![7, 0, 0, 0, 32, 1, 0, 0, 0])]);
    }

    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The NPC.
    #[test]
    fn the_npcs_in_the_forgotten_world_call_a_party_in_and_take_everybody_out() {
        for (option, line, opcode) in [
            (PARTY_CALL, "1. Summon Party member", 0x7519),
            (WORLD_EXIT, "1. Exit Dungeon", 0x751D),
        ] {
            let ([_, texts], asked) = asked_in_a_fortress(option, 0);
            assert_eq!(texts, [line, "2. End conversation."]);
            assert_eq!(asked, [(opcode, vec![7, 0, 0, 0])]);
        }
    }

    /// The answer of who works in the fortress opens the page of who can be hired. A line asks
    /// the master first, and that of somebody who works there does nothing.
    #[test]
    fn the_master_is_asked_before_he_hires_somebody() {
        let mut app = at_the_manager();
        let mut press = |done| {
            hear(&mut app, done);
            let (options, texts) = lines(&mut app);
            let aide = "1. Employing combat assistant ([30,000] Gold, [3000]GP)";
            assert_eq!(texts, [aide, "2. End conversation."]);
            app.world_mut().trigger(Activate { entity: options[0] });
            app.world_mut().resource_mut::<PendingPetition>().0.take()
        };
        let asked = press(SiegeDone::Helpers { hired: 0 });
        let Some(Question::Fortress { request, lines }) = asked else {
            panic!("a line asks first");
        };
        let (fortress_id, hired) = (1, 1);
        let ask = SiegeAsk::HireHelpers { fortress_id, hired };
        assert_eq!(request, SiegeRequest { target: 7, ask });
        assert_eq!(lines[0], "Hire [Combat Assistant]?");
        assert!(press(SiegeDone::HelpersHired { hired: 1 }).is_none());
    }

    /// The guild that holds the fortress in which the aide stands gets to its structures.
    ///
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The NPC, the kind 24 and
    /// the fortress.
    #[test]
    fn the_aide_of_a_fortress_is_asked_for_its_structures() {
        let ([to_others, to_own], asked) = asked_in_a_fortress(FORTRESS_AIDE, 0);
        assert_eq!(to_others, ["1. End conversation."]);
        assert_eq!(to_own, ["1. Structure management", "2. End conversation."]);
        assert_eq!(asked, [(0x705E, vec![7, 0, 0, 0, 24, 1, 0, 0, 0])]);
    }

    /// So do its smith and its trainer, for what they make.
    ///
    /// Witness: OpenVSRO alone, `[F OpenVSRO, e404152d5]`; no capture. The NPC, the kind 13 or
    /// 17 and the fortress.
    #[test]
    fn the_smith_and_the_trainer_of_a_fortress_are_asked_for_what_they_make() {
        for (option, line, kind) in [
            (FORTRESS_SMITH, "1. Item production", 13),
            (FORTRESS_TRAINER, "1. Training", 17),
        ] {
            let ([to_others, to_own], asked) = asked_in_a_fortress(option, 0);
            assert_eq!(to_others, ["1. End conversation."]);
            assert_eq!(to_own, [line, "2. End conversation."]);
            assert_eq!(asked, [(0x705E, vec![7, 0, 0, 0, kind, 1, 0, 0, 0])]);
        }
    }
}
