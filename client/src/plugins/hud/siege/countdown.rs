//! The two counters of the war in the window of the player [F OpenVSRO, e404152d5]: for how long
//! attackers stay out of the fortress of the player's guild once it has fallen, and for how long
//! its heart stays shut once its seal has. The window has an icon for them, drawn from its own
//! file, whose tooltip lists them; the notice over the world says them at every whole minute, at 90
//! seconds and in each of the last 30.

use std::time::Duration;

use bevy::prelude::*;
use sro_layout::tree::LayoutNode;
use sro_ui::tooltip::{TipLine, TipText, Tooltip, TooltipSource};

use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::plugins::error_text::Shown;
use crate::plugins::hud::file_window::FileWindows;
use crate::plugins::hud::layout::{control_by_id, section_with, HudLayouts};
use crate::plugins::hud::player_mini_info::PlayerMiniInfoRoot;
use crate::plugins::hud::siege::rank::RankIcon;
use crate::plugins::net::news::{News, NewsTeller, Row};
use crate::plugins::net::siege::{FortressHolders, FortressWar};
use crate::plugins::textdata::Tables;

/// The file that draws the window of the player, and the `ID`s in it of the icon of the war
/// (`GDR_PMI_FORTRESS_INFO`) and that of the player's rank in it (`GDR_PMI_BATTLE_GRADE`)
/// [V PK2].
const WINDOW_FILE: &str = "ifplayerminiinfo.txt";
const ICON_ID: i32 = 70;
const RANK_ID: i32 = 60;

const ENTER_NOTICE: Row = Row(
    Shown::Notice,
    "UIIT_MSG_FORT_ETC_ENTER_COUNTDOWN",
    "It is allowed to enter the fortress after %d seconds.",
);
const HEART_NOTICE: Row = Row(
    Shown::Notice,
    "UIIT_MSG_FORT_ATTACK_FORT_STONE_COUNTDOWN",
    "It is allowed to attack Fortress Heart after %d seconds.",
);
const ENTER_LABEL: (&str, &str) = (
    "UIIT_STT_FORT_ETC_ENTER_COUNTDOWN",
    "Period available of entering the fortress",
);
const HEART_LABEL: (&str, &str) = (
    "UIIT_STT_FORT_ETC_ATTACK_FORT_STONE_COUNTDOWN",
    "Period available of attacking the heart",
);

/// The icon of the war in the window of the player.
#[derive(Component)]
pub struct WarIcon;

/// The window of the player has its icons, or has none to get.
#[derive(Component)]
pub struct IconsMade;

/// For how many seconds more each counter of the fortress of the player's guild runs. Both are 0
/// outside a war, and for a guild without a fortress in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Seconds {
    closed: u32,
    sealed: u32,
}

fn seconds_of(war: &FortressWar, now: Duration) -> Seconds {
    if !war.on || war.own_fortress == 0 {
        return Seconds::default();
    }
    Seconds {
        closed: war.closed_for(war.own_fortress, now),
        sealed: war.sealed_for(war.own_fortress, now),
    }
}

/// At every whole minute, at 90 seconds, and from 30 seconds down to the last one.
fn is_told(seconds: u32) -> bool {
    seconds > 0 && (seconds % 60 == 0 || seconds == 90 || seconds <= 30)
}

pub(super) fn request_layout(mut layouts: ResMut<HudLayouts>, asset_server: Res<AssetServer>) {
    layouts.request(&asset_server, WINDOW_FILE);
}

/// The icons are controls of the file, in the places that the file gives them. They stay hidden
/// until there is a war to tell of, and a rank.
pub(super) fn spawn_icons(
    mut windows: FileWindows,
    layouts: Res<HudLayouts>,
    files: Res<Assets<InterfaceTextAsset>>,
    roots: Query<Entity, (With<PlayerMiniInfoRoot>, Without<IconsMade>)>,
) {
    let Ok(root) = roots.single() else {
        return;
    };
    let Some(file) = layouts.get(WINDOW_FILE, &files) else {
        if layouts.failed(WINDOW_FILE, &windows.asset_server) {
            warn!("siege: resinfo/{WINDOW_FILE} did not load; the window has no icon of the war");
            windows.commands.entity(root).insert(IconsMade);
        }
        return;
    };
    windows.commands.entity(root).insert(IconsMade);
    let section = section_with(file, "GDR_PMI_FORTRESS_INFO");
    for id in [ICON_ID, RANK_ID] {
        let Some(control) = section.and_then(|section| control_by_id(section, id)) else {
            warn!("siege: resinfo/{WINDOW_FILE} has no icon {id} of the war");
            continue;
        };
        let (icon, _) = windows.spawn(&LayoutNode::from_element(control), root);
        let mut icon = windows.commands.entity(icon);
        icon.insert((Visibility::Hidden, Pickable::default()));
        match id {
            RANK_ID => icon.insert(RankIcon),
            _ => icon.insert(WarIcon),
        };
    }
}

