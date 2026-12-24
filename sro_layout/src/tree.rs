//! The one layout tree (KONZEPT/06 §6.1.2): every layout file, whatever its
//! format, becomes a [`LayoutDoc`] of windows and their controls.
//!
//! Idea: the readers differ, the tree does not. A resinfo section is a window
//! with a flat list of controls, a `.2dt` file a window with one root
//! control and nested children; values the tree does not name yet stay raw in
//! [`LayoutNode::extra`], so reading more of them later needs no new reader.

use std::collections::{HashMap, HashSet};

use thiserror::Error;
use tracing::warn;

use crate::preprocess::{preprocess, Defines, PreprocessError};
use crate::resinfo::{decode_text, Element, InterfaceText, Section, Value};
use crate::twodt::{Jmxv2dtEntry, JMXV2DT};

/// A rect in design-space pixels: position and size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Where a document came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A `resinfo\*.txt` file of the player's data.
    Resinfo,
    /// A `res_ui\*.2dt` file of the player's data.
    TwoDt,
}

/// One layout file as a tree.
#[derive(Debug)]
pub struct LayoutDoc {
    pub file: String,
    pub source: Source,
    pub windows: Vec<LayoutWindow>,
}

/// A window: a resinfo section.
#[derive(Debug)]
pub struct LayoutWindow {
    /// `Create`, `ConfirmBuy`, …
    pub section: String,
    pub rect: IRect,
    /// In drawing order, back to front: a later sibling lies on top.
    pub root: Vec<LayoutNode>,
}

/// The key a binding finds a control by; unique within its window.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CtlKey(pub String);

/// What a control draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Art {
    None,
    /// A path as the data spells it (`interface\…\x.ddj`).
    Image(String),
    /// The common prefix of the 8 frame pieces (the path ends on `_`).
    Frame {
        prefix: String,
    },
}

/// One control.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutNode {
    pub key: CtlKey,
    pub name: String,
    pub id: i32,
    /// `CIFButton`, `CIFStatic`, …
    pub class: String,
    /// Relative to the window; a width or height of 0 means "the image's size".
    pub rect: IRect,
    pub client_rect: IRect,
    pub art: Art,
    /// The image cut-out as `[left-top, right-bottom]` UVs; `None` = whole image.
    pub uv: Option<[[f32; 2]; 2]>,
    /// A key of `textuisystem.txt`, or literal text; `None` = no text.
    pub text_key: Option<String>,
    /// Raw values: the readers do not clamp them (the data holds `FontIndex` 7
    /// and `HAlign` 1900); `sro_ui` decides what an outlier means.
    pub font_index: i32,
    /// ARGB.
    pub font_color: u32,
    pub halign: i32,
    pub valign: i32,
    pub style: i32,
    pub command_id: Option<i32>,
    /// Every key the fields above do not read (`SubSection`, `HelpString`,
    /// `Color`, …), in key order.
    pub extra: Vec<(String, Value)>,
    /// Back to front like the window's list. Empty for resinfo, whose
    /// controls all sit directly in the window.
    pub children: Vec<LayoutNode>,
}

#[derive(Error, Debug, PartialEq)]
pub enum LayoutError {
    /// The first line is not `Interface Text` (11 of the 247 `resinfo` files
    /// are other tables).
    #[error("not a layout file")]
    NotLayout,
    #[error("{0}")]
    Preprocess(#[from] PreprocessError),
    /// A `.2dt` file without the record marked `is_root`.
    #[error("no root record")]
    NoRoot,
    /// A `.2dt` record whose parent is not an earlier record.
    #[error("record {0} has no parent")]
    Orphan(u32),
}

/// The keys [`LayoutNode`] reads into its own fields.
const NAMED_KEYS: [&str; 15] = [
    "ClientRect",
    "CommandID",
    "DDJ",
    "FontColor",
    "FontIndex",
    "HAlign",
    "ID",
    "Rect",
    "Style",
    "Text",
    "UV_LB",
    "UV_LT",
    "UV_RB",
    "UV_RT",
    "VAlign",
];

/// Read a resinfo file: decode, `#ifdef` pass with the symbols of
/// `config/define.txt`, key parser, tree.
pub fn read_resinfo(file: &str, bytes: &[u8], defs: &Defines) -> Result<LayoutDoc, LayoutError> {
    let text = decode_text(bytes);
    if text.lines().next().map(str::trim) != Some("Interface Text") {
        return Err(LayoutError::NotLayout);
    }
    let text = preprocess(&text, defs)?;
    let lines: Vec<String> = text.lines().skip(1).map(str::to_owned).collect();
    let doc = LayoutDoc::from_resinfo(file, &InterfaceText::from(lines));
    for (section, key) in doc.duplicate_keys() {
        warn!(
            "resinfo: {file}: control {} twice in section {section}",
            key.0
        );
    }
    Ok(doc)
}

impl LayoutDoc {
    /// The tree of an already parsed resinfo file.
    pub fn from_resinfo(file: &str, text: &InterfaceText) -> Self {
        Self {
            file: file.to_owned(),
            source: Source::Resinfo,
            windows: text.0.iter().map(LayoutWindow::from_section).collect(),
        }
    }

