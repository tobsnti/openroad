//! A window as data plus one pure function (KONZEPT/06 §6.3.1-§6.3.2): a
//! `WindowSpec` names its layout and turns its feature's state into `Bind`
//! operations.
//!
//! Idea: a window writes no Bevy code. `bind` reads only the state and writes
//! only what each control should show, addressed by the control's NAME from the
//! layout, so it is tested without an app. Where a control sits, how large it
//! is and what it is cut from come from the layout alone: `Bind` has no
//! operation for them, and a window that needs one is missing a building block.

use bevy::prelude::{Node, Resource, Val};
use sro_layout::tree::{CtlKey, LayoutNode, LayoutWindow};

use crate::command::WindowId;
use crate::tooltip::Tooltip;

/// A window: its name, its layout and how its state is shown.
pub trait WindowSpec: Send + Sync + 'static {
    const ID: WindowId;
    const LAYOUT: LayoutRef;
    /// A layout file of our own (`or_login.txt`) whose section of the same name
    /// places controls of the original's file ([`sro_layout::places`]).
    const PLACES: Option<&'static str> = None;
    /// The block of `ginterface.txt` that gives the window its frame, size and
    /// title, by name (`GDR_GUILDSTORAGEROOM`). A class with one block needs
    /// none; a class with several (`CIFStorageRoom`: the warehouse and the
    /// guild's) has to name its own.
    const REGISTER: Option<&'static str> = None;
    /// What the window's place counts from.
    const PLACE: WindowPlace = WindowPlace::Design;
    /// How long the window fades in and out where the original fades it itself:
    /// it does so whatever [`WindowFades`](crate::windows::WindowFades) says, and
    /// keeps its size.
    const FADE_SECS: Option<f32> = None;
    /// The feature's model; a window has no view type of its own.
    type Zustand: Resource;
    /// Pure: reads only `z`, writes only `b`.
    fn bind(z: &Self::Zustand, b: &mut Bind);
}

/// What a window's place counts from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WindowPlace {
    /// The original's design space, from its top left corner (the register's
    /// place, else the section's, else its middle).
    Design,
    /// The middle of the screen: the place of the section is how far the
    /// window stands from there. For the pre-game screens, which the original
    /// places by program on whatever screen it has.
    ScreenCenter,
    /// A point of the screen, as shares of its width and height: the place of the
    /// section is how far the window's upper left corner stands from there. `1.0,
    /// 0.0` is the upper right corner of the screen, on whatever screen.
    ScreenPoint(f32, f32),
    /// The whole screen: the section is the original's screen (a loading
    /// screen, `0,0,1600,1200`), scaled from our screen's middle until all of
    /// it fits, with bars on the longer axis.
    Contain,
}

impl WindowPlace {
    /// Moves a built root to where its place on the screen is, for the two that
    /// count from a point of it. It follows a screen that changes its size.
    pub fn stand(self, node: &mut Node) {
        let ((x, y), corner) = match self {
            Self::ScreenCenter => ((0.5, 0.5), 0.5),
            Self::ScreenPoint(x, y) => ((x, y), 0.0),
            Self::Design | Self::Contain => return,
        };
        let (Val::Px(left), Val::Px(top), Val::Px(w), Val::Px(h)) =
            (node.left, node.top, node.width, node.height)
        else {
            return;
        };
        node.left = Val::Percent(100.0 * x);
        node.top = Val::Percent(100.0 * y);
        node.margin.left = Val::Px(left - w * corner);
        node.margin.top = Val::Px(top - h * corner);
    }
}

/// Where a window's layout comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutRef {
    /// A row of `assets/ui/class_layouts.tsv` (`"CIFExchange"`).
    Class(&'static str),
    /// A section of the file a row of `class_layouts.tsv` names, for a class
    /// whose file holds several windows (`CPSTitle`, `pstitle.txt`: `Login`,
    /// `Server`, …), where the row has no section.
    ClassSection {
        class: &'static str,
        section: &'static str,
    },
    /// A section of a layout file (`("or_login.txt", "Create")`).
    File {
        file: &'static str,
        section: &'static str,
    },
}

