//! Rows, and what turns some of them into others.
//!
//! Idea: whoever has something to keep says which rows stand for it, as it was
//! and as it is. What has to be written follows from the two, so nobody lists
//! changes by hand and none is forgotten. A change carries the whole row it
//! starts from, and the store takes it only if it finds that row. Should the
//! world and the store ever disagree, the next write says so, before an item is
//! there twice.

use std::cmp::Ordering;
use std::collections::BTreeMap;

/// A table: its name and its columns, the first `key` of which name a row. No
/// two rows agree in all of the `unique` columns, if it names any.
#[derive(Debug, PartialEq, Eq)]
pub struct Table {
    pub name: &'static str,
    pub key: usize,
    pub columns: &'static [&'static str],
    pub unique: &'static [&'static str],
}

impl Table {
    /// Where `column` stands in a row.
    pub fn position(&self, column: &str) -> Result<usize, String> {
        let at = self.columns.iter().position(|c| *c == column);
        at.ok_or_else(|| format!("{} has no column {column}", self.name))
    }
}

/// A row's values, in the order of its table's columns.
pub type Row = Vec<Value>;

#[derive(Clone, Debug)]
pub enum Value {
    Int(i64),
    Real(f32),
    Text(String),
    Bool(bool),
    /// A list that is written and read as one, for what no query asks for.
    Ints(Vec<i64>),
}

impl Ord for Value {
    /// Reals in their total order, so that any value can stand in a key.
    fn cmp(&self, other: &Value) -> Ordering {
        let kind = |value: &Value| match value {
            Value::Int(_) => 0,
            Value::Real(_) => 1,
            Value::Text(_) => 2,
            Value::Bool(_) => 3,
            Value::Ints(_) => 4,
        };
        match (self, other) {
            (Value::Int(a), Value::Int(b)) => a.cmp(b),
            (Value::Real(a), Value::Real(b)) => a.total_cmp(b),
            (Value::Text(a), Value::Text(b)) => a.cmp(b),
            (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
            (Value::Ints(a), Value::Ints(b)) => a.cmp(b),
            _ => kind(self).cmp(&kind(other)),
        }
    }
}

impl PartialOrd for Value {
    fn partial_cmp(&self, other: &Value) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Value {}

impl From<f32> for Value {
    fn from(value: f32) -> Value {
        Value::Real(value)
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Value {
        Value::Bool(value)
    }
}

impl From<&str> for Value {
    /// Without the NULs a client can send: Postgres has none in a text, and a
    /// write that fails ends the server. In a key or a unique column that is not
    /// enough, for two names that differ in a NUL alone would become one: a module
    /// that names its rows so refuses them itself.
    fn from(value: &str) -> Value {
        Value::Text(value.replace('\0', ""))
    }
}

/// A type a column is read into; `None` for a value that is none of it.
pub trait FromValue: Sized {
    fn from_value(value: &Value) -> Option<Self>;
}

impl From<u64> for Value {
    fn from(value: u64) -> Value {
        Value::Int(i64::try_from(value).expect("the game stays far below 2^63"))
    }
}

macro_rules! into_value {
    ($($integer:ty),*) => {$(
        impl From<$integer> for Value {
            fn from(value: $integer) -> Value {
                Value::Int(value.into())
            }
        }
    )*};
}
into_value!(u8, u16, u32, i32);

macro_rules! from_value {
    ($($integer:ty),*) => {$(
        impl FromValue for $integer {
            fn from_value(value: &Value) -> Option<$integer> {
                match value {
                    Value::Int(value) => (*value).try_into().ok(),
                    _ => None,
                }
            }
        }
    )*};
}
from_value!(u8, u16, u32, u64, i32);

impl FromValue for f32 {
    fn from_value(value: &Value) -> Option<f32> {
        match value {
            Value::Real(value) => Some(*value),
            _ => None,
        }
    }
}

impl FromValue for bool {
    fn from_value(value: &Value) -> Option<bool> {
        match value {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }
}

impl FromValue for String {
    fn from_value(value: &Value) -> Option<String> {
        match value {
            Value::Text(value) => Some(value.clone()),
            _ => None,
        }
    }
}

/// Reads a row's values one after the other.
pub struct Reader<'a> {
    table: &'static Table,
    row: &'a [Value],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(table: &'static Table, row: &'a [Value]) -> Reader<'a> {
        Reader { table, row, at: 0 }
    }

