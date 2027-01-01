//! The vanilla MagicStateBoard: buff/debuff icons with remaining-time
//! gauges, sitting immediately right of the player mini info.
//!
//! Idea: the board stands at the place of `ginterface.txt` (the mini info ends at x 216).
//! Its icons are 20x20, each over a 20x4 time gauge
//! (`icon/stateodd/s_stateodd_time_gauge.ddj`, the blue draining bar), and stand in rows of
//! eight, as many as it takes: first the blessings, then the curses. That is what the
//! original does [F OpenVSRO, e404152d5], and not the two rows of nine that
//! `ifmagicstateboard.txt` has. Ours (`hud.buff_time`): the time left as a short number under
//! each gauge, for which the rows stand further apart; and a row ends before the target window. Buff icons
//! are the buff skill's own icon (skilldata col 61); debuff icons come from
//! the `icon/StateOdd/` status set. The board rebuilds when the buff/debuff
//! set changes and the gauges and numbers track their timers every frame.
//!
//! Sources today are the player's [`ActiveBuffs`] component, the
//! [`Stunned`]/[`Frozen`] status components, its [`AcademyPoints`], what its
//! items set for a time ([`ItemEffects`]), what the [`Missions`] of the server
//! give and its [`WorldWaits`] — item-granted buffs have no item-use pipeline yet.
//!
//! Two visuals here are openroad conventions with no counterpart in the data:
//! the `GlobalZIndex` (the resinfo grammar has no z-order key) and the slot /
//! gauge-track background fills (the tree authors no background controls).

mod question;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui::UiTargetCamera;

use packets::agent::prelude::{
    ActionCommand, Ailment, BadStatus, LinkInstance, ObjectActionRequest,
};
use sro_textdata::media_path;
use sro_ui::fit::FitText;
use sro_ui::screen::UiScreen;

use self::question::Question;
use crate::assets::resinfo::interface_text::font_index_px;
use crate::assets::textdata::skilldata::SkillDataRow;
use crate::assets::FontAssets;
use crate::features::forgotten_world::wait::{self, WorldWaits};
use crate::features::missions::Missions;
use crate::net::out::NetOut;
use crate::plugins::config::ClientConfig;
use crate::plugins::hud::academy::points as academy;
use crate::plugins::hud::consignment::model::Consignment;
use crate::plugins::hud::consignment::ui::icon;
use crate::plugins::hud::gauge::{gauge_art_node, gauge_crop_node, gauge_fill_width};
use crate::plugins::hud::layer;
use crate::plugins::hud::scale::{hud_scale, text_px};
use crate::plugins::hud::target_menu::TARGET_FRAME_W;
use crate::plugins::net::academy::savings::{AcademyPoints, PointsFrom};
use crate::plugins::net::entities::EntityAilments;
use crate::plugins::net::item_effects::ItemEffects;
use crate::plugins::net::job::{OwnTrade, BARGAIN_WAIT};
use crate::plugins::net::own_ailments::OwnAilments;
use crate::plugins::player::Player;
use crate::plugins::skills::status::{self, ActiveBuffs, Frozen, Stunned};
use crate::plugins::textdata::Tables;

/// Board anchor in vanilla window units, straight from the registry:
/// `GDR_MAGICSTATEBOARD` `Rect="220,10,160,40"` (`ginterface.txt:407`, ID 22).
/// The `160,40` is a stale editor bound rather than the size — the tree's own
/// content bbox is 188×51. Do not hand-tune x: a previous 208 here was
/// justified by a transparent tail on the mini-info frame crop that the pixel
/// data does not show (#344).
const BOARD_POS: (f32, f32) = (220.0, 10.0);
const SLOT: f32 = 20.0;
const GAUGE_H: f32 = 4.0;
/// How many icons a row has at most, how far they stand apart, and how much further down than their row
/// the curses do [F OpenVSRO, e404152d5].
const COLUMNS: usize = 8;
const CELL: Vec2 = vec2(23.0, 27.0);
const CURSE_GAP: f32 = 2.0;
/// The height of the number under a gauge, and its font, that of the numbers on the player's
/// gauges (`GDR_PMI_TXT_HP` in `ifplayerminiinfo.txt`).
const TIME_H: f32 = 10.0;
const TIME_FONT_INDEX: usize = 1;