/// What an operation is written to: a control, a cell of a lattice, or a
/// child (by its template NAME) of a list row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Ctl(CtlKey),
    Cell(CtlKey, u16),
    Row(CtlKey, u16, CtlKey),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Text(String),
    /// A key of `textuisystem.txt`.
    TextKey(String),
    /// `None` = no image.
    Image(Option<String>),
    Visible(bool),
    Enabled(bool),
    Checked(bool),
    /// 0.0..=1.0.
    Progress(f32),
    /// Rows of a list, made from its row template.
    Rows(u16),
    /// Combo, radio group, list, tab.
    Selected(Option<u16>),
    /// `None` = no tooltip.
    Tooltip(Option<Tooltip>),
    /// A slot or cell: its icon (a loadable path, `media://…`, as
    /// `ItemDataRow::icon_path` gives it), stack count and plus level.
    Icon {
        path: Option<String>,
        count: Option<u32>,
        plus: u8,
    },
    /// The number of a lattice's first cell ([`Bind::cells_from`]).
    CellsFrom(u16),
}

/// The operations one `bind` call wrote, in order.
#[derive(Debug, Default, PartialEq)]
pub struct Bind {
    ops: Vec<(Target, Op)>,
}

fn key(k: &str) -> CtlKey {
    CtlKey(k.to_string())
}

impl Bind {
    pub fn ops(&self) -> &[(Target, Op)] {
        &self.ops
    }

    fn ctl(&mut self, k: &str, op: Op) {
        self.ops.push((Target::Ctl(key(k)), op));
    }

    pub fn text(&mut self, k: &str, s: impl Into<String>) {
        self.ctl(k, Op::Text(s.into()));
    }
    pub fn text_key(&mut self, k: &str, text_key: &str) {
        self.ctl(k, Op::TextKey(text_key.to_string()));
    }
    pub fn image(&mut self, k: &str, path: Option<&str>) {
        self.ctl(k, Op::Image(path.map(str::to_string)));
    }
    pub fn visible(&mut self, k: &str, on: bool) {
        self.ctl(k, Op::Visible(on));
    }
    pub fn enabled(&mut self, k: &str, on: bool) {
        self.ctl(k, Op::Enabled(on));
    }
    pub fn checked(&mut self, k: &str, on: bool) {
        self.ctl(k, Op::Checked(on));
    }
    pub fn progress(&mut self, k: &str, v: f32) {
        self.ctl(k, Op::Progress(v));
    }
    pub fn selected(&mut self, k: &str, i: Option<u16>) {
        self.ctl(k, Op::Selected(i));
    }
    pub fn tooltip(&mut self, k: &str, t: Option<Tooltip>) {
        self.ctl(k, Op::Tooltip(t));
    }
    pub fn rows(&mut self, list: &str, n: u16) {
        self.ctl(list, Op::Rows(n));
    }

    /// The cells of `lattice` count from `first`: `cell(lattice, first)` is
    /// its first cell, and a `UiCommand` names a cell by the same number. A
    /// page of a bag numbers its cells by their slot on the wire.
    pub fn cells_from(&mut self, lattice: &str, first: u16) {
        self.ctl(lattice, Op::CellsFrom(first));
    }

    /// Cell `i` of the lattice `lattice`.
    pub fn cell(&mut self, lattice: &str, i: u16) -> CellBind<'_> {
        CellBind {
            b: self,
            at: Target::Cell(key(lattice), i),
        }
    }

    /// Row `i` of the list `list`; its children by their template NAME.
    pub fn row(&mut self, list: &str, i: u16) -> RowBind<'_> {
        RowBind {
            b: self,
            list: key(list),
            i,
        }
    }
}

pub struct CellBind<'a> {
    b: &'a mut Bind,
    at: Target,
}

impl CellBind<'_> {
    pub fn icon(self, path: Option<&str>, count: Option<u32>) -> Self {
        let path = path.map(str::to_string);
        self.op(Op::Icon {
            path,
            count,
            plus: 0,
        })
    }
    /// The plus level of the icon given to this cell, also with other
    /// operations on it in between: `+N` over it when N > 0.
    pub fn plus(self, level: u8) -> Self {
        let icon = (self.b.ops.iter_mut().rev()).find_map(|(at, op)| match op {
            Op::Icon { plus, .. } if *at == self.at => Some(plus),
            _ => None,
        });
        if let Some(plus) = icon {
            *plus = level;
        }
        self
    }
    pub fn enabled(self, on: bool) -> Self {
        self.op(Op::Enabled(on))
    }
    pub fn tooltip(self, t: Option<Tooltip>) -> Self {
        self.op(Op::Tooltip(t))
    }
    fn op(self, op: Op) -> Self {
        self.b.ops.push((self.at.clone(), op));
        self
    }
}

