//! The icon in the player's panel as long as anything counts that it did to others. Its place and
//! its picture are the data's, and its tooltip says how much [F OpenVSRO, e404152d5].

use bevy::prelude::*;
use packets::agent::murder::MurdersTodayUpdate;
use sro_ui::layout::{art_of, control, control_rect, section_with, Art, HudLayouts};
use sro_ui::tooltip::{TipLine, TipText, Tooltip, TooltipSource};

use super::Crimes;
use crate::assets::resinfo::interface_text::InterfaceTextAsset;
use crate::plugins::hud::player_mini_info::PlayerMiniInfoRoot;
use crate::plugins::hud::system_message::model::format_template;
use crate::plugins::textdata::{ClientUiStrings, Tables};

const LAYOUT_FILE: &str = "ifplayerminiinfo.txt";
const CONTROL: &str = "GDR_PMI_PK";

/// How large the panel is in the files. The icon's place is a part of that, so it goes along
/// with the panel's scale.
const PANEL: (f32, f32) = (212.0, 70.0);

#[derive(Component)]
pub(super) struct Icon;

/// The panel has its icon, or never gets one.
#[derive(Component)]
pub(super) struct Hung;

/// Hangs the icon into the panel once the file with its place has loaded.
pub(super) fn hang(
    panels: Query<Entity, (With<PlayerMiniInfoRoot>, Without<Hung>)>,
    mut layouts: ResMut<HudLayouts>,
    files: Res<Assets<InterfaceTextAsset>>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    let Ok(panel) = panels.single() else {
        return;
    };
    layouts.request(&asset_server, LAYOUT_FILE);
    let file = layouts.get(LAYOUT_FILE, &files);
    if file.is_none() && !layouts.failed(LAYOUT_FILE, &asset_server) {
        return;
    }
    commands.entity(panel).insert(Hung);
    let section = file.and_then(|file| section_with(file, CONTROL));
    let Some(icon) = section.and_then(|section| control(section, CONTROL)) else {
        warn!("murder: no {CONTROL} in resinfo/{LAYOUT_FILE}, so no icon shows the counts");
        return;
    };
    let mut hung = commands.spawn((
        Icon,
        place(control_rect(icon)),
        Visibility::Hidden,
        ChildOf(panel),
    ));
    if let Art::Image { path, .. } = art_of(icon) {
        hung.insert(ImageNode::new(asset_server.load(path)));
    }
}

fn place((x, y, width, height): (f32, f32, f32, f32)) -> Node {
    let part = |length: f32, of: f32| percent(100.0 * length / of);
    Node {
        position_type: PositionType::Absolute,
        left: part(x, PANEL.0),
        top: part(y, PANEL.1),
        width: part(width, PANEL.0),
        height: part(height, PANEL.1),
        ..default()
    }
}

/// Shows the icon if anything counts, with what does in its tooltip.
pub(super) fn show(
    crimes: Res<Crimes>,
    tables: Res<Tables>,
    mut icons: Query<(Entity, &mut Visibility, Ref<Icon>)>,
    mut commands: Commands,
) {
    for (icon, mut visibility, hung) in &mut icons {
        if !crimes.is_changed() && !hung.is_added() {
            continue;
        }
        visibility.set_if_neq(if *crimes == Crimes::default() {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
        let text = tooltip(&crimes, &tables.ui_strings);
        commands.entity(icon).insert(TooltipSource(text));
    }
}

/// The data have two numbers in each line, and the original fills in the first one. The other
/// two are ours: how many murders of a day there can be, and how much the points cost.
fn tooltip(crimes: &Crimes, ui: &ClientUiStrings) -> Tooltip {
    let line = |key, fallback, numbers: [u32; 2]| {
        let numbers = numbers.map(|number| number.to_string());
        let numbers = numbers.each_ref().map(|number| &number[..]);
        let text = format_template(ui.get_or(key, fallback), &numbers);
        TipLine {
            text: TipText::Plain(text),
            color: None,
        }
    };
    let today = [crimes.today.into(), MurdersTodayUpdate::MOST.into()];
    let points = [crimes.points, grade(crimes.points)];
    Tooltip {
        lines: vec![
            line("UIIT_TOOLTIP_PK_DAY", "Daily PK %d / %d", today),
            line(
                "UIIT_TOOLTIP_PK_PENALTY_TIME",
                "Murderer points %d (level %d)",
                points,
            ),
        ],
    }
}

/// By these steps a murderer loses its things more often when it dies.
fn grade(points: u32) -> u32 {
    match points {
        0 => 0,
        1..4_000 => 1,
        4_000..15_000 => 2,
        15_000..30_000 => 3,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use bevy::asset::AssetPlugin;

    use super::*;
    use crate::assets::resinfo::interface_text::InterfaceText;

    /// The player's own file is not here. This is its place for the icon.
    const FILE: &str = r#"Section = Create,"0","0"
{
GDR_PMI_PK:CIFStatic
{
DDJ=STRING,"icon\\etc\\stwin_pk.ddj"
Rect=RECT,"11,103,20,20"
}
}"#;

    #[test]
    fn the_icon_is_there_as_long_as_anything_counts() {
        let mut app = App::new();
        app.add_plugins((bevy::app::TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<InterfaceTextAsset>()
            .init_resource::<HudLayouts>()
            .init_resource::<Tables>()
            .init_resource::<Crimes>()
            .add_systems(Update, (hang, show).chain());
        let panel = app.world_mut().spawn(PlayerMiniInfoRoot).id();
        app.update();
        let world = app.world_mut();
        let handle = world
            .resource::<AssetServer>()
            .get_handle::<InterfaceTextAsset>(format!("media://resinfo/{LAYOUT_FILE}"))
            .expect("the panel asks for its file");
        let file = InterfaceText::from(FILE.lines().map(str::to_string).collect::<Vec<_>>());
        world
            .resource_mut::<Assets<InterfaceTextAsset>>()
            .insert(&handle, file.into())
            .expect("the handle is alive");
        app.update();

        let icon = app.world().get::<Children>(panel).expect("it hangs")[0];
        let shown = |app: &App| *app.world().get::<Visibility>(icon).unwrap();
        assert_eq!(shown(&app), Visibility::Hidden);
        let node = app.world().get::<Node>(icon).unwrap();
        assert_eq!(*node, place((11.0, 103.0, 20.0, 20.0)));

        *app.world_mut().resource_mut::<Crimes>() = Crimes {
            points: 4_800,
            today: 3,
            murders: 3,
        };
        app.update();
        assert_eq!(shown(&app), Visibility::Inherited);
        let TooltipSource(tooltip) = app.world().get::<TooltipSource>(icon).unwrap();
        let lines = tooltip.lines.iter().map(|line| line.text.clone());
        let expected = ["Daily PK 3 / 15", "Murderer points 4800 (level 2)"];
        let expected = expected.map(|text| TipText::Plain(text.to_owned()));
        assert_eq!(lines.collect::<Vec<_>>(), expected);
    }
}
