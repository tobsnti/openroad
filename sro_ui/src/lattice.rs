//! The slot grid (`CIFLattice`, KONZEPT/06 §6.2.3 "Lattice-Zelle").
//!
//! Idea: a lattice's `DDJ` is a prefix like a frame's, but its pieces are
//! cells, not a ring: `<prefix>left_up.ddj` is one slot with its separator
//! lines to the right and below, `right_up` the slot of the last column (no
//! line to the right), `left_down` of the last row (no line below),
//! `right_down` the last slot (no line) [V picture of the four images,
//! 27-12]. The cell's edge is the edge of `left_up`; columns and rows are the
//! rect divided by it. All 14 lattices of the data divide evenly (V5).

use bevy::prelude::*;

use crate::command::UiCells;
use crate::layout::media_path;
use crate::node::{abs_node, text_px};
use crate::properties::font_index_px;
use crate::skin::drawable;

/// The four cell images after the prefix, in [`Grid::piece`] order.
pub const CELL_PIECES: [&str; 4] = ["left_up", "right_up", "left_down", "right_down"];

/// The cell edge when `<prefix>left_up.ddj` is missing: the size of
/// `com_lattice_left_up.ddj`, the only lattice image of the data [V V5].
pub const CELL_FALLBACK: u32 = 36;

/// The side of a slot: 254 of the 259 `CIFSlotWithHelp` controls in the
/// player's `resinfo/*.txt` are 32 x 32. A cell's slot is its upper left; the
/// rest is the lattice's lines.
pub(crate) const SLOT_SIDE: f32 = 32.0;

/// The side of a count digit: `interface/item_number/item_number_<d>.ddj` is
/// 8 x 8 by its texture header.
const DIGIT_SIDE: f32 = 8.0;

/// The plus level over an icon. A deliberate deviation: the original shows it
/// only in the slot's tooltip [F OpenVSRO, e404152d5: CIFSlotWithHelp]; on the
/// face the player sees the level without pointing at the cell. Font index 1
/// in the upper right corner (2 px in, 1 px down), clear of the count in the
/// upper left, in the yellow the original gives a sealed item's name
/// [F OpenVSRO, e404152d5: CIFSlotWithHelp].
const PLUS_COLOR: Color = Color::srgb_u8(255, 217, 83);

/// Columns and rows of a lattice rect, and its cell edge, in design pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    pub cols: u32,
    pub rows: u32,
    pub cell: u32,
}

impl Grid {
    /// The grid of a `w`×`h` rect, or `None` when the rect is no whole
    /// number of cells.
    pub fn of(w: i32, h: i32, cell: u32) -> Option<Self> {
        let cell_i = cell as i32;
        let fits = cell > 0 && w > 0 && h > 0 && w % cell_i == 0 && h % cell_i == 0;
        fits.then(|| Self {
            cols: (w / cell_i) as u32,
            rows: (h / cell_i) as u32,
            cell,
        })
    }

    pub fn len(&self) -> usize {
        (self.cols * self.rows) as usize
    }

    /// The cell image of cell `index` (row by row, left to right), as an
    /// index into [`CELL_PIECES`].
    pub fn piece(&self, index: usize) -> usize {
        let (col, row) = (index as u32 % self.cols, index as u32 / self.cols);
        usize::from(col + 1 == self.cols) + 2 * usize::from(row + 1 == self.rows)
    }

    /// The cell whose corner is nearest to `(x, y)`, relative to the
    /// lattice: where a slot control over the grid belongs, by its top left
    /// corner (`ifexchange.txt` puts the own slots 1 px above their cells).
    pub fn cell_at(&self, x: i32, y: i32) -> Option<usize> {
        let cell = self.cell as i32;
        let (col, row) = (
            (x + cell / 2).div_euclid(cell),
            (y + cell / 2).div_euclid(cell),
        );
        let inside = (0..self.cols as i32).contains(&col) && (0..self.rows as i32).contains(&row);
        inside.then_some((row * self.cols as i32 + col) as usize)
    }
}

/// A lattice control waiting for its cell image's size.
#[derive(Component)]
pub struct LayoutLattice {
    pub(crate) pieces: [Handle<Image>; 4],
    pub(crate) size: IVec2,
    pub(crate) scale: f32,
}

