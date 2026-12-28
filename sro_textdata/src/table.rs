//! The one reader of the game's tables (C-BESCHLUSS E-06). A row type names
//! the files that hold it (`Row::FILES`) and reads its columns in the order of
//! its fields (`#[derive(Row)]`); a [`Table`] holds the rows of all its files.
//! Blank lines, `//` comment lines and `#section` headers are no rows. A line that does not read
//! as a row is an error naming file, line and column — never skipped, so a
//! run over the data shows every row a type gets wrong.

use std::any::type_name;
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::path::Path;

use crate::decode::decode_textdata;

/// One row of a table. Derive it: `#[derive(Row)]` with
/// `#[row(files = ["npcpos.txt"], columns = 5)]` on the struct, and
/// `#[row(skip = n)]`, `#[row(with = function)]`, `#[row(key)]` on fields.
/// `#[row(section = "NAME")]` reads only the lines after `#section NAME`.
pub trait Row: Sized {
    /// The files that hold the rows, in load order.
    const FILES: &'static [&'static str];
    /// The width of a row in the reference data; the fields may read fewer.
    const COLUMNS: usize;
    /// Column 0 is the service flag: a row with 0 is not loaded.
    const SERVICE: bool = false;
    /// The `#section` of the file that holds the rows, where it has several.
    const SECTION: Option<&'static str> = None;
    /// From a `/*` line to the line that holds `*/` is a comment. Not every
    /// file's rule: `skilleffect.txt:792-899` brackets the Jupiter temple's
    /// live rows that way, `worldmap_mapinfo.txt:29-37` a note.
    const BLOCK_COMMENTS: bool = false;

    fn parse(fields: &mut Fields<'_>) -> Result<Self, RowError>;

    /// The key [`Table::get`] finds the row by; unique in the table.
    fn key(&self) -> Option<u32> {
        None
    }
}

/// A column value. Numbers ignore surrounding blanks; a `String` is the
/// column as it stands.
pub trait FromField: Sized {
    fn from_field(raw: &str) -> Option<Self>;

    /// The value when the row ends before the column; only `Option` has one.
    fn missing() -> Option<Self> {
        None
    }
}

macro_rules! number {
    ($($t:ty),*) => {$(
        impl FromField for $t {
            fn from_field(raw: &str) -> Option<Self> {
                raw.trim().parse().ok()
            }
        }
    )*};
}
number!(u8, u16, u32, u64, i8, i16, i32, i64, f64);

/// Some tables have a comma where others have the point.
impl FromField for f32 {
    fn from_field(raw: &str) -> Option<Self> {
        raw.trim().replace(',', ".").parse().ok()
    }
}

/// A flag column: `1` or `0`.
impl FromField for bool {
    fn from_field(raw: &str) -> Option<Self> {
        match raw.trim() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        }
    }
}

impl FromField for String {
    fn from_field(raw: &str) -> Option<Self> {
        Some(raw.to_owned())
    }
}

/// An empty column, or one the row ends before, is `None`.
impl<T: FromField> FromField for Option<T> {
    fn from_field(raw: &str) -> Option<Self> {
        if raw.trim().is_empty() {
            return Some(None);
        }
        T::from_field(raw).map(Some)
    }

    fn missing() -> Option<Self> {
        Some(None)
    }
}

/// The columns of one line, read front to back. The only place a table line
/// is split.
pub struct Fields<'a> {
    columns: Vec<&'a str>,
    next: usize,
}

impl<'a> Fields<'a> {
    pub fn new(line: &'a str) -> Self {
        Fields {
            columns: line.split('\t').collect(),
            next: 0,
        }
    }

    /// The number of columns, counting the empty one after a trailing tab.
    pub fn len(&self) -> usize {
        self.columns.len()
    }

    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }

    pub fn read<T: FromField>(&mut self) -> Result<T, RowError> {
        self.read_with(T::from_field, T::missing)
    }

    /// The next column through `parse`, for a column whose value the type
    /// alone does not tell (a signed region read as the unsigned id).
    pub fn read_by<T>(&mut self, parse: fn(&str) -> Option<T>) -> Result<T, RowError> {
        self.read_with(parse, || None)
    }

    pub fn skip(&mut self, columns: usize) {
        self.next += columns;
    }

    fn read_with<T>(
        &mut self,
        parse: impl Fn(&str) -> Option<T>,
        missing: impl Fn() -> Option<T>,
    ) -> Result<T, RowError> {
        let column = self.next;
        self.next += 1;
        match self.columns.get(column) {
            Some(raw) => parse(raw).ok_or_else(|| RowError::Invalid {
                column,
                value: (*raw).to_owned(),
                ty: type_name::<T>(),
            }),
            None => missing().ok_or(RowError::Missing { column }),
        }
    }
}

