//! The one tooltip (KONZEPT/06 §6.2.6): a control carries [`TooltipSource`],
//! and while the pointer is over it one bubble shows its lines, framed by
//! the data's `frame_tooltip_` pieces, beside the control.
//!
//! Idea: a window says only *what* its tooltip reads ([`Tooltip`], plain data
//! that a binding test can check); where the bubble stands and what it looks
//! like is this module's. The bubble is laid out once hidden, so its size is
//! known, then placed at the control's lower right, kept on the screen, and
//! framed. It shows at once: the original's delay is not known, and no delay
//! is the one value that needs no invented number.

use bevy::prelude::*;
use bevy::ui::{
    ComputedUiRenderTargetInfo, ComputedUiTargetCamera, UiGlobalTransform, UiTargetCamera,
};

use crate::layout::{media_path, LayoutFrame};
use crate::windows::UiStringsSource;

/// The frame of every tooltip of the data (8 pieces).
const FRAME: &str = "interface\\frame\\frame_tooltip_";
/// Room between the frame and the text, in pixels. Ours: the frame pieces
/// draw the edge, the data gives no inner margin.
const INSET: f32 = 6.0;
/// **Ours**: a sentence breaks here. The longest help of the options is 1325 wide on one line.
const WIDEST: f32 = 400.0;

/// One line's text: a `textuisystem.txt` key, or text as it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TipText {
    Key(String),
    Plain(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TipLine {
    pub text: TipText,
    /// `0xRRGGBB`; `None` is the bubble's text colour.
    pub color: Option<u32>,
}

/// What a tooltip reads, line by line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tooltip {
    pub lines: Vec<TipLine>,
}

impl Tooltip {
    /// One line of text as it stands.
    pub fn plain(text: impl Into<String>) -> Self {
        let text = TipText::Plain(text.into());
        Self {
            lines: vec![TipLine { text, color: None }],
        }
    }
}

/// The tooltip of the control it sits on.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct TooltipSource(pub Tooltip);

/// Font, text colour and layer of the bubble; the client sets them.
#[derive(Resource, Debug, Clone)]
pub struct TooltipLook {
    pub font: TextFont,
    pub color: Color,
    pub layer: GlobalZIndex,
}

impl Default for TooltipLook {
    fn default() -> Self {
        Self {
            font: TextFont::default(),
            color: Color::WHITE,
            layer: GlobalZIndex(i32::MAX - 1),
        }
    }
}

/// The control the pointer is over, if it has a tooltip, and its bubble.
#[derive(Resource, Debug, Default)]
pub struct ShownTooltip {
    pub owner: Option<Entity>,
    bubble: Option<Entity>,
}

/// A bubble laid out but not yet placed.
#[derive(Component)]
struct Unplaced;

/// The tooltip service; `S` holds the client's text table.
pub struct TooltipPlugin<S>(std::marker::PhantomData<S>);

impl<S> Default for TooltipPlugin<S> {
    fn default() -> Self {
        Self(std::marker::PhantomData)
    }
}

impl<S: UiStringsSource> Plugin for TooltipPlugin<S> {
    fn build(&self, app: &mut App) {
        app.init_resource::<ShownTooltip>()
            .init_resource::<TooltipLook>()
            .add_observer(watch_owner)
            .add_systems(Update, (build_bubble::<S>, place_bubble).chain());
    }
}

/// A control that gets a tooltip shows it while the pointer is over it.
fn watch_owner(add: On<Add<TooltipSource>>, mut commands: Commands) {
    let owner = add.entity;
    commands
        .entity(owner)
        .observe(
            move |mut over: On<PointerOver>, mut shown: ResMut<ShownTooltip>| {
                // the innermost control with a tooltip is the one meant
                over.propagate(false);
                shown.owner = Some(owner);
            },
        )
        .observe(move |_: On<PointerOut>, mut shown: ResMut<ShownTooltip>| {
            if shown.owner == Some(owner) {
                shown.owner = None;
            }
        });
}

/// The text of each line, keys looked up (an unknown key stands as it is).
pub fn line_texts(tooltip: &Tooltip, strings: &dyn crate::strings::UiStrings) -> Vec<String> {
    let text = |line: &TipLine| match &line.text {
        TipText::Key(key) => strings.get(key).unwrap_or(key).to_owned(),
        TipText::Plain(text) => text.clone(),
    };
    tooltip.lines.iter().map(text).collect()
}

/// Where a bubble of `size` stands beside the control `owner` (its min and
/// max corner), on a screen of `screen`: at the control's lower right, moved
/// back onto the screen where it would leave it. All in logical pixels.
pub fn place(owner: Rect, size: Vec2, screen: Vec2) -> Vec2 {
    let at = owner.max;
    at.min(screen - size).max(Vec2::ZERO)
}