const GAUGE_DDJ: &str = "media://icon/stateodd/s_stateodd_time_gauge.ddj";
const STUN_ICON: &str = "media://icon/stateodd/s_stun_icon.ddj";
const FREEZE_ICON: &str = "media://icon/stateodd/s_freeze_icon.ddj";
/// [F OpenVSRO, e404152d5]
const SAFE_TRADE_ICON: &str = "media://icon/etc/icon_safetrade_progress.ddj";
/// [F OpenVSRO, e404152d5]
const BARGAIN_WAIT_ICON: &str = "media://icon/etc/icon_trade_timer.ddj";
/// [F OpenVSRO, e404152d5]
const MISSION_ICON: &str = "media://icon/item/etc/etc_japan_event_giftbox.ddj";

#[derive(Component)]
pub struct MagicStateBoardRoot;

/// The number under a gauge: how long the effect still lasts.
#[derive(Component)]
pub struct TimeLeft(GaugeSource);

/// What a gauge's fill tracks; looked up per frame.
#[derive(Component, Clone, PartialEq)]
pub enum GaugeSource {
    /// A buff, identified by its skilleffect codename.
    Buff(String),
    Stunned,
    Frozen,
    /// A server-reported ailment (0x3057), with its time from 0x30D2.
    Ailment(Ailment),
    /// The safe trade of the player (0x34D5), which has no end of its own.
    SafeTrade,
    /// The time in which the player buys no bargain goods (0x320C).
    BargainWait,
    /// The ticket for better terms of the consignment (0x3530).
    ConsignmentTicket,
    /// Points of the player's academy.
    Academy(PointsFrom),
    /// What an item sets for a time (0x325F), by the item.
    ItemEffect(u32),
    /// What a mission of the whole server gives for a time (0x34F2), by its number.
    MissionReward(u32),
    /// The wait until the player may go into other worlds of this group (0x320C).
    WorldWait(u32),
}

/// A hoverable board icon (feeds the skill tooltip; buffs also cancel on
/// right-click).
#[derive(Component)]
pub struct BuffIcon(pub GaugeSource);

/// On an icon of an effect that is not the player's: who has it.
#[derive(Component, Clone, Copy, PartialEq)]
pub struct Bearer {
    pub body: Entity,
    /// How long an effect still lasts is told of the player's own pets alone (0x3206).
    pub is_own_pet: bool,
}

/// The state the current board children were built for.
#[derive(Default, PartialEq)]
pub struct BoardSignature {
    buffs: Vec<(String, Option<String>)>,
    stunned: bool,
    frozen: bool,
    /// The local player's 0x3057 bad-status mask — the live, server-owned
    /// ailment source, as against the two skilldata-inferred flags above.
    ailments: u32,
    safe_trade: bool,
    bargain_wait: bool,
    /// By its item.
    consignment_ticket: Option<u32>,
    academy: Vec<PointsFrom>,
    /// By their items, those that run.
    item_effects: Vec<u32>,
    /// By their numbers, those that run.
    mission_rewards: Vec<u32>,
    /// By the groups of the worlds, those that run.
    world_waits: Vec<u32>,
    /// Whether the numbers stand under the gauges.
    times: bool,
    columns: usize,
}

/// How many icons of a row stand left of the target window, which is in the middle of a screen
/// `width` pixels of the original wide. **Ours**: the original lets that window cover the last ones.
fn columns(width: f32) -> usize {
    let room = (width - TARGET_FRAME_W) / 2.0 - BOARD_POS.0;
    (((room + CELL.x - SLOT) / CELL.x) as usize).clamp(1, COLUMNS)
}

/// Where the icons of the blessings and of the curses stand, in pixels of the original. The curses
/// begin under the rows of the blessings, of which there is always one.
fn places(
    blessings: usize,
    curses: usize,
    columns: usize,
    times: bool,
) -> impl Iterator<Item = Vec2> {
    let row_height = CELL.y + if times { TIME_H } else { 0.0 };
    let place = move |nth: usize, top: f32| {
        let (column, row) = (nth % columns, nth / columns);
        vec2(column as f32 * CELL.x, row as f32 * row_height + top)
    };
    let rows = blessings.max(1).div_ceil(columns);
    let under = rows as f32 * row_height + CURSE_GAP;
    let blessings = (0..blessings).map(move |nth| place(nth, 0.0));
    blessings.chain((0..curses).map(move |nth| place(nth, under)))
}

/// `seconds` in the largest unit that is full, so that it fits under an icon: `45s`, `12m`, `3h`.
fn short_time(seconds: f32) -> String {
    let seconds = seconds.ceil() as u32;
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        3600..86_400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}

