//! The vanilla MagicStateBoard: buff/debuff icons with remaining-time
//! gauges, sitting immediately right of the player mini info.
//!
//! Idea: transcribed from `resinfo/ifmagicstateboard.txt` + `ginterface.txt`
//! — the board anchors at window (220,10) (mini info ends at x 216); two
//! rows of nine 20×20 icon slots on a 21px pitch, each over a 20×4 time
//! gauge (`icon/stateodd/s_stateodd_time_gauge.ddj`, the blue draining
//! bar): BLESS (buffs) at y 0/20, CURSE (debuffs) at y 27/47. Buff icons
//! are the buff skill's own icon (skilldata col 61); debuff icons come from
//! the `icon/StateOdd/` status set. The board rebuilds when the buff/debuff
//! set changes and the gauge widths track their timers every frame.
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
use bevy::ui::UiTargetCamera;

use packets::agent::prelude::{
    ActionCommand, Ailment, BadStatus, LinkInstance, ObjectActionRequest,
};
use sro_textdata::media_path;

use self::question::Question;
use crate::assets::textdata::skilldata::SkillDataRow;
use crate::features::forgotten_world::wait::{self, WorldWaits};
use crate::features::missions::Missions;
use crate::net::out::NetOut;
use crate::plugins::hud::academy::points as academy;
use crate::plugins::hud::consignment::model::Consignment;
use crate::plugins::hud::consignment::ui::icon;
use crate::plugins::hud::gauge::{gauge_art_node, gauge_crop_node, gauge_fill_width};
use crate::plugins::hud::layer;
use crate::plugins::hud::scale::hud_scale;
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
const PITCH: f32 = 21.0;
const GAUGE_H: f32 = 4.0;
/// The curse (debuff) row's icon y (gauges sit at y + SLOT).
const CURSE_Y: f32 = 27.0;
/// Icon slots per authored row — `ifmagicstateboard.txt` authors exactly nine
/// per row and no wrap, so a tenth buff has no slot in the original either.
const SLOTS: usize = 9;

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
    asset_server: Res<AssetServer>,
    mut signature: Local<BoardSignature>,
    mut commands: Commands,
) {
    let current = BoardSignature {
        buffs: buffs
            .single()
            .map(|active| {
                active
                    .0
                    .iter()
                    .take(SLOTS)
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
        item_effects: effects.running(time.elapsed()).take(SLOTS).collect(),
        mission_rewards: missions.running(time.elapsed()).take(SLOTS).collect(),
        world_waits: waits.running(time.elapsed()).take(SLOTS).collect(),
    };
    let root = roots.single().ok();
    if root.is_some() && *signature == current {
        return;
    }

    let s = hud_scale();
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

    let mut slots: Vec<(usize, f32, Option<String>, GaugeSource)> = Vec::new();
    for (i, (codename, icon)) in current.buffs.iter().enumerate() {
        slots.push((i, 0.0, icon.clone(), GaugeSource::Buff(codename.clone())));
    }
    if current.safe_trade && slots.len() < SLOTS {
        let icon = Some(SAFE_TRADE_ICON.into());
        slots.push((slots.len(), 0.0, icon, GaugeSource::SafeTrade));
    }
    if current.bargain_wait && slots.len() < SLOTS {
        let icon = Some(BARGAIN_WAIT_ICON.into());
        slots.push((slots.len(), 0.0, icon, GaugeSource::BargainWait));
    }
    if let Some(ref_id) = current.consignment_ticket.filter(|_| slots.len() < SLOTS) {
        let icon = icon(&tables, ref_id);
        slots.push((slots.len(), 0.0, icon, GaugeSource::ConsignmentTicket));
    }
    for &from in current.academy.iter().take(SLOTS - slots.len()) {
        let icon = Some(academy::icon(from).into());
        slots.push((slots.len(), 0.0, icon, GaugeSource::Academy(from)));
    }
    for &item in current.item_effects.iter().take(SLOTS - slots.len()) {
        let icon = icon(&tables, item);
        slots.push((slots.len(), 0.0, icon, GaugeSource::ItemEffect(item)));
    }
    for &number in current.mission_rewards.iter().take(SLOTS - slots.len()) {
        let icon = Some(MISSION_ICON.into());
        slots.push((slots.len(), 0.0, icon, GaugeSource::MissionReward(number)));
    }
    for &group in current.world_waits.iter().take(SLOTS - slots.len()) {
        let icon = wait::icon(&tables, group);
        slots.push((slots.len(), 0.0, icon, GaugeSource::WorldWait(group)));
    }
    let mut curse = 0;
    if current.stunned {
        slots.push((curse, CURSE_Y, Some(STUN_ICON.into()), GaugeSource::Stunned));
        curse += 1;
    }
    if current.frozen {
        slots.push((
            curse,
            CURSE_Y,
            Some(FREEZE_ICON.into()),
            GaugeSource::Frozen,
        ));
        curse += 1;
    }
    // The server-owned ailments (0x3057), truncated at the authored nine
    // slots like the bless row.
    for ailment in BadStatus(current.ailments).ailments() {
        if curse >= SLOTS {
            break;
        }
        slots.push((
            curse,
            CURSE_Y,
            Some(ailment_icon(ailment)),
            GaugeSource::Ailment(ailment),
        ));
        curse += 1;
    }

    commands
        .entity(root)
        .despawn_related::<Children>()
        .with_children(|board| {
            for (column, y, icon, source) in slots {
                let x = column as f32 * PITCH;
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

/// Track the gauge fills against their timers every frame.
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
) {
    for (source, mut node) in gauges.iter_mut() {
        let fraction = match source {
            GaugeSource::Buff(codename) => buffs
                .single()
                .ok()
                .and_then(|active| active.0.iter().find(|buff| &buff.codename == codename))
                .map(|buff| buff.timer.fraction_remaining()),
            GaugeSource::Stunned => stunned.single().ok().map(|s| s.0.fraction_remaining()),
            GaugeSource::Frozen => frozen.single().ok().map(|f| f.0.fraction_remaining()),
            GaugeSource::ConsignmentTicket => consignment.ticket.map(|ticket| ticket.fraction()),
            GaugeSource::BargainWait => trade
                .bargain_wait(time.elapsed())
                .map(|left| left.div_duration_f32(BARGAIN_WAIT)),
            GaugeSource::Academy(from) => points
                .get(*from)
                .map(|points| points.part_left(time.elapsed())),
            GaugeSource::Ailment(ailment) => ailments
                .get(*ailment)
                .map(|ailment| ailment.part_left(time.elapsed())),
            GaugeSource::ItemEffect(item) => effects
                .get(*item)
                .map(|effect| effect.part_left(time.elapsed())),
            GaugeSource::MissionReward(number) => missions
                .reward(*number)
                .map(|reward| reward.part_left(time.elapsed())),
            GaugeSource::WorldWait(group) => {
                waits.get(*group).map(|wait| wait.part_left(time.elapsed()))
            }
            // Empty rather than full: a permanently-full bar would read as
            // "just applied, forever".
            GaugeSource::SafeTrade => None,
        }
        .unwrap_or(0.0);
        // Drives the crop node (`gauge_crop_node`), never the art node.
        let width = gauge_fill_width(fraction, SLOT * hud_scale());
        if node.width != width {
            node.width = width;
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

    /// Slot metrics transcribed from `ifmagicstateboard.txt`: 36 controls, of
    /// which 18 are icon slots (two rows of nine) and 18 the gauges beneath
    /// them. The curse row's icons are authored at y 27 (e.g. `Rect="168,27,
    /// 20,20"` down to `Rect="42,27,20,20"`), a 21px pitch on 20x20 slots.
    #[test]
    fn slot_metrics_match_the_authored_tree() {
        assert_eq!((SLOT, PITCH, GAUGE_H), (20.0, 21.0, 4.0));
        assert_eq!(SLOTS, 9, "nine authored slots per row, no wrap");
        assert_eq!(CURSE_Y, 27.0);
        // Gauges are authored at y 20 (bless) and y 47 (curse); the spawn path
        // derives both as `y + SLOT`, so that identity must hold.
        assert_eq!(0.0 + SLOT, 20.0);
        assert_eq!(CURSE_Y + SLOT, 47.0);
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