pub(crate) fn resolve_layout_lattices(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    images: Res<Assets<Image>>,
    pending: Query<(Entity, &LayoutLattice)>,
) {
    for (entity, lattice) in &pending {
        let settled = |piece: &Handle<Image>| {
            images.contains(piece) || asset_server.load_state(piece).is_failed()
        };
        if !lattice.pieces.iter().all(settled) {
            continue;
        }
        // a cell image that is not there (failed, or the loader's stand-in)
        // leaves its cells empty, in their place
        let drawn = lattice
            .pieces
            .clone()
            .map(|piece| drawable(&images, &piece).is_some().then_some(piece));
        let cell = match drawable(&images, &lattice.pieces[0]) {
            Some(image) => image.width(),
            None => {
                warn!(
                    "resinfo: no {:?}; cells of {CELL_FALLBACK} px",
                    lattice.pieces[0].path()
                );
                CELL_FALLBACK
            }
        };
        let IVec2 { x: w, y: h } = lattice.size;
        let Some(grid) = Grid::of(w, h, cell) else {
            warn!("resinfo: lattice {w}x{h} is no whole number of {cell} px cells");
            commands.entity(entity).remove::<LayoutLattice>();
            continue;
        };
        // at scale 1.5 a 36 px cell is 54 px: whole, so the lines meet
        let edge = grid.cell as f32 * lattice.scale;
        let scale = lattice.scale;
        // One command, as for frames: a window built anew in the same frame
        // has taken its lattice away by then.
        let draw = move |mut lattice: EntityWorldMut| {
            lattice.remove::<LayoutLattice>();
            if let Some(mut node) = lattice.get_mut::<Node>() {
                node.display = Display::Grid;
                node.grid_template_columns = RepeatedGridTrack::px(grid.cols as u16, edge);
                node.grid_template_rows = RepeatedGridTrack::px(grid.rows as u16, edge);
            }
            let mut cells = Vec::with_capacity(grid.len());
            lattice.with_children(|parent| {
                for index in 0..grid.len() {
                    // the pointer's target: what lies on it lets the pointer through
                    let mut cell = parent.spawn(Node::default());
                    if let Some(image) = &drawn[grid.piece(index)] {
                        cell.insert(ImageNode::new(image.clone()));
                    }
                    let (mut icon, mut overlay) = (Entity::PLACEHOLDER, Entity::PLACEHOLDER);
                    cell.with_children(|slot| {
                        icon = slot.spawn(over_slot(scale)).id();
                        overlay = slot.spawn(over_slot(scale)).id();
                    });
                    cell.insert(CellFace {
                        icon,
                        overlay,
                        scale,
                    });
                    cells.push(cell.id());
                }
            });
            // row by row: where a window puts its slots when the layout has no
            // slot controls of its own (`ifinventory.txt`), and the cell of a
            // `UiCommand`
            lattice.insert(UiCells(cells));
        };
        commands.entity(entity).queue_silenced(draw);
    }
}

/// What lies on a cell's slot: its icon, and over it the count and the plus
/// level, which are made anew with every write.
#[derive(Component, Debug)]
pub(crate) struct CellFace {
    pub(crate) icon: Entity,
    pub(crate) overlay: Entity,
    pub(crate) scale: f32,
}

/// A node over a cell's slot that the pointer passes through.
fn over_slot(scale: f32) -> impl Bundle {
    (
        abs_node((0.0, 0.0, SLOT_SIDE, SLOT_SIDE), scale),
        Pickable::IGNORE,
    )
}

/// Where the digits of `count` stand on a slot, in design pixels from its
/// left: from `3 - digits` on, 5 apart, as in `hud::slot`
/// [F OpenVSRO, e404152d5: CIFSlotWithHelp::RenderOverlapCount].
pub(crate) fn count_digits(count: u32) -> Vec<(f32, char)> {
    let number = count.to_string();
    let first = 3.0 - number.len() as f32;
    let place = |(i, digit): (usize, char)| (first + 5.0 * i as f32, digit);
    number.chars().enumerate().map(place).collect()
}

