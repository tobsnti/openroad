//! The resinfo grammar's sprite-sheet animation: one description, read from a
//! control's own keys, and the one system that pages through it.
//!
//! Idea: six controls in the whole 247-file corpus carry the animation set
//! (`FrameCount`, `WidthCount`, `HeightCount`, `Speed`, `EnableLoop`,
//! `ImageWidth`, `ImageHeight`), and they all animate the same way: walk a
//! row-major grid of equal tiles at a fixed millisecond period and loop. The
//! keys describe the whole animation, so [`crate::layout::spawn_node`] gives
//! such a control its [`LayoutFlipbook`], and `turn_pages` moves the cut of its
//! art from tile to tile. A sheet the original animates in its code is such a
//! control too, in a layout file of ours (`assets/ui/layout/or_*.txt`); a
//! window that draws it itself reads it as a [`Sheet`].
//!
//! The sheet is data, not a constant: the two low-vitals warnings are authored
//! twice at different sizes, the mini-info's pair at 512x64 (128x32 tiles) and
//! the quick-party board's at 256x64 (64x32 tiles), with the same 8 frames, 4x2
//! grid and 100 ms.

use std::time::Duration;

use bevy::prelude::*;
use sro_layout::preprocess::Defines;
use sro_layout::resinfo::Value;
use sro_layout::tree::{read_resinfo, Art, LayoutNode};

use crate::layout::{media_path, uv_pixel_rect};

/// The keys [`Flipbook::of`] reads, in the order of its fields.
const KEYS: [&str; 6] = [
    "FrameCount",
    "WidthCount",
    "HeightCount",
    "Speed",
    "ImageWidth",
    "ImageHeight",
];

/// One sprite sheet: a grid of equal tiles, walked at a fixed period.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flipbook {
    /// `FrameCount`.
    pub frame_count: usize,
    /// `WidthCount` — tiles per row.
    pub cols: usize,
    /// `HeightCount` — rows of tiles.
    pub rows: usize,
    /// `Speed`, in milliseconds per frame.
    pub frame_ms: f32,
    /// `ImageWidth` / `ImageHeight` of the sheet.
    pub sheet: (f32, f32),
}

impl Flipbook {
    /// The animation set of a control, or `None` for a control without one (no
    /// `FrameCount`). A set with a key missing or not above zero is logged, and
    /// the control keeps its still art.
    ///
    /// `EnableLoop`, `FrameIndex`, `EnableStopTimer` and `StopTime` are not
    /// read: all six controls hold 1, 0, 0 and 0, a loop from the first frame.
    pub fn of(node: &LayoutNode) -> Option<Self> {
        let int = |key: &str| {
            node.extra.iter().find_map(|(name, value)| match value {
                Value::Integer(n) if name == key => Some(*n),
                _ => None,
            })
        };
        int("FrameCount")?;
        let count = |key: &str| {
            int(key)
                .and_then(|n| usize::try_from(n).ok())
                .filter(|&n| n > 0)
        };
        match KEYS.map(count) {
            [Some(frame_count), Some(cols), Some(rows), Some(ms), Some(w), Some(h)] => Some(Self {
                frame_count,
                cols,
                rows,
                frame_ms: ms as f32,
                sheet: (w as f32, h as f32),
            }),
            _ => {
                warn!(
                    "resinfo: {} has an incomplete animation set; drawn still",
                    node.name
                );
                None
            }
        }
    }

    /// One tile's size. The corpus's sheets all divide exactly.
    pub fn tile(&self) -> (f32, f32) {
        (
            self.sheet.0 / self.cols as f32,
            self.sheet.1 / self.rows as f32,
        )
    }

