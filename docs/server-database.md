# The server's database

`openroad-server` keeps accounts, characters and items in PostgreSQL if `DATABASE_URL` names a
database. Unset, they are in memory: the log says `WARNING: ephemeral`, and nothing outlives the
process. What is written when is in [ADR 0018](adrs/adr-0018-persistence.md).

It needs PostgreSQL 12 or newer and is tested with 17.

## Make a database

A role with a password, and a database that is its own:

```sh
createuser --pwprompt openroad
createdb --owner=openroad openroad
```

## Start the server on it

```sh
export DATABASE_URL='postgres://openroad:<password>@127.0.0.1:5432/openroad'
openroad-server
```

- The server makes its tables at the first start and brings them up to date at every later one.
  Then it logs `store: PostgreSQL, database openroad on 127.0.0.1`. The password never gets into
  the log.
- The accounts of `BENCH_FIXTURE` are added once. One that exists stays as it is, its character's
  place included.
- One server works on a database. Another one waits 5 s for it to leave and then ends with
  `another server works on this database`.
- The connection is not encrypted. Keep the database on the same machine or reach it through a
  tunnel.
- When the database fails, the server ends with exit code 3 and the reason. Start it again, best
  by a supervisor: it goes on from the last action that was written.

## Back it up

The server can go on meanwhile. The dump has every action whole or not at all:

```sh
pg_dump --host=127.0.0.1 --username=openroad --format=custom --file=openroad.dump openroad
```

Make one before every new version of the server. It may change the tables, and there is no way
back but the dump.

## Restore it

Stop the server. Put the old database aside, make an empty one and fill it:

```sh
psql --dbname=postgres --command='ALTER DATABASE openroad RENAME TO openroad_old'
createdb --owner=openroad openroad
pg_restore --host=127.0.0.1 --username=openroad --dbname=openroad --no-owner \
    --single-transaction openroad.dump
```

Start the server and look whether everything is there. Then `dropdb openroad_old`.