/// Writes an icon, loaded as its path comes, its count and its plus level
/// onto a cell's face; `None` takes the icon away.
pub(crate) fn write_icon(
    commands: &mut Commands,
    asset_server: &AssetServer,
    font: &TextFont,
    face: &CellFace,
    path: Option<&str>,
    count: Option<u32>,
    plus: u8,
) {
    let mut icon = commands.entity(face.icon);
    match path {
        Some(path) => icon.insert(ImageNode::new(asset_server.load(path))),
        None => icon.remove::<ImageNode>(),
    };
    let s = face.scale;
    let digits = count.map(count_digits).unwrap_or_default();
    let font = TextFont {
        font_size: FontSize::Px(text_px(font_index_px(1), s)),
        ..font.clone()
    };
    let mut overlay = commands.entity(face.overlay);
    overlay.despawn_children().with_children(|over| {
        for (x, digit) in digits {
            let file = format!("interface/item_number/item_number_{digit}.ddj");
            let art = ImageNode::new(asset_server.load(media_path(&file)));
            let at = abs_node((x, 2.0, DIGIT_SIDE, DIGIT_SIDE), s);
            over.spawn((at, art, Pickable::IGNORE));
        }
        if plus > 0 {
            let at = Node {
                position_type: PositionType::Absolute,
                right: Val::Px((2.0 * s).round()),
                top: Val::Px((1.0 * s).round()),
                ..default()
            };
            let text = (Text::new(format!("+{plus}")), font, TextColor(PLUS_COLOR));
            over.spawn((text, at, Pickable::IGNORE));
        }
    });
}

#[cfg(test)]
mod test {
    use super::*;

    /// One digit stands 2 in; more start further left, 5 apart.
    #[test]
    fn count_digits_stand_in_the_upper_left_corner() {
        assert_eq!(count_digits(7), [(2.0, '7')]);
        assert_eq!(count_digits(12), [(1.0, '1'), (6.0, '2')]);
        assert_eq!(count_digits(250), [(0.0, '2'), (5.0, '5'), (10.0, '0')]);
    }

    #[test]
    fn a_rect_divides_into_whole_cells_or_none() {
        assert_eq!(
            Grid::of(216, 72, 36),
            Some(Grid {
                cols: 6,
                rows: 2,
                cell: 36
            })
        );
        assert_eq!(Grid::of(216, 70, 36), None);
        assert_eq!(Grid::of(0, 0, 36), None);
    }

    /// The separator lines run between cells only: the last column and the
    /// last row take the images without them.
    #[test]
    fn edge_cells_take_the_images_without_a_line() {
        let grid = Grid::of(108, 72, 36).unwrap();
        let pieces: Vec<_> = (0..grid.len())
            .map(|i| CELL_PIECES[grid.piece(i)])
            .collect();
        assert_eq!(
            pieces,
            [
                "left_up",
                "left_up",
                "right_up",
                "left_down",
                "left_down",
                "right_down"
            ]
        );
    }

    /// `ifexchange.txt`: the other's slots sit on their cells, the own slots
    /// 1 px above them; both find cell 0 for the first slot of the row.
    #[test]
    fn a_slot_finds_the_cell_it_lies_on() {
        let grid = Grid::of(216, 72, 36).unwrap();
        assert_eq!(grid.cell_at(0, 0), Some(0));
        assert_eq!(grid.cell_at(0, -1), Some(0));
        assert_eq!(grid.cell_at(180, 35), Some(11));
        assert_eq!(grid.cell_at(216, 0), None);
    }

