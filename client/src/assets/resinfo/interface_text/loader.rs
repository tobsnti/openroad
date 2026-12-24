use std::collections::HashMap;
use std::io::BufReader;
use std::ops::Deref;

use bevy::asset::{io::Reader, AssetLoader, AssetPath, LoadContext};
use bevy::log::warn;
use thiserror::Error;

use crate::assets::resinfo::interface_text::preprocess::{preprocess, Defines, PreprocessError};
use crate::assets::resinfo::interface_text::{Case, Element, InterfaceText, Section, Value};

/// The symbol list the `#ifdef` pass reads, in the same asset source as the layout.
const DEFINE_FILE: &str = "config/define.txt";

#[derive(Default, bevy::reflect::TypePath)]
pub struct InterfaceTextLoader;

#[derive(Error, Debug)]
pub enum InterfaceTextLoaderError {
    #[error("unsupported file extension: {0}")]
    UnsupportedFileExtension(&'static str),
    #[error("not an interface text")]
    InvalidData,
    #[error("{0}")]
    Preprocess(#[from] PreprocessError),
    #[error("empty file")]
    EmptyFile,
    #[error("IO error: {0}")]
    IO(#[from] std::io::Error),
    #[error("YAML error: {0}")]
    Yaml(serde_yaml::Error),
}

impl AssetLoader for InterfaceTextLoader {
    type Asset = InterfaceText;
    type Settings = ();
    type Error = InterfaceTextLoaderError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf).await?;
        let bytes = buf.deref();
        if let Some(ext) = load_context.path().path().extension() {
            match ext.to_str() {
                Some("yaml") | Some("yml") => {
                    match serde_yaml::from_reader::<BufReader<&[u8]>, InterfaceText>(
                        BufReader::new(bytes),
                    ) {
                        Ok(interface_text) => {
                            return Ok(interface_text);
                        }
                        Err(e) => {
                            return Err(InterfaceTextLoaderError::Yaml(e));
                        }
                    }
                }
                Some("txt") => {}
                _ => {
                    return Err(InterfaceTextLoaderError::UnsupportedFileExtension("txt"));
                }
            }
        }
        let text = decode_text(bytes);
        match text.lines().next() {
            Some(header) if header.trim() == "Interface Text" => {}
            Some(_) => return Err(InterfaceTextLoaderError::InvalidData),
            None => return Err(InterfaceTextLoaderError::EmptyFile),
        }

        let define_path =
            AssetPath::from(DEFINE_FILE).with_source(load_context.path().source().clone_owned());
        let defines = match load_context.read_asset_bytes(define_path).await {
            Ok(bytes) => Defines::parse(&decode_text(&bytes)),
            Err(e) => {
                warn!("resinfo: no {DEFINE_FILE} ({e}); every #ifdef symbol counts as unset");
                Defines::default()
            }
        };
        let text = preprocess(&text, &defines)?;

        let lines = text
            .lines()
            .skip(1)
            .map(|line| String::from(line.trim()))
            .collect::<Vec<String>>();

        let interface_text = InterfaceText::from(lines);

        Ok(interface_text)
    }

    fn extensions(&self) -> &[&str] {
        &["txt", "yaml"]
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
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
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
            Case::Section(name) => {
                // an unclosed previous section still yields what it collected
                if let Some(section) = current_section.take() {
                    sections.push(section);
                }
                current_section = Some(Section {
                    name,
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

#[cfg(test)]
mod test {
    use super::*;
    use crate::assets::resinfo::interface_text::Value;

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
}
