//! A button's image per state (KONZEPT/06 §6.2.3 "Knopfzustaende").
//!
//! Idea: the data names only a button's base image; its other states lie
//! next to it by name ending (`com_button.ddj`, `com_button_focus.ddj`,
//! `com_button_press.ddj`, `com_button_disable.ddj`). There is no `_hover`
//! art: hover shows `_focus`. A state without its image (the file is missing,
//! as `_disable` is for about 200 buttons) shows the base image.

use bevy::asset::HandleTemplate;
use bevy::log::warn_once;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{Checked, InteractionDisabled, Pressed};

/// Image handles for the four visual states of an image button.
///
/// `disable` may be left unset (`Handle::default()`) for call sites whose art
/// has no `_disable` frame: [`update_image_button_visuals`] then falls back
/// to `normal` and says so once in the log, rather than silently.
#[derive(Component, Default, Clone, FromTemplate)]
pub struct ImageButtonStyle {
    #[template(HandleTemplate<Image>)]
    pub normal: Handle<Image>,
    #[template(HandleTemplate<Image>)]
    pub hover: Handle<Image>,
    #[template(HandleTemplate<Image>)]
    pub press: Handle<Image>,
    #[template(HandleTemplate<Image>)]
    pub disable: Handle<Image>,
}

/// The label of the image that a loader gives for a file that is not there. A
/// name that stands in the data shows it; one that the data only implies, a
/// button's state or a piece of a frame, is left out ([`drawable`]).
pub const MISSING: &str = "missing";

/// The image of `handle`, once it is loaded and unless it is [`MISSING`].
pub(crate) fn drawable<'a>(images: &'a Assets<Image>, handle: &Handle<Image>) -> Option<&'a Image> {
    let image = images.get(handle)?;
    (image.texture_descriptor.label != Some(MISSING)).then_some(image)
}

/// The image of a ticked box: `com_checkbutton_on.ddj` next to the data's
/// `com_checkbutton_off.ddj`. While the box is [`Checked`], it takes the
/// place of `normal`, also for a state without its own image.
#[derive(Component, Clone)]
pub struct CheckedImage(pub Handle<Image>);

/// The name endings of a button's states, next to its base image.
pub const BUTTON_STATES: [&str; 3] = ["_focus", "_press", "_disable"];

impl ImageButtonStyle {
    /// The states of the button whose base image is `path` (`….ddj`), already
    /// loading as `normal`; `None` for a path that is no `.ddj`.
    pub fn from_base(
        asset_server: &AssetServer,
        path: &str,
        normal: Handle<Image>,
    ) -> Option<Self> {
        let stem = path.strip_suffix(".ddj")?;
        let [hover, press, disable] =
            BUTTON_STATES.map(|state| asset_server.load(format!("{stem}{state}.ddj")));
        Some(Self {
            normal,
            hover,
            press,
            disable,
        })
    }
}

pub fn update_image_button_visuals(
    images: Res<Assets<Image>>,
    mut query: Query<(
        &Hovered,
        Has<Pressed>,
        Has<InteractionDisabled>,
        Has<Checked>,
        &ImageButtonStyle,
        Option<&CheckedImage>,
        &mut ImageNode,
    )>,
) {
    for (hovered, pressed, disabled, checked, style, on, mut image) in query.iter_mut() {
        let base = match on {
            Some(on) if checked && drawable(&images, &on.0).is_some() => &on.0,
            _ => &style.normal,
        };
        let mut target = match (disabled, pressed, hovered.get()) {
            (true, _, _) => disabled_art(style),
            (_, true, _) => &style.press,
            (_, _, true) => &style.hover,
            _ => base,
        };
        if drawable(&images, target).is_none() {
            target = base;
        }
        if image.image != *target {
            image.image = target.clone();
        }
    }
}

/// What the label of a disabled button is written in, whatever color it has otherwise
/// [F OpenVSRO, e404152d5].
const DISABLED_LABEL: Color = Color::srgb_u8(230, 230, 230);

/// What the label of a disabled button was written in before.
#[derive(Component)]
pub struct EnabledColor(TextColor);

/// Writes the label of a disabled button in [`DISABLED_LABEL`] and gives it its own color back
/// once the button is enabled. A label that is still fading in has not got its own color yet
/// and is left alone.
pub fn update_button_labels(
    mut commands: Commands,
    buttons: Query<(&Children, Has<InteractionDisabled>), With<ImageButtonStyle>>,
    mut labels: Query<(&mut TextColor, Option<&EnabledColor>)>,
) {
    for (children, disabled) in &buttons {
        for label in children.iter() {
            let Ok((mut color, before)) = labels.get_mut(label) else {
                continue;
            };
            match (disabled, before) {
                (true, None) if color.0.is_fully_opaque() => {
                    commands.entity(label).try_insert(EnabledColor(*color));
                    color.0 = DISABLED_LABEL;
                }
                (false, Some(before)) => {
                    *color = before.0;
                    commands.entity(label).try_remove::<EnabledColor>();
                }
                _ => {}
            }
        }
    }
}