pub fn cleanup_magic_state_board(
    mut commands: Commands,
    roots: Query<Entity, With<MagicStateBoardRoot>>,
) {
    for root in roots.iter() {
        commands.entity(root).despawn();
    }
}

/// The icon of a server-owned ailment, on this board and in the target window.
pub fn ailment_icon(ailment: Ailment) -> String {
    media_path(&format!("icon/stateodd/{}.ddj", ailment.icon_name()))
}

/// Spawn/rebuild the board when the player's buff/debuff set changes.
pub fn update_magic_state_board(
    buffs: Query<&ActiveBuffs, With<Player>>,
    stunned: Query<(), (With<Stunned>, With<Player>)>,
    frozen: Query<(), (With<Frozen>, With<Player>)>,
    ailing: Query<&EntityAilments, With<Player>>,
    (trade, consignment, points, tables, effects, missions, waits, time): (
        Res<OwnTrade>,
        Res<Consignment>,
        Res<AcademyPoints>,
        Res<Tables>,
        Res<ItemEffects>,
        Res<Missions>,
        Res<WorldWaits>,
        Res<Time>,
    ),
    roots: Query<Entity, With<MagicStateBoardRoot>>,
    cam_query: Query<Entity, With<Camera2d>>,
    (asset_server, fonts): (Res<AssetServer>, Res<FontAssets>),
    config: Option<Res<ClientConfig>>,
    screen: UiScreen,
    mut signature: Local<BoardSignature>,
    mut commands: Commands,
) {
    let s = hud_scale();
    let current = BoardSignature {
        buffs: buffs
            .single()
            .map(|active| {
                active
                    .0
                    .iter()
                    .map(|buff| (buff.codename.clone(), buff.icon.clone()))
                    .collect()
            })
            .unwrap_or_default(),
        stunned: !stunned.is_empty(),
        frozen: !frozen.is_empty(),
        ailments: ailing.single().map(|a| a.0 .0).unwrap_or(0),
        safe_trade: trade.is_safe,
        bargain_wait: trade.bargain_wait(time.elapsed()).is_some(),
        consignment_ticket: consignment.ticket.map(|ticket| ticket.ref_id),
        academy: points.0.iter().map(|points| points.from).collect(),
        item_effects: effects.running(time.elapsed()).collect(),
        mission_rewards: missions.running(time.elapsed()).collect(),
        world_waits: waits.running(time.elapsed()).collect(),
        times: config.is_none_or(|config| config.hud.buff_time),
        columns: screen.size().map_or(COLUMNS, |size| columns(size.x / s)),
    };
    let root = roots.single().ok();
    if root.is_some() && *signature == current {
        return;
    }

    let root = match root {
        Some(root) => root,
        None => {
            let Ok(camera) = cam_query.single() else {
                return;
            };
            commands
                .spawn((
                    MagicStateBoardRoot,
                    Name::from("Magic State Board"),
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(BOARD_POS.0 * s),
                        top: Val::Px(BOARD_POS.1 * s),
                        ..default()
                    },
                    layer::STANDING,
                    Pickable::IGNORE,
                    UiTargetCamera(camera),
                ))
                .id()
        }
    };

    let mut slots: Vec<(Option<String>, GaugeSource)> = Vec::new();
    for (codename, icon) in &current.buffs {
        slots.push((icon.clone(), GaugeSource::Buff(codename.clone())));
    }
    if current.safe_trade {
        slots.push((Some(SAFE_TRADE_ICON.into()), GaugeSource::SafeTrade));
    }
    if current.bargain_wait {
        slots.push((Some(BARGAIN_WAIT_ICON.into()), GaugeSource::BargainWait));
    }
    if let Some(ref_id) = current.consignment_ticket {
        slots.push((icon(&tables, ref_id), GaugeSource::ConsignmentTicket));
    }
    for &from in &current.academy {
        let icon = Some(academy::icon(from).into());
        slots.push((icon, GaugeSource::Academy(from)));
    }
    for &item in &current.item_effects {
        slots.push((icon(&tables, item), GaugeSource::ItemEffect(item)));
    }
    for &number in &current.mission_rewards {
        let icon = Some(MISSION_ICON.into());
        slots.push((icon, GaugeSource::MissionReward(number)));
    }
    for &group in &current.world_waits {
        slots.push((wait::icon(&tables, group), GaugeSource::WorldWait(group)));
    }
    let blessings = slots.len();
    if current.stunned {
        slots.push((Some(STUN_ICON.into()), GaugeSource::Stunned));
    }
    if current.frozen {
        slots.push((Some(FREEZE_ICON.into()), GaugeSource::Frozen));
    }
    for ailment in BadStatus(current.ailments).ailments() {
        slots.push((Some(ailment_icon(ailment)), GaugeSource::Ailment(ailment)));
    }
    let curses = slots.len() - blessings;
    let places = places(blessings, curses, current.columns, current.times);

    commands
        .entity(root)
        .despawn_related::<Children>()
        .with_children(|board| {
            for (Vec2 { x, y }, (icon, source)) in places.zip(slots) {
                // the icon is hoverable (skill tooltip with remaining time)
                // and, for buffs, right-clickable to cancel
                let mut slot = board.spawn((
                    BuffIcon(source.clone()),
                    Hovered::default(),
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(x * s),
                        top: Val::Px(y * s),
                        width: Val::Px(SLOT * s),
                        height: Val::Px(SLOT * s),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)),
                ));
                slot.observe(on_buff_press);
                if source == GaugeSource::Academy(PointsFrom::Savings) {
                    slot.observe(academy::on_savings_press);
                }
                if let Some(icon) = icon {
                    slot.insert(ImageNode {
                        image: asset_server.load(icon),
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    });
                }
                if current.times {
                    // as wide as its icon, so that two numbers never touch
                    let field = Node {
                        position_type: PositionType::Absolute,
                        left: px(x * s),
                        top: px((y + SLOT + GAUGE_H) * s),
                        width: px(SLOT * s),
                        justify_content: JustifyContent::Center,
                        ..default()
                    };
                    let number = (
                        TimeLeft(source.clone()),
                        Text::default(),
                        FitText::default(),
                        TextFont {
                            font: fonts.two.clone().into(),
                            font_size: FontSize::Px(text_px(font_index_px(TIME_FONT_INDEX), s)),
                            ..default()
                        },
                        LineHeight::Px(TIME_H * s),
                        TextLayout::new(Justify::Center, LineBreak::NoWrap),
                        TextShadow {
                            offset: Vec2::splat(s),
                            color: Color::BLACK,
                        },
                        Pickable::IGNORE,
                    );
                    board.spawn((field, Pickable::IGNORE, children![number]));
                }
                // the time gauge: dark track under the icon, blue fill
                // whose width tracks the remaining fraction
                board
                    .spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(x * s),
                            top: Val::Px((y + SLOT) * s),
                            width: Val::Px(SLOT * s),
                            height: Val::Px(GAUGE_H * s),
                            // The track clipped nothing before: the fill was
                            // the art node itself, so it shrank the bitmap
                            // instead of cropping it (#630).
                            overflow: Overflow::clip(),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.02, 0.02, 0.06, 0.9)),
                        Pickable::IGNORE,
                    ))
                    .with_children(|track| {
                        track
                            .spawn((
                                source,
                                gauge_crop_node(gauge_fill_width(1.0, SLOT * s), GAUGE_H * s),
                                Pickable::IGNORE,
                            ))
                            .with_children(|crop| {
                                crop.spawn((
                                    gauge_art_node(SLOT * s, GAUGE_H * s),
                                    ImageNode {
                                        image: asset_server.load(GAUGE_DDJ),
                                        image_mode: NodeImageMode::Stretch,
                                        ..default()
                                    },
                                    Pickable::IGNORE,
                                ));
                            });
                    });
            }
        });
    *signature = current;
}

