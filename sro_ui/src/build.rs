//! The one window renderer (KONZEPT/06 §6.2): a window of the layout tree
//! becomes Bevy UI nodes, every control from its own node.
//!
//! Idea: a window does no layout by hand. Its root takes the window's rect,
//! each control its node's rect, art and text (the same step as
//! [`spawn_controls`](crate::layout::spawn_controls)); a `.2dt` child sits
//! under its parent, as the tree holds it relative to that parent. A size
//! the data leaves at 0 is the image's, set once the image has loaded
//! (`LayoutArt`). Everything is in design-space pixels: the scale is the
//! window's as a whole (§6.2.4), not each number's.

use bevy::prelude::*;
use sro_layout::tree::{LayoutNode, LayoutWindow};

use crate::layout::{spawn_node, LayoutEntities};
use crate::node::abs_node;
use crate::strings::UiStrings;

/// Spawn `window` with all its controls; returns the window's root node and
/// the controls by key, name and `ID`.
pub fn spawn_window(
    commands: &mut Commands,
    asset_server: &AssetServer,
    strings: &dyn UiStrings,
    font: &TextFont,
    window: &LayoutWindow,
) -> (Entity, LayoutEntities) {
    let r = window.rect;
    let root = commands
        .spawn((
            Name::new(window.section.clone()),
            abs_node((r.x as f32, r.y as f32, r.w as f32, r.h as f32), 1.0),
            Pickable::IGNORE,
        ))
        .id();
    let mut out = LayoutEntities::default();
    let mut cx = Spawn {
        commands,
        asset_server,
        strings,
        font,
        out: &mut out,
    };
    cx.nodes(&window.root, root);
    (root, out)
}

struct Spawn<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    asset_server: &'a AssetServer,
    strings: &'a dyn UiStrings,
    font: &'a TextFont,
    out: &'a mut LayoutEntities,
}

impl Spawn<'_, '_, '_> {
    /// Back to front, as the tree lists them: Bevy draws a later sibling on top.
    fn nodes(&mut self, nodes: &[LayoutNode], parent: Entity) {
        for node in nodes {
            let (entity, text) = spawn_node(
                self.commands,
                self.asset_server,
                self.strings,
                self.font,
                node,
                parent,
                1.0,
            );
            self.out.by_key.insert(node.key.clone(), entity);
            self.out.by_name.insert(node.name.clone(), entity);
            self.out.by_id.insert(node.id, entity);
            if let Some(text) = text {
                self.out.text_by_id.insert(node.id, text);
            }
            self.nodes(&node.children, entity);
        }
    }
}

#[cfg(test)]
mod test {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use bevy::camera::{ComputedCameraValues, RenderTargetInfo, Viewport};
    use bevy::ui::{ComputedNode, UiGlobalTransform};
    use sro_layout::preprocess::Defines;
    use sro_layout::resinfo::DEFINE_FILE;
    use sro_layout::tree::{read_resinfo, CtlKey, IRect};
    use sro_textdata::decode_textdata;

    use super::*;
    use crate::layout::LayoutArt;

