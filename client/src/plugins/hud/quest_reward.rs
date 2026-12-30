//! Quest reward picker (`quest_re.2dt`, root `CNIFQuestReward` id 188).
//!
//! Idea: this window is **4th-gen only** — there is no classic counterpart, and
//! in particular `resinfo/ifquestreward.txt` is NOT this window: it is a paper
//! scroll with a PML body and an Abandon button, no slots at all
//! (`docs/re/ui/quest-reward-window.md` §3, which corrects
//! `docs/re/systems/quest.md:127,205`). So everything here comes from
//! `res_ui/quest_re.2dt` (48 entries, `4 + 48*976 = 46852` B): the shared
//! renderer places and paints its parts, and this file gives those it knows by
//! their ids something to say or to do.
//!
//! The finding that shapes the code is that **choose-one vs receive-all is a
//! DATA mode, not a UI variant**: `refqusetreward.txt` has 678 quests give every
//! listed item and 17 the one that the player picks. Where a quest has items for
//! both countries, the player sees those of its own [F OpenVSRO, e404152d5].
//!
//! The grid **over-provisions**: 20 slots for a candidate pool that maxes out
//! at 14 rows in this corpus, which is why nothing here scrolls.
//!
//! Above the slots the NPC says its last word on the quest, and below that stand
//! the four `CNIFGoldSlot` rows: experience, gold, skill experience and skill
//! points, whatever of it there is [F OpenVSRO, e404152d5].
//!
//! The server opens the window (0x3514). Only a quest that lets the player choose
//! goes on to the confirm step, `corfim.2dt`, a separate root.
//!
//! The window takes the place of the NPC's, and shows no part that has nothing to
//! show [F OpenVSRO, e404152d5].
//!
//! Not built, deliberately: the id-40 scroll (nothing to scroll past 20 slots).
//! The words of the NPC are cut where they do not fit. Not drawn yet: the lattice
//! under the slots.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::Overflow;
use bevy::ui_widgets::{Activate, Button};
use packets::agent::quest::{QuestRewardOffer, QuestRewardRequest, QuestRewardResponse};
use sro_layout::tree::{Art, LayoutDoc};

use crate::assets::textdata::questreward::{QuestRewardItem, QuestRewardValue};
use crate::assets::twodt::TwoDtAsset;
use crate::assets::FontAssets;
use crate::net::out::NetOut;
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::game_window::{
    anchor_of, outer_size, spawn_blacksquare, spawn_game_window,
};
use crate::plugins::hud::layout::{rect_of, spawn_node};
use crate::plugins::hud::npc_dialog::model::{end_talk, NpcDialogState};
use crate::plugins::hud::npc_dialog::ui::{NpcDialogRoot, OUTER_SIZE as DIALOG_SIZE};
use crate::plugins::hud::quest_reward_confirm::QuestRewardConfirmState;
use crate::plugins::hud::scale::hud_scale;
use crate::plugins::hud::skill_window::model::SkillTreeRace;
use crate::plugins::hud::slot::StackCount;
use crate::plugins::net::entities::NetworkId;
use crate::plugins::textdata::Tables;

/// Authored root rect `554,195,425,456`. The chrome shell derives its outer
/// size from the content, and the authored `int_window_` interior
/// (`566,237,401,402`) reproduces the width exactly — 401 — so the content
/// size is that interior, and the derived outer height lands 2px under the
/// authored 456.
const CONTENT_SIZE: (f32, f32) = (401.0, 402.0);
/// Where the window sits without an NPC's to take the place of, as in the preview:
/// the authored x 554 on a 1024-wide canvas leaves 45px to the right edge
/// (1024 - 554 - 425); the top is the authored 195.
const ANCHOR_RIGHT_TOP: (f32, f32) = (45.0, 195.0);

const LAYOUT: &str = "media://res_ui/quest_re.2dt";
/// The words of the NPC.
const SPEECH: i32 = 96;
/// The first of the four `CNIFGoldSlot` rows, and the name and the amount in it.
const FIRST_PAY_ROW: i32 = 99;
const PAY_NAME: i32 = 44;
const PAY_AMOUNT: i32 = 50;
/// The part with the pay rows, and the one with the slots under it.
const PAY_PART: i32 = 121;
const ITEM_PART: i32 = 120;
/// How far the slots move up when no pay rows stand above them.
const ITEMS_UP: i32 = 61;
const FIRST_SLOT: i32 = 301;
const LAST_SLOT: i32 = 320;
const REWARD_BUTTON: i32 = 38;