    /// `(section, key)` of every key that is not unique in its window.
    pub fn duplicate_keys(&self) -> Vec<(&str, &CtlKey)> {
        fn walk<'a>(
            nodes: &'a [LayoutNode],
            seen: &mut HashSet<&'a CtlKey>,
            out: &mut Vec<&'a CtlKey>,
        ) {
            for node in nodes {
                if !seen.insert(&node.key) {
                    out.push(&node.key);
                }
                walk(&node.children, seen, out);
            }
        }
        let mut out = Vec::new();
        for window in &self.windows {
            let mut keys = Vec::new();
            walk(&window.root, &mut HashSet::new(), &mut keys);
            out.extend(keys.into_iter().map(|key| (window.section.as_str(), key)));
        }
        out
    }
}

impl LayoutWindow {
    fn from_section(section: &Section) -> Self {
        let [x, y, w, h] = section.rect;
        Self {
            section: section.name.clone(),
            rect: IRect { x, y, w, h },
            // the file lists the topmost control first
            root: section
                .structs
                .iter()
                .rev()
                .map(LayoutNode::from_element)
                .collect(),
        }
    }
}

impl LayoutNode {
    fn from_element(element: &Element) -> Self {
        let get = |key: &str| element.entries.get(key);
        let int = |key: &str| match get(key) {
            Some(Value::Integer(i)) => Some(*i),
            _ => None,
        };
        let point = |key: &str| match get(key) {
            Some(Value::Point { x, y }) => [*x, *y],
            _ => [0.0, 0.0],
        };
        let mut extra: Vec<(String, Value)> = element
            .entries
            .iter()
            .filter(|(key, _)| !NAMED_KEYS.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        extra.sort_by(|a, b| a.0.cmp(&b.0));
        Self {
            key: CtlKey(element.name.clone()),
            name: element.name.clone(),
            id: int("ID").unwrap_or(0),
            class: element.typ.clone(),
            rect: rect(get("Rect")),
            client_rect: rect(get("ClientRect")),
            art: match get("DDJ") {
                Some(Value::Str(path)) => art(path),
                _ => Art::None,
            },
            uv: uv_cut(point("UV_LT"), point("UV_RB")),
            text_key: match get("Text") {
                Some(Value::Str(text)) if !text.is_empty() => Some(text.clone()),
                _ => None,
            },
            font_index: int("FontIndex").unwrap_or(0),
            font_color: match get("FontColor") {
                Some(Value::Color { a, r, g, b }) => {
                    u32::from_be_bytes([*a as u8, *r as u8, *g as u8, *b as u8])
                }
                _ => 0,
            },
            halign: int("HAlign").unwrap_or(0),
            valign: int("VAlign").unwrap_or(0),
            style: int("Style").unwrap_or(0),
            command_id: int("CommandID"),
            extra,
            children: Vec::new(),
        }
    }
}

/// A path ending on `_` is the prefix of the 8 frame pieces, in both formats.
fn art(path: &str) -> Art {
    match path {
        "" => Art::None,
        frame if frame.ends_with('_') => Art::Frame {
            prefix: frame.to_owned(),
        },
        image => Art::Image(image.to_owned()),
    }
}

/// `None` for the whole image: the unit quad, or an all-zero quad (a control
/// that never set its UVs).
fn uv_cut(lt: [f32; 2], rb: [f32; 2]) -> Option<[[f32; 2]; 2]> {
    let whole = lt == [0.0, 0.0] && (rb == [1.0, 1.0] || rb == [0.0, 0.0]);
    (!whole).then_some([lt, rb])
}

fn rect(value: Option<&Value>) -> IRect {
    match value {
        Some(Value::Rect {
            x,
            y,
            width,
            height,
        }) => IRect {
            x: *x,
            y: *y,
            w: *width,
            h: *height,
        },
        _ => IRect::default(),
    }
}

/// Read a `.2dt` file into a one-window tree.
pub fn read_2dt(file: &str, bytes: &[u8]) -> Result<LayoutDoc, LayoutError> {
    LayoutDoc::from_2dt(file, &JMXV2DT::from_bytes(bytes))
}

impl LayoutDoc {
    /// The tree of a parsed `.2dt` file (KONZEPT/06 §6.1.5). The record with
    /// `is_root` is the window and its own first node; a record with
    /// `(grandparent G, parent P)` is a child of the earlier record with
    /// `id = P` whose own parent is `G`, `parent = 0` a child of the root.
    /// IDs repeat across siblings' subtrees, so no lookup by `id` alone.
    /// Rects become relative to the parent; file order (back to front) stays.
    pub fn from_2dt(file: &str, twodt: &JMXV2DT) -> Result<Self, LayoutError> {
        let records = twodt.entries();
        let root = records
            .iter()
            .position(Jmxv2dtEntry::is_root)
            .ok_or(LayoutError::NoRoot)?;
        let mut children = vec![Vec::new(); records.len()];
        for (i, record) in records.iter().enumerate() {
            if i == root {
                continue;
            }
            let parent = if record.parent_id() == 0 {
                Some(root)
            } else {
                records[..i].iter().position(|p| {
                    p.id() == record.parent_id() && p.parent_id() == record.grand_parent_id()
                })
            };
            children[parent.ok_or(LayoutError::Orphan(record.id()))?].push(i);
        }

        let [x, y, w, h] = screen_xywh(&records[root]);
        let mut tree = TwoDtTree {
            records,
            children,
            seen: HashMap::new(),
        };
        let window = LayoutWindow {
            section: match records[root].name() {
                "" => file
                    .rsplit_once('.')
                    .map_or(file, |(stem, _)| stem)
                    .to_owned(),
                name => name.to_owned(),
            },
            rect: IRect { x, y, w, h },
            root: vec![tree.node(root, [x, y])],
        };
        Ok(Self {
            file: file.to_owned(),
            source: Source::TwoDt,
            windows: vec![window],
        })
    }
}

/// The records of one `.2dt` file and who is whose child, turned into nodes.
struct TwoDtTree<'a> {
    records: &'a [Jmxv2dtEntry],
    children: Vec<Vec<usize>>,
    seen: HashMap<String, usize>,
}

