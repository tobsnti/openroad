//! The store in PostgreSQL (ADR 0013 §7; the synchronous `postgres` client,
//! decision 0009 addendum).
//!
//! Idea: a table's description ([`Table`]) is enough to write its statements,
//! so there is one of each kind and none by hand. A change names every column
//! of the row it expects and has to hit exactly one row; one that does not
//! undoes its whole change set.
//!
//! The schema is made by versioned migrations, applied in order when the store
//! opens: those in `server/migrations` for the core's tables, then those of the
//! modules for their own. One server works on a database at a time
//! ([`PgStore::open`]). How to run one is in `docs/server-database.md`.

use std::collections::HashMap;
use std::error::Error;
use std::sync::Mutex;

use bytes::BytesMut;
use postgres::config::Host;
use postgres::types::{to_sql_checked, FromSql, IsNull, ToSql, Type};
use postgres::{Client, Config, NoTls, Statement};

use crate::persist::rows::{Change, Row, Table, Value};
use crate::persist::Migrations;
use crate::store::Store;

const CORE: Migrations = Migrations {
    owner: "core",
    steps: &[
        include_str!("../migrations/0001_core.sql"),
        include_str!("../migrations/0002_item_log.sql"),
        include_str!("../migrations/0003_item_wear.sql"),
        include_str!("../migrations/0004_item_plus.sql"),
        include_str!("../migrations/0005_item_max_durability_cut.sql"),
        include_str!("../migrations/0006_items_of_guilds.sql"),
        include_str!("../migrations/0007_item_log_of_guilds.sql"),
        include_str!("../migrations/0008_items_of_pets.sql"),
        include_str!("../migrations/0009_items_of_consignment.sql"),
        include_str!("../migrations/0010_items_of_transports.sql"),
        include_str!("../migrations/0011_item_variance.sql"),
        include_str!("../migrations/0012_item_blue.sql"),
        include_str!("../migrations/0013_item_bought_by.sql"),
        include_str!("../migrations/0014_item_awake_until.sql"),
        include_str!("../migrations/0015_item_mask.sql"),
    ],
};

/// The migrations applied so far: whose tables they are of, their numbers from
/// 1 on, and the checksum of what was run.
const LEDGER: &str = "CREATE TABLE IF NOT EXISTS schema_migrations (
    owner      TEXT NOT NULL,
    number     INTEGER NOT NULL,
    sha256     BYTEA NOT NULL,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (owner, number)
)";

/// Takes the lock that the one server on this schema holds as long as it is
/// connected. After 5 s it is given up [S].
const ALONE: &str = "SET lock_timeout = '5s';
    SELECT pg_advisory_lock('schema_migrations'::regclass::oid::bigint);
    RESET lock_timeout";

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
    /// Connects and brings the tables of the core and of `modules` up to date.
    /// Those of a module that is not among them stay as they are. Another
    /// server may work on the database, or one that was killed may have left
    /// its last transaction there. This one reads nothing until that
    /// connection is gone, and waits 5 s for it at most.
    pub fn open(config: &Config, modules: &[Migrations]) -> Result<PgStore, String> {
        let mut client = config.connect(NoTls).map_err(reason)?;
        client.batch_execute(LEDGER).map_err(reason)?;
        let alone = client.batch_execute(ALONE);
        alone.map_err(|e| format!("another server works on this database: {}", reason(e)))?;
        for migrations in [CORE].iter().chain(modules) {
            migrate(&mut client, *migrations)?;
        }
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
        only: &[(&'static str, Value)],
    ) -> Result<Vec<Row>, String> {
        let mut connection = self.connection.lock().expect("no store user panicked");
        let filters = (1..).zip(only);
        let filters = filters.map(|(at, (column, _))| format!("AND {column} = ${at} "));
        let filters: String = filters.collect();
        let statement = connection.prepare(format!(
            "SELECT {} FROM {} WHERE true {filters}ORDER BY {}",
            table.columns.join(", "),
            table.name,
            table.columns[..table.key].join(", ")
        ))?;
        let values: Vec<&(dyn ToSql + Sync)> = only.iter().map(|(_, value)| value as _).collect();
        let rows = connection
            .client
            .query(&statement, &values)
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

/// Where `config` leads, for the log: the database and its host.
pub fn place(config: &Config) -> String {
    let hosts = config.get_hosts().iter().map(|host| match host {
        Host::Tcp(name) => name.clone(),
        #[cfg(unix)]
        Host::Unix(path) => path.display().to_string(),
    });
    let hosts: Vec<String> = hosts.collect();
    let name = config.get_dbname().unwrap_or("of the user's name");
    format!("database {name} on {}", hosts.join(", "))
}

/// Applies those of `owner`'s steps that are new, each in a transaction. One
/// that is not what was applied here once is an error: nobody knows what the
/// tables are then.
fn migrate(client: &mut Client, Migrations { owner, steps }: Migrations) -> Result<(), String> {
    for (number, sql) in (1_i32..).zip(steps) {
        let applied = client.query_opt(
            "SELECT sha256 = sha256(convert_to($3, 'UTF8')) FROM schema_migrations
             WHERE owner = $1 AND number = $2",
            &[&owner, &number, sql],
        );
        match applied.map_err(reason)?.map(|row| row.get(0)) {
            Some(true) => continue,
            Some(false) => {
                return Err(format!(
                    "the migration {owner} {number} was edited after it was applied here"
                ))
            }
            None => apply(client, owner, number, sql).map_err(reason)?,
        }
        eprintln!("store: migration {owner} {number} applied");
    }
    Ok(())
}

fn apply(client: &mut Client, owner: &str, number: i32, sql: &str) -> Result<(), postgres::Error> {
    let mut transaction = client.transaction()?;
    transaction.batch_execute(sql)?;
    transaction.execute(
        "INSERT INTO schema_migrations (owner, number, sha256)
         VALUES ($1, $2, sha256(convert_to($3, 'UTF8')))",
        &[&owner, &number, &sql],
    )?;
    transaction.commit()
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
            (Value::Ints(value), &Type::INT8_ARRAY) => value.to_sql(ty, out),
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
            Type::INT8_ARRAY => Value::Ints(Vec::from_sql(ty, raw)?),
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
            Type::INT8_ARRAY,
        ];
        types.contains(ty)
    }
}