/// Builds the bubble when the control under the pointer changes, hidden until
/// it is placed.
fn build_bubble<S: UiStringsSource>(
    mut shown: ResMut<ShownTooltip>,
    sources: Query<(&TooltipSource, Option<&ComputedUiTargetCamera>)>,
    strings: Res<S>,
    look: Res<TooltipLook>,
    mut commands: Commands,
) {
    if !shown.is_changed() {
        return;
    }
    if let Some(old) = shown.bypass_change_detection().bubble.take() {
        commands.entity(old).try_despawn();
    }
    let Some((source, camera)) = shown.owner.and_then(|owner| sources.get(owner).ok()) else {
        return;
    };
    let colors = source.0.lines.iter().map(|line| match line.color {
        Some(rgb) => Color::srgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8),
        None => look.color,
    });
    let texts = line_texts(&source.0, strings.ui_strings());
    let mut bubble = commands.spawn((
        Name::new("Tooltip"),
        Node {
            position_type: PositionType::Absolute,
            max_width: Val::Px(WIDEST),
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(Val::Px(INSET)),
            ..default()
        },
        look.layer,
        Visibility::Hidden,
        Pickable::IGNORE,
        Unplaced,
    ));
    if let Some(camera) = camera.and_then(ComputedUiTargetCamera::get) {
        bubble.insert(UiTargetCamera(camera));
    }
    bubble.with_children(|bubble| {
        for (text, color) in texts.into_iter().zip(colors) {
            bubble.spawn((Text::new(text), look.font.clone(), TextColor(color)));
        }
    });
    let bubble = bubble.id();
    shown.bypass_change_detection().bubble = Some(bubble);
}

/// Places a laid-out bubble beside its control and frames it.
fn place_bubble(
    shown: Res<ShownTooltip>,
    asset_server: Res<AssetServer>,
    mut bubbles: Query<(Entity, &ComputedNode, &mut Node, &mut Visibility), With<Unplaced>>,
    owners: Query<(
        &ComputedNode,
        &UiGlobalTransform,
        &ComputedUiRenderTargetInfo,
    )>,
    mut commands: Commands,
) {
    let (Some(bubble), Some(owner)) = (shown.bubble, shown.owner) else {
        return;
    };
    let Ok((entity, laid_out, mut node, mut visibility)) = bubbles.get_mut(bubble) else {
        return;
    };
    let Ok((computed, transform, target)) = owners.get(owner) else {
        return;
    };
    if laid_out.size() == Vec2::ZERO {
        return;
    }
    let logical = computed.inverse_scale_factor();
    let owner_rect =
        Rect::from_center_size(transform.translation * logical, computed.size() * logical);
    let size = laid_out.size() * laid_out.inverse_scale_factor();
    let at = place(owner_rect, size, target.logical_size());
    node.left = Val::Px(at.x);
    node.top = Val::Px(at.y);
    *visibility = Visibility::Inherited;
    let frame = LayoutFrame::of(&asset_server, &media_path(FRAME), size, 1.0);
    commands.entity(entity).remove::<Unplaced>().insert(frame);
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// Beside the control at its lower right; at the screen's edge it moves
    /// back onto the screen, never off its top or left.
    #[test]
    fn a_bubble_stands_beside_its_control_and_on_the_screen() {
        let screen = Vec2::new(1024.0, 768.0);
        let size = Vec2::new(200.0, 60.0);
        let control = Rect::new(100.0, 100.0, 132.0, 132.0);
        assert_eq!(place(control, size, screen), Vec2::new(132.0, 132.0));
        let corner = Rect::new(950.0, 740.0, 982.0, 760.0);
        assert_eq!(place(corner, size, screen), Vec2::new(824.0, 708.0));
        let huge = Vec2::new(2000.0, 60.0);
        assert_eq!(place(control, huge, screen).x, 0.0);
    }

    /// A key is looked up, an unknown key and plain text stand as they are.
    #[test]
    fn keys_are_looked_up() {
        let strings = HashMap::from([("UIIT_A".to_string(), "Alpha".to_string())]);
        let line = |text| TipLine { text, color: None };
        let tooltip = Tooltip {
            lines: vec![
                line(TipText::Key("UIIT_A".into())),
                line(TipText::Key("UIIT_NONE".into())),
                line(TipText::Plain("as is".into())),
            ],
        };
        assert_eq!(
            line_texts(&tooltip, &strings),
            ["Alpha", "UIIT_NONE", "as is"]
        );
    }

    #[derive(Resource, Default)]
    struct NoStrings;

    impl crate::strings::UiStrings for NoStrings {
        fn get(&self, _: &str) -> Option<&str> {
            None
        }
    }

    impl UiStringsSource for NoStrings {
        fn ui_strings(&self) -> &dyn crate::strings::UiStrings {
            self
        }
    }

    /// One bubble for the control under the pointer, with its lines; none
    /// once the pointer has left.
    #[test]
    fn the_bubble_follows_the_owner() {
        let mut app = App::new();
        app.init_resource::<NoStrings>()
            .init_resource::<ShownTooltip>()
            .init_resource::<TooltipLook>()
            .add_systems(Update, build_bubble::<NoStrings>);
        let owner = app
            .world_mut()
            .spawn(TooltipSource(Tooltip::plain("Shadow quality")))
            .id();
        app.world_mut().resource_mut::<ShownTooltip>().owner = Some(owner);
        app.update();
        let mut texts = app.world_mut().query::<&Text>();
        let shown: Vec<_> = texts.iter(app.world()).map(|t| t.0.clone()).collect();
        assert_eq!(shown, ["Shadow quality"]);

        app.world_mut().resource_mut::<ShownTooltip>().owner = None;
        app.update();
        assert_eq!(texts.iter(app.world()).count(), 0);
    }
}