/// The `disable` slot, or `normal` when the call site has no `_disable` art.
/// The fallback is legitimate (not every button in the archive ships a
/// disabled frame), but it is reported once so an unset slot on art that
/// *does* have one cannot hide as "looks normal".
fn disabled_art(style: &ImageButtonStyle) -> &Handle<Image> {
    if style.disable == Handle::default() {
        warn_once!(
            "ui_v2: disabled button has no `disable` art, falling back to `normal` ({:?})",
            style.normal.path()
        );
        &style.normal
    } else {
        &style.disable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drive the real system in an `App`: the disabled arm used to resolve to
    /// `normal`, which is exactly the defect (#640) — a button that cannot be
    /// pressed looked like one that can.
    fn app_with_button(loaded: &[&str], state: impl Bundle) -> (App, Entity, ImageButtonStyle) {
        let mut app = App::new();
        // TaskPoolPlugin BEFORE AssetPlugin: `asset_server.load()` touches the
        // IoTaskPool, so the order decides green/red, not the test itself.
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        // `Image` alone: `ImagePlugin` would drag in the whole render stack.
        .init_asset::<Image>()
        .add_systems(Update, update_image_button_visuals);
        let assets = app.world().resource::<AssetServer>().clone();
        let normal: Handle<Image> = assets.load("x/b.ddj");
        let style = ImageButtonStyle::from_base(&assets, "x/b.ddj", normal.clone()).unwrap();
        // what has loaded, in place of a loader
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        for handle in [&style.normal, &style.hover, &style.press, &style.disable] {
            let path = handle.path().unwrap().to_string();
            if loaded.contains(&path.as_str()) {
                images.insert(handle, Image::default()).unwrap();
            }
        }
        let entity = app
            .world_mut()
            .spawn((
                state,
                style.clone(),
                ImageNode {
                    image: normal,
                    ..Default::default()
                },
            ))
            .id();
        app.update();
        (app, entity, style)
    }

    fn shown(app: &App, entity: Entity) -> Handle<Image> {
        app.world().get::<ImageNode>(entity).unwrap().image.clone()
    }

    #[test]
    fn the_states_lie_next_to_the_base_image() {
        let paths = |style: &ImageButtonStyle| {
            [&style.hover, &style.press, &style.disable].map(|h| h.path().unwrap().to_string())
        };
        let (_, _, style) = app_with_button(&[], Hovered::default());
        assert_eq!(
            paths(&style),
            ["x/b_focus.ddj", "x/b_press.ddj", "x/b_disable.ddj"]
        );
    }

    #[test]
    fn a_disabled_button_shows_the_disable_art() {
        let all = [
            "x/b.ddj",
            "x/b_focus.ddj",
            "x/b_press.ddj",
            "x/b_disable.ddj",
        ];
        let (app, entity, style) = app_with_button(&all, (Hovered(true), InteractionDisabled));
        assert_eq!(shown(&app, entity), style.disable);
        let (app, entity, style) = app_with_button(&all, (Hovered(true), Pressed));
        assert_eq!(shown(&app, entity), style.press);
        let (app, entity, style) = app_with_button(&all, Hovered(true));
        assert_eq!(shown(&app, entity), style.hover);
    }

    /// 218 buttons of the data have no `_disable` image: disabled, they show
    /// their base image instead of nothing.
    #[test]
    fn a_state_without_its_image_shows_the_base_image() {
        let (mut app, entity, style) = app_with_button(
            &["x/b.ddj", "x/b_focus.ddj"],
            (Hovered(true), InteractionDisabled),
        );
        assert_eq!(shown(&app, entity), style.normal);

        // nor does the image that stands in for the file
        let mut stand_in = Image::default();
        stand_in.texture_descriptor.label = Some(MISSING);
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        images.insert(&style.disable, stand_in).unwrap();
        app.update();
        assert_eq!(shown(&app, entity), style.normal);
    }

    #[test]
    fn a_disabled_button_without_disable_art_falls_back_to_normal() {
        let (mut app, entity, mut style) = app_with_button(&["x/b.ddj"], Hovered::default());
        style.disable = Handle::default();
        app.world_mut()
            .entity_mut(entity)
            .insert((style.clone(), InteractionDisabled));
        app.update();
        assert_eq!(shown(&app, entity), style.normal);
    }

    #[test]
    fn the_label_of_a_disabled_button_can_be_read() {
        let mut app = App::new();
        app.add_systems(Update, update_button_labels);
        let own = TextColor(Color::srgb_u8(254, 251, 216));
        let label = app.world_mut().spawn((Text::new("Repair"), own)).id();
        let button = (ImageButtonStyle::default(), InteractionDisabled);
        let button = app.world_mut().spawn(button).add_child(label).id();
        app.update();
        let written = |app: &App| *app.world().get::<TextColor>(label).unwrap();
        assert_eq!(written(&app), TextColor(DISABLED_LABEL));

        let mut button = app.world_mut().entity_mut(button);
        button.remove::<InteractionDisabled>();
        app.update();
        assert_eq!(written(&app), own);
    }

    /// "Select" of the server list is disabled before its label has faded in.
    #[test]
    fn a_label_that_faded_in_on_a_disabled_button_can_be_read_once_it_is_enabled() {
        let mut app = App::new();
        app.add_systems(Update, update_button_labels);
        let faded_out = (Text::new("Select"), TextColor(Color::NONE));
        let label = app.world_mut().spawn(faded_out).id();
        let button = (ImageButtonStyle::default(), InteractionDisabled);
        let button = app.world_mut().spawn(button).add_child(label).id();
        app.update();
        app.world_mut()
            .entity_mut(label)
            .insert(TextColor(Color::WHITE));
        app.update();
        app.world_mut()
            .entity_mut(button)
            .remove::<InteractionDisabled>();
        app.update();
        let written = app.world().get::<TextColor>(label).unwrap();
        assert_eq!(*written, TextColor(Color::WHITE));
    }

    /// The one registration: `HudLayoutPlugin` runs the state system in
    /// every scene, so a layout's button in the game world shows `_press`
    /// while pressed (Bevy 0.20 has no `Interaction`; the widget sets
    /// `Pressed`).
    #[test]
    fn a_layout_button_shows_its_press_image_under_the_hud_plugin() {
        use sro_layout::preprocess::Defines;
        use sro_layout::tree::read_resinfo;

        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .add_plugins(crate::layout::HudLayoutPlugin);
        let text = "Interface Text\nSection = Create,\"0,0,100,40\",\"0\"\n{\n\
                    GDR_OK:CIFButton\n{\nRect=RECT,\"10,10,44,20\"\n\
                    DDJ=STRING,\"interface\\\\x\\\\b.ddj\"\n}\n}\n";
        let doc = read_resinfo("ifx.txt", text.as_bytes(), &Defines::default()).unwrap();
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let parent = world.spawn(Node::default()).id();
        let strings: std::collections::HashMap<String, String> = Default::default();
        let (button, _) = crate::layout::spawn_node(
            &mut world.commands(),
            &server,
            &strings,
            &TextFont::default(),
            &doc.windows[0].root[0],
            parent,
            1.0,
        );
        world.flush();
        let style = world.get::<ImageButtonStyle>(button).unwrap().clone();
        let mut images = world.resource_mut::<Assets<Image>>();
        for handle in [&style.normal, &style.press] {
            images.insert(handle, Image::default()).unwrap();
        }
        world.entity_mut(button).insert((Hovered(true), Pressed));
        app.update();
        assert_eq!(shown(&app, button), style.press);
        assert_eq!(
            style.press.path().unwrap().to_string(),
            "media://interface/x/b_press.ddj"
        );
    }

    /// KONZEPT/06 §6.2.3 "Knopfzustaende", Daten-Lauf: how many of each
    /// `CIFButton`'s 4 images (base + [`BUTTON_STATES`]) are in Media.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p sro_ui skin -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn every_button_counts_its_state_images() {
        use std::collections::BTreeMap;
        use std::path::{Path, PathBuf};

        use sro_layout::preprocess::Defines;
        use sro_layout::resinfo::DEFINE_FILE;
        use sro_layout::tree::{read_resinfo, Art, LayoutNode};
        use sro_textdata::decode_textdata;

        fn buttons(nodes: &[LayoutNode], media: &Path, out: &mut BTreeMap<usize, usize>) {
            for node in nodes {
                if let (Art::Image(path), "CIFButton") = (&node.art, node.class.as_str()) {
                    let path = crate::layout::media_path(path);
                    let path = path.strip_prefix("media://").unwrap();
                    if let Some(stem) = path.strip_suffix(".ddj") {
                        let images = [""]
                            .iter()
                            .chain(&BUTTON_STATES)
                            .filter(|state| media.join(format!("{stem}{state}.ddj")).exists())
                            .count();
                        let base = media.join(path).exists();
                        *out.entry(if base { images } else { 0 }).or_default() += 1;
                    }
                }
                buttons(&node.children, media, out);
            }
        }
        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defines = Defines::parse(&decode_textdata(
            &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
        ));
        let mut counts = BTreeMap::new();
        for entry in std::fs::read_dir(media.join("resinfo")).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if let Ok(doc) = read_resinfo(&name, &std::fs::read(&path).unwrap(), &defines) {
                for window in &doc.windows {
                    buttons(&window.root, &media, &mut counts);
                }
            }
        }
        // images in Media -> buttons; 0 = the base image is missing
        println!("buttons by state images: {counts:?}");
        let counts: Vec<_> = counts.into_iter().collect();
        assert_eq!(counts, [(0, 4), (2, 2), (3, 208), (4, 286)]);
    }
}
