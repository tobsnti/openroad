//! The one tooltip: a control carries [`TooltipSource`],
//! and while the pointer is over it one bubble shows its lines, framed by
//! the data's `frame_tooltip_` pieces, beside the control.
//!
//! Idea: a window says only *what* its tooltip reads ([`Tooltip`], plain data
//! that a binding test can check); where the bubble stands and what it looks
//! like is this module's. Whose tooltip shows is looked up each frame from
//! the entity under the pointer, up to the first control with one, so a
//! control may get, change and lose its tooltip while the pointer rests on
//! it, as a cell does with its item. The bubble is laid out once hidden, so
//! its size is known, then placed at the control's lower right, or on the
//! control where there is no room below ([`place`]), and framed. It shows at once: the original's delay is not known,
//! and no delay is the one value that needs no invented number.

use bevy::prelude::*;
use bevy::ui::{
    ComputedUiRenderTargetInfo, ComputedUiTargetCamera, UiGlobalTransform, UiTargetCamera,
};

use crate::command::CarriedIcon;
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

/// The entity under the pointer, the control at or above it whose tooltip
/// shows, and its bubble.
#[derive(Resource, Debug, Default)]
pub struct ShownTooltip {
    pub owner: Option<Entity>,
    under: Option<Entity>,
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
            .add_observer(pointer_over)
            .add_observer(pointer_out)
            .add_systems(
                Update,
                (find_owner, build_bubble::<S>, place_bubble).chain(),
            );
    }
}

/// The pointer came over an entity. A global observer sees the event at
/// every entity it rises through; the first is the one under the pointer.
fn pointer_over(over: On<PointerOver>, mut shown: ResMut<ShownTooltip>) {
    if over.entity == over.original_event_target() {
        shown.bypass_change_detection().under = Some(over.entity);
    }
}

fn pointer_out(out: On<PointerOut>, mut shown: ResMut<ShownTooltip>) {
    if out.entity == out.original_event_target() && shown.under == Some(out.entity) {
        shown.bypass_change_detection().under = None;
    }
}