/// The right button on the icon of a buff ends it (the curse row ignores it: debuffs can't be
/// clicked away). Its icon and aura go when the server says so (0xB072): one that refuses keeps
/// the buff running, and the board shows what runs. Where combat is simulated here, the buff
/// ends here.
fn on_buff_press(
    mut press: On<PointerPress>,
    icons: Query<&BuffIcon>,
    mut buffs: Query<&mut ActiveBuffs, With<Player>>,
    local: Option<Res<crate::plugins::skills::LocalCombat>>,
    tables: Res<Tables>,
    (mut question, out): (ResMut<Question>, NetOut),
    mut commands: Commands,
) {
    if press.button != PointerButton::Secondary {
        return;
    }
    let Ok(BuffIcon(GaugeSource::Buff(codename))) = icons.get(press.entity) else {
        return;
    };
    press.propagate(false);
    let Ok(mut active) = buffs.single_mut() else {
        return;
    };
    if local.is_some() {
        status::cancel_buff(&mut active, codename, &mut commands);
        return;
    }
    let buff = active.0.iter().find(|buff| buff.codename == *codename);
    let Some((skill, instance)) = buff.and_then(|buff| Some((buff.skill_id?, buff.instance_id)))
    else {
        return;
    };
    let row = tables.skill_data.get(&(skill as i32));
    match row.map_or(Ending::Never, ending) {
        Ending::Buff => {
            out.send(end_request(skill, None));
        }
        Ending::Link => {
            out.send(end_request(skill, instance));
        }
        Ending::Asked => {
            question.0.get_or_insert(skill);
        }
        Ending::Never => {}
    }
}