/// Slot backdrop + selection ring: the 2dt authors no slot art and has no
/// colour key, so both are openroad conventions (the picker needs the chosen
/// slot to be distinguishable, and per the doc's WCAG note not by colour
/// alone — hence a ring, not just a tint).
const SLOT_BG: Color = Color::srgba(0.0, 0.0, 0.0, 0.55);
const SELECTED_RING: Color = Color::srgb_u8(255, 226, 123);

#[derive(Component)]
pub struct QuestRewardWindow;
/// A reward slot with its index into the quest's reward rows.
#[derive(Component)]
pub struct QuestRewardSlot(pub usize);

/// Open quest and, in pick-one mode, the chosen candidate.
#[derive(Resource, Default)]
pub struct QuestRewardState {
    pub quest: Option<u32>,
    /// The key of what the NPC says.
    pub text: String,
    /// What the player gets, or chooses from.
    pub items: Vec<QuestRewardItem>,
    pub selected: Option<usize>,
}

/// What a quest pays, in the order of the original: the key of each name, its
/// English and the amount [F OpenVSRO, e404152d5].
pub fn pay(value: QuestRewardValue) -> Vec<(&'static str, &'static str, u64)> {
    let mut rows = vec![
        ("UIIT_STT_QUESTREWARD_EXP", "EXP", value.exp),
        ("UIIT_STT_QUESTREWARD_GOLD", "Gold", value.gold),
        ("UIIT_STT_QUESTREWARD_SPEXP", "SP EXP", value.skill_exp),
        ("UIIT_STT_QUESTREWARD_SP", "SP", value.skill_points.into()),
        ("UIIT_STT_QUESTREWARD_AP", "AP", value.shrine_points.into()),
    ];
    rows.retain(|(_, _, amount)| *amount > 0);
    rows
}

/// 0x3514: the NPC has the reward of a quest ready.
fn on_reward_offer(
    mut offers: MessageReader<QuestRewardOffer>,
    dialog: Res<NpcDialogState>,
    tables: Res<Tables>,
    race: Res<SkillTreeRace>,
    mut state: ResMut<QuestRewardState>,
) {
    for offer in offers.read() {
        if dialog.npc().is_some() {
            *state = QuestRewardState {
                quest: Some(offer.quest),
                text: offer.text.clone(),
                items: tables.quest_items(offer.quest, race.country()),
                selected: None,
            };
        }
    }
}

/// 0xB515: the server did not give the reward.
fn on_reward_answer(
    mut answers: MessageReader<QuestRewardResponse>,
    mut refusals: MessageWriter<Refusal>,
) {
    for answer in answers.read() {
        if let QuestRewardResponse::Refused { code } = answer {
            refusals.write(Refusal::QuestReward(u16::from(*code)));
        }
    }
}

/// The reward is offered in a talk, and gone when that ends.
fn close_reward_with_dialog(
    dialog: Res<NpcDialogState>,
    mut state: ResMut<QuestRewardState>,
    mut confirm: ResMut<QuestRewardConfirmState>,
) {
    if dialog.is_changed() && dialog.npc().is_none() && state.quest.is_some() {
        *state = QuestRewardState::default();
        confirm.open = false;
    }
}

/// Asks the server for the reward, with the item the player chose where there are
/// some to choose from, and ends the talk like the original
/// [F OpenVSRO, e404152d5].
pub fn accept(
    out: &NetOut,
    ids: &Query<&NetworkId>,
    tables: &Tables,
    state: &mut QuestRewardState,
    dialog: &mut NpcDialogState,
) {
    let QuestRewardState {
        quest,
        items,
        selected,
        ..
    } = std::mem::take(state);
    let Some(quest) = quest else {
        return;
    };
    let item = selected.and_then(|index| items.get(index));
    let chosen = item
        .and_then(|item| tables.item_index.id(&item.codename))
        .and_then(|id| u32::try_from(id).ok());
    out.send(QuestRewardRequest {
        quest,
        chosen: chosen.into_iter().collect(),
    });
    end_talk(out, ids, dialog);
}