/// The notice says each counter as the original's window does, once for each second.
pub(super) fn tell_countdowns(
    war: Res<FortressWar>,
    time: Res<Time>,
    mut told: Local<Seconds>,
    mut news: NewsTeller,
) {
    let now = seconds_of(&war, time.elapsed());
    let both = [
        (now.closed, told.closed, ENTER_NOTICE),
        (now.sealed, told.sealed, HEART_NOTICE),
    ];
    for (seconds, before, row) in both {
        if seconds != before && is_told(seconds) {
            news.tell(News(row, vec![seconds.to_string()]));
        }
    }
    *told = now;
}

/// The icon shows while the guild is in a war, with the fortress, the guild that holds it and the
/// counters that run.
pub(super) fn show_icon(
    war: Res<FortressWar>,
    holders: Res<FortressHolders>,
    tables: Res<Tables>,
    time: Res<Time>,
    mut icons: Query<(Entity, &mut Visibility, Option<&TooltipSource>), With<WarIcon>>,
    mut commands: Commands,
) {
    let tip = tooltip_of(&war, &holders, &tables, time.elapsed());
    for (icon, mut visibility, shown) in &mut icons {
        visibility.set_if_neq(match tip {
            Some(_) => Visibility::Inherited,
            None => Visibility::Hidden,
        });
        if let Some(tip) = &tip {
            if shown.map(|source| &source.0) != Some(tip) {
                commands.entity(icon).insert(TooltipSource(tip.clone()));
            }
        }
    }
}

fn tooltip_of(
    war: &FortressWar,
    holders: &FortressHolders,
    tables: &Tables,
    now: Duration,
) -> Option<Tooltip> {
    if !war.on || war.own_fortress == 0 {
        return None;
    }
    let text = |(key, english): (&str, &str)| tables.ui_strings.get_plain_or(key, english);
    let fortress = tables
        .fortresses
        .rows()
        .iter()
        .find(|row| row.id == war.own_fortress);
    let name = fortress.and_then(|row| tables.text_names.name(&row.name_key));
    let guild = holders
        .of(war.own_fortress)
        .map(|holder| holder.guild.as_str());
    let mut lines = vec![
        format!(
            "{} : {}",
            text(("UIIT_STT_FORT_OFFICAL_FORTRESSNAME", "Fortress name")),
            name.unwrap_or_default()
        ),
        format!(
            "{} : {}",
            text(("UIIT_STT_FORT_OFFICAL_OCCUPYGUILD", "Occupying guild")),
            guild.unwrap_or_default()
        ),
    ];
    let seconds = seconds_of(war, now);
    let (minute, second) = (
        text(("PARAM_MINUTE", "Minute")),
        text(("PARAM_SECOND", "Second")),
    );
    for (left, label) in [(seconds.closed, ENTER_LABEL), (seconds.sealed, HEART_LABEL)] {
        if left > 0 {
            let words = time_words(left, &minute, &second);
            lines.push(format!("{} : {words}", text(label)));
        }
    }
    let lines = lines.into_iter().map(|line| TipLine {
        text: TipText::Plain(line),
        color: None,
    });
    Some(Tooltip {
        lines: lines.collect(),
    })
}

/// `2Minute 30Second`: each number with the word that the data has for it.
fn time_words(seconds: u32, minute: &str, second: &str) -> String {
    let (minutes, rest) = (seconds / 60, seconds % 60);
    if minutes == 0 {
        return format!("{rest}{second}");
    }
    format!("{minutes}{minute} {rest}{second}")
}

#[cfg(test)]
mod tests {
    use packets::agent::guild_crest::CrestUpdate;
    use packets::agent::siege::{FortressStatus, SiegeUpdate};
    use packets::agent::siege_request::{SiegeResponse, SiegeReturnResponse};

