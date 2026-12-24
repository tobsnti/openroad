//! The resinfo parser: `Interface Text` files read by key into sections and
//! blocks, without Bevy. The client wraps [`InterfaceText`] in its asset type
//! (`InterfaceTextAsset` in `loader.rs`).

use std::collections::HashMap;
use std::path::{PathBuf, MAIN_SEPARATOR_STR};
use std::str::FromStr;

use lazy_static::lazy_static;
use regex::Regex;
use thiserror::Error;
use tracing::warn;

/// The symbol list the `#ifdef` pass reads, in the same asset source as the layout.
pub const DEFINE_FILE: &str = "config/define.txt";

/// One resinfo file as the parser reads it: its sections in file order.
pub struct InterfaceText(pub Vec<Section>);

pub struct Section {
    pub name: String,
    /// `x, y, w, h` from the section line; all 476 sections of the original
    /// files say `0,0,0,0` (the window's place is in `ginterface.txt`), our own
    /// layout files put the window's rect here.
    pub rect: [i32; 4],
    pub structs: Vec<Element>,
}

#[derive(Clone)]
pub struct Element {
    pub name: String,
    pub typ: String,
    pub entries: HashMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Integer(i32),
    Str(String),
    Point {
        x: f32,
        y: f32,
    },
    Rect {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    },
    Color {
        a: i32,
        r: i32,
        g: i32,
        b: i32,
    },
}

/// Why a resinfo line could not be read. Every one of these used to be a
/// `panic!` in the load path, which is a client crash on one malformed line
/// in a 247-file corpus that provably contains malformed lines.
#[derive(Error, Debug, PartialEq)]
pub enum ResinfoError {
    #[error("line {line}: unknown value type {typ:?}")]
    UnknownType { line: usize, typ: String },
    #[error("line {line}: {typ} value {value:?} is malformed")]
    MalformedValue {
        line: usize,
        typ: String,
        value: String,
    },
}

/// Unescape the two-character `\n` sequences the corpus stores inside string
/// values (1160 occurrences across 28 files). Read literally, every
/// multi-line string collapses into one run-on line.
fn unescape(value: &str) -> String {
    value.replace("\\n", "\n")
}

impl Value {
    /// Parse one `Key=TYPE,"value"` payload. Fallible by design — see
    /// [`ResinfoError`].
    pub fn parse(typ: &str, value: &str, line: usize) -> Result<Self, ResinfoError> {
        let numbers = |count: usize| -> Option<Vec<f32>> {
            let parsed: Vec<f32> = value
                .split(',')
                .map(|n| f32::from_str(n.trim()).ok())
                .collect::<Option<Vec<f32>>>()?;
            (parsed.len() == count).then_some(parsed)
        };
        let malformed = || ResinfoError::MalformedValue {
            line,
            typ: typ.to_string(),
            value: value.to_string(),
        };
        match typ {
            "INTEGER" => Ok(Value::Integer(
                value.trim().parse::<i32>().map_err(|_| malformed())?,
            )),
            "STRING" => Ok(Value::Str(unescape(value))),
            "POINT" => {
                let n = numbers(2).ok_or_else(malformed)?;
                Ok(Value::Point { x: n[0], y: n[1] })
            }
            "RECT" => {
                let n = numbers(4).ok_or_else(malformed)?;
                Ok(Value::Rect {
                    x: n[0] as i32,
                    y: n[1] as i32,
                    width: n[2] as i32,
                    height: n[3] as i32,
                })
            }
            "COLOR" => {
                let n = numbers(4).ok_or_else(malformed)?;
                Ok(Value::Color {
                    a: n[0] as i32,
                    r: n[1] as i32,
                    g: n[2] as i32,
                    b: n[3] as i32,
                })
            }
            _ => Err(ResinfoError::UnknownType {
                line,
                typ: typ.to_string(),
            }),
        }
    }
}

impl Element {
    pub fn add_entry(&mut self, key: String, val: Value) {
        self.entries.insert(key, val);
    }
}

#[derive(Debug)]
pub enum Case {
    Start,
    End,
    Section(String, [i32; 4]),
    Struct(String, String),
    StructVal(String, String, String),
    Unknown,
}

impl From<&String> for Case {
    fn from(line: &String) -> Self {
        Self::from(line.as_str())
    }
}