/// The innermost control with a tooltip at or above the entity under the
/// pointer, a few steps up; none while an icon is carried, as the old
/// inventory showed none while dragging.
fn find_owner(
    sources: Query<(), With<TooltipSource>>,
    parents: Query<&ChildOf>,
    carried: Query<(), With<CarriedIcon>>,
    mut shown: ResMut<ShownTooltip>,
) {
    let under = shown.under.filter(|_| carried.is_empty());
    let mut up = std::iter::successors(under, |&e| parents.get(e).ok().map(ChildOf::parent));
    let owner = up.find(|&e| sources.contains(e));
    if shown.owner != owner {
        shown.owner = owner;
    }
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
/// max corner), on a screen of `screen`: at the control's lower right. With
/// no room below it stands on the control, left edges in line: pushed up
/// beside it, it would cover the neighbours, as in the bar at the bottom.
/// Too tall for that as well, it is moved back onto the screen. All in
/// logical pixels.
pub fn place(owner: Rect, size: Vec2, screen: Vec2) -> Vec2 {
    let above = owner.min.y - size.y;
    let at = if owner.max.y + size.y > screen.y && above >= 0.0 {
        Vec2::new(owner.min.x, above)
    } else {
        owner.max
    };
    at.min(screen - size).max(Vec2::ZERO)
}

/// Builds the bubble when the owner or its tooltip changes, hidden until it
/// is placed.
fn build_bubble<S: UiStringsSource>(
    mut shown: ResMut<ShownTooltip>,
    sources: Query<(Ref<TooltipSource>, Option<&ComputedUiTargetCamera>)>,
    strings: Res<S>,
    look: Res<TooltipLook>,
    mut commands: Commands,
) {
    let owned = shown.owner.and_then(|owner| sources.get(owner).ok());
    let edited = owned
        .as_ref()
        .is_some_and(|(source, _)| source.is_changed());
    if !shown.is_changed() && !edited {
        return;
    }
    if let Some(old) = shown.bypass_change_detection().bubble.take() {
        commands.entity(old).try_despawn();
    }
    let Some((source, camera)) = owned else {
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
    // The width ends at each line, not at the bubble: a column measures the height of its
    // children in the room it is given, here the whole screen, and only then takes its own
    // `max_width`. A sentence of two lines would get a bubble of one.
    let line = Node {
        max_width: Val::Px(WIDEST - 2.0 * INSET),
        ..default()
    };
    bubble.with_children(|bubble| {
        for (text, color) in texts.into_iter().zip(colors) {
            let look = (look.font.clone(), TextColor(color));
            bubble.spawn((Text::new(text), look, line.clone()));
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

    use bevy::camera::NormalizedRenderTarget;
    use bevy::picking::backend::HitData;
    use bevy::picking::pointer::{Location, PointerId};

    use super::*;

    /// Beside the control at its lower right, and on it at the lower edge of
    /// the screen; one too tall for both moves back onto the screen, never
    /// off its top or left.
    #[test]
    fn a_bubble_stands_beside_its_control_and_on_the_screen() {
        let screen = Vec2::new(1024.0, 768.0);
        let size = Vec2::new(200.0, 60.0);
        let control = Rect::new(100.0, 100.0, 132.0, 132.0);
        assert_eq!(place(control, size, screen), Vec2::new(132.0, 132.0));
        let corner = Rect::new(950.0, 740.0, 982.0, 760.0);
        assert_eq!(place(corner, size, screen), Vec2::new(824.0, 680.0));
        let bar = Rect::new(300.0, 740.0, 400.0, 760.0);
        assert_eq!(place(bar, size, screen), Vec2::new(300.0, 680.0));
        let tall = Vec2::new(200.0, 750.0);
        assert_eq!(place(bar, tall, screen), Vec2::new(400.0, 18.0));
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

    /// An app with what shows the bubble, without what places it.
    fn bubble_app() -> App {
        let mut app = App::new();
        app.init_resource::<NoStrings>()
            .init_resource::<ShownTooltip>()
            .init_resource::<TooltipLook>()
            .add_observer(pointer_over)
            .add_observer(pointer_out)
            .add_systems(Update, (find_owner, build_bubble::<NoStrings>).chain());
        app
    }

    /// The mouse comes over `entity`, or leaves it.
    fn hover(world: &mut World, entity: Entity, over: bool) {
        let target = NormalizedRenderTarget::None {
            width: 800,
            height: 600,
        };
        let at = Location {
            target,
            position: Vec2::ZERO,
        };
        let pointer = Pointer::new(PointerId::Mouse, at);
        let hit = HitData::new(Entity::PLACEHOLDER, 0.0, None, None);
        if over {
            world.trigger(PointerOver {
                entity,
                pointer,
                hit,
            });
        } else {
            world.trigger(PointerOut {
                entity,
                pointer,
                hit,
            });
        }
    }

    /// The lines the bubble shows after the next frame.
    fn bubble(app: &mut App) -> Vec<String> {
        app.update();
        let mut texts = app.world_mut().query::<&Text>();
        texts.iter(app.world()).map(|t| t.0.clone()).collect()
    }

    fn tip(text: &str) -> TooltipSource {
        TooltipSource(Tooltip::plain(text))
    }

    /// Over a cell without a tooltip, its lattice's shows; the cell's own as
    /// soon as it gets one, and anew as it changes or goes, while the pointer
    /// rests there; none once the pointer has left.
    #[test]
    fn the_innermost_tooltip_under_the_pointer_shows() {
        let mut app = bubble_app();
        let world = app.world_mut();
        let lattice = world.spawn(tip("Bag")).id();
        let cell = world.spawn(ChildOf(lattice)).id();
        hover(world, cell, true);
        assert_eq!(bubble(&mut app), ["Bag"]);
        app.world_mut().entity_mut(cell).insert(tip("Sword"));
        assert_eq!(bubble(&mut app), ["Sword"]);
        app.world_mut().entity_mut(cell).insert(tip("Sword +1"));
        assert_eq!(bubble(&mut app), ["Sword +1"]);
        app.world_mut().entity_mut(cell).remove::<TooltipSource>();
        assert_eq!(bubble(&mut app), ["Bag"]);
        hover(app.world_mut(), cell, false);
        assert!(bubble(&mut app).is_empty());
    }

    /// While an icon is carried no tooltip shows; once it is put down, the
    /// one under the pointer shows again.
    #[test]
    fn no_tooltip_shows_while_an_icon_is_carried() {
        let mut app = bubble_app();
        let world = app.world_mut();
        let cell = world.spawn(tip("Sword")).id();
        hover(world, cell, true);
        let icon = world.spawn(CarriedIcon).id();
        assert!(bubble(&mut app).is_empty());
        app.world_mut().despawn(icon);
        assert_eq!(bubble(&mut app), ["Sword"]);
    }
}