/// How the player can end a buff `[F OpenVSRO, e404152d5]`.
#[derive(Debug, PartialEq)]
enum Ending {
    Buff,
    /// By its instance too (`'lnks'`).
    Link,
    /// After a question: the buff would go on through a death (`'cbuf'`).
    Asked,
    /// Not at all (`'nbuf'`).
    Never,
}

fn ending(skill: &SkillDataRow) -> Ending {
    let has = |key| skill.param(key).is_some();
    match (has("nbuf"), has("lnks"), has("cbuf")) {
        (true, false, _) => Ending::Never,
        (_, _, true) => Ending::Asked,
        (_, true, false) => Ending::Link,
        (false, false, false) => Ending::Buff,
    }
}

/// The request to end the buff cast from `skill`; that for a link names its `instance`.
fn end_request(skill: u32, instance: Option<u32>) -> ObjectActionRequest {
    ObjectActionRequest::Execute(ActionCommand::CancelBuff {
        ref_skill_id: skill,
        instance: LinkInstance(instance),
    })
}

/// Track the gauge fills and the numbers against their timers every frame.
pub fn update_state_gauges(
    buffs: Query<&ActiveBuffs, With<Player>>,
    stunned: Query<&Stunned, With<Player>>,
    frozen: Query<&Frozen, With<Player>>,
    (consignment, trade): (Res<Consignment>, Res<OwnTrade>),
    points: Res<AcademyPoints>,
    ailments: Res<OwnAilments>,
    (effects, missions, waits): (Res<ItemEffects>, Res<Missions>, Res<WorldWaits>),
    time: Res<Time>,
    mut gauges: Query<(&GaugeSource, &mut Node)>,
    mut times: Query<(&TimeLeft, &mut Text)>,
) {
    let now = time.elapsed();
    // the part of its time that an effect has left, and the seconds, if it ends by itself
    let left = |source: &GaugeSource| -> Option<(f32, Option<f32>)> {
        let of_timer = |timer: &Timer| (timer.fraction_remaining(), Some(timer.remaining_secs()));
        match source {
            GaugeSource::Buff(codename) => {
                let mut buffs = buffs.single().ok()?.0.iter();
                let buff = buffs.find(|buff| &buff.codename == codename)?;
                Some((buff.timer.fraction_remaining(), buff.seconds_left()))
            }
            GaugeSource::Stunned => stunned.single().ok().map(|s| of_timer(&s.0)),
            GaugeSource::Frozen => frozen.single().ok().map(|f| of_timer(&f.0)),
            GaugeSource::ConsignmentTicket => consignment
                .ticket
                .map(|ticket| (ticket.fraction(), Some(ticket.left() as f32))),
            GaugeSource::BargainWait => trade.bargain_wait(now).map(|left| {
                (
                    left.div_duration_f32(BARGAIN_WAIT),
                    Some(left.as_secs_f32()),
                )
            }),
            GaugeSource::Academy(from) => points
                .get(*from)
                .map(|points| (points.part_left(now), Some(points.left(now).as_secs_f32()))),
            GaugeSource::Ailment(ailment) => ailments.get(*ailment).map(|ailment| {
                (
                    ailment.part_left(now),
                    Some(ailment.left(now).as_secs_f32()),
                )
            }),
            GaugeSource::ItemEffect(item) => effects
                .get(*item)
                .map(|effect| (effect.part_left(now), Some(effect.left(now).as_secs_f32()))),
            GaugeSource::MissionReward(number) => missions
                .reward(*number)
                .map(|reward| (reward.part_left(now), Some(reward.left(now).as_secs_f32()))),
            GaugeSource::WorldWait(group) => waits
                .get(*group)
                .map(|wait| (wait.part_left(now), Some(wait.left(now).as_secs_f32()))),
            // Empty rather than full: a permanently-full bar would read as
            // "just applied, forever".
            GaugeSource::SafeTrade => None,
        }
    };
    for (source, mut node) in gauges.iter_mut() {
        let fraction = left(source).map_or(0.0, |(fraction, _)| fraction);
        // Drives the crop node (`gauge_crop_node`), never the art node.
        let width = gauge_fill_width(fraction, SLOT * hud_scale());
        if node.width != width {
            node.width = width;
        }
    }
    for (TimeLeft(source), mut text) in &mut times {
        let seconds = left(source).and_then(|(_, seconds)| seconds);
        let told = seconds.map(short_time).unwrap_or_default();
        if text.0 != told {
            text.0 = told;
        }
    }
}

