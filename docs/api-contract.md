# dbboard HTTP API Contract

This document is the **canonical** definition of the dbboard HTTP API.
Both implementations conform to it:

- **Desktop** (this repo): the in-process loopback server
  `crates/dbboard-server` (axum). See [ADR-0006](decisions.md) and
  [ADR-0009](decisions.md). No client boots it today — the Tauri client
  reaches the core crates over Tauri IPC instead (ADR-0089) — so the crate
  now stands as the executable statement of this contract rather than a
  live transport.
- **Web** ([`dbboard-web`](https://github.com/meta-taro/dbboard-web)):
  the NestJS service mirrors this same surface.

Breaking changes are drafted here first and mirrored to `dbboard-web`
before either side ships against them (ADR-0004).

## Transport

- The desktop server binds **loopback only** (`127.0.0.1`) on an
  **OS-assigned ephemeral port** (`bind 127.0.0.1:0`, port read back from
  the listener). The spawning process passes the resulting base URL
  (e.g. `http://127.0.0.1:54123`) to the UI.
- Requests and responses are JSON (`Content-Type: application/json`)
  except where noted.
- The server is **unauthenticated by design** (single-user, loopback,
  ephemeral port). See the security note in ADR-0009 before widening the
  bind address or persisting the port.
- `POST /query` bodies are capped at **64 KiB**; a larger body is
  rejected with `413 Payload Too Large` before any handler runs.
- Each adapter caps a single query at **10,000 rows**. A statement that
  would return more is rejected with a `query` error (status `400`) so
  the UI never silently shows a truncated grid. The cap is uniform
  across every backend.
- The cap still stands; what changed is that it is no longer the end of
  the table. A browsed table is read one keyset page at a time and every
  page is reachable — see `has_more` and `next_cursor` on
  [`QueryResult`](#queryresult) (ADR-0145). Streaming is still not
  offered.

## Endpoints

### `GET /health`

Liveness probe. Does not touch the database — a `200` means the HTTP
server is up and the backend connected successfully at startup.

```
200 OK
{ "status": "ok" }
```

### `GET /tables`

List user tables for the sidebar.

```
200 OK
{ "tables": [ { "schema": null, "name": "users" } ] }
```

- `tables` is an array of [`TableInfo`](#tableinfo) objects, in the order
  the adapter returns them.

### `GET /capabilities`

Adapter discovery (ADR-0012). Returns the connected adapter's stable id
plus a flat set of boolean capability flags so the UI can decide which
optional features to surface without probing each one individually.

```
200 OK
{
  "id": "turso",
  "capabilities": {
    "has_views": false,
    "has_functions": false,
    "has_auth": false,
    "has_storage": false,
    "has_realtime": false,
    "has_describe_table": true,
    "has_table_ddl": true,
    "has_execute": true,
    "has_atomic_restore": true,
    "has_foreign_keys": true
  }
}
```

- `id` is a lowercase, adapter-stable identifier. Current values:

  | `id` | Backend |
  |---|---|
  | `"turso"` | Turso / libSQL |
  | `"d1"` | Cloudflare D1 |
  | `"postgres"` | Postgres |
  | `"mysql"` | MySQL (ADR-0068) |
  | `"dolt"` | Dolt, over the MySQL adapter (ADR-0191) |
  | `"neon"` | Neon (ADR-0018) |
  | `"supabase"` | Supabase (ADR-0019) |
  | `"aurora-dsql"` | AWS Aurora DSQL (ADR-0021, ADR-0036) |
  | `"firestore"` | Cloud Firestore (ADR-0091, ADR-0093) |
  | `"mongodb"` | MongoDB (ADR-0096) |
  | `"redis"` | Redis-compatible stores: Redis, Valkey, Amazon MemoryDB, Amazon ElastiCache, Upstash (ADR-0166) |
  | `"terminusdb"` | TerminusDB, read-only over its HTTP document API (ADR-0197) |
  | `"datomic"` | Datomic, read-only over its REST server, Datalog allow-listed (ADR-0199) |

  The three Postgres-wire flavours (`neon`, `supabase`, `aurora-dsql`)
  speak the same protocol as `postgres` and differ only in this label,
  so a client that only cares about dialect may treat them as
  `postgres`. Both Aurora DSQL credential paths — pre-signed URL and
  agent-minted IAM token — report `"aurora-dsql"`. In the same way
  `dolt` is the MySQL wire and dialect under its own label, so it may be
  treated as `mysql`. A server reached through a plain MySQL connection
  still reports `"mysql"`, even when it is Dolt.
- `capabilities` is a [`Capabilities`](#capabilities) object. Flags are
  set per adapter; there is no version at which they are uniformly
  `false`.
- Forward-compatibility: a client must tolerate **additional** flags in
  the `capabilities` object (treat unknown flags as the safest default,
  typically `false`). Renaming or removing an existing flag is a
  breaking change.

### `POST /query`

Run a single SQL statement.

Request:

```
Content-Type: application/json
{ "sql": "SELECT 1 AS one" }
```

Response:

```
200 OK
{
  "columns": [ { "name": "one", "declared_type": null } ],
  "rows": [ [ 1 ] ],
  "rows_affected": 0
}
```

The body is a [`QueryResult`](#queryresult). A non-`SELECT` statement
returns an empty `rows` array and a non-zero `rows_affected`.

## Data Shapes

### `Value`

A cell value. Most variants map to a native JSON scalar. Two need a tag:
JSON has no byte type, and a bare tree would be indistinguishable from a
string that happens to look like JSON.

| Domain variant | JSON encoding | Example |
|---|---|---|
| `Null` | `null` | `null` |
| `Integer(i64)` | number | `42` |
| `Real(f64)` | number | `3.5` |
| `Text(String)` | string | `"hi"` |
| `Blob(Vec<u8>)` | `{ "$blob": "<base64>" }` | bytes `[0, 255]` → `{ "$blob": "AP8=" }` |
| `Json(tree)` | `{ "$json": <any JSON> }` | `{ "$json": { "a": [1, 2] } }` |

- Blob base64 uses the **standard** alphabet (`+`/`/`, `=` padding).
- The `$blob` object must have exactly that one key; any other or extra
  key is a malformed value.

#### `$json` — nested documents

`$json` carries a structured value from a document store — an object, an
array, or any JSON scalar nested inside one (ADR-0091). It exists so a
document never has to be flattened into a `Text` cell, which would force
every consumer to guess whether a string is prose or a serialized document.

- The `$json` object must have exactly that one key, like `$blob`.
- **The payload is opaque.** It is ordinary JSON, not a nested `Value`. A
  document that itself contains a `"$blob"` key is that document, not a
  blob — consumers must not walk into the tree looking for tags.
- The payload may be any JSON, including `null`. `{ "$json": null }` is a
  document whose content is JSON null; it is **not** a SQL `NULL`, which is
  encoded as bare `null`. Conflating the two loses the distinction between
  "the column held nothing" and "the document held a null".
- A `Text` cell and a `$json` cell may render to the same characters. They
  are different values, and the tag is the only thing that says which is
  which.
- Consumers should render a document readably — its JSON text is the
  minimum — rather than as `[object Object]`.
- No SQL adapter emits `$json` today; SQL `JSON`/`JSONB` columns still
  arrive as `Text`. A consumer must accept the tag anyway, because the
  variant is on the wire as of this contract version.

### `QueryResult`

```jsonc
{
  "columns": [ /* Column */ ],
  "rows": [ [ /* Value */, ... ], ... ],  // each row is a bare array
  "rows_affected": 0,                      // u64
  "has_more": true,                        // optional; absent means false
  "next_cursor": [ /* Value */, ... ]      // optional; absent means none
}
```

- `rows` is an array of arrays: one inner array per row, positional,
  aligned with `columns`.
- `has_more` says whether rows exist beyond this one. It is **absent**
  unless true, so a result that is not a page is byte-identical to what
  this shape produced before paging existed.
- `next_cursor` is the page's last row's primary-key values, in key
  order, to be sent back as the next page's cursor. It is absent when
  there is no next page — and also when there is no *reachable* one:
  a table with no primary key can report `has_more: true` and offer no
  cursor, because there is no stable order to resume from (ADR-0145).
  Treat "more rows exist" and "here is how to reach them" as separate
  answers; they are not always the same one.
- A client must not construct a cursor itself. Its contents are the
  server's business and may change shape; the only supported use is
  sending back what was received.
- Paging applies to the client's *generated* browse query. A statement a
  person typed is run as written and reports neither field (ADR-0145).

### `Column`

```jsonc
{ "name": "id", "declared_type": "INTEGER" }  // declared_type may be null
```

- `declared_type` is `null` when the adapter reports no type (e.g. SQLite
  expression columns, D1 `/raw` results).

### `TableInfo`

```jsonc
{ "schema": null, "name": "users" }            // unqualified (SQLite/D1)
{ "schema": "public", "name": "accounts" }     // schema-qualified (Postgres)
```

- `schema` is `null` for engines without a schema namespace.

### `Capabilities`

```jsonc
{
  "has_views": false,
  "has_functions": false,
  "has_auth": false,
  "has_storage": false,
  "has_realtime": false,
  "has_describe_table": false,  // ADR-0028
  "has_table_ddl": false,       // ADR-0049 (dump)
  "has_execute": false,         // ADR-0051 (restore)
  "has_atomic_restore": false,  // ADR-0051 (restore)
  "has_foreign_keys": false,    // ADR-0054 (relationship discovery)
  "has_list_indexes": false,    // ADR-0152 (schema comparison)
  "has_list_databases": false, // ADR-0162 (every database a connection can see)
  "has_history": false,         // ADR-0165 (the history a versioned database keeps)
  "has_review": false           // ADR-0176 (agents' changes waiting for a person; desktop only, never an HTTP route)
}
```

- A flat object of `snake_case` boolean flags, one per optional
  capability defined in ADR-0012 and its successors. The set grows over
  time (`has_describe_table`, `has_table_ddl`, the restore flags,
  `has_foreign_keys`, `has_list_indexes`, `has_list_databases`, `has_history` and `has_review` were each added by a later
  ADR); clients must tolerate unknown flags (see `GET /capabilities`).
- A `true` flag states that the **adapter** implements the capability.
  It does not promise that this document already defines an HTTP
  surface for it: several flags describe capabilities the desktop client
  reaches over Tauri IPC (ADR-0089), and their endpoints are specified
  here as they land. Adding an endpoint is additive and does not break
  this contract. A client seeing a `true` flag with no endpoint defined
  here must treat the capability as not yet reachable over HTTP, not as
  a drift.

## Errors

Any non-2xx response carries an error envelope:

```jsonc
{ "error": { "category": "query", "message": "..." } }
```

- `message` is the bare detail string (no category prefix), so it can be
  reconstructed into a domain error without doubling the prefix.

### Categories and statuses

| `category` | HTTP status | Meaning |
|---|---|---|
| `query` | `400 Bad Request` | The SQL statement is the caller's fault. |
| `type_conversion` | `422 Unprocessable Entity` | A value cannot be represented in the domain `Value` set. |
| `connection` | `502 Bad Gateway` | The upstream database is unreachable / failed. |
| `schema` | `502 Bad Gateway` | Schema introspection failed upstream. |
| `capability` | `404 Not Found` | The adapter does not implement the requested capability (ADR-0012). Distinct from `query` so the UI can hide or grey out the feature instead of surfacing it as a SQL error. |

An unknown `category` received by a client degrades to `query` so a
contract drift surfaces as a visible error rather than a crash.

### Request-level rejections

These come from the HTTP layer before a handler runs and do **not** use
the error envelope (the body is plain text):

| Condition | HTTP status |
|---|---|
| Body is not valid JSON | `400 Bad Request` |
| Valid JSON missing the `sql` field | `422 Unprocessable Entity` |
| `Content-Type` is not `application/json` | `415 Unsupported Media Type` |
| Body exceeds 64 KiB | `413 Payload Too Large` |
