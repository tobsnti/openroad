//! The one layout tree (KONZEPT/06 §6.1.2): every layout file, whatever its
//! format, becomes a [`LayoutDoc`] of windows and their controls.
//!
//! Idea: the readers differ, the tree does not. A resinfo section is a window
//! with a flat list of controls; values the tree does not name yet stay raw in
//! [`LayoutNode::extra`], so reading more of them later needs no new reader.

use std::collections::HashSet;

use thiserror::Error;
use tracing::warn;

use crate::preprocess::{preprocess, Defines, PreprocessError};
use crate::resinfo::{decode_text, Element, InterfaceText, Section, Value};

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
    /// Empty for resinfo, whose controls all sit directly in the window.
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
        let mut out = Vec::new();
        for window in &self.windows {
            let mut seen = HashSet::new();
            for node in &window.root {
                if !seen.insert(&node.key) {
                    out.push((window.section.as_str(), &node.key));
                }
            }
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
        let (lt, rb) = (point("UV_LT"), point("UV_RB"));
        // an all-zero quad is a control that never set its UVs
        let whole =
            (lt == [0.0, 0.0] && rb == [1.0, 1.0]) || (lt == [0.0, 0.0] && rb == [0.0, 0.0]);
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
                Some(Value::Str(path)) if path.ends_with('_') => Art::Frame {
                    prefix: path.clone(),
                },
                Some(Value::Str(path)) if !path.is_empty() => Art::Image(path.clone()),
                _ => Art::None,
            },
            uv: (!whole).then_some([lt, rb]),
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
}