/// Why a line is no row. Columns count from 0, as in the row types.
#[derive(Debug, Clone, PartialEq)]
pub enum RowError {
    Missing {
        column: usize,
    },
    Invalid {
        column: usize,
        value: String,
        ty: &'static str,
    },
}

impl fmt::Display for RowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RowError::Missing { column } => write!(f, "column {column} is missing"),
            RowError::Invalid { column, value, ty } => {
                write!(f, "column {column} {value:?} is no {ty}")
            }
        }
    }
}

#[derive(Debug)]
pub enum LoadError {
    Io {
        file: String,
        error: io::Error,
    },
    Row {
        file: String,
        line: usize,
        error: RowError,
    },
    DuplicateKey {
        file: String,
        line: usize,
        key: u32,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Io { file, error } => write!(f, "{file}: {error}"),
            LoadError::Row { file, line, error } => write!(f, "{file}:{line}: {error}"),
            LoadError::DuplicateKey { file, line, key } => {
                write!(f, "{file}:{line}: key {key} is already in the table")
            }
        }
    }
}

impl std::error::Error for LoadError {}

/// Where the files come from: a folder, or later a PK2 archive.
pub trait Source {
    fn read(&self, file: &str) -> io::Result<Vec<u8>>;
}

impl Source for Path {
    fn read(&self, file: &str) -> io::Result<Vec<u8>> {
        std::fs::read(self.join(file))
    }
}

/// The rows of a table in file order, found by key where the row has one.
#[derive(Debug, Clone)]
pub struct Table<R> {
    rows: Vec<R>,
    by_key: HashMap<u32, usize>,
}

impl<R> Default for Table<R> {
    fn default() -> Self {
        Table {
            rows: Vec::new(),
            by_key: HashMap::new(),
        }
    }
}

impl<R: Row> Table<R> {
    /// Every file of `R::FILES` from `source`, decoded and read in order.
    pub fn load<S: Source + ?Sized>(source: &S) -> Result<Self, LoadError> {
        let mut table = Table::default();
        for file in R::FILES {
            let bytes = source.read(file).map_err(|error| LoadError::Io {
                file: (*file).to_owned(),
                error,
            })?;
            table.add(file, &decode_textdata(&bytes))?;
        }
        Ok(table)
    }

    /// The rows of text already decoded; errors name the table's files.
    pub fn parse(text: &str) -> Result<Self, LoadError> {
        let mut table = Table::default();
        table.add(&R::FILES.join("+"), text)?;
        Ok(table)
    }

    /// The lines of `text` that are rows of `R`, numbered from 1: not blank,
    /// no `//` comment, also after empty cells (`worldmap_localinfo.txt:3`),
    /// nor the lines its open quote runs on to
    /// (`skillmasterydata.txt:1-5`), no block comment where `R` has them, no
    /// `#section` header, and inside
    /// `R::SECTION` where the row names one.
    pub fn row_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
        let (mut open_quote, mut block) = (false, false);
        let mut section = None;
        text.lines().enumerate().filter_map(move |(at, line)| {
            let odd_quotes = line.matches('"').count() % 2 == 1;
            if open_quote {
                open_quote = !odd_quotes;
                return None;
            }
            if block {
                block = !line.contains("*/");
                return None;
            }
            if R::BLOCK_COMMENTS && line.starts_with("/*") {
                block = !line.contains("*/");
                return None;
            }
            if line.trim_start().starts_with("//") {
                open_quote = odd_quotes;
                return None;
            }
            if let Some(header) = line.strip_prefix("#section") {
                section = header.split_whitespace().next();
                return None;
            }
            let outside = R::SECTION.is_some() && section != R::SECTION;
            (!line.trim().is_empty() && !outside).then_some((at + 1, line))
        })
    }

    fn add(&mut self, file: &str, text: &str) -> Result<(), LoadError> {
        for (line, text) in Self::row_lines(text) {
            let failed = |error| LoadError::Row {
                file: file.to_owned(),
                line,
                error,
            };
            let mut fields = Fields::new(text);
            if R::SERVICE && fields.read::<u8>().map_err(failed)? == 0 {
                continue;
            }
            let row = R::parse(&mut fields).map_err(failed)?;
            if let Some(key) = row.key() {
                if self.by_key.insert(key, self.rows.len()).is_some() {
                    let file = file.to_owned();
                    return Err(LoadError::DuplicateKey { file, line, key });
                }
            }
            self.rows.push(row);
        }
        Ok(())
    }
}