    /// The next value; an error for one that does not fit its type.
    pub fn take<T: FromValue>(&mut self) -> Result<T, String> {
        let value = self.row.get(self.at);
        let read = value.and_then(T::from_value).ok_or_else(|| {
            let column = self.table.columns.get(self.at);
            format!("{}: {column:?} holds {value:?}", self.table.name)
        });
        self.at += 1;
        read
    }
}

/// What becomes of one row, from `before` to `after`; `None` is no row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub table: &'static Table,
    pub before: Option<Row>,
    pub after: Option<Row>,
}

/// The rows that stand for a part of the world.
#[derive(Default)]
pub struct Rows(BTreeMap<(&'static str, Row), (&'static Table, Row)>);

impl Rows {
    /// Adds a row. Two rows with one key are a mistake of the world's own and
    /// panic here, before anything of it is written.
    pub fn add(&mut self, table: &'static Table, row: Row) {
        let key = (table.name, row[..table.key].to_vec());
        if let Some((_, other)) = self.0.insert(key, (table, row)) {
            panic!("{} has the row {other:?} twice", table.name);
        }
    }

    /// What turns these rows into `after`: what changes and what goes, then
    /// what is new.
    pub fn changes_to(self, mut after: Rows) -> Vec<Change> {
        let mut changes = Vec::new();
        for (key, (table, before)) in self.0 {
            let after = after.0.remove(&key).map(|(_, row)| row);
            if after.as_ref() != Some(&before) {
                changes.push(Change {
                    table,
                    before: Some(before),
                    after,
                });
            }
        }
        let new = after.0.into_values().map(|(table, row)| Change {
            table,
            before: None,
            after: Some(row),
        });
        changes.extend(new);
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static PURSES: Table = Table {
        name: "purses",
        key: 1,
        columns: &["owner", "gold"],
        unique: &[],
    };

    fn purses(held: &[(u32, u32)]) -> Rows {
        let mut rows = Rows::default();
        for (owner, gold) in held {
            rows.add(&PURSES, vec![Value::from(*owner), Value::from(*gold)]);
        }
        rows
    }

    /// Of three purses one stays, one changes and one goes, and a fourth is
    /// new: three changes, each with the whole row before and after.
    #[test]
    fn only_the_rows_that_differ_change() {
        let changes =
            purses(&[(1, 10), (2, 20), (3, 30)]).changes_to(purses(&[(1, 10), (2, 25), (4, 40)]));
        let row = |owner: u32, gold: u32| Some(vec![Value::from(owner), Value::from(gold)]);
        let change = |before, after| Change {
            table: &PURSES,
            before,
            after,
        };
        let expected = [
            change(row(2, 20), row(2, 25)),
            change(row(3, 30), None),
            change(None, row(4, 40)),
        ];
        assert_eq!(changes, expected);
    }

    #[test]
    #[should_panic(expected = "purses has the row")]
    fn a_row_that_is_there_twice_panics() {
        purses(&[(1, 10), (1, 20)]);
    }

    #[test]
    fn a_text_has_no_nul() {
        assert_eq!(Value::from("Ra\0id"), Value::from("Raid"));
    }

    #[test]
    fn a_value_that_does_not_fit_is_an_error_that_names_its_column() {
        let row = [Value::from(1_u32), Value::from(300_u32)];
        let mut reader = Reader::new(&PURSES, &row);
        assert_eq!(reader.take::<u32>(), Ok(1));
        let misfit = reader.take::<u8>().unwrap_err();
        assert_eq!(misfit, "purses: Some(\"gold\") holds Some(Int(300))");
    }
}
