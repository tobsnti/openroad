//! The tab strip (KONZEPT/06 §6.2.2 group 2, `Tab`): a row of headers, one of
//! them chosen.
//!
//! Idea: `bevy_ui_widgets` already keeps a strip's choice, its arrow keys and
//! its roving focus (`TabList`, `Tab`); this file adds what the windows need on
//! top. The strip is controlled: a click is only reported, as the `UiCommand`
//! select that any choice makes (the translator finds the headers in
//! [`UiCells`]), and the window says its choice back as [`Chosen`], so the
//! window's state stays the one source. A header is drawn like a ticked box,
//! with the images the data has for it: `_off`, and `_on` next to it while it
//! is chosen. The original's classic windows draw their strips in code, so a
//! strip is built from a [`Strip`], not from a block of a layout.

use bevy::prelude::*;
use bevy::ui::Selected;
use bevy::ui_widgets::{SelectedTab, Tab, TabList};
use sro_layout::tree::IRect;

use crate::command::{UiCells, UiCtl, UiRef};
use crate::layout::media_path;
use crate::node::abs_node;
use crate::skin::drawable;

/// The cell a window has chosen in a choice control, counted from 0; `None`
/// is none. A tab strip shows it.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Chosen(pub Option<u16>);

/// One header of a strip.
pub struct Header<'a> {
    pub label: &'a str,
    /// The data's `DDJ` value of its `_off` image (`….ddj`); the `_on` image
    /// lies next to it.
    pub art: &'a str,
}

/// A strip of tabs: the control it is, where it lies, and its headers.
pub struct Strip<'a> {
    pub ui: UiRef,
    /// In design pixels, in its parent. The headers share its width, `gap`
    /// apart, and are as high as it.
    pub rect: IRect,
    pub gap: i32,
    pub headers: &'a [Header<'a>],
}

/// The images of a header.
#[derive(Component)]
struct TabArt {
    off: Handle<Image>,
    on: Handle<Image>,
}