impl<R> Table<R> {
    pub fn get(&self, key: u32) -> Option<&R> {
        self.by_key.get(&key).map(|&at| &self.rows[at])
    }

    pub fn rows(&self) -> &[R] {
        &self.rows
    }

    pub fn into_rows(self) -> Vec<R> {
        self.rows
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[derive(Debug, PartialEq, crate::Row)]
    #[row(files = ["a.txt", "b.txt"], columns = 4, service)]
    struct Pair {
        #[row(key)]
        id: u16,
        #[row(skip = 1)]
        name: Option<String>,
    }

    #[test]
    fn blank_comment_and_out_of_service_lines_are_no_rows() {
        let table =
            Table::<Pair>::parse("// c\r\n\r\n0\t1\r\n1\t2\tx\tTWO\t\r\n1\t3\t\t\r\n").unwrap();
        let name = |s: &str| Some(s.to_owned());
        assert_eq!(
            table.get(2),
            Some(&Pair {
                id: 2,
                name: name("TWO")
            })
        );
        assert_eq!(table.get(3), Some(&Pair { id: 3, name: None }));
        assert_eq!(table.len(), 2);
    }

    #[derive(Debug, PartialEq, crate::Row)]
    #[row(files = ["c.txt"], columns = 2, block_comments)]
    struct Commented {
        id: u8,
    }

    #[test]
    fn a_block_comment_is_no_rows_where_the_row_has_them() {
        let text = "/*a\t1\r\nb\r\nc */\r\n1\t2\r\n";
        assert_eq!(Table::<Commented>::parse(text).unwrap().len(), 1);
        assert!(Table::<Pair>::parse(text).is_err());
    }

    #[test]
    fn a_comment_runs_on_while_its_quote_is_open() {
        let text = "//id\t\"a\r\nb\r\n\"\tc\r\n1\t2\r\n";
        assert_eq!(Table::<Pair>::parse(text).unwrap().len(), 1);
    }

    #[derive(Debug, PartialEq, crate::Row)]
    #[row(files = ["s.txt"], columns = 2, section = "B")]
    struct InB {
        #[row(skip = 1)]
        name: String,
    }

    #[test]
    fn a_section_row_reads_only_its_section() {
        let text = "#section\tA\r\n1\tx\textra\r\n#section\tB\r\n1\ty\r\n";
        let rows = Table::<InB>::parse(text).unwrap().into_rows();
        assert_eq!(rows, [InB { name: "y".into() }]);
    }

    #[test]
    fn a_key_twice_is_an_error() {
        let error = Table::<Pair>::parse("1\t5\r\n1\t5\r\n").unwrap_err();
        assert_eq!(
            error.to_string(),
            "a.txt+b.txt:2: key 5 is already in the table"
        );
    }

    /// The files load in the order the row names them, each decoded on its
    /// own: here one UTF-16LE behind its byte-order mark, one CP949.
    #[test]
    fn a_table_loads_its_files_from_a_folder() {
        let dir = std::env::temp_dir().join(format!("sro_textdata_table_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend("1\t7\t\tSEVEN".encode_utf16().flat_map(u16::to_le_bytes));
        std::fs::write(dir.join("a.txt"), utf16).unwrap();
        std::fs::write(dir.join("b.txt"), b"1\t8\t\t\xC7\xD1").unwrap();
        let table = Table::<Pair>::load(dir.as_path());
        std::fs::remove_dir_all(&dir).unwrap();
        let ids: Vec<_> = table
            .unwrap()
            .into_rows()
            .into_iter()
            .map(|p| (p.id, p.name))
            .collect();
        assert_eq!(
            ids,
            [(7, Some("SEVEN".into())), (8, Some("\u{d55c}".into()))]
        );
    }
}