    /// The lattice of `ifexchange.txt` (216×72) once its cell images have
    /// loaded at 36×36: a grid of 6×2 cells, each with its image, except
    /// where the image is the loader's stand-in.
    #[test]
    fn a_lattice_becomes_a_grid_of_its_cells() {
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            bevy::asset::AssetPlugin::default(),
        ))
        .init_asset::<Image>()
        .add_systems(Update, resolve_layout_lattices);
        let server = app.world().resource::<AssetServer>().clone();
        let pieces = CELL_PIECES.map(|p| server.load(format!("x/com_lattice_{p}.ddj")));
        let image = Image::new_fill(
            bevy::render::render_resource::Extent3d {
                width: 36,
                height: 36,
                depth_or_array_layers: 1,
            },
            bevy::render::render_resource::TextureDimension::D2,
            &[0, 0, 0, 255],
            bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
            bevy::asset::RenderAssetUsages::default(),
        );
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        for piece in &pieces[..3] {
            images.insert(piece, image.clone()).unwrap();
        }
        // the loader's stand-in for a file that is not there
        let mut stand_in = image;
        stand_in.texture_descriptor.label = Some(crate::skin::MISSING);
        images.insert(&pieces[3], stand_in).unwrap();
        let lattice = app
            .world_mut()
            .spawn((
                Node::default(),
                LayoutLattice {
                    pieces: pieces.clone(),
                    size: IVec2::new(216, 72),
                    scale: 1.5,
                },
            ))
            .id();
        app.update();
        let world = app.world();
        let node = world.get::<Node>(lattice).unwrap();
        assert_eq!(node.display, Display::Grid);
        assert_eq!(
            node.grid_template_columns,
            RepeatedGridTrack::px::<Vec<RepeatedGridTrack>>(6, 54.0)
        );
        assert_eq!(
            node.grid_template_rows,
            RepeatedGridTrack::px::<Vec<RepeatedGridTrack>>(2, 54.0)
        );
        let cells = &world.get::<UiCells>(lattice).unwrap().0;
        let shown: Vec<_> = cells
            .iter()
            .map(|&c| world.get::<ImageNode>(c).map(|i| i.image.clone()))
            .collect();
        // the last cell's image is the stand-in: that cell stays empty
        let want: Vec<_> = (0..12)
            .map(
                |i| match usize::from(i % 6 == 5) + 2 * usize::from(i >= 6) {
                    3 => None,
                    piece => Some(pieces[piece].clone()),
                },
            )
            .collect();
        assert_eq!(shown, want);
        assert_eq!(world.get::<Children>(lattice).unwrap()[..], cells[..]);
        assert!(world.get::<LayoutLattice>(lattice).is_none());
    }

    /// PLAN M3.2c: every `CIFLattice` of the data is a whole number of
    /// 36 px cells; their slot counts are 8/18/28/12/32/30 (V5). Where a
    /// section has slot controls of its own over the grid (8 of the 14, as
    /// `ifexchange.txt`), they cover every cell once; the other 6 (as
    /// `ifinventory.txt`) get their cells from the grid.
    /// Run with `SRO_MEDIA_DIR=<dir> cargo test -p sro_ui lattice -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn every_lattice_of_the_data_divides_into_cells() {
        use std::collections::{BTreeMap, BTreeSet};
        use std::path::PathBuf;

        use sro_layout::preprocess::Defines;
        use sro_layout::resinfo::DEFINE_FILE;
        use sro_layout::tree::read_resinfo;
        use sro_textdata::decode_textdata;

        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defines = Defines::parse(&decode_textdata(
            &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
        ));
        let mut slots = BTreeMap::<usize, usize>::new();
        let mut own_slots = Vec::new();
        for entry in std::fs::read_dir(media.join("resinfo")).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let Ok(doc) = read_resinfo(&name, &std::fs::read(&path).unwrap(), &defines) else {
                continue;
            };
            for window in &doc.windows {
                for lattice in window.root.iter().filter(|n| n.class == "CIFLattice") {
                    let r = lattice.rect;
                    let grid = Grid::of(r.w, r.h, CELL_FALLBACK)
                        .unwrap_or_else(|| panic!("{name} {}: {r:?}", lattice.name));
                    *slots.entry(grid.len()).or_default() += 1;
                    let cells: BTreeSet<_> = window
                        .root
                        .iter()
                        .filter(|n| n.class == "CIFSlotWithHelp")
                        .filter_map(|n| grid.cell_at(n.rect.x - r.x, n.rect.y - r.y))
                        .collect();
                    assert!(
                        cells.is_empty() || cells.len() == grid.len(),
                        "{name} {}: {} of {} cells have a slot control",
                        lattice.name,
                        cells.len(),
                        grid.len()
                    );
                    if !cells.is_empty() {
                        own_slots.push(cells.len());
                    }
                    println!(
                        "{name} {}: {grid:?}, {} slot controls on it",
                        lattice.name,
                        cells.len()
                    );
                }
            }
        }
        println!("lattices by slots: {slots:?}");
        let slots: Vec<_> = slots.into_iter().collect();
        assert_eq!(slots, [(8, 2), (12, 3), (18, 2), (28, 1), (30, 3), (32, 3)]);
        assert_eq!((own_slots.len(), own_slots.iter().sum::<usize>()), (8, 118));
    }
}