/// Spawn/despawn the window to match [`QuestRewardState`].
#[allow(clippy::too_many_arguments)]
pub fn sync_quest_reward_window(
    state: Res<QuestRewardState>,
    tables: Res<Tables>,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    files: Res<Assets<TwoDtAsset>>,
    mut file: Local<Option<Handle<TwoDtAsset>>>,
    cameras: Query<Entity, With<Camera2d>>,
    windows: Query<(Entity, &Node), With<QuestRewardWindow>>,
    dialogs: Query<&Node, With<NpcDialogRoot>>,
    mut commands: Commands,
) {
    if !state.is_changed() && !files.is_changed() {
        return;
    }
    let mut anchor = None;
    for (window, node) in &windows {
        anchor = anchor_of(node);
        commands.entity(window).despawn();
    }
    let (Some(quest), Some(camera)) = (state.quest, cameras.iter().next()) else {
        return;
    };
    let ui_strings = &tables.ui_strings;
    let s = hud_scale();
    // Corner on corner with the NPC's window, and both hang from their right edges.
    let wider = (outer_size(CONTENT_SIZE).0 - DIALOG_SIZE.0) * s;
    let npc_window = || {
        let (right, top) = dialogs.iter().find_map(anchor_of)?;
        Some((right - wider, top))
    };
    let anchor = anchor.or_else(npc_window).unwrap_or(ANCHOR_RIGHT_TOP);
    let window = spawn_game_window(
        &mut commands,
        &asset_server,
        &fonts,
        camera,
        ui_strings.get_or("UIIT_STT_QUEST", "Quest"),
        CONTENT_SIZE,
        anchor,
        s,
    );
    commands.entity(window.root).insert(QuestRewardWindow);
    commands.entity(window.expect_close_button()).observe(
        |_: On<Activate>,
         out: NetOut,
         ids: Query<&NetworkId>,
         mut dialog: ResMut<NpcDialogState>,
         mut state: ResMut<QuestRewardState>| {
            *state = QuestRewardState::default();
            end_talk(&out, &ids, &mut dialog);
        },
    );

    let file = file.get_or_insert_with(|| asset_server.load(LAYOUT));
    let Some(file) = files.get(&*file) else {
        return;
    };
    let mut layout = match LayoutDoc::from_2dt(LAYOUT, file) {
        Ok(layout) => layout,
        Err(error) => {
            error!("{LAYOUT}: {error}");
            return;
        }
    };

    let rewards = &tables.quest_rewards;
    let items = &state.items;
    let paid = rewards.values(quest).map(pay).unwrap_or_default();
    let parts = &mut layout.windows[0].root[0].children;
    parts.retain(|part| match part.id {
        PAY_PART => !paid.is_empty(),
        ITEM_PART => !items.is_empty(),
        _ => true,
    });
    if paid.is_empty() {
        for part in parts.iter_mut().filter(|part| part.id == ITEM_PART) {
            part.rect.y -= ITEMS_UP;
        }
    }
    let speech = tables.speech_text.get(&state.text).unwrap_or(&state.text);
    let picked = state.selected.filter(|_| rewards.choose_one(quest));
    let font = TextFont::from(fonts.nine.clone());

    // The file counts from the corner of the window, not from its content.
    let mut open = vec![(window.root, &layout.windows[0].root[0])];
    while let Some((parent, outer)) = open.pop() {
        let row = usize::try_from(outer.id - FIRST_PAY_ROW).ok();
        let row = row.and_then(|row| paid.get(row));
        for part in &outer.children {
            // The renderer draws whole frames, which these two families are not.
            match &part.art {
                Art::Frame { prefix } if prefix.ends_with("com_blacksquare_") => {
                    commands.entity(parent).with_children(|parent| {
                        spawn_blacksquare(parent, &asset_server, rect_of(part), s);
                    });
                    continue;
                }
                Art::Frame { .. } if part.class != "CNIFFrame" => continue,
                _ => {}
            }
            let (entity, text) = spawn_node(
                &mut commands,
                &asset_server,
                ui_strings,
                &font,
                part,
                parent,
                s,
            );
            open.push((entity, part));

            let words = match part.id {
                SPEECH => Some(speech.replace("\\n", "\n")),
                PAY_NAME => {
                    row.map(|(key, fallback, _)| ui_strings.get_or(key, fallback).to_string())
                }
                PAY_AMOUNT => row.map(|(_, _, amount)| amount.to_string()),
                _ => None,
            };
            if let (Some(text), Some(words)) = (text, words) {
                commands.entity(text).insert(Text::new(words));
            }

            let mut entity = commands.entity(entity);
            match part.id {
                SPEECH => {
                    entity
                        .entry::<Node>()
                        .and_modify(|mut node| node.overflow = Overflow::clip());
                }
                REWARD_BUTTON => {
                    entity
                        .insert((Button, Hovered::default(), Pickable::default()))
                        .observe(on_reward_activate);
                }
                FIRST_SLOT..=LAST_SLOT => {
                    let index = (part.id - FIRST_SLOT) as usize;
                    entity
                        .insert((
                            QuestRewardSlot(index),
                            Button,
                            Hovered::default(),
                            Pickable::default(),
                            BackgroundColor(SLOT_BG),
                        ))
                        .observe(on_slot_activate);
                    if picked == Some(index) {
                        entity.insert(Outline::new(Val::Px(2.0), Val::ZERO, SELECTED_RING));
                    }
                    let item = items.get(index);
                    let row = item
                        .and_then(|item| tables.item_index.id(&item.codename))
                        .and_then(|id| tables.item_data.get(&id));
                    if let Some(icon) = row.and_then(|row| row.icon_path()) {
                        entity.insert(ImageNode {
                            image: asset_server.load(icon),
                            image_mode: NodeImageMode::Stretch,
                            ..default()
                        });
                    }
                    let pieces = item.and_then(|item| u16::try_from(item.count).ok());
                    entity.with_child(StackCount::pieces(row, pieces));
                }
                _ => {}
            }
        }
    }
}

