//! The store in PostgreSQL (ADR 0013 §7; the synchronous `postgres` client,
//! decision 0009 addendum).
//!
//! Idea: a table's description ([`Table`]) is enough to write its statements,
//! so there is one of each kind and none by hand. A change names every column
//! of the row it expects and has to hit exactly one row; one that does not
//! undoes its whole change set.
//!
//! The schema is the versioned migrations in `server/migrations`, applied in
//! order when the store opens. Connection settings come from the environment
//! only.

use std::collections::HashMap;
use std::error::Error;
use std::sync::Mutex;

use bytes::BytesMut;
use postgres::types::{to_sql_checked, FromSql, IsNull, ToSql, Type};
use postgres::{Client, Config, NoTls, Statement};

use crate::persist::rows::{Change, Row, Table, Value};
use crate::store::Store;

/// The migrations in order. A version once applied is never edited; a change
/// is a new version.
const MIGRATIONS: [(i32, &str); 6] = [
    (
        1,
        include_str!("../migrations/0001_accounts_and_characters.sql"),
    ),
    (2, include_str!("../migrations/0002_items_and_storage.sql")),
    (
        3,
        include_str!("../migrations/0003_skills_and_max_level.sql"),
    ),
    (4, include_str!("../migrations/0004_return_point.sql")),
    (5, include_str!("../migrations/0005_saved_points.sql")),
    (6, include_str!("../migrations/0006_change_sets.sql")),
];

pub struct PgStore {
    /// One connection, for the one thread that does the orders.
    connection: Mutex<Connection>,
}

struct Connection {
    client: Client,
    /// The statements prepared so far, by their text.
    prepared: HashMap<String, Statement>,
}

impl PgStore {
    /// Connects and brings the schema up to date.
    pub fn open(config: &Config) -> Result<PgStore, postgres::Error> {
        let mut client = config.connect(NoTls)?;
        migrate(&mut client)?;
        let connection = Connection {
            client,
            prepared: HashMap::new(),
        };
        Ok(PgStore {
            connection: Mutex::new(connection),
        })
    }
}

impl Connection {
    fn prepare(&mut self, sql: String) -> Result<Statement, String> {
        if let Some(statement) = self.prepared.get(&sql) {
            return Ok(statement.clone());
        }
        let statement = self.client.prepare(&sql).map_err(reason)?;
        self.prepared.insert(sql, statement.clone());
        Ok(statement)
    }
}