    /// Frame index at `elapsed` seconds, looping (`EnableLoop=1`).
    ///
    /// Negative time cannot happen from `Time::elapsed_secs`, but clamping it
    /// costs nothing and keeps the cast from wrapping if it ever does.
    pub fn frame_at(&self, elapsed_secs: f32) -> usize {
        if self.frame_count == 0 || self.frame_ms <= 0.0 {
            return 0;
        }
        let ticks = (elapsed_secs * 1000.0 / self.frame_ms).max(0.0) as usize;
        ticks % self.frame_count
    }

    /// Source rect of frame `n`, row-major across the grid.
    pub fn frame_rect(&self, frame: usize) -> Rect {
        let (tile_w, tile_h) = self.tile();
        let frame = if self.frame_count == 0 {
            0
        } else {
            frame % self.frame_count
        };
        let col = (frame % self.cols) as f32;
        let row = (frame / self.cols) as f32;
        let (x, y) = (col * tile_w, row * tile_h);
        Rect::new(x, y, x + tile_w, y + tile_h)
    }

    /// The source rect to draw at `elapsed` seconds.
    pub fn rect_at(&self, elapsed_secs: f32) -> Rect {
        self.frame_rect(self.frame_at(elapsed_secs))
    }

    /// One run through the sheet, in whole milliseconds as `Speed` counts them.
    pub fn run(&self) -> Duration {
        Duration::from_millis((self.frame_count as f32 * self.frame_ms).round() as u64)
    }
}

/// A control that pages through its sheet: its [`Flipbook`] and the cut its UVs
/// make of the first tile, in pixels of the sheet. Five of the six cut the
/// whole tile; the pet's warning shows 107 of its 128 columns.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct LayoutFlipbook {
    pub book: Flipbook,
    pub cut: Rect,
}

impl LayoutFlipbook {
    /// The flipbook of a control with an animation set ([`Flipbook::of`]).
    pub fn of(node: &LayoutNode) -> Option<Self> {
        let book = Flipbook::of(node)?;
        let cut = match node.uv {
            Some([lt, rb]) => {
                let sheet = Vec2::new(book.sheet.0, book.sheet.1);
                uv_pixel_rect(Vec2::from(lt), Vec2::from(rb), sheet)
            }
            None => book.frame_rect(0),
        };
        Some(Self { book, cut })
    }

    /// The source rect at `elapsed` seconds: the cut, moved onto the frame's
    /// tile.
    pub fn rect_at(&self, elapsed_secs: f32) -> Rect {
        let tile = self.book.rect_at(elapsed_secs).min;
        Rect::from_corners(self.cut.min + tile, self.cut.max + tile)
    }
}

/// A sheet that a window draws itself: a control of a layout file of ours with
/// its art, its rect and its animation set.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    /// `DDJ`, as an asset path.
    pub art: String,
    /// `Rect`, on whatever the window lays the sheet on.
    pub rect: sro_layout::tree::IRect,
    pub book: Flipbook,
}

impl Sheet {
    /// The control `name` of the layout file `file`, read from its `bytes`, or
    /// `None` when the file lacks it or it has no art or no whole animation set.
    pub fn of_file(file: &str, bytes: &[u8], name: &str) -> Option<Self> {
        let doc = read_resinfo(file, bytes, &Defines::default()).ok()?;
        let mut nodes = doc.windows.iter().flat_map(|window| &window.root);
        let node = nodes.find(|node| node.name == name)?;
        let Art::Image(path) = &node.art else {
            return None;
        };
        Some(Self {
            art: media_path(path),
            rect: node.rect,
            book: Flipbook::of(node)?,
        })
    }
}