pub struct RowBind<'a> {
    b: &'a mut Bind,
    list: CtlKey,
    i: u16,
}

impl RowBind<'_> {
    pub fn text(self, child: &str, s: impl Into<String>) -> Self {
        self.op(child, Op::Text(s.into()))
    }
    pub fn text_key(self, child: &str, text_key: &str) -> Self {
        self.op(child, Op::TextKey(text_key.to_string()))
    }
    pub fn image(self, child: &str, path: Option<&str>) -> Self {
        self.op(child, Op::Image(path.map(str::to_string)))
    }
    fn op(self, child: &str, op: Op) -> Self {
        let at = Target::Row(self.list.clone(), self.i, key(child));
        self.b.ops.push((at, op));
        self
    }
}

/// The targets of `b` whose control is not in `window`: the key test of a
/// window against its layout (§6.3.6). Cells and rows are checked by their
/// lattice or list; their index is the renderer's to check.
pub fn missing_keys<'a>(b: &'a Bind, window: &LayoutWindow) -> Vec<&'a Target> {
    fn has(nodes: &[LayoutNode], k: &CtlKey) -> bool {
        nodes.iter().any(|n| n.key == *k || has(&n.children, k))
    }
    b.ops
        .iter()
        .map(|(target, _)| target)
        .filter(|target| {
            let (Target::Ctl(k) | Target::Cell(k, _) | Target::Row(k, _, _)) = target;
            !has(&window.root, k)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use sro_layout::preprocess::Defines;
    use sro_layout::resinfo::DEFINE_FILE;
    use sro_layout::tree::read_resinfo;
    use sro_textdata::decode_textdata;

    use super::*;

    /// The trade window as an example of a window description: the partner's
    /// name, both gold sums and both item grids. The model is made up for the
    /// test; the keys are the NAMEs in the original's `ifexchange.txt`.
    #[derive(Resource, Default)]
    struct Trade {
        partner: String,
        my_gold: u64,
        other_gold: u64,
        /// By cell: icon path and count.
        mine: Vec<Option<(String, u32)>>,
        theirs: Vec<Option<(String, u32)>>,
        /// The own offer is confirmed and can no longer change.
        confirmed: bool,
    }

    struct TradeWindow;

    impl WindowSpec for TradeWindow {
        const ID: WindowId = WindowId("exchange");
        const LAYOUT: LayoutRef = LayoutRef::Class("CIFExchange");
        type Zustand = Trade;

        fn bind(z: &Trade, b: &mut Bind) {
            b.text("GDR_EXCHANGE_USER_NAME", &z.partner);
            b.text("GDR_EXCHANGE_STATIC_MYMONEY", z.my_gold.to_string());
            b.text("GDR_EXCHANGE_STATIC_OTHERMONEY", z.other_gold.to_string());
            for (lattice, items) in [
                ("GDR_EXCHANGE_LAT_MY", &z.mine),
                ("GDR_EXCHANGE_LAT_OTHER", &z.theirs),
            ] {
                for (i, item) in items.iter().enumerate() {
                    let (path, count) = match item {
                        Some((path, count)) => (Some(path.as_str()), Some(*count)),
                        None => (None, None),
                    };
                    b.cell(lattice, i as u16).icon(path, count);
                }
            }
            b.enabled("GDR_EXCHANGE_BUTTON_MONEYBTN", !z.confirmed);
            b.enabled("GDR_EXCHANGE_BUTTON_EXCHANGE", !z.confirmed);
        }
    }

    fn bind(z: &Trade) -> Bind {
        let mut b = Bind::default();
        TradeWindow::bind(z, &mut b);
        b
    }

    fn ctl(k: &str, op: Op) -> (Target, Op) {
        (Target::Ctl(key(k)), op)
    }

    /// An empty trade shows zero gold and no items, and can still be changed.
    #[test]
    fn an_empty_trade_binds_names_gold_and_buttons() {
        let b = bind(&Trade::default());
        assert_eq!(
            b.ops(),
            [
                ctl("GDR_EXCHANGE_USER_NAME", Op::Text(String::new())),
                ctl("GDR_EXCHANGE_STATIC_MYMONEY", Op::Text("0".into())),
                ctl("GDR_EXCHANGE_STATIC_OTHERMONEY", Op::Text("0".into())),
                ctl("GDR_EXCHANGE_BUTTON_MONEYBTN", Op::Enabled(true)),
                ctl("GDR_EXCHANGE_BUTTON_EXCHANGE", Op::Enabled(true)),
            ]
        );
    }

    /// A full trade writes every cell of both grids, an empty slot as no icon.
    #[test]
    fn a_full_trade_binds_every_cell() {
        let item = |n: u32| Some((format!("item\\{n}.ddj"), n));
        let z = Trade {
            partner: "Partner".into(),
            my_gold: 1_000,
            other_gold: 25,
            mine: (0..12).map(item).collect(),
            theirs: vec![None, item(7)],
            confirmed: true,
        };
        let b = bind(&z);
        let cells: Vec<_> = b
            .ops()
            .iter()
            .filter(|(t, _)| matches!(t, Target::Cell(..)))
            .collect();
        assert_eq!(cells.len(), 14);
        assert_eq!(
            cells[13],
            &(
                Target::Cell(key("GDR_EXCHANGE_LAT_OTHER"), 1),
                Op::Icon {
                    path: Some("item\\7.ddj".into()),
                    count: Some(7),
                    plus: 0
                }
            )
        );
        assert_eq!(
            cells[12].1,
            Op::Icon {
                path: None,
                count: None,
                plus: 0
            }
        );
        assert!(b
            .ops()
            .contains(&ctl("GDR_EXCHANGE_BUTTON_EXCHANGE", Op::Enabled(false))));
    }

    /// The plus level goes onto the icon the cell was given, past another
    /// operation on the cell, and only onto that cell's.
    #[test]
    fn a_plus_level_goes_onto_the_cells_icon() {
        let mut b = Bind::default();
        let sword = Some("media://icon/sword.ddj");
        b.cell("GDR_EXCHANGE_LAT_MY", 0)
            .icon(sword, None)
            .tooltip(None)
            .plus(5);
        b.cell("GDR_EXCHANGE_LAT_MY", 1).plus(3);
        let icon = Op::Icon {
            path: sword.map(str::to_string),
            count: None,
            plus: 5,
        };
        let cell = Target::Cell(key("GDR_EXCHANGE_LAT_MY"), 0);
        assert_eq!(b.ops(), [(cell.clone(), icon), (cell, Op::Tooltip(None))]);
    }

    /// A key the layout does not have is found; a cell counts by its lattice.
    #[test]
    fn a_key_missing_from_the_layout_is_reported() {
        let text = "Interface Text\nSection = Create,\"0,0,100,100\",\"0\"\n{\n\
            GDR_EXCHANGE_USER_NAME:CIFStatic\n{\nRect=RECT,\"1,2,3,4\"\nDDJ=STRING,\"\"\n}\n\
            GDR_EXCHANGE_LAT_MY:CIFLattice\n{\nRect=RECT,\"5,6,72,36\"\nDDJ=STRING,\"\"\n}\n}\n";
        let doc = read_resinfo("ifexchange.txt", text.as_bytes(), &Defines::default()).unwrap();
        let mut b = Bind::default();
        b.text("GDR_EXCHANGE_USER_NAME", "Partner");
        b.cell("GDR_EXCHANGE_LAT_MY", 3).icon(None, None);
        b.text("GDR_EXCHANGE_TYPO", "x");
        assert_eq!(
            missing_keys(&b, &doc.windows[0]),
            [&Target::Ctl(key("GDR_EXCHANGE_TYPO"))]
        );
    }

    /// Run with `SRO_MEDIA_DIR=<dir> cargo test --workspace --lib -- bind::tests::trade_keys -- --ignored`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn trade_keys_are_in_the_originals_layout() {
        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defines = Defines::parse(&decode_textdata(
            &std::fs::read(media.join(DEFINE_FILE)).unwrap(),
        ));
        let bytes = std::fs::read(media.join("resinfo/ifexchange.txt")).unwrap();
        let doc = read_resinfo("ifexchange.txt", &bytes, &defines).unwrap();
        let z = Trade {
            mine: vec![None; 12],
            theirs: vec![None; 12],
            ..Trade::default()
        };
        let b = bind(&z);
        assert_eq!(missing_keys(&b, &doc.windows[0]), Vec::<&Target>::new());
    }
}