impl Store for PgStore {
    fn read(
        &self,
        table: &'static Table,
        only: Option<(&'static str, &Value)>,
    ) -> Result<Vec<Row>, String> {
        let mut connection = self.connection.lock().expect("no store user panicked");
        let filter = only.map_or(String::new(), |(column, _)| format!("WHERE {column} = $1 "));
        let statement = connection.prepare(format!(
            "SELECT {} FROM {} {filter}ORDER BY {}",
            table.columns.join(", "),
            table.name,
            table.columns[..table.key].join(", ")
        ))?;
        let value: Vec<&(dyn ToSql + Sync)> = only.iter().map(|(_, value)| *value as _).collect();
        let rows = connection
            .client
            .query(&statement, &value)
            .map_err(reason)?;
        let read = |row: &postgres::Row| {
            let columns = 0..table.columns.len();
            columns.map(|at| row.try_get(at).map_err(reason)).collect()
        };
        rows.iter().map(read).collect()
    }

    /// One transaction, undone if it is dropped before its commit.
    fn write(&self, changes: &[Change]) -> Result<(), String> {
        let mut connection = self.connection.lock().expect("no store user panicked");
        let mut statements = Vec::with_capacity(changes.len());
        for change in changes {
            statements.push(connection.prepare(statement(change))?);
        }
        let mut transaction = connection.client.transaction().map_err(reason)?;
        for (change, statement) in changes.iter().zip(&statements) {
            let values = change.after.iter().chain(&change.before).flatten();
            let values: Vec<&(dyn ToSql + Sync)> = values.map(|value| value as _).collect();
            let hit = transaction.execute(statement, &values);
            match hit.map_err(|e| format!("{change:?}: {}", reason(e)))? {
                1 => {}
                hit => return Err(format!("{change:?} hit {hit} rows, not one")),
            }
        }
        transaction.commit().map_err(reason)
    }
}

/// The statement for a change of this kind, its parameters the values of
/// `after` and then those of `before`.
fn statement(change: &Change) -> String {
    let Table { name, columns, .. } = change.table;
    let each = |first: usize, between: &str| {
        let equals = columns.iter().enumerate();
        let equals = equals.map(|(at, column)| format!("{column} = ${}", first + at));
        equals.collect::<Vec<_>>().join(between)
    };
    match (&change.before, &change.after) {
        (Some(_), Some(_)) => {
            let (set, was) = (each(1, ", "), each(1 + columns.len(), " AND "));
            format!("UPDATE {name} SET {set} WHERE {was}")
        }
        (Some(_), None) => format!("DELETE FROM {name} WHERE {}", each(1, " AND ")),
        (None, _) => {
            let values: Vec<String> = (1..=columns.len()).map(|at| format!("${at}")).collect();
            let (columns, values) = (columns.join(", "), values.join(", "));
            format!("INSERT INTO {name} ({columns}) VALUES ({values})")
        }
    }
}

/// The reason of an error with the database's own words, which `Display`
/// leaves out.
fn reason(e: postgres::Error) -> String {
    match e.as_db_error() {
        Some(db) => format!("{db}"),
        None => match e.source() {
            Some(source) => format!("{e}: {source}"),
            None => e.to_string(),
        },
    }
}

fn migrate(client: &mut Client) -> Result<(), postgres::Error> {
    client.batch_execute(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
             version    INTEGER PRIMARY KEY,
             applied_at TIMESTAMPTZ NOT NULL DEFAULT now()
         )",
    )?;
    for (version, sql) in MIGRATIONS {
        let mut tx = client.transaction()?;
        let applied = "SELECT 1 FROM schema_migrations WHERE version = $1";
        if tx.query_opt(applied, &[&version])?.is_none() {
            tx.batch_execute(sql)?;
            tx.execute(
                "INSERT INTO schema_migrations (version) VALUES ($1)",
                &[&version],
            )?;
        }
        tx.commit()?;
    }
    Ok(())
}

/// An integer goes into a column of any width it fits.
impl ToSql for Value {
    fn to_sql(
        &self,
        ty: &Type,
        out: &mut BytesMut,
    ) -> Result<IsNull, Box<dyn Error + Sync + Send>> {
        match (self, ty) {
            (Value::Int(value), &Type::INT2) => i16::try_from(*value)?.to_sql(ty, out),
            (Value::Int(value), &Type::INT4) => i32::try_from(*value)?.to_sql(ty, out),
            (Value::Int(value), &Type::INT8) => value.to_sql(ty, out),
            (Value::Real(value), &Type::FLOAT4) => value.to_sql(ty, out),
            (Value::Text(value), &Type::TEXT) => value.to_sql(ty, out),
            (Value::Bool(value), &Type::BOOL) => value.to_sql(ty, out),
            _ => Err(format!("{self:?} does not go into a column of type {ty}").into()),
        }
    }

    fn accepts(ty: &Type) -> bool {
        <Value as FromSql>::accepts(ty)
    }

    to_sql_checked!();
}

impl<'a> FromSql<'a> for Value {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Value, Box<dyn Error + Sync + Send>> {
        Ok(match *ty {
            Type::INT2 => Value::Int(i16::from_sql(ty, raw)?.into()),
            Type::INT4 => Value::Int(i32::from_sql(ty, raw)?.into()),
            Type::INT8 => Value::Int(i64::from_sql(ty, raw)?),
            Type::FLOAT4 => Value::Real(f32::from_sql(ty, raw)?),
            Type::BOOL => Value::Bool(bool::from_sql(ty, raw)?),
            _ => Value::Text(String::from_sql(ty, raw)?),
        })
    }

    fn accepts(ty: &Type) -> bool {
        let types = [
            Type::INT2,
            Type::INT4,
            Type::INT8,
            Type::FLOAT4,
            Type::BOOL,
            Type::TEXT,
        ];
        types.contains(ty)
    }
}