    /// Bevy UI without a GPU or a window: the camera is told its target size,
    /// so the layout runs (set-up of the client's inventory layout test).
    fn ui_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::asset::AssetPlugin::default(),
            bevy::image::ImagePlugin::default(),
            bevy::transform::TransformPlugin,
            bevy::camera::visibility::VisibilityPlugin,
            bevy::text::TextPlugin,
            bevy::window::WindowPlugin {
                primary_window: None,
                exit_condition: bevy::window::ExitCondition::DontExit,
                ..default()
            },
            bevy::input::InputPlugin,
            bevy::picking::DefaultPickingPlugins,
            bevy::ui::UiPlugin,
        ))
        .init_asset::<bevy::image::TextureAtlasLayout>()
        .init_asset::<Mesh>()
        .init_asset::<bevy::mesh::skinning::SkinnedMeshInverseBindposes>();
        let target = UVec2::new(2048, 2048);
        app.world_mut().spawn((
            Camera2d,
            Camera {
                computed: ComputedCameraValues {
                    target_info: Some(RenderTargetInfo {
                        physical_size: target,
                        scale_factor: 1.0,
                    }),
                    ..default()
                },
                viewport: Some(Viewport {
                    physical_size: target,
                    ..default()
                }),
                ..default()
            },
        ));
        app
    }

    fn build(app: &mut App, window: &LayoutWindow) -> (Entity, LayoutEntities) {
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let mut queue = bevy::ecs::world::CommandQueue::default();
        let strings: HashMap<String, String> = HashMap::new();
        let spawned = spawn_window(
            &mut Commands::new(&mut queue, world),
            &server,
            &strings,
            &TextFont::default(),
            window,
        );
        queue.apply(world);
        app.update();
        spawned
    }

    /// Every node's rect in window pixels, a child's offset by its parents'.
    fn tree_rects(nodes: &[LayoutNode], at: IVec2, out: &mut Vec<(CtlKey, IRect)>) {
        for node in nodes {
            let r = node.rect;
            out.push((
                node.key.clone(),
                IRect {
                    x: at.x + r.x,
                    y: at.y + r.y,
                    ..r
                },
            ));
            tree_rects(&node.children, at + IVec2::new(r.x, r.y), out);
        }
    }

    /// What Bevy laid out for `entity`, in pixels from `origin`.
    fn laid_out(world: &World, entity: Entity, origin: Vec2) -> IRect {
        let size = world.get::<ComputedNode>(entity).unwrap().size();
        let min = world.get::<UiGlobalTransform>(entity).unwrap().translation - size / 2.0;
        let (at, size) = ((min - origin).round(), size.round());
        IRect {
            x: at.x as i32,
            y: at.y as i32,
            w: size.x as i32,
            h: size.y as i32,
        }
    }

    /// Each control is laid out at its rect from the tree, or waits for its
    /// art when the data gives it no size. Returns (laid out, waiting).
    fn check(
        world: &World,
        window: &LayoutWindow,
        root: Entity,
        spawned: &LayoutEntities,
    ) -> (usize, usize) {
        let r = window.rect;
        let origin = Vec2::new(r.x as f32, r.y as f32);
        assert_eq!(laid_out(world, root, Vec2::ZERO), r, "window root");
        let mut want = Vec::new();
        tree_rects(&window.root, IVec2::ZERO, &mut want);
        assert_eq!(spawned.by_key.len(), want.len(), "one entity per node");
        let (mut placed, mut waiting) = (0, 0);
        for (key, rect) in want {
            let entity = spawned.by_key[&key];
            if rect.w == 0 || rect.h == 0 {
                assert!(
                    world.get::<LayoutArt>(entity).is_some(),
                    "{key:?} waits for its art"
                );
                waiting += 1;
            } else {
                assert_eq!(laid_out(world, entity, origin), rect, "{key:?}");
                placed += 1;
            }
        }
        (placed, waiting)
    }

    fn block(name: &str, class: &str, rect: &str, ddj: &str) -> String {
        format!("{name}:{class}\n{{\nRect=RECT,\"{rect}\"\nDDJ=STRING,\"{ddj}\"\n}}\n")
    }

    /// A resinfo window with a label, an image, a frame and an art-sized
    /// image; one `.2dt`-style child under the label.
    #[test]
    fn a_window_is_laid_out_from_its_tree() {
        let text = format!(
            "Interface Text\nSection = Create,\"100,50,300,200\",\"0\"\n{{\n{}{}{}{}}}\n",
            block("GDR_LABEL", "CIFStatic", "14,11,70,12", ""),
            block(
                "GDR_BOX",
                "CIFStatic",
                "0,150,300,36",
                "interface\\\\x\\\\box.ddj"
            ),
            block(
                "GDR_FRAME",
                "CIFFrame",
                "6,29,288,120",
                "interface\\\\frame\\\\x_"
            ),
            block(
                "GDR_ICON",
                "CIFStatic",
                "40,60,0,0",
                "interface\\\\x\\\\icon.ddj"
            ),
        );
        let mut doc = read_resinfo("ifx.txt", text.as_bytes(), &Defines::default()).unwrap();
        let window = &mut doc.windows[0];
        let mut child = window.root[0].clone();
        (child.key, child.name, child.rect) = (
            CtlKey("GDR_CHILD".into()),
            "GDR_CHILD".into(),
            IRect {
                x: 5,
                y: 6,
                w: 20,
                h: 10,
            },
        );
        window.root[3].children.push(child);

        let mut app = ui_app();
        let (root, spawned) = build(&mut app, window);
        let world = app.world();
        assert_eq!(check(world, window, root, &spawned), (4, 1));
        // back to front as in the tree, the first listed control on top
        let order: Vec<_> = window.root.iter().map(|n| spawned.by_key[&n.key]).collect();
        assert_eq!(world.get::<Children>(root).unwrap()[..], order[..]);
        assert_eq!(
            world
                .get::<ChildOf>(spawned.by_name["GDR_CHILD"])
                .unwrap()
                .parent(),
            spawned.by_name["GDR_LABEL"]
        );
    }

    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p sro_ui ifexchange -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn ifexchange_is_laid_out_from_its_tree() {
        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defines = Defines::parse(&decode_textdata(
            &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
        ));
        let bytes = std::fs::read(media.join("resinfo/ifexchange.txt")).unwrap();
        let doc = read_resinfo("ifexchange.txt", &bytes, &defines).unwrap();
        let mut app = ui_app();
        for window in &doc.windows {
            let (root, spawned) = build(&mut app, window);
            let (placed, waiting) = check(app.world(), window, root, &spawned);
            println!(
                "ifexchange {}: {placed} at their rect, {waiting} wait for art",
                window.section
            );
        }
    }
}