lazy_static! {
    static ref SECTION_REGEX: Regex =
        Regex::new(r#"^Section = (?P<name>\w+),"(?P<rect>-?\d+(,-?\d+)*)","\d+"$"#)
            .expect("SECTION_REGEX is a compile-time constant pattern");
    static ref STRUCT_NAME_REGEX: Regex =
        Regex::new(r#"^(?P<name>[a-zA-Z0-9_]+):(?P<type>[a-zA-Z0-9_]+)$"#).expect("i failed");
    /// The trailing `\.?` is not cosmetic: `ifallianceguild.txt:78` ships
    /// `SubSection=STRING,"".` — a stray period after the closing quote.
    /// Anchored on `"$` that line does not match at all, and the old parser
    /// then panicked on it.
    static ref STRUCT_VAL_REGEX: Regex =
        Regex::new(r#"^(?P<key>[a-zA-Z0-9_]+)=(?P<type>[a-zA-Z0-9_]+),"(?P<value>.*)"\.?$"#)
            .expect("STRUCT_VAL_REGEX is a compile-time constant pattern");
}

impl From<&str> for Case {
    fn from(line: &str) -> Self {
        match line {
            "{" => Case::Start,
            "}" => Case::End,
            _ => {
                if SECTION_REGEX.is_match(line) {
                    let capt = SECTION_REGEX.captures(line).expect("i failed");
                    let name = capt.name("name").expect("i failed").as_str();
                    // four numbers are a rect; anything else (tests write "0")
                    // and a number too big for i32 read as 0
                    let n: Vec<i32> = capt["rect"]
                        .split(',')
                        .map(|n| n.parse().unwrap_or(0))
                        .collect();
                    let rect = <[i32; 4]>::try_from(n).unwrap_or_default();
                    Case::Section(String::from(name), rect)
                } else if STRUCT_NAME_REGEX.is_match(line) {
                    let capt = STRUCT_NAME_REGEX.captures(line).expect("i failed");
                    let name = capt.name("name").expect("i failed").as_str();
                    let ty = capt.name("type").expect("i failed").as_str();
                    Case::Struct(String::from(name), String::from(ty))
                } else if STRUCT_VAL_REGEX.is_match(line) {
                    let capt = STRUCT_VAL_REGEX.captures(line).expect("i failed");
                    let key = capt.name("key").expect("i failed").as_str();
                    let ty = capt.name("type").expect("i failed").as_str();
                    let value = capt.name("value").expect("i failed").as_str();
                    Case::StructVal(String::from(key), String::from(ty), String::from(value))
                } else {
                    Case::Unknown
                }
            }
        }
    }
}

impl From<&Value> for i32 {
    fn from(value: &Value) -> Self {
        match value {
            Value::Integer(i) => *i,
            other => {
                warn!("resinfo: {other:?} is not an integer; using 0");
                0
            }
        }
    }
}

impl From<&Value> for String {
    fn from(value: &Value) -> Self {
        match value {
            Value::Str(s) => s.clone(),
            other => {
                warn!("resinfo: {other:?} is not a string; using an empty one");
                String::new()
            }
        }
    }
}

impl From<&Value> for Option<PathBuf> {
    fn from(value: &Value) -> Self {
        match value {
            Value::Str(s) => {
                if s.is_empty() {
                    return None;
                }
                let s = s.replace(r"\\", MAIN_SEPARATOR_STR);
                Some(PathBuf::from(s))
            }
            other => {
                warn!("resinfo: {other:?} is not a path; using none");
                None
            }
        }
    }
}

/// The file's bytes as text, whatever the encoding.
///
/// The resinfo layouts are single-byte text, but not guaranteed UTF-8: a
/// stray CP949 (Korean) byte in a value or comment made the old line reader
/// stop at that line and silently drop the rest of the file. The keys and
/// values a layout needs are ASCII, so a lossy decode keeps everything that
/// matters. A UTF-16LE file (BOM `FF FE`, the encoding of the textdata
/// tables in the same archive) and a UTF-8 BOM are accepted too, so a
/// re-saved file still loads.
pub fn decode_text(bytes: &[u8]) -> String {
    if let Some(body) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = body
            .as_chunks()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(body).into_owned()
}

/// Parse a resinfo body **by key name**, never by line offset.
///
/// Idea: the file is a tiny brace grammar — `Section = Name,"…","…"`, then
/// `Name:Class` blocks of `Key=TYPE,"value"` lines — and the keys inside a
/// block are emitted **alphabetically**, so a block's key *set* decides where
/// any given key lands. A corpus census over all 3740 blocks found seven
/// distinct key-sets: `Rect` sits 9 lines below the header in 3403 of them and
/// 10/11/13/17 lines below in the other 337, because `CommandID` and
/// `HelpString` sort above `Rect` and push it down. Those 337 are exactly the
/// interactive controls — buttons, slots, anything with a help string — so a
/// line-offset reader is wrong precisely where it matters (#477).
///
/// Malformed input is **skipped, not fatal**: this parses user-supplied PK2
/// data, and one stray line in 247 files must not take the client down. The
/// corpus is known to contain at least two malformed blocks and one stray
/// trailing period.
pub fn parse_sections(lines: &[String]) -> Vec<Section> {
    let mut sections: Vec<Section> = Vec::new();
    let mut current_section: Option<Section> = None;
    let mut current_struct: Option<Element> = None;
    let mut skipped = 0usize;

    for (index, line) in lines.iter().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // 1-based, and the caller strips the "Interface Text" header line
        let line_no = index + 2;
        match Case::from(line) {
            Case::Section(name, rect) => {
                // an unclosed previous section still yields what it collected
                if let Some(section) = current_section.take() {
                    sections.push(section);
                }
                current_section = Some(Section {
                    name,
                    rect,
                    structs: Vec::new(),
                });
            }
            Case::Struct(name, typ) => {
                if let (Some(section), Some(element)) =
                    (current_section.as_mut(), current_struct.take())
                {
                    section.structs.push(element);
                }
                current_struct = Some(Element {
                    name,
                    typ,
                    entries: HashMap::new(),
                });
            }
            Case::StructVal(key, typ, value) => match Value::parse(&typ, &value, line_no) {
                Ok(value) => match current_struct.as_mut() {
                    Some(element) => element.add_entry(key, value),
                    None => {
                        skipped += 1;
                        warn!("resinfo: {key} at line {line_no} is outside any block, skipped");
                    }
                },
                Err(e) => {
                    skipped += 1;
                    warn!("resinfo: {e}, skipped");
                }
            },
            Case::Start => {}
            Case::End => {
                // `}` closes the innermost open thing: a block if one is open,
                // otherwise the section
                if let Some(element) = current_struct.take() {
                    match current_section.as_mut() {
                        Some(section) => section.structs.push(element),
                        None => {
                            skipped += 1;
                            warn!("resinfo: block {} at line {line_no} is outside any section, skipped", element.name);
                        }
                    }
                } else if let Some(section) = current_section.take() {
                    sections.push(section);
                }
            }
            Case::Unknown => {
                skipped += 1;
                warn!("resinfo: unparsable line {line_no}: {line:?}, skipped");
            }
        }
    }

    // tolerate a truncated file rather than losing everything before the tear
    if let (Some(section), Some(element)) = (current_section.as_mut(), current_struct.take()) {
        section.structs.push(element);
    }
    if let Some(section) = current_section.take() {
        sections.push(section);
    }
    if skipped > 0 {
        warn!("resinfo: {skipped} malformed line(s) skipped");
    }
    sections
}

impl From<Vec<String>> for InterfaceText {
    fn from(lines: Vec<String>) -> Self {
        Self(parse_sections(&lines))
    }
}

/// What a resinfo file lacks for a window; every case names its section.
#[derive(Error, Debug, PartialEq)]
pub enum MissingRect {
    #[error("no section {0}")]
    Section(String),
    #[error("no block {1} in section {0}")]
    Block(String, String),
    #[error("no Rect in block {1} of section {0}")]
    Rect(String, String),
}

impl InterfaceText {
    /// `block`'s `Rect` in `section` as `(x, y, width, height)`. The section
    /// is part of the key: `ifmessagebox.txt` authors a `GDR_MBS_BTN_OK` in
    /// both `MsgBoxStore` and `MsgBoxStoreMoney`, at different rects.
    pub fn rect(&self, section: &str, block: &str) -> Result<(f32, f32, f32, f32), MissingRect> {
        let element = self
            .0
            .iter()
            .find(|s| s.name == section)
            .ok_or_else(|| MissingRect::Section(section.into()))?
            .structs
            .iter()
            .find(|e| e.name == block)
            .ok_or_else(|| MissingRect::Block(section.into(), block.into()))?;
        match element.entries.get("Rect") {
            Some(Value::Rect {
                x,
                y,
                width,
                height,
            }) => Ok((*x as f32, *y as f32, *width as f32, *height as f32)),
            _ => Err(MissingRect::Rect(section.into(), block.into())),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::preprocess::{preprocess, Defines};

    fn lines(body: &str) -> Vec<String> {
        body.lines().map(|l| l.trim().to_string()).collect()
    }

    /// Both versions of a section in one file read as one section once the
    /// `#ifdef` pass has chosen: the bug was reading every branch.
    #[test]
    fn a_file_with_two_versions_of_a_section_reads_one() {
        let text = "Interface Text\n#ifdef X\nSection = A,\"0\",\"0\"\n{\n}\n#else\nSection = A,\"0\",\"0\"\n{\n}\n#endif\n";
        let text = preprocess(text, &Defines::parse("X")).unwrap();
        let sections = parse_sections(&lines(&text.lines().skip(1).collect::<Vec<_>>().join("\n")));
        assert_eq!(sections.len(), 1);
    }

    /// A non-UTF-8 byte mid-file no longer ends the file there, and the two
    /// BOM'd encodings decode to the same text.
    #[test]
    fn decode_text_survives_cp949_bytes_and_boms() {
        let mut ansi = b"Interface Text\n// \xB0\xA1 comment\nSection = Create".to_vec();
        assert!(decode_text(&ansi).ends_with("Section = Create"));
        ansi.splice(0..0, [0xEF, 0xBB, 0xBF]);
        assert!(decode_text(&ansi).starts_with("Interface Text\n"));
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend(
            "Interface Text\r\n"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        );
        assert_eq!(decode_text(&utf16), "Interface Text\r\n");
    }

    /// The whole point of #477: a block whose key-set contains `CommandID`
    /// and `HelpString` sorts them above `Rect`, so `Rect` is no longer the
    /// 9th line of the block. Reading by key name is immune; a line-offset
    /// reader gets `HAlign` here.
    #[test]
    fn rect_is_read_by_key_name_not_by_line_offset() {
        let sections = parse_sections(&lines(
            r#"
            Section = Create,"0","0"
            {
                GDR_BTN:CIFButton
                {
                    ClientRect=RECT,"0,0,0,0"
                    Color=COLOR,"255,255,255,255"
                    CommandID=INTEGER,"7"
                    DDJ=STRING,"interface\\btn.ddj"
                    FontColor=COLOR,"255,255,255,255"
                    FontIndex=INTEGER,"0"
                    HAlign=INTEGER,"1"
                    HelpString=STRING,""
                    ID=INTEGER,"11"
                    Rect=RECT,"406,15,16,16"
                    Style=INTEGER,"0"
                    SubSection=STRING,""
                    Text=STRING,""
                }
            }
            "#,
        ));
        let block = &sections[0].structs[0];
        assert_eq!(block.name, "GDR_BTN");
        assert_eq!(block.typ, "CIFButton");
        assert_eq!(
            block.entries.get("Rect"),
            Some(&Value::Rect {
                x: 406,
                y: 15,
                width: 16,
                height: 16
            })
        );
        // the line-offset reading would have landed here instead
        assert_eq!(block.entries.get("HAlign"), Some(&Value::Integer(1)));
    }

    /// `ifallianceguild.txt:78` ships `SubSection=STRING,"".` — a stray
    /// trailing period. It used to miss the regex entirely and panic the
    /// parser; now it parses as the empty string.
    #[test]
    fn a_stray_trailing_period_parses_instead_of_panicking() {
        let sections = parse_sections(&lines(
            r#"
            Section = Create,"0","0"
            {
                GDR_X:CIFStatic
                {
                    SubSection=STRING,"".
                    ID=INTEGER,"3"
                }
            }
            "#,
        ));
        let block = &sections[0].structs[0];
        assert_eq!(
            block.entries.get("SubSection"),
            Some(&Value::Str(String::new()))
        );
        assert_eq!(block.entries.get("ID"), Some(&Value::Integer(3)));
    }

    /// Malformed lines are skipped, never fatal — this parses user PK2 data,
    /// and the corpus is known to contain malformed blocks.
    #[test]
    fn malformed_lines_are_skipped_and_the_rest_of_the_block_survives() {
        let sections = parse_sections(&lines(
            r#"
            Section = Create,"0","0"
            {
                GDR_X:CIFStatic
                {
                    Rect=RECT,"nonsense"
                    Color=COLOR,"1,2,3"
                    Weird=NOTATYPE,"1"
                    this line is not grammar at all
                    ID=INTEGER,"5"
                }
            }
            "#,
        ));
        let block = &sections[0].structs[0];
        assert_eq!(block.entries.get("ID"), Some(&Value::Integer(5)));
        assert_eq!(block.entries.get("Rect"), None);
        assert_eq!(block.entries.get("Color"), None);
        assert_eq!(block.entries.get("Weird"), None);
    }

    /// The corpus stores multi-line strings as literal two-character `\n`
    /// sequences (1160 of them across 28 files); read verbatim every one of
    /// those collapses into a run-on line.
    #[test]
    fn literal_backslash_n_is_unescaped_into_a_newline() {
        let sections = parse_sections(&lines(
            r#"
            Section = Create,"0","0"
            {
                GDR_X:CIFStatic
                {
                    Text=STRING,"first\nsecond"
                }
            }
            "#,
        ));
        let text = sections[0].structs[0].entries.get("Text").cloned();
        assert_eq!(text, Some(Value::Str("first\nsecond".to_string())));
    }

    /// Data run over the player's Media data, unpacked to a directory named by
    /// `SRO_MEDIA_DIR`: every layout file read with its own `config/define.txt`
    /// gives 3602 blocks and no section name twice in a file. Run with
    /// `SRO_MEDIA_DIR=<dir> cargo test -p client --bin client resinfo_corpus -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the player's unpacked Media.pk2 (SRO_MEDIA_DIR)"]
    fn resinfo_corpus_has_no_duplicate_sections_after_the_ifdef_pass() {
        use std::collections::HashSet;
        use std::path::PathBuf;
        let media = PathBuf::from(std::env::var("SRO_MEDIA_DIR").expect("SRO_MEDIA_DIR"));
        let read = |path: &std::path::Path| decode_text(&std::fs::read(path).unwrap());
        let defines = Defines::parse(&read(&media.join(DEFINE_FILE)));
        let (mut files, mut blocks, mut duplicates) = (0, 0, Vec::new());
        for entry in std::fs::read_dir(media.join("resinfo")).unwrap() {
            let path = entry.unwrap().path();
            if path
                .extension()
                .is_none_or(|e| !e.eq_ignore_ascii_case("txt"))
            {
                continue;
            }
            let text = read(&path);
            if text.lines().next().map(str::trim) != Some("Interface Text") {
                continue;
            }
            let text =
                preprocess(&text, &defines).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let sections =
                parse_sections(&lines(&text.lines().skip(1).collect::<Vec<_>>().join("\n")));
            let mut seen = HashSet::new();
            for section in &sections {
                if !seen.insert(section.name.clone()) {
                    duplicates.push(format!("{}: {}", path.display(), section.name));
                }
                blocks += section.structs.len();
            }
            files += 1;
        }
        println!("defines: {defines:?}\nfiles: {files}, blocks: {blocks}, duplicate sections: {duplicates:?}");
        assert_eq!(files, 236);
        assert_eq!(blocks, 3602);
        assert!(duplicates.is_empty(), "{duplicates:?}");
    }

    /// A block is found by section and name: the same name in two sections
    /// answers per section (the player's `ifmessagebox.txt:605`, `:958`), and
    /// every miss names the section it looked in. The parser skips a malformed
    /// `Rect`, so that block has none.
    #[test]
    fn a_rect_is_found_by_section_and_block() {
        let file = InterfaceText::from(
            r#"
            Section = MsgBoxStore,"0,0,0,0","0"
            {
                GDR_MBS_BTN_OK:CIFButton
                {
                    Rect=RECT,"123,124,76,22"
                }
            }
            Section = MsgBoxStoreMoney,"0,0,0,0","0"
            {
                GDR_MBS_BTN_OK:CIFButton
                {
                    Rect=RECT,"123,101,76,24"
                }
                GDR_MBS_STATIC_AMOUNT:CIFStatic
                {
                    Rect=RECT,"malformed"
                }
            }
            "#
            .lines()
            .map(|line| line.trim().to_string())
            .collect::<Vec<_>>(),
        );
        let ok = |section| file.rect(section, "GDR_MBS_BTN_OK");
        assert_eq!(ok("MsgBoxStore"), Ok((123.0, 124.0, 76.0, 22.0)));
        assert_eq!(ok("MsgBoxStoreMoney"), Ok((123.0, 101.0, 76.0, 24.0)));
        for (section, block) in [
            ("MsgBoxSimple", "GDR_MBS_BTN_OK"),
            ("MsgBoxStore", "GDR_MBS_BTN_CANCEL"),
            ("MsgBoxStoreMoney", "GDR_MBS_STATIC_AMOUNT"),
        ] {
            let missing = file.rect(section, block).expect_err("nothing to find");
            assert!(missing.to_string().contains(section), "{missing}");
        }
    }
}