/// Moves the cut of every flipbook onto the tile of the moment, on the app's
/// one clock: all six loop from their first frame. `HudLayoutPlugin` asks for
/// no `TimePlugin`; without a clock the pages stand still.
pub(crate) fn turn_pages(time: If<Res<Time>>, mut pages: Query<(&LayoutFlipbook, &mut ImageNode)>) {
    let now = time.elapsed_secs();
    for (flipbook, mut image) in &mut pages {
        let rect = Some(flipbook.rect_at(now));
        if image.rect != rect {
            image.rect = rect;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::Duration;

    use sro_layout::preprocess::Defines;
    use sro_layout::tree::{read_resinfo, LayoutDoc};

    use super::*;
    use crate::layout::{spawn_node, HudLayoutPlugin, LayoutArt};

    /// The mini-info pair, whose keys this module was extracted from.
    const CHA: Flipbook = Flipbook {
        frame_count: 8,
        cols: 4,
        rows: 2,
        frame_ms: 100.0,
        sheet: (512.0, 64.0),
    };
    /// The quick-party pair — same animation, half the sheet.
    const QUICK: Flipbook = Flipbook {
        frame_count: 8,
        cols: 4,
        rows: 2,
        frame_ms: 100.0,
        sheet: (256.0, 64.0),
    };

    /// Frames step at `Speed` and loop at `FrameCount`.
    #[test]
    fn frames_step_at_the_declared_speed_and_loop() {
        assert_eq!(CHA.frame_at(0.0), 0);
        assert_eq!(CHA.frame_at(0.099), 0);
        assert_eq!(CHA.frame_at(0.1), 1);
        assert_eq!(CHA.frame_at(0.75), 7);
        assert_eq!(CHA.frame_at(0.8), 0, "EnableLoop=1");
    }

    /// The grid is walked row-major: frame 4 is the start of the second row,
    /// not the fifth column of the first.
    #[test]
    fn the_grid_is_row_major() {
        let (tile_w, tile_h) = CHA.tile();
        assert_eq!((tile_w, tile_h), (128.0, 32.0));
        assert_eq!(CHA.frame_rect(0), Rect::new(0.0, 0.0, 128.0, 32.0));
        assert_eq!(CHA.frame_rect(3).min.x, 3.0 * tile_w);
        assert_eq!(
            CHA.frame_rect(4),
            Rect::new(0.0, tile_h, tile_w, 2.0 * tile_h)
        );
        // and it wraps rather than running off the sheet
        assert_eq!(CHA.frame_rect(8), CHA.frame_rect(0));
    }

    /// The whole reason this is shared: the two sheets animate identically but
    /// crop different tiles, so the sheet size cannot be a constant.
    #[test]
    fn the_same_animation_crops_different_tiles_per_sheet() {
        assert_eq!(CHA.frame_at(0.35), QUICK.frame_at(0.35));
        assert_eq!(CHA.tile(), (128.0, 32.0));
        assert_eq!(QUICK.tile(), (64.0, 32.0));
        assert_ne!(CHA.frame_rect(1), QUICK.frame_rect(1));
    }

    /// A degenerate description must not divide by zero or wrap a cast.
    #[test]
    fn a_stopped_flipbook_stays_on_its_first_frame() {
        let stopped = Flipbook {
            frame_ms: 0.0,
            ..CHA
        };
        assert_eq!(stopped.frame_at(10.0), 0);
        assert_eq!(CHA.frame_at(-1.0), 0);
    }

    /// The pet's warning as its file writes it (`ifpetminiinfo.txt`, ID 100):
    /// the mini-info's sheet and grid, of which its UVs cut the left 107
    /// columns.
    const PET_WARNING: &str = r#"Interface Text
Section = Create,"0,0,160,64","0"
{
GDR_PET_MINI_EFFECT_HP:CIFStatic
{
DDJ=STRING,"interface\\playerminiinfo\\pet_hp_effect_caution.ddj"
Rect=RECT,"42,24,107,32"
Style=INTEGER,"512"
UV_LT=POINT,"0,0"
UV_RB=POINT,"0.20898,0.5"
EnableLoop=INTEGER,"1"
FrameCount=INTEGER,"8"
WidthCount=INTEGER,"4"
HeightCount=INTEGER,"2"
Speed=INTEGER,"100"
ImageWidth=INTEGER,"512"
ImageHeight=INTEGER,"64"
}
}
"#;

    fn parsed(text: &str) -> LayoutDoc {
        read_resinfo("ifx.txt", text.as_bytes(), &Defines::default()).unwrap()
    }

    /// The set comes from the control's keys, and the cut of its UVs travels
    /// with the frame: the pet's warning stays 107 wide on every tile.
    #[test]
    fn the_animation_set_is_read_from_the_control() {
        let doc = parsed(PET_WARNING);
        let pages = LayoutFlipbook::of(&doc.windows[0].root[0]).expect("an animation set");
        assert_eq!(pages.book, CHA);
        let frame = pages.rect_at(0.5);
        assert_eq!(
            frame.min,
            Vec2::new(128.0, 32.0),
            "frame 5: second tile, second row"
        );
        assert!((frame.width() - 107.0).abs() < 0.01);
        assert_eq!(frame.height(), 32.0);
    }

    /// A control without `FrameCount` is still art, and so is one whose set
    /// lacks a key: no animation is guessed.
    #[test]
    fn only_a_whole_animation_set_pages() {
        let still = PET_WARNING.replace(r#"FrameCount=INTEGER,"8""#, "");
        assert_eq!(LayoutFlipbook::of(&parsed(&still).windows[0].root[0]), None);
        let torn = PET_WARNING.replace(r#"Speed=INTEGER,"100""#, "");
        assert_eq!(LayoutFlipbook::of(&parsed(&torn).windows[0].root[0]), None);
    }

    /// A sheet is read from its control, its art as an asset path, and runs
    /// through its frames at its `Speed`. A name the file lacks and a control
    /// without art are no sheet.
    #[test]
    fn a_sheet_is_read_from_its_control() {
        let read = |text: &str, name| Sheet::of_file("or_x.txt", text.as_bytes(), name);
        let name = "GDR_PET_MINI_EFFECT_HP";
        let sheet = read(PET_WARNING, name).expect("a sheet");
        let art = "media://interface/playerminiinfo/pet_hp_effect_caution.ddj";
        assert_eq!(sheet.art, art);
        let rect = &sheet.rect;
        assert_eq!((rect.x, rect.y, rect.w, rect.h), (42, 24, 107, 32));
        assert_eq!(sheet.book, CHA);
        assert_eq!(sheet.book.run(), Duration::from_millis(800));
        assert_eq!(read(PET_WARNING, "ORW_X"), None);
        let still = PET_WARNING.replace("DDJ=STRING", "HelpString=STRING");
        assert_eq!(read(still.as_str(), name), None);
    }

    /// `spawn_node` gives the control its flipbook, and `HudLayoutPlugin` pages
    /// it with the clock, over the cut its art gets once loaded.
    #[test]
    fn a_spawned_control_pages_through_its_sheet() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .init_resource::<Time>()
        .add_plugins(HudLayoutPlugin);
        let doc = parsed(PET_WARNING);
        let world = app.world_mut();
        let server = world.resource::<AssetServer>().clone();
        let parent = world.spawn(Node::default()).id();
        let strings: HashMap<String, String> = HashMap::new();
        let (warning, _) = spawn_node(
            &mut world.commands(),
            &server,
            &strings,
            &TextFont::default(),
            &doc.windows[0].root[0],
            parent,
            1.0,
        );
        world.flush();
        let art = world.get::<ImageNode>(warning).unwrap().image.clone();
        world
            .resource_mut::<Assets<Image>>()
            .insert(&art, Image::default())
            .unwrap();
        world
            .resource_mut::<Time>()
            .advance_by(Duration::from_millis(500));
        app.update();

        let world = app.world();
        assert!(
            world.get::<LayoutArt>(warning).is_none(),
            "the art has loaded"
        );
        let pages = world.get::<LayoutFlipbook>(warning).expect("its flipbook");
        let image = world.get::<ImageNode>(warning).unwrap();
        assert_eq!(image.rect, Some(pages.rect_at(0.5)));
    }
}
