//! The one window renderer (KONZEPT/06 §6.2): a window of the layout tree
//! becomes Bevy UI nodes, every control from its own node.
//!
//! Idea: a window does no layout by hand. Its root takes the window's rect,
//! each control its node's rect, art and text (the same step as
//! [`spawn_controls`](crate::layout::spawn_controls)); a `.2dt` child sits
//! under its parent, as the tree holds it relative to that parent. A size
//! the data leaves at 0 is the image's, set once the image has loaded
//! (`LayoutArt`). The tree is in design-space pixels, and one scale is the
//! window's as a whole (§6.2.4).

use bevy::prelude::*;
use sro_layout::tree::{LayoutNode, LayoutWindow};

use crate::layout::{spawn_node, LayoutEntities};
use crate::node::abs_node;
use crate::strings::UiStrings;

/// Spawn `window` with all its controls, `s` times as large as in the data;
/// returns the window's root node and the controls by key, name and `ID`.
pub fn spawn_window(
    commands: &mut Commands,
    asset_server: &AssetServer,
    strings: &dyn UiStrings,
    font: &TextFont,
    window: &LayoutWindow,
    s: f32,
) -> (Entity, LayoutEntities) {
    let r = window.rect;
    let root = commands
        .spawn((
            Name::new(window.section.clone()),
            abs_node((r.x as f32, r.y as f32, r.w as f32, r.h as f32), s),
            Pickable::IGNORE,
        ))
        .id();
    let mut out = LayoutEntities::default();
    let mut cx = Spawn {
        commands,
        asset_server,
        strings,
        font,
        s,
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
    s: f32,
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
                self.s,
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
pub(crate) mod test {
    use std::collections::{BTreeMap, HashMap};
    use std::path::PathBuf;

    use bevy::camera::{ComputedCameraValues, RenderTargetInfo, Viewport};
    use bevy::ui::{ComputedNode, UiGlobalTransform};
    use sro_layout::preprocess::Defines;
    use sro_layout::resinfo::DEFINE_FILE;
    use sro_layout::tree::{read_resinfo, CtlKey, IRect};
    use sro_textdata::decode_textdata;

    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    use sro_layout::tree::Art;

    use super::*;
    use crate::layout::{
        media_path, uv_pixel_rect, HudLayoutPlugin, LayoutArt, LayoutFrame, FRAME_PIECES,
    };

    /// Image sizes by Media path (`interface/x/box.ddj`), as the loader would
    /// find them.
    type Sizes<'a> = &'a dyn Fn(&str) -> Option<UVec2>;

    /// Bevy UI without a GPU or a window: the camera is told its target size,
    /// so the layout runs (set-up of the client's inventory layout test).
    /// No image loads (there is no `media` source); [`give_art`] stands in.
    pub(crate) fn ui_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            HudLayoutPlugin,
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
        let spawned = spawn(app, window, 1.0);
        app.update();
        spawned
    }

    fn spawn(app: &mut App, window: &LayoutWindow, s: f32) -> (Entity, LayoutEntities) {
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
            s,
        );
        queue.apply(world);
        spawned
    }

    /// Every node's rect in window pixels, a child's offset by its parents'.
    fn tree_rects<'a>(nodes: &'a [LayoutNode], at: IVec2, out: &mut Vec<(&'a LayoutNode, IRect)>) {
        for node in nodes {
            let r = node.rect;
            out.push((
                node,
                IRect {
                    x: at.x + r.x,
                    y: at.y + r.y,
                    ..r
                },
            ));
            tree_rects(&node.children, at + IVec2::new(r.x, r.y), out);
        }
    }

    fn asset_path(media: &str) -> &str {
        media.strip_prefix("media://").unwrap_or(media)
    }

    /// The size an image control takes from its art: the image's, or its UV cut's.
    fn art_size(node: &LayoutNode, sizes: Sizes) -> Option<IVec2> {
        let Art::Image(path) = &node.art else {
            return None;
        };
        let size = sizes(asset_path(&media_path(path)))?.as_vec2();
        let drawn = match node.uv {
            Some([lt, rb]) => uv_pixel_rect(lt.into(), rb.into(), size).size(),
            None => size,
        };
        Some(drawn.round().as_ivec2())
    }

    /// Finish every image the controls wait for, as a loaded image of the
    /// size `sizes` gives, and let the layout run again.
    fn give_art(app: &mut App, sizes: Sizes) {
        let world = app.world_mut();
        let mut handles: Vec<Handle<Image>> = Vec::new();
        handles.extend(
            world
                .query::<&LayoutArt>()
                .iter(world)
                .map(|a| a.image.clone()),
        );
        for frame in world.query::<&LayoutFrame>().iter(world) {
            handles.extend(frame.pieces.iter().cloned());
        }
        for node in world.query::<&ImageNode>().iter(world) {
            handles.push(node.image.clone());
        }
        let mut images = world.resource_mut::<Assets<Image>>();
        for handle in handles {
            let Some(size) = handle
                .path()
                .and_then(|p| sizes(&p.path().to_string_lossy()))
            else {
                continue;
            };
            let image = Image::new_fill(
                Extent3d {
                    width: size.x,
                    height: size.y,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                &[255; 4],
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::MAIN_WORLD,
            );
            images.insert(&handle, image).unwrap();
        }
        app.update();
        app.update();
    }

    /// What Bevy laid out for `entity`, upright or turned a quarter, in pixels from `origin`.
    fn laid_out(world: &World, entity: Entity, origin: Vec2) -> IRect {
        let lies = world.get::<UiGlobalTransform>(entity).unwrap();
        let size = (lies.matrix2 * world.get::<ComputedNode>(entity).unwrap().size()).abs();
        let min = lies.translation - size / 2.0;
        let (at, size) = ((min - origin).round(), size.round());
        IRect {
            x: at.x as i32,
            y: at.y as i32,
            w: size.x as i32,
            h: size.y as i32,
        }
    }

    /// Each control is laid out at its rect from the tree. One the data gives
    /// no size takes its art's size from `sizes`, or still waits for its art.
    /// Returns (laid out, waiting).
    fn check(
        world: &World,
        window: &LayoutWindow,
        root: Entity,
        spawned: &LayoutEntities,
        sizes: Sizes,
    ) -> (usize, usize) {
        let r = window.rect;
        let origin = Vec2::new(r.x as f32, r.y as f32);
        assert_eq!(laid_out(world, root, Vec2::ZERO), r, "window root");
        let mut want = Vec::new();
        tree_rects(&window.root, IVec2::ZERO, &mut want);
        assert_eq!(spawned.by_key.len(), want.len(), "one entity per node");
        let (mut placed, mut waiting) = (0, 0);
        for (node, mut rect) in want {
            let entity = spawned.by_key[&node.key];
            if rect.w == 0 || rect.h == 0 {
                let Some(size) = art_size(node, sizes) else {
                    assert!(
                        world.get::<LayoutArt>(entity).is_some(),
                        "{:?} waits for its art",
                        node.key
                    );
                    waiting += 1;
                    continue;
                };
                (rect.w, rect.h) = (size.x, size.y);
            }
            assert_eq!(laid_out(world, entity, origin), rect, "{:?}", node.key);
            placed += 1;
        }
        (placed, waiting)
    }

    /// No image has loaded.
    fn none(_: &str) -> Option<UVec2> {
        None
    }

    fn block(name: &str, class: &str, rect: &str, ddj: &str) -> String {
        format!("{name}:{class}\n{{\nRect=RECT,\"{rect}\"\nDDJ=STRING,\"{ddj}\"\n}}\n")
    }

    /// A resinfo window with a label, an image, a frame and an art-sized
    /// image; one `.2dt`-style child under the label.
    fn fixture() -> LayoutWindow {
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
        let mut window = doc.windows.remove(0);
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
        window
    }

    #[test]
    fn a_window_is_laid_out_from_its_tree() {
        let window = &fixture();
        let mut app = ui_app();
        let (root, spawned) = build(&mut app, window);
        let world = app.world();
        assert_eq!(check(world, window, root, &spawned, &none), (4, 1));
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

    #[test]
    fn a_window_twice_as_large_has_all_its_rects_twice_as_large() {
        let window = fixture();
        let mut app = ui_app();
        let (root, spawned) = spawn(&mut app, &window, 2.0);
        app.update();
        let twice = |r: IRect| IRect {
            x: 2 * r.x,
            y: 2 * r.y,
            w: 2 * r.w,
            h: 2 * r.h,
        };
        let world = app.world();
        let r = twice(window.rect);
        assert_eq!(laid_out(world, root, Vec2::ZERO), r);
        let origin = Vec2::new(r.x as f32, r.y as f32);
        let mut controls = Vec::new();
        tree_rects(&window.root, IVec2::ZERO, &mut controls);
        controls.retain(|(_, rect)| rect.w > 0 && rect.h > 0);
        assert!(!controls.is_empty());
        for (node, rect) in controls {
            let drawn = laid_out(world, spawned.by_key[&node.key], origin);
            assert_eq!(drawn, twice(rect), "{:?}", node.key);
        }
    }

    /// `Rect` `40,60,0,0`: once its image has loaded, the icon is as big as
    /// the image (KONZEPT/06 §6.2.3 "Bildgroesse").
    #[test]
    fn a_control_without_a_size_takes_its_images() {
        let window = &fixture();
        let sizes = |path: &str| match path {
            "interface/x/icon.ddj" => Some(UVec2::new(32, 24)),
            "interface/x/box.ddj" => Some(UVec2::new(300, 36)),
            _ => path
                .starts_with("interface/frame/x_")
                .then_some(UVec2::splat(4)),
        };
        let mut app = ui_app();
        let (root, spawned) = build(&mut app, window);
        give_art(&mut app, &sizes);
        assert_eq!(check(app.world(), window, root, &spawned, &sizes), (5, 0));
        assert_eq!(
            laid_out(
                app.world(),
                spawned.by_name["GDR_ICON"],
                Vec2::new(100.0, 50.0)
            ),
            IRect {
                x: 40,
                y: 60,
                w: 32,
                h: 24
            }
        );
    }

    /// A frame without its `mid_up` and its `mid_down` draws the other 6 once the loads of
    /// these two have failed.
    #[test]
    fn a_frame_draws_the_pieces_the_data_has() {
        let window = &fixture();
        let sizes = |path: &str| {
            let piece = path.strip_prefix("interface/frame/x_")?;
            (!piece.starts_with("mid_")).then_some(UVec2::splat(4))
        };
        let mut app = ui_app();
        // The art is there before the first frame, in which all loads may have
        // failed already.
        let (_, spawned) = spawn(&mut app, window, 1.0);
        give_art(&mut app, &sizes);
        let frame = spawned.by_name["GDR_FRAME"];
        for _ in 0..200 {
            if app.world().get::<LayoutFrame>(frame).is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.update();
        }
        assert!(
            app.world().get::<LayoutFrame>(frame).is_none(),
            "the failed loads came in"
        );
        let pieces = app.world().get::<Children>(frame).map_or(0, |c| c.len());
        assert_eq!(pieces, 6);
    }

    #[test]
    fn a_bar_has_two_caps_and_a_middle() {
        ["left", "mid", "right"].map(bar_named_by);
    }

    /// The data names one of the three pieces. The caps keep the shape of their art.
    fn bar_named_by(piece: &str) {
        let mut window = fixture();
        let node = window.root.iter_mut().find(|n| n.name == "GDR_BOX");
        let node = node.unwrap();
        node.class = "CNIFBarWnd".into();
        node.art = Art::Image(format!("interface\\x\\bar_{piece}.ddj"));
        let mut app = ui_app();
        let (_, spawned) = spawn(&mut app, &window, 2.0);
        let world = app.world_mut();
        let row = world.get::<Children>(spawned.by_name["GDR_BOX"]).unwrap()[0];
        let pieces: Vec<Entity> = world.get::<Children>(row).unwrap().iter().collect();
        let art = |piece: &Entity| world.get::<ImageNode>(*piece).unwrap().image.clone();
        let art: Vec<_> = pieces.iter().map(art).collect();
        for (image, name) in art.iter().zip(["left", "mid", "right"]) {
            let path = image.path().unwrap().path().to_owned();
            assert_eq!(path, PathBuf::from(format!("interface/x/bar_{name}.ddj")));
        }
        let mut images = world.resource_mut::<Assets<Image>>();
        for image in &art {
            let size = Extent3d {
                width: 4,
                height: 24,
                ..default()
            };
            let (dimension, format) = (TextureDimension::D2, TextureFormat::Rgba8Unorm);
            let usages = RenderAssetUsages::MAIN_WORLD;
            let art = Image::new_fill(size, dimension, &[0; 4], format, usages);
            images.insert(image, art).unwrap();
        }
        for _ in 0..3 {
            app.update();
        }
        let width = |piece: &Entity| app.world().get::<ComputedNode>(*piece).unwrap().size.x;
        // The bar is 300 x 36, and twice as large on the screen.
        assert_eq!(
            pieces.iter().map(width).collect::<Vec<_>>(),
            [12.0, 576.0, 12.0]
        );
    }

    /// `com_blacksquare_` is no such frame. Its class has no art for the top and the bottom, and
    /// the client shows a placeholder for a file that no archive has.
    #[test]
    fn a_stretch_window_lays_its_sides_down_for_its_top_and_bottom() {
        let mut window = fixture();
        let frame = window.root.iter_mut().find(|n| n.name == "GDR_FRAME");
        frame.unwrap().class = "CIFStretchWnd".into();
        let sizes = |path: &str| {
            let piece = path.strip_prefix("interface/frame/x_")?;
            Some(UVec2::new(4, if piece.contains("side") { 64 } else { 4 }))
        };
        let mut app = ui_app();
        let (_, spawned) = spawn(&mut app, &window, 1.0);
        give_art(&mut app, &sizes);
        let world = app.world();
        let pieces = world.get::<Children>(spawned.by_name["GDR_FRAME"]).unwrap();
        let drawn: Vec<_> = pieces
            .iter()
            .map(|piece| {
                let art = &world.get::<ImageNode>(piece).unwrap().image;
                let file = art.path().unwrap().path().file_stem().unwrap();
                let IRect { x, y, w, h } = laid_out(world, piece, Vec2::new(106.0, 79.0));
                (file.to_string_lossy().into_owned(), [x, y, w, h])
            })
            .collect();
        let drawn: Vec<_> = drawn
            .iter()
            .map(|(file, at)| (file.as_str(), *at))
            .collect();
        assert_eq!(
            drawn,
            [
                ("x_left_up", [0, 0, 4, 4]),
                ("x_left_side", [3, 0, 282, 4]),
                ("x_right_up", [284, 0, 4, 4]),
                ("x_left_side", [0, 3, 4, 114]),
                ("x_right_side", [284, 3, 4, 114]),
                ("x_left_down", [0, 116, 4, 4]),
                ("x_right_side", [3, 116, 282, 4]),
                ("x_right_down", [284, 116, 4, 4]),
            ]
        );
    }

    #[test]
    fn a_strip_has_its_ends_as_wide_as_their_art() {
        let mut window = fixture();
        let strip = window.root.iter_mut().find(|n| n.name == "GDR_FRAME");
        strip.unwrap().class = "CIFBarWnd".into();
        let sizes = |path: &str| {
            let piece = path.strip_prefix("interface/frame/x_")?;
            Some(UVec2::new(if piece == "mid.ddj" { 24 } else { 12 }, 120))
        };
        let mut app = ui_app();
        let (_, spawned) = spawn(&mut app, &window, 1.0);
        give_art(&mut app, &sizes);
        let world = app.world();
        let plate = world.get::<Children>(spawned.by_name["GDR_FRAME"]).unwrap()[0];
        let pieces = world.get::<Children>(plate).unwrap().iter();
        let drawn: Vec<_> = pieces
            .map(|piece| laid_out(world, piece, Vec2::new(106.0, 79.0)))
            .map(|IRect { x, y, w, h }| [x, y, w, h])
            .collect();
        assert_eq!(
            drawn,
            [[0, 0, 12, 120], [12, 0, 264, 120], [276, 0, 12, 120]]
        );
    }

    /// The image size from a DDJ's head, without decoding it: the DDS header
    /// behind the 20-byte DDJ head holds the height at +12 and the width at
    /// +16, counted from its `DDS ` tag (KONZEPT/06 §6.7.1).
    fn ddj_size(bytes: &[u8]) -> Option<UVec2> {
        let dds = bytes
            .strip_prefix(b"JMXVDDJ 1000")?
            .get(8..)?
            .strip_prefix(b"DDS ")?;
        let word = |at: usize| Some(u32::from_le_bytes(dds.get(at..at + 4)?.try_into().ok()?));
        Some(UVec2::new(word(12)?, word(8)?))
    }

    fn media_and_defines() -> (PathBuf, Defines) {
        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defines = Defines::parse(&decode_textdata(
            &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
        ));
        (media, defines)
    }

    /// KONZEPT/06 §6.2.3 "Rahmen": each frame family the layouts use, with
    /// its pieces' sizes from the DDJ heads. A family has all 8 pieces, or is
    /// one of the documented cases: 6 without the mids (`com_blacksquare_`),
    /// the 4 corners of a slot grid (`com_lattice_`, M3.2c) or none, as the
    /// 3-piece bars `com_bar01_`/`com_bar02_` (`left`/`mid`/`right`, M3.2d).
    /// "slice" = the borders line up, so one 9-slice image could draw it.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn every_frame_family_is_measured() {
        fn frames(nodes: &[LayoutNode], out: &mut BTreeMap<String, usize>) {
            for node in nodes {
                if let Art::Frame { prefix } = &node.art {
                    *out.entry(asset_path(&media_path(prefix)).to_lowercase())
                        .or_default() += 1;
                }
                frames(&node.children, out);
            }
        }
        let (media, defines) = media_and_defines();
        let mut families = BTreeMap::new();
        for entry in std::fs::read_dir(media.join("resinfo")).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if let Ok(doc) = read_resinfo(&name, &std::fs::read(&path).unwrap(), &defines) {
                for window in &doc.windows {
                    frames(&window.root, &mut families);
                }
            }
        }
        let mut kinds = BTreeMap::<&str, usize>::new();
        for (prefix, blocks) in &families {
            let sizes = FRAME_PIECES.map(|piece| {
                ddj_size(&std::fs::read(media.join(format!("{prefix}{piece}.ddj"))).ok()?)
            });
            assert!(
                sizes.iter().flatten().all(|s| s.min_element() >= 1),
                "{prefix}: a piece under 1 px"
            );
            const ALL: [bool; 8] = [true; 8];
            const NO_MIDS: [bool; 8] = [true, false, true, true, true, true, false, true];
            const CORNERS: [bool; 8] = [true, false, true, false, false, true, false, true];
            const NONE: [bool; 8] = [false; 8];
            let have = sizes.map(|s| s.is_some());
            let kind = match have {
                ALL => {
                    let [lu, mu, ru, ls, rs, ld, md, rd] = sizes.map(Option::unwrap);
                    let lined_up = lu.x == ls.x
                        && ls.x == ld.x
                        && ru.x == rs.x
                        && rs.x == rd.x
                        && lu.y == mu.y
                        && mu.y == ru.y
                        && ld.y == md.y
                        && md.y == rd.y;
                    if lined_up {
                        "8, slice"
                    } else {
                        "8"
                    }
                }
                NO_MIDS => "6, no mids",
                CORNERS => "4 corners",
                NONE => "none",
                _ => panic!("{prefix}: pieces {have:?}"),
            };
            *kinds.entry(kind).or_default() += 1;
            let sizes: Vec<_> = sizes.iter().map(|s| s.map(|s| (s.x, s.y))).collect();
            println!("frame {prefix}: {blocks} blocks, {kind}, {sizes:?}");
        }
        let blocks: usize = families.values().sum();
        println!(
            "frame families {} in {blocks} blocks: {kinds:?}",
            families.len()
        );
        // Counted over the player's data (2026-12-29): the same 26 prefixes a plain scan of
        // the layouts' `DDJ=` strings finds.
        assert_eq!((families.len(), blocks), (26, 456));
        let kinds: Vec<_> = kinds.into_iter().collect();
        assert_eq!(
            kinds,
            [
                ("4 corners", 1),
                ("6, no mids", 3),
                ("8", 2),
                ("8, slice", 18),
                ("none", 2)
            ]
        );
    }

    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p sro_ui ifexchange -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn ifexchange_is_laid_out_from_its_tree() {
        let (media, defines) = media_and_defines();
        let bytes = std::fs::read(media.join("resinfo/ifexchange.txt")).unwrap();
        let doc = read_resinfo("ifexchange.txt", &bytes, &defines).unwrap();
        let sizes = |path: &str| ddj_size(&std::fs::read(media.join(path)).ok()?);
        let mut app = ui_app();
        for window in &doc.windows {
            let (root, spawned) = build(&mut app, window);
            let before = check(app.world(), window, root, &spawned, &none);
            give_art(&mut app, &sizes);
            let after = check(app.world(), window, root, &spawned, &sizes);
            println!(
                "ifexchange {}: {before:?} -> {after:?} (at their rect, waiting for art)",
                window.section
            );
            assert_eq!(after.1, 0, "every image of {} is in Media", window.section);
        }
    }
}