/// Clicking a slot picks it — but only in pick-one mode. In receive-all mode
/// every listed item is granted, so a "selection" would be meaningless.
fn on_slot_activate(
    activate: On<Activate>,
    slots: Query<&QuestRewardSlot>,
    tables: Res<Tables>,
    mut state: ResMut<QuestRewardState>,
) {
    let Ok(QuestRewardSlot(index)) = slots.get(activate.entity) else {
        return;
    };
    let Some(quest) = state.quest else {
        return;
    };
    if !tables.quest_rewards.choose_one(quest) || *index >= state.items.len() {
        return;
    }
    state.selected = Some(*index);
}

/// Accept the reward. After a choice the original asks "Will you take this
/// reward?" first (`corfim.2dt`, its own root id 189 and its own module, #663).
/// The picker's state is left untouched so Cancel can come back to it with the
/// selection intact.
fn on_reward_activate(
    _: On<Activate>,
    out: NetOut,
    ids: Query<&NetworkId>,
    tables: Res<Tables>,
    mut state: ResMut<QuestRewardState>,
    mut dialog: ResMut<NpcDialogState>,
    mut confirm: ResMut<QuestRewardConfirmState>,
) {
    let choice = state
        .quest
        .is_some_and(|q| tables.quest_rewards.choose_one(q));
    if !choice {
        accept(&out, &ids, &tables, &mut state, &mut dialog);
    } else if state.selected.is_some() {
        confirm.open = true;
    }
}