impl TwoDtTree<'_> {
    fn node(&mut self, i: usize, parent_xy: [i32; 2]) -> LayoutNode {
        let record = &self.records[i];
        let path = format!(
            "@{}/{}/{}",
            record.grand_parent_id(),
            record.parent_id(),
            record.id()
        );
        // C-BESCHLUSS Nachtrag 9 #2: the same path again is told apart by its
        // occurrence (one pair in worldmapguide.2dt)
        let n = *self
            .seen
            .entry(path.clone())
            .and_modify(|n| *n += 1)
            .or_insert(1);
        let key = if n == 1 { path } else { format!("{path}#{n}") };
        let [x, y, w, h] = screen_xywh(record);
        let rect = IRect {
            x: x - parent_xy[0],
            y: y - parent_xy[1],
            w,
            h,
        };
        let mut node = LayoutNode::from_record(record, CtlKey(key), rect);
        node.children = std::mem::take(&mut self.children[i])
            .into_iter()
            .map(|child| self.node(child, [x, y]))
            .collect();
        node
    }
}

/// The corpus' largest value is 65 535 (7 outlier records), far inside i32.
fn screen_xywh(record: &Jmxv2dtEntry) -> [i32; 4] {
    record.xywh().map(|v| v as i32)
}

impl LayoutNode {
    /// A 2DT record. The fields resinfo has and 2DT lacks stay at their
    /// defaults (KONZEPT/06 §6.1.5): `FontIndex`, `ClientRect`, `Style`,
    /// `CommandID`. `extra` keeps `TextStyle` (2DT's own alignment bits),
    /// `ContentId` (when set), `Description` (the editor's comment) and
    /// `Background` when a record has both a foreground and a background.
    fn from_record(record: &Jmxv2dtEntry, key: CtlKey, rect: IRect) -> Self {
        let [lt, _, rb, _] = record.uv_quad();
        let (image, background) = (record.image(), record.background());
        let mut extra = vec![("TextStyle".to_owned(), Value::Integer(record.style().0))];
        if record.content_id() != 0 {
            extra.push(("ContentId".to_owned(), Value::Integer(record.content_id())));
        }
        if !record.description().is_empty() {
            extra.push((
                "Description".to_owned(),
                Value::Str(record.description().to_owned()),
            ));
        }
        if !image.is_empty() && !background.is_empty() {
            extra.push(("Background".to_owned(), Value::Str(background.to_owned())));
        }
        extra.sort_by(|a, b| a.0.cmp(&b.0));
        Self {
            key,
            name: record.name().to_owned(),
            id: record.id() as i32,
            class: match record.ni_type() {
                Some(kind) => kind.class_name().to_owned(),
                None => format!("2DT type {}", record.raw_ni_type()),
            },
            rect,
            client_rect: IRect::default(),
            art: art(if image.is_empty() { background } else { image }),
            uv: uv_cut(lt, rb),
            text_key: (!record.text().is_empty()).then(|| record.text().to_owned()),
            font_index: 0,
            font_color: record.argb(),
            halign: 0,
            valign: 0,
            style: 0,
            command_id: None,
            extra,
            children: Vec::new(),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const FILE: &str = r#"Interface Text
#ifdef NEW
Section = Create,"10,20,300,200","0"
#else
Section = Create,"0,0,0,0","0"
#endif
{
    GDR_X_FRAME:CIFFrame
    {
        ClientRect=RECT,"0,0,0,0"
        Color=COLOR,"255,255,255,255"
        DDJ=STRING,"interface\\frame\\mframe_wnd_"
        FontColor=COLOR,"255,10,20,30"
        FontIndex=INTEGER,"0"
        HAlign=INTEGER,"0"
        ID=INTEGER,"1"
        Rect=RECT,"0,0,300,200"
        Style=INTEGER,"0"
        SubSection=STRING,""
        Text=STRING,""
        UV_LB=POINT,"0,0"
        UV_LT=POINT,"0,0"
        UV_RB=POINT,"0,0"
        UV_RT=POINT,"0,0"
        VAlign=INTEGER,"0"
    }
    GDR_X_OK:CIFButton
    {
        CommandID=INTEGER,"7"
        DDJ=STRING,"interface\\ifcommon\\com_button.ddj"
        FontIndex=INTEGER,"2"
        HAlign=INTEGER,"1900"
        HelpString=STRING,"UIIT_TT_OK"
        ID=INTEGER,"11"
        Rect=RECT,"100,150,76,22"
        Text=STRING,"UIIT_STT_OK"
        UV_LT=POINT,"0,0.5"
        UV_RB=POINT,"1,1"
    }
}
"#;

    /// A section becomes a window, its blocks become controls back to front,
    /// and every named key lands in its field; the rest stays raw.
    #[test]
    fn a_resinfo_section_reads_into_the_tree() {
        let doc = read_resinfo("ifx.txt", FILE.as_bytes(), &Defines::parse("NEW")).unwrap();
        assert_eq!(doc.source, Source::Resinfo);
        let [window] = &doc.windows[..] else {
            panic!("one window, the #else branch dropped");
        };
        assert_eq!(window.section, "Create");
        assert_eq!(
            window.rect,
            IRect {
                x: 10,
                y: 20,
                w: 300,
                h: 200
            }
        );
        let [ok, frame] = &window.root[..] else {
            panic!("two controls");
        };
        // the file's first block is on top, so it comes last here
        assert_eq!(frame.key, CtlKey("GDR_X_FRAME".into()));
        assert_eq!(
            frame.art,
            Art::Frame {
                prefix: r"interface\\frame\\mframe_wnd_".into()
            }
        );
        assert_eq!(frame.uv, None, "an all-zero quad is the whole image");
        assert_eq!(frame.font_color, 0xFF0A141E);
        assert_eq!(frame.text_key, None);
        assert_eq!(frame.command_id, None);
        assert_eq!(
            frame
                .extra
                .iter()
                .map(|(k, _)| k.as_str())
                .collect::<Vec<_>>(),
            ["Color", "SubSection"]
        );

        assert_eq!(ok.class, "CIFButton");
        assert_eq!((ok.id, ok.command_id), (11, Some(7)));
        assert_eq!(
            ok.rect,
            IRect {
                x: 100,
                y: 150,
                w: 76,
                h: 22
            }
        );
        assert_eq!(
            ok.art,
            Art::Image(r"interface\\ifcommon\\com_button.ddj".into())
        );
        assert_eq!(ok.uv, Some([[0.0, 0.5], [1.0, 1.0]]));
        assert_eq!(ok.text_key.as_deref(), Some("UIIT_STT_OK"));
        assert_eq!((ok.font_index, ok.halign), (2, 1900), "raw, not clamped");
        assert!(ok.children.is_empty());
    }

    #[test]
    fn a_file_without_the_layout_header_is_no_layout() {
        let err = read_resinfo("effectsound.txt", b"1\tfoo\n", &Defines::default());
        assert_eq!(err.unwrap_err(), LayoutError::NotLayout);
    }

    #[test]
    fn a_name_twice_in_one_section_is_reported() {
        let text = "Interface Text\nSection = Create,\"0,0,0,0\",\"0\"\n{\nA:CIFStatic\n{\n}\nA:CIFStatic\n{\n}\n}\n";
        let doc = read_resinfo("x.txt", text.as_bytes(), &Defines::default()).unwrap();
        assert_eq!(doc.duplicate_keys(), [("Create", &CtlKey("A".into()))]);
    }

    /// Data run over the player's Media data, unpacked to a directory named by
    /// `SRO_MEDIA_DIR`: every layout file reads into a tree, 3602 controls, no
    /// key twice in a window. Run with
    /// `SRO_MEDIA_DIR=<dir> cargo test -p sro_layout --lib tree -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn every_resinfo_layout_reads_into_a_tree() {
        use std::path::PathBuf;
        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let defs = Defines::parse(&decode_text(
            &std::fs::read(media.join(crate::resinfo::DEFINE_FILE)).unwrap(),
        ));
        let (mut docs, mut other, mut windows, mut nodes, mut duplicates) =
            (0, 0, 0, 0, Vec::new());
        for entry in std::fs::read_dir(media.join("resinfo")).unwrap() {
            let path = entry.unwrap().path();
            if path
                .extension()
                .is_none_or(|e| !e.eq_ignore_ascii_case("txt"))
            {
                continue;
            }
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            match read_resinfo(&name, &std::fs::read(&path).unwrap(), &defs) {
                Ok(doc) => {
                    docs += 1;
                    windows += doc.windows.len();
                    nodes += doc.windows.iter().map(|w| w.root.len()).sum::<usize>();
                    for (section, key) in doc.duplicate_keys() {
                        duplicates.push(format!("{name}: {section}: {}", key.0));
                    }
                }
                Err(LayoutError::NotLayout) => other += 1,
                Err(e) => panic!("{name}: {e}"),
            }
        }
        println!("layouts: {docs}, other: {other}, windows: {windows}, controls: {nodes}, duplicate keys: {duplicates:?}");
        assert_eq!((docs, other), (236, 11));
        assert_eq!(nodes, 3602);
        assert!(duplicates.is_empty(), "{duplicates:?}");
    }

    mod twodt {
        use super::*;
        use crate::twodt::test::{entry_bytes, file_bytes};

        /// A fixture record with a grandparent (the shared fixture writes 0).
        fn record(id: u32, parent: u32, grandparent: u32, xy: (u32, u32), root: bool) -> Vec<u8> {
            let mut bytes = entry_bytes("", 16, id, parent, (xy.0, xy.1, 10, 10), root as u32, 0);
            bytes[844..848].copy_from_slice(&grandparent.to_le_bytes());
            bytes
        }

        /// Parents are found by `(grandparent, parent)`, not by `id` alone: two
        /// records with id 2 hang under different parents. Rects become
        /// parent-relative, file order stays, and a repeated ID path gets its
        /// occurrence number.
        #[test]
        fn records_nest_by_id_path_with_parent_relative_rects() {
            let file = file_bytes(&[
                record(10, 0, 0, (413, 33), true),
                record(1, 10, 0, (430, 60), false),
                record(2, 1, 10, (440, 70), false),
                record(5, 0, 0, (500, 40), false),
                record(3, 10, 0, (420, 200), false),
                record(2, 3, 10, (425, 210), false),
                record(2, 3, 10, (425, 230), false),
            ]);
            let doc = read_2dt("nifx.2dt", &file).unwrap();
            assert_eq!(doc.source, Source::TwoDt);
            let [window] = &doc.windows[..] else {
                panic!("one window per file");
            };
            assert_eq!(
                window.section, "nifx",
                "an unnamed root is named by the file"
            );
            assert_eq!(
                window.rect,
                IRect {
                    x: 413,
                    y: 33,
                    w: 10,
                    h: 10
                }
            );
            let [root] = &window.root[..] else {
                panic!("the root record is the window's one top node");
            };
            assert_eq!(root.key, CtlKey("@0/0/10".into()));
            assert_eq!(
                root.rect,
                IRect {
                    x: 0,
                    y: 0,
                    w: 10,
                    h: 10
                }
            );
            let keys =
                |nodes: &[LayoutNode]| nodes.iter().map(|n| n.key.0.clone()).collect::<Vec<_>>();
            assert_eq!(keys(&root.children), ["@0/10/1", "@0/0/5", "@0/10/3"]);
            let [a, _, d] = &root.children[..] else {
                unreachable!()
            };
            assert_eq!(keys(&a.children), ["@10/1/2"]);
            assert_eq!(
                a.children[0].rect,
                IRect {
                    x: 10,
                    y: 10,
                    w: 10,
                    h: 10
                }
            );
            assert_eq!(keys(&d.children), ["@10/3/2", "@10/3/2#2"]);
            assert_eq!(
                d.children[1].rect,
                IRect {
                    x: 5,
                    y: 30,
                    w: 10,
                    h: 10
                }
            );
            assert!(doc.duplicate_keys().is_empty());

            assert_eq!(a.class, "CNIFTabButton");
            assert_eq!(a.art, Art::Image(r"interface\x.ddj".into()));
            assert_eq!(a.text_key.as_deref(), Some("UIIT_STT_X"));
            assert_eq!(a.font_color, 0x80_11_22_33);
            assert_eq!(a.extra, [("TextStyle".to_owned(), Value::Integer(0x10100))]);
        }

        #[test]
        fn a_record_without_its_parent_or_a_file_without_root_is_an_error() {
            let orphan = file_bytes(&[
                record(10, 0, 0, (0, 0), true),
                record(4, 99, 10, (0, 0), false),
            ]);
            assert_eq!(
                read_2dt("x.2dt", &orphan).unwrap_err(),
                LayoutError::Orphan(4)
            );
            let rootless = file_bytes(&[record(10, 0, 0, (0, 0), false)]);
            assert_eq!(
                read_2dt("x.2dt", &rootless).unwrap_err(),
                LayoutError::NoRoot
            );
        }

        /// Data run over the player's unpacked Media (`SRO_MEDIA_DIR`): all 42
        /// `.2dt` files read into a tree, 2 312 records, every type known, no
        /// key twice. Run with
        /// `SRO_MEDIA_DIR=<dir> cargo test -p sro_layout --lib twodt -- --ignored --nocapture`.
        #[test]
        #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
        fn every_2dt_reads_into_a_tree() {
            fn walk(node: &LayoutNode, depth: usize, out: &mut Vec<(usize, String, String)>) {
                out.push((depth, node.class.clone(), node.key.0.clone()));
                node.children
                    .iter()
                    .for_each(|child| walk(child, depth + 1, out));
            }
            let media =
                std::path::PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
            let (mut files, mut nodes, mut outliers, mut duplicates) =
                (0, Vec::new(), 0, Vec::new());
            for entry in std::fs::read_dir(media.join("res_ui")).unwrap() {
                let path = entry.unwrap().path();
                if path
                    .extension()
                    .is_none_or(|e| !e.eq_ignore_ascii_case("2dt"))
                {
                    continue;
                }
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let parsed = JMXV2DT::from_bytes(&std::fs::read(&path).unwrap());
                outliers += parsed
                    .entries()
                    .iter()
                    .filter(|e| e.xywh().iter().any(|&v| v > 2000))
                    .count();
                let doc =
                    LayoutDoc::from_2dt(&name, &parsed).unwrap_or_else(|e| panic!("{name}: {e}"));
                files += 1;
                walk(&doc.windows[0].root[0], 0, &mut nodes);
                duplicates.extend(
                    doc.duplicate_keys()
                        .iter()
                        .map(|(s, k)| format!("{name}: {s}: {}", k.0)),
                );
            }
            let mut depths = [0; 6];
            nodes.iter().for_each(|(depth, ..)| depths[*depth] += 1);
            let unknown = nodes
                .iter()
                .filter(|(_, class, _)| class.starts_with("2DT type"))
                .count();
            let repeated = nodes.iter().filter(|(.., key)| key.contains('#')).count();
            println!("2dt files: {files}, records: {}, depth 0..5: {depths:?}, unknown types: {unknown}, repeated paths: {repeated}, outlier records: {outliers}, duplicate keys: {duplicates:?}", nodes.len());
            assert_eq!((files, nodes.len(), unknown), (42, 2312, 0));
            assert!(duplicates.is_empty(), "{duplicates:?}");
        }
    }
}