/// Spawns the strip in `parent`, `s` times its design size, and returns it.
pub fn spawn_tabs(
    commands: &mut Commands,
    asset_server: &AssetServer,
    font: &TextFont,
    strip: &Strip,
    parent: Entity,
    s: f32,
) -> Entity {
    let Strip {
        rect, gap, headers, ..
    } = strip;
    let count = i32::try_from(headers.len()).unwrap_or(i32::MAX).max(1);
    let width = (rect.w - gap * (count - 1)) / count;
    let mut row = abs_node(
        (rect.x as f32, rect.y as f32, rect.w as f32, rect.h as f32),
        s,
    );
    row.flex_direction = FlexDirection::Row;
    row.column_gap = Val::Px(*gap as f32 * s);
    let list = commands
        .spawn((
            Name::new(strip.ui.key.0.clone()),
            row,
            TabList::default(),
            UiCtl(strip.ui.clone()),
            ChildOf(parent),
        ))
        .id();
    let cells: Vec<Entity> = headers
        .iter()
        .map(|header| {
            let off = media_path(header.art);
            let on = off.replace("_off.ddj", "_on.ddj");
            let art = TabArt {
                off: asset_server.load(off),
                on: asset_server.load(on),
            };
            let tab = commands
                .spawn((
                    Tab,
                    Node {
                        width: Val::Px(width as f32 * s),
                        height: Val::Percent(100.0),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    ImageNode::new(art.off.clone()),
                    art,
                    ChildOf(list),
                ))
                .id();
            commands.spawn((
                Text::new(header.label),
                font.clone(),
                TextColor(Color::WHITE),
                TextLayout::no_wrap(),
                Pickable::IGNORE,
                ChildOf(tab),
            ));
            tab
        })
        .collect();
    commands.entity(list).insert(UiCells(cells));
    list
}

/// Writes each strip's choice into the state `bevy_ui_widgets` derives its
/// headers' `Selected` from.
pub(crate) fn show_tabs(
    strips: Query<
        (Entity, &Chosen, &Children),
        (With<TabList>, Or<(Changed<Chosen>, Changed<Children>)>),
    >,
    mut commands: Commands,
) {
    for (strip, &Chosen(at), headers) in &strips {
        let chosen = at.and_then(|at| headers.get(usize::from(at)).copied());
        commands.entity(strip).try_insert(SelectedTab(chosen));
    }
}

/// Shows each header in the image of its state: `_on` while chosen, else `_off`
/// (also while the `_on` file is missing).
pub(crate) fn paint_tabs(
    images: Res<Assets<Image>>,
    mut tabs: Query<(&TabArt, Has<Selected>, &mut ImageNode)>,
) {
    for (art, chosen, mut node) in &mut tabs {
        let state = if chosen { &art.on } else { &art.off };
        let want = if drawable(&images, state).is_some() {
            state
        } else {
            &art.off
        };
        if node.image != *want {
            node.image = want.clone();
        }
    }
}

#[cfg(test)]
mod test {
    use bevy::ui_widgets::{TabPlugin, ValueChange};
    use sro_layout::tree::CtlKey;

    use super::*;
    use crate::command::{UiArt, UiCommand, UiCommandPlugin, WindowId};
    use crate::layout::HudLayoutPlugin;

    const OFF: &str = "interface\\option\\opt_long_tab_off.ddj";
    const LABELS: [&str; 5] = ["Video", "Audio", "Setting", "Key Map", "View"];

    fn strip_ui() -> UiRef {
        UiRef {
            window: WindowId("options"),
            key: CtlKey("GDR_OPTION_TABS".into()),
            cell: None,
        }
    }

    /// An app with a strip of five headers, as the options window has them.
    fn app() -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .add_plugins((HudLayoutPlugin, TabPlugin, UiCommandPlugin));
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let parent = world.spawn(Node::default()).id();
        let headers = LABELS.map(|label| Header { label, art: OFF });
        let strip = Strip {
            ui: strip_ui(),
            rect: IRect {
                x: 11,
                y: 38,
                w: 364,
                h: 24,
            },
            gap: 2,
            headers: &headers,
        };
        let list = spawn_tabs(
            &mut world.commands(),
            &server,
            &TextFont::default(),
            &strip,
            parent,
            1.0,
        );
        world.flush();
        (app, list)
    }

    fn headers(app: &App, list: Entity) -> Vec<Entity> {
        app.world().get::<Children>(list).unwrap().to_vec()
    }

    /// One header per label, in order, sharing the strip's width; the strip
    /// lists them as its cells.
    #[test]
    fn a_strip_has_a_header_per_label_sharing_its_width() {
        let (app, list) = app();
        let world = app.world();
        let tabs = headers(&app, list);
        assert_eq!(tabs.len(), LABELS.len());
        assert_eq!(world.get::<UiCells>(list).unwrap().0, tabs);
        for (tab, label) in tabs.iter().zip(LABELS) {
            let node = world.get::<Node>(*tab).unwrap();
            assert_eq!(node.width, Val::Px(71.0));
            let words = world.get::<Children>(*tab).unwrap()[0];
            assert_eq!(world.get::<Text>(words).unwrap().0, label);
            assert!(world.get::<Tab>(*tab).is_some());
        }
        let strip = world.get::<Node>(list).unwrap();
        assert_eq!(strip.column_gap, Val::Px(2.0));
    }

    /// A choice of the strip reaches the window as the strip's select.
    #[test]
    fn a_click_on_a_header_is_reported_as_a_select_of_its_position() {
        let (mut app, list) = app();
        let tabs = headers(&app, list);
        let world = app.world_mut();
        world.trigger(ValueChange::<Option<Entity>> {
            source: list,
            value: Some(tabs[3]),
            is_final: true,
        });
        let sent: Vec<UiCommand> = world
            .resource_mut::<Messages<UiCommand>>()
            .drain()
            .collect();
        let select = UiCommand {
            ui: strip_ui(),
            art: UiArt::Select { index: 3 },
        };
        assert_eq!(sent, [select]);
    }

    /// The window says its choice; that header shows its `_on` image and the
    /// one before it goes back to `_off`. A choice past the strip is none.
    #[test]
    fn the_chosen_header_is_the_one_the_window_says_and_shows_its_on_image() {
        let (mut app, list) = app();
        let tabs = headers(&app, list);
        let world = app.world_mut();
        let arts: Vec<(Handle<Image>, Handle<Image>)> = tabs
            .iter()
            .map(|tab| {
                let art = world.get::<TabArt>(*tab).unwrap();
                (art.off.clone(), art.on.clone())
            })
            .collect();
        // the files are not there: stand-ins make both images drawable
        let mut images = world.resource_mut::<Assets<Image>>();
        for (off, on) in &arts {
            images.insert(off, Image::default()).unwrap();
            images.insert(on, Image::default()).unwrap();
        }
        let mut say = |at: Option<u16>| -> Vec<bool> {
            app.world_mut().entity_mut(list).insert(Chosen(at));
            // the choice reaches `Selected` in `PostUpdate`, the image a frame later
            app.update();
            app.update();
            let world = app.world();
            let shown = |(tab, (_, on)): (&Entity, &(Handle<Image>, Handle<Image>))| {
                let chosen = world.get::<Selected>(*tab).is_some();
                assert_eq!(world.get::<ImageNode>(*tab).unwrap().image == *on, chosen);
                chosen
            };
            tabs.iter().zip(&arts).map(shown).collect()
        };
        assert_eq!(say(Some(1)), [false, true, false, false, false]);
        assert_eq!(say(Some(4)), [false, false, false, false, true]);
        assert_eq!(say(None), [false; 5]);
        assert_eq!(say(Some(9)), [false; 5]);
    }
}