pub fn cleanup_quest_reward_window(
    mut commands: Commands,
    windows: Query<Entity, With<QuestRewardWindow>>,
    mut state: ResMut<QuestRewardState>,
) {
    for window in windows.iter() {
        commands.entity(window).despawn();
    }
    *state = QuestRewardState::default();
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::plugins::cursor::interactions::entity_select::SelectedEntity;
    use crate::plugins::hud::npc_dialog::model::DialogPage;
    use crate::plugins::hud::window_smoke::hud_app;

    #[test]
    fn a_quest_names_only_what_it_pays() {
        let value = QuestRewardValue {
            gold: 1000,
            exp: 2752,
            shrine_points: 100,
            ..default()
        };
        let rows = [
            ("UIIT_STT_QUESTREWARD_EXP", "EXP", 2752),
            ("UIIT_STT_QUESTREWARD_GOLD", "Gold", 1000),
            ("UIIT_STT_QUESTREWARD_AP", "AP", 100),
        ];
        assert_eq!(pay(value), rows);
    }

    #[test]
    fn taking_a_reward_asks_for_it_and_ends_the_talk() {
        let (connection, _peer) = SilkroadConnection::loopback();
        let mut app = App::new();
        app.init_resource::<Tables>()
            .init_resource::<QuestRewardConfirmState>();
        let world = app.world_mut();
        let agent = world.spawn((connection, AgentConnection)).id();
        let npc = world.spawn(NetworkId(7)).id();
        world.insert_resource(NpcDialogState::Open {
            npc,
            page: DialogPage::Options,
            offers: Vec::new(),
        });
        world.insert_resource(QuestRewardState {
            quest: Some(5),
            ..default()
        });
        let button = world.spawn_empty().observe(on_reward_activate).id();
        world.trigger(Activate { entity: button });

        let connection = world.get::<SilkroadConnection>(agent).unwrap();
        let sent = [
            (0x7515_u16, vec![5_u8, 0, 0, 0, 0]),
            (0x704B, vec![7, 0, 0, 0]),
        ];
        assert_eq!(connection.queued(), sent);
        assert_eq!(*world.resource::<NpcDialogState>(), NpcDialogState::Closed);
        assert_eq!(world.resource::<QuestRewardState>().quest, None);
    }

    /// The left edge of a window, counted from the right of the screen, its upper
    /// edge and its height among the others.
    fn place<Root: Component>(app: &mut App) -> (f32, f32, i32) {
        let world = app.world_mut();
        let mut roots = world.query_filtered::<(&Node, &GlobalZIndex), With<Root>>();
        let (node, z) = roots.single(world).unwrap();
        let (right, top) = anchor_of(node).unwrap();
        let Val::Px(width) = node.width else {
            panic!("{:?}", node.width);
        };
        (right + width, top, z.0)
    }

    #[test]
    fn the_reward_takes_the_place_of_the_npcs_window() {
        let mut app = hud_app();
        let npc = app.world_mut().spawn(NetworkId(7)).id();
        app.insert_resource(SelectedEntity(Some(npc)))
            .insert_resource(NpcDialogState::Open {
                npc,
                page: DialogPage::Options,
                offers: Vec::new(),
            });
        app.update();
        app.world_mut().resource_mut::<QuestRewardState>().quest = Some(5);
        app.update();
        let npc_window = place::<NpcDialogRoot>(&mut app);
        assert_eq!(place::<QuestRewardWindow>(&mut app), npc_window);

        // Drawn anew, it stays where the player moved it.
        let world = app.world_mut();
        let mut roots = world.query_filtered::<&mut Node, With<QuestRewardWindow>>();
        roots.single_mut(world).unwrap().top = Val::ZERO;
        world.resource_mut::<QuestRewardState>().set_changed();
        app.update();
        assert_eq!(place::<QuestRewardWindow>(&mut app).1, 0.0);
    }

    /// The content width is the authored `int_window_` interior, which is how
    /// the derived outer size reproduces the authored root width of 425.
    #[test]
    fn the_content_size_reproduces_the_authored_root_width() {
        use crate::plugins::hud::game_window::outer_size;
        assert_eq!(CONTENT_SIZE.0, 401.0, "int_window_ 566,237,401,402");
        assert_eq!(outer_size(CONTENT_SIZE).0, 425.0, "authored root width");
        // the height lands 2px under the authored 456 — stated, not hidden
        assert_eq!(outer_size(CONTENT_SIZE).1, 454.0);
    }
}

/// Self-registration for the quest reward picker (#345) (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct QuestRewardPlugin;

impl Plugin for QuestRewardPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        use super::quest_reward_confirm::{
            cleanup_quest_reward_confirm, sync_quest_reward_confirm,
        };

        app.init_resource::<QuestRewardState>()
            .init_resource::<QuestRewardConfirmState>()
            .add_systems(
                OnExit(SceneState::GameWorld),
                (cleanup_quest_reward_window, cleanup_quest_reward_confirm),
            )
            .add_systems(
                Update,
                (on_reward_offer, on_reward_answer, close_reward_with_dialog)
                    .run_if(in_state(SceneState::GameWorld)),
            )
            // the live world plus the offline preview scene
            .add_systems(
                Update,
                (sync_quest_reward_window, sync_quest_reward_confirm).run_if(
                    in_state(SceneState::GameWorld).or_else(in_state(SceneState::UiTesting)),
                ),
            );
    }
}