    use super::*;
    use crate::plugins::hud::system_message::model::SystemMessageLog;
    use crate::plugins::hud::toast::ShowToast;
    use crate::plugins::hud::window_smoke::{hud_app, plant_tree};
    use crate::plugins::net::siege::SiegePlugin;

    /// A war in which the guild of the player holds the fortress 6, which stays shut for
    /// `closed` seconds.
    fn war_app(closed: u32) -> App {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<Tables>()
            .init_resource::<SystemMessageLog>()
            .add_message::<CrestUpdate>()
            .add_message::<SiegeUpdate>()
            .add_message::<SiegeResponse>()
            .add_message::<SiegeReturnResponse>()
            .add_message::<ShowToast>()
            .add_plugins(SiegePlugin)
            .add_systems(Update, (tell_countdowns, show_icon));
        let shut = FortressStatus {
            fortress_id: 6,
            closed_for: Some(closed),
            ..default()
        };
        app.world_mut().write_message(SiegeUpdate::Fortresses {
            fortresses: vec![shut],
            phases: 1,
            own_fortress: 6,
        });
        app.update();
        app
    }

    fn notices(app: &mut App) -> usize {
        let mut toasts = app.world_mut().resource_mut::<Messages<ShowToast>>();
        toasts.drain().count()
    }

    #[test]
    fn a_counter_is_told_at_whole_minutes_at_ninety_and_in_each_of_the_last_thirty() {
        let told = [180, 120, 90, 60, 30, 29, 1];
        let not_told = [0, 179, 121, 91, 89, 61, 59, 45, 31];
        assert!(told.into_iter().all(is_told));
        assert!(!not_told.into_iter().any(is_told));
    }

    /// A counter of 95 seconds is said at 90, at 60 and from 30 to 1, and not when it is over.
    #[test]
    fn the_notice_follows_the_counter_second_by_second() {
        let mut app = war_app(95);
        assert_eq!(notices(&mut app), 0, "95 seconds are none of them");
        let mut said = Vec::new();
        for left in (0..95).rev() {
            let second = Duration::from_secs(1);
            app.world_mut().resource_mut::<Time>().advance_by(second);
            app.update();
            if notices(&mut app) > 0 {
                said.push(left);
            }
        }
        let mut told = vec![90, 60];
        told.extend((1..=30).rev());
        assert_eq!(said, told);
    }

    /// The real HUD gives the window of the player its icons from the file of the window, hidden
    /// until there is a war.
    #[test]
    fn the_window_of_the_player_gets_the_icons_from_its_file() {
        let mut app = hud_app();
        let controls = [
            ("GDR_PMI_FORTRESS_INFO", ICON_ID),
            ("GDR_PMI_BATTLE_GRADE", RANK_ID),
        ];
        plant_tree(&mut app, WINDOW_FILE, &controls);
        // Nobody finds the file in a test, so the window may have given up on it by now.
        let mut roots = app
            .world_mut()
            .query_filtered::<Entity, With<PlayerMiniInfoRoot>>();
        let root = roots.single(app.world()).expect("the window");
        app.world_mut().entity_mut(root).remove::<IconsMade>();
        app.update();
        type Icons = Or<(With<WarIcon>, With<RankIcon>)>;
        let mut icons = app
            .world_mut()
            .query_filtered::<(&ChildOf, &Visibility), Icons>();
        let icons: Vec<_> = icons
            .iter(app.world())
            .map(|(parent, visibility)| (parent.parent(), *visibility))
            .collect();
        assert_eq!(icons, [(root, Visibility::Hidden); 2]);
    }

    /// The icon is there while the guild is in a war: it lists the fortress, its guild and the
    /// counter that runs, and it goes with the war.
    #[test]
    fn the_icon_shows_with_the_war_and_goes_with_it() {
        let mut app = war_app(95);
        let icon = app.world_mut().spawn((WarIcon, Visibility::Hidden)).id();
        app.update();
        let visible = app.world().get::<Visibility>(icon);
        assert_eq!(visible, Some(&Visibility::Inherited));
        let tip = app.world().get::<TooltipSource>(icon);
        assert_eq!(tip.map(|tip| tip.0.lines.len()), Some(3));

        app.world_mut().write_message(SiegeUpdate::WarEnds);
        app.update();
        app.update();
        let visible = app.world().get::<Visibility>(icon);
        assert_eq!(visible, Some(&Visibility::Hidden));
    }
}