#[cfg(test)]
mod test {
    use bevy::camera::NormalizedRenderTarget;
    use bevy::picking::backend::HitData;
    use bevy::picking::events::Pointer;
    use bevy::picking::pointer::{Location, PointerId};
    use bevy::ui_widgets::Activate;
    use bytes::Bytes;
    use packets::agent::consignment::consignment_terms::COMMON;

    use super::*;
    use crate::assets::textdata::test_row;
    use crate::net::connection::{AgentConnection, SilkroadConnection};
    use crate::net::out::queued;
    use crate::plugins::hud::consignment::model::Ticket;
    use crate::plugins::hud::message_box::testing::{box_app, control, file_comes};
    use crate::plugins::hud::store::for_good::{NO, SECTION, SHOWN, YES};
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::skills::status::BuffInstance;
    use crate::plugins::textdata::ClientSkillData;

    /// The registry entry is the only anchor this board has: it is absent from
    /// the 10-entry `wndpos` list (`docs/formats/wndpos.md:16-25`), so the
    /// player cannot move it and `220,10` is not a default but *the* position.
    /// Three modules in this lane have drifted by hand-tuning a constant whose
    /// own doc comment states the data value (#344), so pin it.
    #[test]
    fn the_anchor_is_the_registry_rect() {
        // GDR_MAGICSTATEBOARD, ID 22: Rect="220,10,160,40" (ginterface.txt:407)
        assert_eq!(BOARD_POS, (220.0, 10.0));
    }

    /// The ninth of a kind begins a row, and the curses go down with the rows of the blessings.
    /// Without a blessing they stand where they do with one.
    #[test]
    fn a_full_row_goes_on_in_the_next() {
        let at = |blessings, curses, times| Vec::from_iter(places(blessings, curses, 8, times));
        let nine = at(9, 9, false);
        assert_eq!(
            nine[7..10],
            [vec2(161.0, 0.0), vec2(0.0, 27.0), vec2(0.0, 56.0)]
        );
        assert_eq!(nine[17], vec2(0.0, 83.0));
        assert_eq!(at(8, 1, false)[8], vec2(0.0, 29.0));
        assert_eq!(at(0, 1, false), [vec2(0.0, 29.0)]);
        assert_eq!(at(9, 1, true)[8..], [vec2(0.0, 37.0), vec2(0.0, 76.0)]);
    }

    /// At 960 the eighth icon would be under the target window, at 800 the fourth.
    #[test]
    fn a_row_ends_before_the_target_window() {
        assert_eq!([800.0, 960.0, 1024.0, 1920.0].map(columns), [3, 7, 8, 8]);
        for width in [800.0, 960.0, 1024.0] {
            let last = places(columns(width), 0, columns(width), true).last();
            let right = BOARD_POS.0 + last.unwrap().x + SLOT;
            assert!(right <= (width - TARGET_FRAME_W) / 2.0, "{width}");
        }
        let seven = Vec::from_iter(places(8, 0, 7, false));
        assert_eq!(seven[7], vec2(0.0, 27.0));
    }

    #[test]
    fn a_time_is_told_in_its_largest_unit() {
        let told = [0.0, 44.2, 60.0, 779.0, 3600.0, 256_516.0].map(short_time);
        assert_eq!(told, ["0s", "45s", "1m", "12m", "1h", "2d"]);
    }

    /// Through the whole HUD: ten buffs, of which one ends only when the server says so.
    #[test]
    fn ten_buffs_are_all_on_the_board_and_tell_their_time() {
        let mut app = hud_app();
        let buff = |nth: usize| BuffInstance {
            codename: format!("BUFF_{nth}"),
            timer: Timer::from_seconds(750.0, TimerMode::Once),
            loop_effects: Vec::new(),
            icon: None,
            instance_id: None,
            skill_id: None,
            partner: None,
        };
        let mut buffs = Vec::from_iter((0..10).map(buff));
        buffs[9].timer = Timer::from_seconds(status::PERMANENT_BUFF_SECS, TimerMode::Once);
        let world = app.world_mut();
        let mut players = world.query_filtered::<Entity, With<Player>>();
        let player = players.iter(world).next();
        let player = player.unwrap_or_else(|| world.spawn(Player).id());
        world.entity_mut(player).insert(ActiveBuffs(buffs));
        app.update();
        app.update();
        let world = app.world_mut();
        let mut times = world.query::<(&TimeLeft, &Text)>();
        let told = times.iter(world).map(|(_, text)| text.0.as_str());
        let mut told = Vec::from_iter(told);
        told.sort();
        let mut expected = vec!["12m"; 10];
        expected[0] = "";
        assert_eq!(told, expected);

        world.resource_mut::<ClientConfig>().hud.buff_time = false;
        app.update();
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&TimeLeft>().iter(world).count(), 0);
        assert_eq!(world.query::<&BuffIcon>().iter(world).count(), 10);
    }

    /// Through the whole HUD.
    #[test]
    fn a_ticket_for_the_consignment_has_a_place_on_the_board() {
        let mut app = hud_app();
        let mut on_the_board = |ticket: Option<Ticket>| {
            app.world_mut().resource_mut::<Consignment>().ticket = ticket;
            app.update();
            app.update();
            let mut icons = app.world_mut().query::<&BuffIcon>();
            let mut icons = icons.iter(app.world());
            icons.any(|icon| icon.0 == GaugeSource::ConsignmentTicket)
        };
        let ticket = Ticket {
            ref_id: 35582,
            ends: u32::MAX,
            runs: 1,
            terms: COMMON,
        };
        assert!(!on_the_board(None));
        assert!(on_the_board(Some(ticket)));
        assert!(!on_the_board(None));
    }

    /// Through the whole HUD.
    #[test]
    fn the_wait_for_bargain_goods_has_a_place_on_the_board() {
        let mut app = hud_app();
        let mut on_the_board = |barred_until| {
            app.world_mut().resource_mut::<OwnTrade>().barred_until = barred_until;
            app.update();
            app.update();
            let mut icons = app.world_mut().query::<&BuffIcon>();
            let mut icons = icons.iter(app.world());
            icons.any(|icon| icon.0 == GaugeSource::BargainWait)
        };
        assert!(!on_the_board(std::time::Duration::ZERO));
        assert!(on_the_board(BARGAIN_WAIT));
        assert!(!on_the_board(std::time::Duration::ZERO));
    }

    /// Through the whole HUD: a scroll of experience that runs for an hour.
    #[test]
    fn what_an_item_sets_for_a_time_has_a_place_on_the_board() {
        use std::time::Duration;

        const SCROLL: u32 = 24169;
        let mut app = hud_app();
        let mut on_the_board = |running: bool| {
            let mut effects = ItemEffects::default();
            if running {
                let hour = Duration::from_secs(3600);
                effects.begin(SCROLL, hour, hour, Duration::ZERO);
            }
            *app.world_mut().resource_mut::<ItemEffects>() = effects;
            app.update();
            app.update();
            let mut icons = app.world_mut().query::<&BuffIcon>();
            let mut icons = icons.iter(app.world());
            icons.any(|icon| icon.0 == GaugeSource::ItemEffect(SCROLL))
        };
        assert!(!on_the_board(false));
        assert!(on_the_board(true));
        assert!(!on_the_board(false));
    }

    /// Through the whole HUD: more experience for half an hour, of which ten minutes are left.
    #[test]
    fn what_a_mission_gives_for_a_time_has_a_place_on_the_board() {
        use packets::agent::prelude::{Running, RunningReward, ServerMission};

        const MISSION: u32 = 30001;
        let mut app = hud_app();
        let mut on_the_board = |news: ServerMission| {
            app.world_mut().write_message(news);
            app.update();
            app.update();
            let mut icons = app.world_mut().query::<&BuffIcon>();
            let mut icons = icons.iter(app.world());
            icons.any(|icon| icon.0 == GaugeSource::MissionReward(MISSION))
        };
        let more = RunningReward {
            mission: MISSION,
            reward: MISSION,
            what: Running::Exp {
                seconds: 1800,
                exp: 0.5,
                skill_exp: 0.5,
                left: 600,
            },
        };
        let over = ServerMission::RewardEnds {
            mission: MISSION,
            reward: MISSION,
        };
        assert!(!on_the_board(ServerMission::Rewards { rewards: vec![] }));
        assert!(on_the_board(ServerMission::Rewards {
            rewards: vec![more]
        }));
        assert!(!on_the_board(over));
    }

    /// 0x7074 `01 05 <skill> 00` ends a buff, `01 05 <skill> <instance> 00` a link.
    #[test]
    fn the_request_for_a_link_names_its_instance() {
        let sent = |instance| Bytes::from(end_request(5, instance));
        assert_eq!(&sent(None)[..], &[1, 5, 5, 0, 0, 0, 0]);
        assert_eq!(&sent(Some(7))[..], &[1, 5, 5, 0, 0, 0, 7, 0, 0, 0, 0]);
    }

    fn skill(params: &[&[u8; 4]]) -> SkillDataRow {
        let mut columns = vec!["0".to_string(); 119];
        for (at, key) in params.iter().enumerate() {
            columns[69 + at] = u32::from_be_bytes(**key).to_string();
        }
        test_row(columns)
    }

    #[test]
    fn a_buff_says_by_its_skill_how_it_ends() {
        for (params, how) in [
            (&[][..], Ending::Buff),
            (&[b"lnks"], Ending::Link),
            (&[b"cbuf"], Ending::Asked),
            (&[b"nbuf"], Ending::Never),
            (&[b"nbuf", b"cbuf"], Ending::Never),
            (&[b"nbuf", b"lnks"], Ending::Link),
        ] {
            assert_eq!(ending(&skill(params)), how, "{params:?}");
        }
    }

    /// The player has a buff that would go on through a death, and presses the right button on
    /// its icon.
    fn asked() -> App {
        let mut app = box_app();
        app.init_resource::<Question>()
            .add_systems(Update, question::draw);
        let (connection, _peer) = SilkroadConnection::loopback();
        let world = app.world_mut();
        let rows = [(5, skill(&[b"cbuf"]))];
        world.resource_mut::<Tables>().skill_data = ClientSkillData::from_rows(rows);
        world.spawn((connection, AgentConnection));
        let buff = BuffInstance {
            codename: String::from("SPEED"),
            timer: Timer::from_seconds(9.0, TimerMode::Once),
            loop_effects: Vec::new(),
            icon: None,
            instance_id: Some(7),
            skill_id: Some(5),
            partner: None,
        };
        world.spawn((Player, ActiveBuffs(vec![buff])));
        let icon = BuffIcon(GaugeSource::Buff(String::from("SPEED")));
        let icon = world.spawn(icon).observe(on_buff_press).id();
        let nowhere = Location {
            target: NormalizedRenderTarget::None {
                width: 1,
                height: 1,
            },
            position: Vec2::ZERO,
        };
        world.trigger(PointerPress {
            entity: icon,
            pointer: Pointer::new(PointerId::Mouse, nowhere),
            button: PointerButton::Secondary,
            hit: HitData::new(icon, 0.0, None, None),
            count: 1,
        });
        app.update();
        file_comes(&mut app, SECTION, SHOWN);
        app
    }

    #[test]
    fn a_buff_that_outlives_a_death_ends_after_a_yes_alone() {
        let end = (0x7074, vec![1, 5, 5, 0, 0, 0, 0]);
        for (answer, sent) in [(YES, vec![end]), (NO, vec![])] {
            let mut app = asked();
            let world = app.world_mut();
            assert!(queued::<AgentConnection>(world).is_empty(), "not before");
            let entity = control(world, answer).expect("the box is drawn");
            world.trigger(Activate { entity });
            app.update();
            let world = app.world_mut();
            assert_eq!(control(world, answer), None, "the box is gone");
            assert_eq!(queued::<AgentConnection>(world), sent);
        }
    }
}

/// Self-registration for the buff/debuff board (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct MagicStateBoardPlugin;

impl Plugin for MagicStateBoardPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.init_resource::<OwnTrade>()
            .init_resource::<Consignment>()
            .init_resource::<AcademyPoints>()
            .init_resource::<OwnAilments>()
            .init_resource::<ItemEffects>()
            .init_resource::<Question>()
            .add_systems(
                Update,
                question::draw.run_if(in_state(SceneState::GameWorld)),
            )
            .add_systems(
                OnExit(SceneState::GameWorld),
                |mut question: ResMut<Question>| question.0 = None,
            )
            .add_systems(OnExit(SceneState::GameWorld), cleanup_magic_state_board)
            .add_systems(OnExit(SceneState::Skills), cleanup_magic_state_board)
            // buff/debuff board: only where the skills sim runs (GameWorld +
            // the Skills test scene)
            .add_systems(
                Update,
                (update_magic_state_board, update_state_gauges)
                    .chain()
                    .run_if(in_state(SceneState::GameWorld).or_else(in_state(SceneState::Skills))),
            );
    }
}
