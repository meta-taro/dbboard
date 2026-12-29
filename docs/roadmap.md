# Roadmap

This is the **desktop** dbboard roadmap. The web sibling
([`dbboard-web`](https://github.com/meta-taro/dbboard-web)) has its own
roadmap; the two are coordinated at the concept level only.

Mark phases `✅ done` as they ship. Add concrete dates only after the
fact; estimates belong in the issue tracker, not here.

## Progress

Where every open item on this page stands, kept at the top so it is read
first. **Done** means it was seen working in the app built from `develop`
(for what shipped earlier, when it shipped);
**Done, off screen** is for something with nothing to see, and says what it
was checked with; **In progress** and **Left** are what they say. The plan
below is left as it was written.

| Item | Status | Seen in / waiting on |
|---|---|---|
| v1.0: #161 settled | Done, off screen | Did not reproduce on 0.17.0 in the environment the report names (issue 0021 gate 1) |
| v1.0: contract mirrored to `dbboard-web` | In progress | The mirror pull request is open there; its CI waits for a maintainer to approve the run |
| v1.0: sheets 001–003 executed by a person | Left | Needs a person at the app; not something an agent may sign off |
| Dolt: read-only history | Done | v0.21.0, Commits tab |
| Dolt: its own entry in the connection list | Done, off screen | ADR-0191. Unit tests for `kind = "dolt"` parsing, add/edit/delete, scoping, the `"dolt"` adapter id and contract drift, the form in both modes, and a live test against a throwaway Dolt server |
| Dolt: commit, branch checkout, merge | Left | Each needs its permission design first (ADR-0087) |
| MariaDB system-versioned tables | Done | v0.34.0, Commits tab: the versioned table listed in the sidebar, the log of instants, the diff, a row's history and *Last changed by* |
| XTDB: is the pg-wire adapter enough? | Done, off screen | No: checked against XTDB 2.2.1 through the Postgres adapter (ADR-0192). Browsing and plain queries work; the read-only path, keys, indexes, DDL, the database list and history do not |
| XTDB: its own flavor of the Postgres adapter | Done, off screen | ADR-0193. Unit tests for detection, the read-only preamble, the capabilities, the temporal-clause check and every history SQL builder and parser; `tests/xtdb_live.rs` against XTDB 2.2.1 for the browse, agent-read and history paths. A row's history and *Last changed by* name the row by `_id`, which the history reports as its row key while the structure view still reports none (ADR-0194). Not yet seen on screen |
| TerminusDB | Done, off screen | ADR-0197. Unit tests for every endpoint, parser and the form; `tests/terminusdb_live.rs` against TerminusDB 12.0.9 for browse, document queries, log, diff, row history and blame. In the connection list and MCP; not yet seen on screen |
| Datomic | Done | Unreleased, ADR-0199. Seen on screen against Datomic Pro 1.0.7745: the namespace listed as a table, a Datalog query, the Java-interop query refused with the allow-list, the Commits tab with a diff and *Last changed by* |
| Umbrachyx: read-only history and review | Done | v0.22.x–v0.25.1, Commits and Review tabs (ADR-0170, ADR-0176) |
| Redis-compatible stores, read-only | Done | v0.22.0, key browser |
| Redis-compatible stores, writes | Left | Through the write policy (ADR-0087) |
| Every database a login can read (Postgres, MySQL, MongoDB, D1) | Done, off screen | v0.20.0 and v0.33.0; MongoDB and D1 checked by live and contract tests, not on screen |
| DuckDB | Left, deferred | A spike found it adds about 16 MB to the installer, and `COPY TO` writes files under read-only; waits for demand |
| SQL Server, ClickHouse, Elasticsearch / OpenSearch, Oracle | Left | No slot; demand decides the order |
| Bands 1–8 after 1.0 | Left | Band 1 opens at v1.1 |

## Release plan

This page used to leave two questions unanswered: what the next version will
contain, and what the last one contained. Version numbers were deliberately
unassigned ([ADR-0110](decisions.md)) so a release could never wait on its
slowest initiative. That reasoning still holds, and the trigger below is
unchanged — but the price was that a release arrived as a number with no
advertised content, and the only way to learn what shipped was to read the
diff. Slots are now reserved in advance ([ADR-0122](decisions.md)).

**A slot is a reservation, not a deadline.** Whatever is finished when the
trigger fires is what ships. Content that is not ready moves to the next
slot — it never holds a release, and slots are not renumbered when it moves.

### Near slots — one release each

| Version | Headline | What it carries |
|---|---|---|
| **v0.35** | Datomic, read-only, with its history | A Datomic connection through the peer REST server ([ADR-0199](decisions.md)): each attribute namespace listed as a table, Datalog queries checked against an allow-list before they are sent, and the Commits tab reading transactions with a diff and *Last changed by*. |
| **v1.0** | The HTTP contract freezes | Not a feature release. `docs/api-contract.md` becomes the public API for SemVer ([ADR-0011](decisions.md)): #161 settled — it did not reproduce on 0.17.0 in the environment the report names (issue 0021 gate 1), which is not the same as fixed and is recorded as such; the contract mirrored to `dbboard-web`; sheets 001–003 executed by a person. |

New adapters (DuckDB, SQL Server, Redis/Valkey, ClickHouse,
Elasticsearch/OpenSearch, Oracle) hold no slot on purpose: each is additive
and independent, so one ships in whichever release is open when it is
finished. Demand decides the order, not this table.

**Versioned databases** are on that list for the same reason: they are
additive, and none of them holds a slot. They are grouped here because they
share the history views that v0.21 introduces (ADR-0165), so each one is
measured by whether those views work against it, not only by whether it
connects. How each one is reached:

| Database | What it keeps | Route into dbboard |
|---|---|---|
| Dolt | Commits, branches, merges, cell-level diffs | MySQL wire, so it connects through the MySQL adapter today. v0.21 detects it and adds the read-only history views. After that, Dolt gets its own entry in the connection list (still the MySQL adapter underneath), and then the write side: commit, branch checkout and merge, each behind its own permission design (ADR-0087) |
| MariaDB system-versioned tables | Every past version of a row | MySQL wire, through the existing MySQL / MariaDB adapter |
| XTDB | Bitemporal history per record | PostgreSQL wire. Whether the shared pg-wire adapter is enough has to be checked before anything is built |
| TerminusDB | History per fact, with branch and merge | Its own HTTP API. A new adapter |
| Datomic | Immutable facts per attribute | Datalog, not SQL. A new adapter, read-only like the document stores |
| Umbrachyx | Commits, branches, who changed a value and why, values erased per subject | Redis wire, through the Redis-compatible adapter, which detects it and fills the read-only history views ([ADR-0170](decisions.md)); a table declared to keep only its latest value shows a note instead of history ([ADR-0173](decisions.md)). Who approved a change and which values were erased do not fit the shared shapes yet |

Neon branches are a different kind of history. They branch a whole database
rather than tracking rows, and they are reached through Neon's management
API rather than the connection. They belong with the Neon adapter, not in
this table.

**Redis-compatible stores** come through one adapter
([ADR-0166](decisions.md)): Amazon MemoryDB, Amazon ElastiCache, Valkey,
Redis and Upstash all speak the Redis protocol, so they share it the way
Neon and Supabase share the Postgres adapter. It starts read-only, browsing
keys by prefix and showing each value in a view for its type. Writes come
later, through the write policy (ADR-0087). MemoryDB is the first one asked
for, and is reached from outside its network through an SSH bastion that
forwards every node of the cluster.

MCP verbs hold no slot either, for the same reason and with one condition
attached: a verb is additive only while it opens nothing an operator had not
already opened by hand. One that needs a new permission carries that
permission's design with it ([ADR-0087](decisions.md),
[ADR-0140](decisions.md)), and the design is what gets reviewed — not which
release it lands in.

### Bands after 1.0 — several releases each

The eight phases of the Database Workspace plan
(`.claude/plans/2026-08-17-database-workspace.md`, reviewed in
`.claude/issues/0025-…`). **The order is fixed; the width is not** — a band
is however many minors its phase turns out to need. That review sized the
whole set at multiple years for one maintainer, so this is a sequence, not
a schedule. Band N opens when band N−1 closes.

| Band | Phase | Content |
|---|---|---|
| 1st (opens at v1.1) | 1 | Adapter Capability API, execution history, activity timeline, metrics collection, charts |
| 2nd | 2 | MySQL / PostgreSQL / SQLite native features |
| 3rd | 3 | Backup, restore, verification, S3 / R2 / MinIO, storage explorer |
| 4th | 4 | Scheduler: scheduled queries, scheduled backups, maintenance, retention |
| 5th | 5 | Topology: replication, lag graphs, health |
| 6th | 6 | Load testing, performance metrics, before/after reports |
| 7th | 7 | Migration: pre-flight, compatibility, validation, data and performance comparison, rollback |
| 8th | 8 | AI: compatibility advisor, cross-DB translation, metrics/migration/topology analysis |

Phase 1 is the forced entry point: every later phase needs the capability
API, and most of them need the history and metrics that come with it. Phases
3 through 7 also push dbboard from a database client toward an operations
tool, which is a product decision — taking a band is agreeing to that, and
the place to disagree is before the band opens, not during it.

### What triggers a release

A slot says what a version will contain. It does not say when the tag gets
pushed — unreleased content does. The pre-push hook prints the count and the
slot on every push, so neither has to be looked up:

```
[changelog] 5 unreleased entries — a release is due (0.10.0 -> 0.11.0: Connection repair and duplication)
```

To ask at any other time:

```sh
node scripts/release-due.mjs
```

`>= 1` and `develop` green — a release may be cut. `>= 3` — one is due. The
number is derived from what is in it (additions → minor, fixes only → patch);
a non-additive change to `docs/api-contract.md` is the major bump. Deciding
to release, and pushing the tag, stay human ([ADR-0121](decisions.md)).

When a slot is full, cutting it comes before starting the next one. Software
that is written but not tagged has reached nobody: the people waiting on
dbboard get it at the moment the tag is pushed and not before. Carrying on
implementing while `release-due` says a release is due looks like progress
and is not — the work accumulates where no one can use it.

### What a shipped version contained

Every version heading in [`CHANGELOG.md`](../CHANGELOG.md) carries its date
and its headline, so the question is answerable without reading a diff:

```
## [0.11.0] — 2026-08-24 — Connection repair and duplication
```

The date is the day it was cut and the headline is the slot's;
`scripts/release-cut.mjs` writes both. A slot leaves the table above the
moment its version is cut, because from then on the changelog answers for it
and two answers to one question is how a plan starts lying. If what actually shipped no longer
matches the slot, the headline changes and the slot table is corrected — the
record of what shipped wins over the plan.

## Pacing Note

Two repos are maintained in parallel by a small team. To avoid splitting
focus:

- **Default**: alternate sprints between desktop and web, not concurrent
  work on the same layer in both.
- **Right now (2026-08-20)**: `desktop` has shipped Phases 1 through 6 and
  released **v0.10.0** — nine adapters (Turso, D1, CockroachDB, Neon,
  Supabase, Aurora DSQL, MySQL / MariaDB via `dbboard-mysql`, ADR-0068,
  the first genuinely different SQL dialect, and the two read-only document
  stores Cloud Firestore and MongoDB, ADR-0091), the optional AI assistant
  (Phase 4), an MCP server (`dbboard-mcp`, ADR-0046) that can now write
  behind a per-connection gate (ADR-0087) and is **published as a release
  binary** rather than something you had to build (ADR-0090), SSH
  tunnelling through a bastion (`dbboard-tunnel`, ADR-0069), and in-place
  auto-update (`tauri-plugin-updater`, ADR-0067). Builds are public at
  <https://meta-taro.github.io/dbboard/> (ADR-0047); the MCP server is a
  separate download from the release page. v0.5.1 is a patch on top: it
  fixes an SSH-tunnelled connection that could die and stay dead until
  restart (ADR-0092) and MySQL 8 schema introspection, which failed on
  every table because `information_schema` serves its metadata as bytes.

  **v0.8.0 adds no adapter.** It is the first release cut from using the
  previous one: a document cell that opens as a tree (ADR-0100), a status bar
  (ADR-0101), ENUM columns edited by picking rather than typing (ADR-0102),
  `aurora-dsql-iam` editable in the app (ADR-0103), selective export with an
  overwriting import (ADR-0105), and `DBBOARD_CONFIG_DIR` (ADR-0097). The
  mandatory verification commands also moved into CI, where until then the
  only automated check on a pull request was the PII scan.

  **v0.9.0 (2026-08-19)** adds no adapter either. It is seven MCP verbs —
  the UI language readable and settable ([ADR-0107](decisions.md)), the
  window capturable ([ADR-0108](decisions.md)), and the editor, Run button
  and AI panel drivable ([ADR-0109](decisions.md)) — which together move the
  mechanical half of a UI check off the maintainer's hands and leave the
  judging where it belongs. Plus the fix those verbs turned up: the query
  toolbar had been frozen and unreported.

  **v0.10.0 (2026-08-20)** adds no adapter, but it does add a second kind of
  one. `turso` had always meant a file on disk — the adapter was built with
  libSQL's remote transport switched off, so a hosted database was not
  awkward to open, it could not be opened at all, and one production database
  stayed invisible while its siblings were reachable. `turso-remote`
  ([ADR-0111](decisions.md)) closes that as a second kind rather than a
  second meaning for the first, so nothing migrates. The rest of the release
  is one fault in four places, each of them the program knowing something and
  not saying it: an import that refused to overwrite a live credential and
  called it "already present" ([ADR-0112](decisions.md)), an export that
  wrote a bundle it knew would be refused elsewhere
  ([ADR-0113](decisions.md)), an MCP server several releases behind
  answering exactly like a current one ([ADR-0116](decisions.md)), and an
  update offering itself without saying what it changed
  ([ADR-0115](decisions.md)).

  The Tauri 2 + SvelteKit client reached parity at v0.4.0 and is now the
  **only** client: the egui app and its supporting crates were deleted in
  ADR-0089. Releases up to v0.4.0 still carry the egui binaries; nothing
  after that does.

  The `web` status below is **last-known as of the 2026-05-26 sync** and has
  not been re-verified since (`dbboard-web` is a separate repo, not checked
  out here — only the HTTP contract and the history JSON schema are shared).
  As of that sync `web` had closed its Phase 1 (pnpm + Nuxt 4 + NestJS 11
  monorepo scaffold with a `GET /health` smoke on `develop`, contract
  byte-content-mirrored at `dbboard@9acbdef`), with the baton back on
  `desktop`. **Retiring egui needs no web mirror** — it changed no shared
  contract; `crates/dbboard-server` still implements the HTTP surface
  `dbboard-web` mirrors, it simply has no in-repo consumer now.
- **Exception**: contract changes (endpoint shapes, error categories,
  schema metadata) are drafted in one repo, mirrored in the other
  immediately, and only then built against.
- New DB adapter feature parity is not required at every step. The
  desktop repo ships an adapter first, then the web repo follows when
  it makes sense.

## Phase 1 — Turso vertical slice ✅ done (2026-05-25)

Goal: prove the full path "connect → introspect → query → render" end
to end against a single database before generalising.

- [x] Workspace skeleton (`dbboard-core`, `apps/dbboard`)
- [x] Add `dbboard-turso` crate
- [x] Hard-coded Turso connection from env or local file
- [x] Run `SELECT` and render a result table in egui
- [x] List tables in a sidebar
- [x] Error surface (connection failure, query failure)

Exit criteria met: `cargo run -p dbboard` against a local libSQL file
browses tables, runs queries, and renders results with errors surfaced
inline. Tagged at workspace `0.1.0` (per ADR-0011).

## Phase 1.5 — Local HTTP backend (ADR-0006, ADR-0009) ✅ done (2026-05-23)

Goal: introduce the `dbboard-server` crate behind the UI without
changing what the user can do.

- [x] Draft initial API contract (endpoint paths, request and response
  shapes, error categories) — recorded at
  [`docs/api-contract.md`](api-contract.md) as the canonical source
  (ADR-0009)
- [ ] Mirror the draft contract to `dbboard-web` *(human-owned;
  alternating-repo step per the Pacing Note)*
- [x] Add `crates/dbboard-server` (axum) implementing the contract
  against all three adapters (Turso / D1 / Postgres)
- [x] Auto-port loopback bind in `apps/dbboard`; pass port to the UI
- [x] Convert `dbboard-ui` from direct adapter calls to HTTP client
  (worker now drives `reqwest`; `Command`/`Reply` channels retained)
- [x] Integration tests against the local server (`tower::oneshot`
  in-process plus one real loopback round-trip; Turso `:memory:`)

Exit criteria: `cargo run -p dbboard` still does what Phase 1 did,
but every action now traverses HTTP and the same endpoints are
documented in both repos.

## Phase 1.6 — Cloudflare D1 adapter (REST) ✅ done

Goal: add a second concrete adapter against Cloudflare D1 over its REST
API, ahead of the trait extraction, to give Phase 2 a real second shape
(ADR-0007). UI and core are unchanged.

- [x] Add `crates/dbboard-d1` (`reqwest` + `rustls`, `/raw` endpoint)
- [x] `connect` / `ping` / `list_tables` / `query` mirroring the Turso
  adapter's surface
- [x] Env-driven backend selection in `apps/dbboard`
  (`DBBOARD_D1_ACCOUNT_ID` / `DBBOARD_D1_DATABASE_ID` /
  `DBBOARD_D1_TOKEN`, optional `DBBOARD_D1_BASE_URL`); falls back to
  local Turso when unset
- [x] Unit tests for envelope/value mapping; live round-trip test gated
  behind `DBBOARD_D1_*`

Exit criteria: with the `DBBOARD_D1_*` env vars set, `cargo run -p
dbboard` browses tables and runs queries against a real D1 database;
with them unset it still defaults to local Turso.

## Phase 1.7 — CockroachDB via shared `dbboard-postgres` adapter ✅ done

Goal: add a third concrete adapter for PostgreSQL-wire databases, with
CockroachDB as the first target, ahead of the trait extraction. This is
the first non-SQLite adapter (schemas, typed columns, connection pool),
giving Phase 2 a genuinely different shape (ADR-0008). UI and core are
unchanged.

- [x] Add generic `crates/dbboard-postgres` (`sqlx` + `tls-rustls-ring`)
- [x] `connect` / `ping` / `list_tables` / `query` mirroring the existing
  adapter surface
- [x] Dynamic decoding via the simple query protocol (`sqlx::raw_sql`):
  every value read as text → `Value::Text`, NULL → `Value::Null`; no
  `dbboard-core` change
- [x] Schema-qualified introspection via `information_schema.tables`
  (excludes `pg_catalog` / `information_schema` / `crdb_internal`)
- [x] Single-connection-string backend selection in `apps/dbboard`
  (`DBBOARD_PG_URL`, highest precedence); falls back to D1 then local
  Turso when unset
- [x] Unit tests for error classification / introspection mapping; live
  round-trip test gated behind `DBBOARD_PG_URL`

Exit criteria: with `DBBOARD_PG_URL` set to a CockroachDB connection
string, `cargo run -p dbboard` browses `schema.table` listings and runs
queries against a real CockroachDB database; with it unset the app still
defaults to D1 (if configured) or local Turso.

## Phase 2 — Extract the adapter trait ✅ done

Goal: turn the Turso-shaped types into a real abstraction without
breaking Phase 1. Designed jointly with the capability model (ADR-0012)
so per-DB features can be added later without breaking the HTTP
contract (ADR-0011).

- [x] Define `DatabaseAdapter` trait in `dbboard-core` *(ADR-0012)*
- [x] Move Turso-specific types behind the trait
- [x] Connection management UI (add / edit / delete) *(ADR-0016, Stage 1;
  HeidiSQL multi-process model — the running process keeps talking to
  its launch-time connection and the window mutates the persisted
  store. `ConnectionAdmin` use case in `dbboard-config`,
  `ConnectionsView` egui surface, all 11 locales translated.)*
- [x] Local config file (TOML) + OS keychain for secrets *(ADR-0013;
  `connections.toml` resolved via `directories`, secrets via the
  `keyring` crate behind a `SecretStore` trait; see
  [`docs/connections.md`](connections.md). At-rest hardening
  follow-up — ADR-0024 / PR #25 (2026-06-22): `0o600` on Unix
  via the new `dbboard_config::secure_fs` module, inherited DACL on
  Windows, and a startup stderr warning when the resolved config
  dir traverses a cloud-sync folder (OneDrive / iCloud Drive /
  Dropbox / Google Drive).)*
- [x] Query history — in-memory (ADR-0014, Stage 1)
- [x] Query history — persistent JSON Lines (ADR-0017, Stage 2;
  `history.jsonl` next to `connections.toml`, shared record schema
  with `dbboard-web` per the cross-repo brief in
  `.claude/issues/0003-web-history-schema-mirror.md`. At-rest
  posture tightened by ADR-0024 / PR #25 — `0o600` on Unix on first
  creation, defensively re-tightened on every append for files
  that pre-date the ADR.)
- [x] In-process connection switching (ADR-0020; per-row **Connect**
  button on the connection list swaps the active adapter on the
  running server via `Arc<RwLock<Arc<dyn DatabaseAdapter>>>`. Each
  HTTP handler snapshots the adapter once at request start, so
  in-flight requests complete on the old adapter and new requests
  pick up the new one. Lifts the HeidiSQL multi-process limitation
  noted under ADR-0016 — a single desktop process can now drive
  many connections in one session.)

Exit criteria: nothing in `dbboard-ui` knows the word "Turso". Settled by
[ADR-0089](decisions.md) — `crates/dbboard-ui` was removed with the egui
client, and the Tauri frontend that replaced it never named an adapter.
The remaining reference to a concrete backend is the `id` string in
`GET /capabilities`, which is deliberate discovery data, not coupling.

## Phase 2.5 — Multilingual UI (ADR-0015) ✅ done

Goal: ship the desktop UI in 11 locales (en, ja, ko, zh-CN, zh-TW, de,
fr, es, pt-BR, ru, it) without changing the HTTP contract or any
server-emitted text.

- [x] ADR-0015 — locale set, framework choice (fluent-rs over gettext),
  resolution chain (`DBBOARD_LANG` → OS → `en`), font strategy, scope rule
- [x] `crates/dbboard-i18n` — embedded Fluent resources, runtime
  `t!()` / `t_args!()` macros, OS locale detection via `sys-locale`
- [x] 11 `.ftl` resource files covering every UI string
- [x] `dbboard-ui` translates labels through the macros; `DbError`
  variants stay English on the wire but the UI prefixes a translated
  category label
- [x] `apps/dbboard` resolves the locale at startup and registers an
  OS-installed CJK font so `ja` / `ko` / `zh` users do not render tofu
- [x] Runtime locale switcher (ADR-0022; Language / 言語 submenu in
  the menu bar lists all 11 locales by native name and swaps the
  active Fluent bundle in place. `DBBOARD_LANG` still wins at
  startup; the switcher only mutates the current session. Closes the
  "shipped 11 locales but no switcher" gap ADR-0015 left open.)

Exit criteria: `DBBOARD_LANG=<tag>` switches every UI label to that
locale at startup; the menu-bar Language submenu (ADR-0022) switches
it at runtime in the running session; `DbError` body text stays English
(ADR-0009 HTTP contract); a malformed override falls back to the OS
locale; an unknown locale falls back to `en` without aborting.

## Phase 3 — Neon, Supabase, and Aurora DSQL adapters ✅ done (2026-06-04)

Goal: prove the trait by adding three more adapters without changing
the UI or the core.

- [x] Neon via the shared `dbboard-postgres` adapter (ADR-0018: flavored
  first-class kind. `PostgresAdapter::connect_neon` returns the same
  adapter but with `id() == "neon"`; new `DBBOARD_NEON_URL` env var
  ranks above `DBBOARD_PG_URL`; `ConnectionKind::Neon` is an additive
  v=1 variant in `connections.toml`; UI Add form lists "Neon" alongside
  the three existing kinds. Live test gated on `DBBOARD_NEON_URL`.)
- [x] Connection picker recognises adapter kind (delivered by ADR-0018
  alongside the Neon flavor; ADR-0019 / ADR-0021 extend the same
  machinery to Supabase and Aurora DSQL)
- [x] Supabase via the shared `dbboard-postgres` adapter (ADR-0019:
  second flavored first-class kind. `PostgresAdapter::connect_supabase`
  returns the same adapter with `id() == "supabase"`; new
  `DBBOARD_SUPABASE_URL` env var ranks between Neon and PG;
  `ConnectionKind::Supabase` is an additive v=1 variant. Both the
  direct `:5432` and pooler `:6543` endpoints fit the same kind — the
  URL itself picks. Live test gated on `DBBOARD_SUPABASE_URL`. REST
  hybrid deliberately deferred to a future ADR.)
- [x] AWS Aurora DSQL via the shared `dbboard-postgres` adapter
  (ADR-0021: third flavored first-class kind.
  `PostgresAdapter::connect_aurora_dsql` returns the same adapter with
  `id() == "aurora-dsql"`; new `DBBOARD_AURORA_DSQL_URL` env var ranks
  alphabetically first among the pg-wire flavors (above Neon, Supabase,
  and PG); `ConnectionKind::AuroraDsql` is an additive v=1 variant
  serialized as the kebab-case `kind = "aurora-dsql"`. The URL's
  password segment must carry a short-lived IAM authentication token
  (~15 min TTL); SDK-driven auto-refresh is deliberately deferred to a
  future ADR. Live test gated on `DBBOARD_AURORA_DSQL_URL`.)
- [x] Aurora DSQL self-minted IAM tokens — `aurora-dsql-iam` kind
  ([ADR-0036](decisions.md), PR #56): dbboard mints the ~15-min SigV4
  IAM token itself from stored AWS credentials (hand-rolled SigV4, no
  AWS SDK, preserving the rustls-ring posture), so no hand-refresh. Only
  the AWS secret access key is a secret (keychain); access key id,
  endpoint, region, database, username live inline. 段階A minted once
  at build time with a **Reconnect** button as the stopgap.
- [x] Aurora DSQL in-pool token auto-refresh (段階B) —
  ([ADR-0037](decisions.md), PR #61): a timer-based pool-swap
  (`PoolHandle::{Static,Refreshing}`, `Weak`-held background task
  re-signing at 2/3 of TTL) keeps an `aurora-dsql-iam` connection alive
  unattended around the clock, removing the manual-Reconnect need that
  段階A left open.
- [x] Adapter-specific quirks documented in each crate's README

Exit criteria met: a user can switch between Neon, Supabase, Aurora
DSQL, and a generic Postgres / Cockroach connection in one session
without restarting the app (the in-process swap mechanism is delivered
by ADR-0020 under Phase 2), with each labelled distinctly in the
connection picker and history.

## Phase 4 — AI integration (optional layer)

Goal: ship the optional AI plugin layer behind a trait. Default builds
work without it. Trait + first-provider shape locked in
[ADR-0023](decisions.md); implementation tracked in
`.claude/issues/0005-dbboard-ai-trait-and-anthropic-provider.md`.

- [x] `dbboard-ai` crate with `AiProvider` trait (ADR-0023; trait
      crate landed via PR #20 on 2026-06-15 — `AiProvider` /
      `AiCapabilities` / `ExplainRequest` / `SuggestRequest` /
      `AiResponse` / `AiError`, 15 unit tests, no runtime I/O)
- [x] First provider: Claude (Anthropic API) — `dbboard-anthropic`
      crate (ADR-0023; landed via PR #22 on 2026-06-15 — `reqwest`
      against `POST /v1/messages`, `explain` / `suggest_sql`,
      construction-time key/model validation, redacted `Debug`,
      24 unit + 7 wiremock round-trip tests, no live network.)
- [x] Second provider: ChatGPT (OpenAI API) — `dbboard-openai`
      crate (ADR-0052; landed via PR #114 on 2026-07-24 — `reqwest`
      against `POST /v1/chat/completions`, `explain` / `suggest_sql`
      + full SSE streaming parity (`has_streaming: true`), Bearer
      auth, default model `gpt-4o`, redacted `Debug`, 48 unit +
      wiremock tests, no live network). Selectable alongside Anthropic
      via the AI Providers settings window (`kind = "openai"`); the
      `DBBOARD_ANTHROPIC_*` env path stays Anthropic-only.)
- [x] `apps/dbboard` env-var wiring (ADR-0023; landed via PR #24
      on 2026-06-17 — `DBBOARD_ANTHROPIC_API_KEY` (required gate) +
      optional `DBBOARD_ANTHROPIC_MODEL` (default `claude-sonnet-4-6`)
      resolved at startup, `Option<Arc<dyn AiProvider>>` injected
      into `DbboardApp::connect`, `has_ai_provider()` accessor for
      the slice (b) panel to gate registration. README "AI
      integration (optional)" subsection added.)
- [x] "Explain this query" command — slice (b) of issue 0005:
      `Command::AiExplain { sql, dialect }` routed through the worker
      to `AiProvider::explain`, response rendered in the egui panel.
- [x] "Suggest SQL from prompt" command using current schema snapshot
      (`list_tables` result; full DDL extraction later shipped as
      Stage 2 Group D-1 / ADR-0028) — slice (b) of issue 0005:
      `Command::AiSuggest { prompt, dialect, schema }` carries the
      current `Vec<TableInfo>` to `AiProvider::suggest_sql`.
- [x] Settings UI for API key, provider choice — _Stage 2 Group A,
      planned in ADR-0025 (`ai-providers.toml` + multi-provider
      switcher + Settings UI). Implementation tracked in
      `.claude/issues/0008-ai-provider-settings-ui-and-persistence.md`.
      Env var `DBBOARD_ANTHROPIC_API_KEY` keeps working as the
      highest-precedence resolution path (Stage 1 / PR #24).
      **Closed 2026-06-29 on `feature/ai-settings-ui`.** Slice a-1
      (`dbboard-config` layer = `ai-providers.toml` schema +
      `AiSettingsAdmin` use-case + `dbboard.ai.<id>.api_key` keyring
      namespace + `secure_fs` at-rest hardening) landed via PR #37 on
      2026-06-25. Slice a-2-α (`dbboard-ui` worker plumbing =
      `AiProviderSwitcher` trait + `Command::SwitchAiProvider` +
      `Reply::AiProviderSwitched` / `Reply::AiProviderSwitchFailed` +
      `NullAiSwitcher` apps-side stub) landed via PR #39 on
      2026-06-25. Slice a-2-β (`apps/dbboard` `DesktopAiSwitcher`
      real impl + `resolve_ai_provider_from` env > TOML > None
      precedence chain + `AiProviderSlot =
      Arc<RwLock<Option<Arc<dyn AiProvider>>>>` shared slot + worker
      per-request snapshot + 10 new unit tests + README "AI
      integration" rewritten with TOML as the primary path) landed
      via PR #41 on 2026-06-26. Slice (b) (`dbboard-ui`
      `AiSettingsView` egui state machine — List/Add/Edit/ConfirmDelete
      mirroring `ConnectionsView`, with `SecretField::{Keep,Set}` edit
      semantics from ADR-0016 §3 — plus 13 new unit tests, 19
      `ai-settings-*` Fluent keys + `ai-active-with-name` across all
      11 locales (ADR-0022 Tier 1+2 same-commit sync), AI panel
      "Active: { $name }" subtitle, `apps/dbboard` menu button +
      `AiSettingsView` mount + active-id label push + pending-switch
      drain) closes the loop._
- [x] Graceful degradation when no provider configured (ADR-0023
      Decision 11): `has_ai_provider()` gates both the menu entry
      and the panel; with no key set, neither renders. Defence-in-depth
      in the worker too — `Command::Ai*` with `ai_provider == None`
      returns `Reply::AiFailed { AiError::Configuration }` so the
      panel never deadlocks on its busy flag.
- [x] Streaming responses + cooperative cancel + token meter — _Stage 2
      Group B, planned in [ADR-0026](decisions.md). Implementation
      tracked in
      `.claude/issues/0009-ai-streaming-cancel-tokens.md`.
      **Closed 2026-06-30 on `feature/ai-streaming-cancel-tokens`.**
      Slice (a) `e869ff3` — `dbboard-ai` trait extension with
      `stream_explain` / `stream_suggest_sql` returning
      `BoxStream<'static, AiResult<StreamEvent>>`, normalized
      `StreamEvent` / `StopReason` enums, and the
      `AiCapabilities::has_streaming` flag activated. Slice (b)
      `edff3cb` — Anthropic SSE wired through `dbboard-anthropic` via
      `reqwest-eventsource` 0.6 with `RetryPolicy::Never` (token-billed
      POSTs must not silently retry). Slice (c) `a09316a` —
      `dbboard-ui` worker rewired with a tokio async loop + std-to-tokio
      mpsc bridge thread + per-request `CancellationToken`;
      `tokio::select!` races the stream against the token, with the
      cancel arm emitting `Reply::AiCancelled` directly. Slice (d)
      `3b290da` — `AiPanel` state machine extended with `StreamingAcc`,
      lazy chunk accumulator, real `on_stream_chunk` /
      `on_stream_complete` / `on_cancelled`, Send↔Cancel button toggle,
      "Tokens: N in / M out" meter, and 3 new Fluent keys
      (`ai-cancel-button`, `ai-cancelled-message`, `ai-tokens-meter`)
      in all 11 locales._

- [~] AI calls recorded in `history.jsonl` with schema v:2 bump —
      **shipped 2026-07-01 and gone since [ADR-0089](decisions.md).**
      The reader and writer lived in `dbboard-ui`, the egui crate, and
      were deleted with it; nothing in the Tauri client has written this
      file since. `dbboard-config` still resolves the path, and
      `dbboard-web` still implements the v:2 records desktop was meant to
      emit (issue 0003).
      **The schema is reserved, not implemented** — whether to restore the
      writer or retire the schema is open, and is a contract-layer call
      that needs both repositories (issue 0033,
      [ADR-0153](decisions.md)). The original entry follows, because what
      it describes was true when it was written:
      _      Stage 2 Group C, planned in [ADR-0027](decisions.md).
      Implementation tracked in
      `.claude/issues/0010-ai-history-v2.md`.
      **Closed 2026-07-01 on `feature/ai-history-v2`.** Slice (a)
      `f14a387` — `dbboard-ui::history` v:2 reader + writer with a
      `kind: "query" | "ai"` discriminator, `HistoryEntry::{Query, Ai}`
      variant split, 64 KiB write-side truncation, and transparent
      v:1 read-through as `kind: "query"`. Slice (b) `094e6a0` —
      `dbboard-ai::AiProvider::identity()` additive method +
      `AiResponse { provider, model }` fields + `dbboard-anthropic`
      impl + `dbboard-ui::worker` spawn-time identity snapshot
      stamped on all four terminal AI reply variants. Slice (c)
      `cb5f55d` — `dbboard-ui::lib` UI-thread AI history write point
      (`PendingAiSubmit` submit-time snapshot, terminal-reply
      dispatch composing `HistoryEntry::Ai { … }` from the pending
      record + spawn-time identity + streaming accumulator peek,
      18 new unit tests). Slice (d) — docs sweep + `.claude/issues/0010`
      closed + brief 0008 anchors filled + ADR-0027 flipped to
      Accepted. The cross-repo mirror (web-side v:2 pickup) is
      tracked separately in `.claude/issues/0008-web-history-v2-mirror.md`._

- [x] Full DDL extraction via `DatabaseAdapter::describe_table` —
      _Stage 2 Group D-1, planned in [ADR-0028](decisions.md).
      Implementation tracked in
      `.claude/issues/0011-ddl-extraction.md`.
      **Closed 2026-07-03 on `feature/ddl-extraction` (PR #49, merge
      `3a294dc`).** Slice (a) `92c5749` (+ review-fix `87542e4`) —
      `dbboard-core` `TableSchema` struct, additive `ColumnInfo.ordinal`
      + `default_value`, `describe_table` trait method with a default
      `Capability`-error impl, and the `Capabilities::has_describe_table`
      flag. Slice (b) `305ac63` — Postgres (`information_schema` +
      composite PK), Turso, and D1 (`PRAGMA table_info`) implementations,
      each flipping `has_describe_table = true`; Postgres integration
      test gated by the `DBBOARD_PG_URL` env-var self-skip. Slice (c)
      `50f335e` — additive `SuggestRequest.full_schema`, Anthropic
      prompt rendering, worker `Command::PrefetchSchema` /
      `Reply::SchemaPrefetched` with a Semaphore-8 fan-out, the AiPanel
      "Include column details" checkbox (session-local, gated on
      `has_describe_table`) with a non-blocking partial-failure warning,
      and 11-locale i18n. A narrow `SchemaSource` trait (impl
      `DesktopSchemaSource` in `apps/dbboard`) gives the worker its
      in-process path to the live adapter — the one deviation from the
      ADR, recorded in the ADR status block. Slice (d) `4146bed` —
      docs sweep + `.claude/issues/0011` closed + ADR-0028 flipped to
      Accepted. HTTP contract and `history.jsonl` unchanged, so no
      web mirror is needed._

Exit criteria met for Stage 1: AI panel hidden cleanly when not
configured; visible, two-mode, and usable when it is. Stage 2 Groups
A (in-app settings + multi-provider switcher), B (streaming + cancel
+ token meter), C (AI calls recorded in `history.jsonl` with a
v:2 schema bump), and D-1 (full-DDL schema snapshots via
`describe_table`) are now closed. The remaining Stage 2 deferral
(Group D-2 = function-calling / tool-use, which exposes
`describe_table` as the first callable tool) stays scoped to
ADR-0023 §9 and is queued for its own ADR (ADR-0029).

## Phase 5 — Quality of life *(current)*

- [x] Result table virtualisation for large result sets — delivered by
      the `egui_extras::TableBuilder` grid rebuild (sticky header,
      resizable columns, `body.rows()` virtualisation, long-cell popup)
      ([ADR-0030](decisions.md), PR #51).
- [x] Query-run ergonomics — F5 / Ctrl·Cmd+Enter / editor right-click all
      run the current SQL, not just the Run button (PR #51).
- [x] Bare-`SELECT` auto-`LIMIT` guard — a visible, opt-out default
      `LIMIT 100` stops unbounded scans from freezing the UI
      ([ADR-0030](decisions.md), PR #51).
- [x] Table structure browser — click a sidebar table to inspect its
      columns via the cross-adapter `describe_table`
      ([ADR-0031](decisions.md), PR #51).
- [x] Table right-click quick-SQL — a sidebar-table context menu that
      drops two read-only starter queries (`SELECT *` and `COUNT(*)`,
      identifier-quoted and schema-qualified) into the editor; kept
      non-destructive by design for the collector handoff (PR #59).
- [x] Help menu with version + docs pointer — a menu-bar entry showing
      the running build version (so a handoff bug report pins an exact
      build) and a pointer at README/`docs/` (PR #60), plus a clickable
      **Project on GitHub** link back to the public repo (PR #65).
- [x] Unified copyable error display — every app-generated error is shown
      as a localized message plus its original English, both selectable
      with a Copy button, so a handoff user can paste the English into an
      AI/search while reading their own language ([ADR-0039](decisions.md),
      PR #70). SQL/provider error bodies stay verbatim.
- [x] In-app update check — a best-effort startup GET to the GitHub
      Releases API compares the latest published tag against the running
      version and, only when newer, shows an **Update available** notice in
      the Help menu with the release notes and a download link. Updating is
      manual; the check is silent on failure and opt-out via
      `DBBOARD_NO_UPDATE_CHECK` ([ADR-0040](decisions.md), PR #71).
      In-use follow-ups (PR #86): the Help menu now stays open while its
      update link and **変更点** changelog toggle are clicked (egui menus
      default to close-on-any-click), and the release notes render as
      Markdown via `egui_commonmark` instead of literal `**source**`
      ([ADR-0043](decisions.md); this raised the workspace MSRV to 1.92).
- [x] Auto-run table right-click quick-SQL — the starter query now
      executes on pick, not just drops into the editor (still read-only, still
      subject to the auto-`LIMIT` guard) (issue 0012, PR #76).
- [x] Inline cell editing with explicit Save (HeidiSQL-style) — double-click
      a cell to edit, blur stages it (theme-aware dirty tint, not yet
      written), a Save row below the grid commits every staged edit via
      primary-key `UPDATE`, serialized one at a time through the existing
      SQL-string query path, then re-browses to show engine-normalized
      values. Editable only for single-table browse results with a resolved
      primary key; arbitrary SQL, views and joins stay read-only. The app's
      first write path ([ADR-0042](decisions.md), issue 0013, PR #79).
      In-use follow-ups (PR #82): every cell is now a full click target so
      empty/NULL cells can be re-edited and right-clicked, the Save row is
      pinned to a bottom panel so it can't scroll off screen, and a hover
      hint teaches double-click-to-edit / right-click-for-NULL.
- [x] Light / Dark / Auto theme — a theme switch with an Auto mode that
      follows the OS setting and persists the choice (issue 0014, PR #77).
      In-use follow-up (PR #82): the Windows title bar now follows the theme
      too via `ViewportCommand::SetTheme`, so Dark no longer leaves a light
      title bar (Auto hands the bar back to the OS).
- [x] Official logo — formalised the hand-authored, original app icon
      (ADR-0032) as the project logo: canonical asset, DESIGN.md +
      README usage, kept-source master (issue 0015, PR #78).
- [x] Branded design system — a central `dbboard-ui::theme` module replaces
      stock egui styling: one indigo-tinted palette registered for both Light
      and Dark (Auto swaps for free), spacing/radius tokens, and a semantic
      colour axis (`danger`/`warning`/`success`) so no call site hard-codes a
      theme-blind colour ([ADR-0056](decisions.md)). Applied at the component
      level: a filled accent **Run** primary button, a header strip below the
      menu bar (active-connection pill + inline Auto | Light | Dark toggle), a
      sidebar table-count badge, and a `×1/×1K/×1M` unit editor for the backup
      warn threshold ([ADR-0057](decisions.md), PR #123). Font bundling (Inter +
      JetBrains Mono) stays a deferred Phase 2 fast-follow.
- [x] Local table/column annotations — an editable **Note** column in the
      Structure tab, stored per-user in `annotations.toml` (keyed on the
      stable connection id, so a rename keeps the notes) and written through
      `secure_fs`. Nothing is written to any database, so it works on
      read-only connections and every adapter uniformly. Deliberately does
      *not* surface Postgres `pg_description` (its own ADR) or ride the
      `.dbbx` secret bundle ([ADR-0045](decisions.md), PR #90). Follow-up
      render refactor tracked in issue 0016.
- [x] Read-only MCP server (`dbboard-mcp`) — dbboard now doubles as a
      headless [MCP](https://modelcontextprotocol.io) server that hands its
      already-configured databases to an external AI agent (Claude Desktop /
      Claude Code) over stdio as a small **read-only** tool surface. Seven
      read-only tools (`list_connections`, `list_tables`, `describe_table`,
      `search_schema`, `list_relationships`, `run_read_query`,
      `get_annotations`) — the surface opened at five and grew by
      `search_schema` ([ADR-0053](decisions.md), PR #118) then
      `list_relationships` ([ADR-0054](decisions.md), PR #120) — reusing the
      exact `connections.toml` + OS-keychain machinery as the GUI. Secrets never
      cross the wire (only `{id,name,kind}` is serialized); read-only is
      **engine-enforced** (`BEGIN TRANSACTION READ ONLY` / `PRAGMA
      query_only` / D1 AST classification), not string-matched; result sets
      clamp to 1000 rows; stdout is reserved for JSON-RPC and all logs go to
      stderr. The v0.3.0 headline feature ([ADR-0046](decisions.md), extended
      by [ADR-0053](decisions.md) and [ADR-0054](decisions.md);
      `crates/dbboard-mcp/`). This closes dbboard's AI story in both
      directions: AI *client* (Phase 4) and AI *server* (here).
- [x] Multi-column result sort — click a column header to sort it
      (ascending → descending → off), Ctrl/Shift-click to add a secondary
      then tertiary key (capped at three); headers show a ▲/▼ arrow and, when
      more than one column sorts, a 1-based level number. The ordering lives in
      `dbboard-core::sort` (out of the UI event handlers) and sorts by a
      permutation of row indices rather than moving rows, so selection and
      inline-edit row/PK mappings stay valid; a fresh result resets the sort
      ([ADR-0048](decisions.md), PR #106).
- [x] Logical backup (dump) — a **Backup…** toolbar button dumps the whole
      connection to a single `.sql` file: an in-process worker task walks every
      table (SQLite for Turso/D1, full schema reconstruction for the Postgres
      family incl. Neon/Supabase/Aurora DSQL), streaming `INSERT` batches so a
      large DB never buffers in memory. A preflight row count warns before a
      dump crosses the warn threshold (500k rows by default) so a
      giant DB isn't started blindly, a live progress window shows table/row
      counters + a percent bar and can **Cancel** mid-dump (the file keeps the
      partial dump), and the completion summary surfaces any skipped/truncated
      tables. The read side ships as restore below ([ADR-0049](decisions.md)).
- [x] Configurable backup warn threshold — the 500k dump warn limit is now a
      persisted, user-editable setting under the **Backup** menu (stored in
      `ui-settings.toml`, remembered across restarts) instead of a hard-coded
      constant ([ADR-0050](decisions.md), PR #110). Editing follow-up
      (PR #123): a `×1/×1K/×1M` unit selector so a round 500k reads "500 ×1K"
      instead of scrubbing a raw six-digit `DragValue` ([ADR-0057](decisions.md)).
- [x] Logical restore (import) — a **Restore…** toolbar button plays a `.sql`
      file back into the active connection: a two-layer core pipeline (lexical
      `split_statements` + sqlparser `classify_script`) accepts foreign
      `pg_dump` / `sqlite3 .dump` scripts too, and runs whole-script against an
      engine of the matching family (atomic transaction on Turso/Postgres,
      per-statement on Aurora DSQL and D1). Restore targets **empty** databases
      — a populated target raises a strong-confirm modal rather than merging or
      diffing — and a live progress window can **Cancel** mid-run, with a
      completion summary of applied schema/data statements and failures
      ([ADR-0051](decisions.md), PR #112).
- [x] Export results — CSV / TSV, both to the clipboard and to a file via
      the native save dialog ([ADR-0035](decisions.md)). JSON is not a
      supported export format; it is tracked below rather than left
      implied by this line.
- [x] Export results as JSON — the save dialog's third format, next to
      the CSV and TSV of [ADR-0035](decisions.md). It exists because the
      delimited exports flatten every cell to a string: JSON keeps NULL as
      null, numbers as numbers, and a document as a document
      ([ADR-0146](decisions.md), issue 0031). A repeated column name is
      numbered rather than dropped, `$blob` stays tagged because JSON
      cannot express bytes, and there is no BOM — parsers reject it where
      Excel needs it. The save confirmation now also says when the file
      holds one page rather than the whole result, which corrects the same
      silence in the CSV path.
- [x] Saved queries — statements the operator deliberately kept, in
      `saved-queries.toml` beside `connections.toml` and
      `annotations.toml` ([ADR-0147](decisions.md), issue 0032). Not in
      the webview's storage where the run history lives: the history is
      disposable by design, and "clear site data" empties it, no backup
      sees it, and it does not follow the operator to another machine.
      Scoped and anchored to a connection id, so renaming a connection
      keeps its queries; overwriting one takes an explicit confirmation.
      Deliberately not an MCP tool — an agent can already run any
      statement, so listing these would add no capability, only the
      operator's private notes in its context.
- [x] Schema diff between two connections — pick two connections of the
      same engine on the **Compare** tab and read what their schemas
      disagree about: tables, columns, types, nullability, defaults and
      primary keys ([ADR-0148](decisions.md), [ADR-0149](decisions.md),
      issue 0034). Nothing is normalised — types are compared exactly as
      each engine spells them, because the one mistake a diff must not
      make is calling two things the same. Cross-engine pairs are refused
      before either side is dialled. While a comparison is up the sidebar
      marks every table the report mentions and clicking one jumps to it,
      but never filters the report or replaces it: what you are reading
      does not change under you.
- [ ] Performance: cold-start under 1s on a modern laptop

## Packaging & Distribution

- [x] Windows internal distribution — hardened release exe (console
      suppressed, embedded icon + version metadata, statically-linked
      MSVC CRT so no VC++ Redistributable is needed) plus cargo-wix MSI
      installer sources ([ADR-0032](decisions.md), PR #52). Building the
      MSI is a maintainer step (`cargo wix`); the plain exe needs no
      extra tooling. In-use follow-up (PR #105): the MSI now installs a
      **Start Menu** entry and a **Desktop** shortcut (non-advertised
      `Shortcut` + per-user HKCU `RegistryValue` key-path + `RemoveFolder`),
      both co-located in the Binaries feature to keep WiX ICE69 a benign
      warning; uninstall removes them and the Start Menu folder.
- [x] Collector setup pack — `docs/collector-setup/` ships a
      secret-free `connections.template.toml` (D1 / aurora-dsql-iam /
      supabase) plus a Windows `cmdkey` quickstart, so the
      data-collection operator can seed the OS keychain and launch
      without a secret ever touching a tracked file. A guard test
      (`crates/dbboard-config/tests/collector_template.rs`) parses the
      shipped template through the production schema so drift fails
      `cargo test`, not the operator's launch (PR #63).
- [x] Encrypted connection bundle export/import — a passphrase-encrypted
      `.dbbx` file (`age` scrypt + ChaCha20-Poly1305) that carries all
      connections **and** their resolved secrets, collapsing the collector
      handoff from "template + three hand-seeded secrets" to one file plus
      an out-of-band passphrase ([ADR-0038](decisions.md), PR #68). Import
      is skip-and-report on id- and ref-collision; export/import zeroize the
      plaintext and passphrase.
- [x] Internal test-distribution guides — a maintainer runbook
      (`docs/maintainer/internal-distribution.md`: build, sanity-check,
      optional `.dbbx` export, delivery over two channels, do-not-commit
      hygiene) plus a tester onboarding guide (`docs/internal-testing.md`),
      and `.gitignore` rules that keep `*.dbbx` / `/dist/` /
      `connections.toml` out of the public repo (PR #72).
- [x] PII / secret leak scanning — `scripts/pii-scan.sh` blocks real store
      names, credentials, and maintainer PII from entering the public repo on
      every commit (pre-commit), every commit message (commit-msg), and daily
      in CI (`pii-scan.yml`). Two severities: a never-committed denylist
      (`.pii-denylist` local / `PII_DENYLIST` CI secret) plus private-key/AWS
      shapes BLOCK; the false-positive-prone shapes (passworded URL, personal
      email, home path) are advisory-only. Matches are redacted so a public log
      never echoes a hidden string. The preventive companion to the one-time
      history rewrite (`docs/maintainer/history-sanitize-runbook.md`), which
      remains the human's pending destructive ball ([ADR-0055](decisions.md),
      PR #122).
- [x] Build & hand off the collector release exe from develop — the
      ADR-0038-inclusive `dbboard.exe` was rebuilt and physically handed
      off to the data-collection operator (2026-07-16).
- [x] Release CI (build + checksums on a tagged push) — a `v*.*.*` tag push
      builds Windows (exe + MSI) and macOS (`.dmg`) on native runners and
      publishes them to the matching GitHub Release with a combined
      `SHA256SUMS.txt`; `workflow_dispatch` runs the same build as a
      non-publishing smoke test ([ADR-0044](decisions.md), PR #88). **Proven
      green** by the v0.3.0 release (2026-07-22): the first live tag push
      surfaced two macOS `cargo-bundle` quirks (no `--package` selector; can't
      read a workspace-inherited `version.workspace = true` — fixed by
      inlining the resolved version for the bundle step, PR #100) and one
      operational gotcha — `gh release upload` only *attaches* to an existing
      release, so the release object must be created before the publish job
      runs (it did for v0.1.0/v0.2.0 by hand). That last one is **fixed**: the
      publish job now views-or-creates the release with `--generate-notes`
      before uploading, so a tag push is self-sufficient.
- [x] macOS packaging — `[package.metadata.bundle]` lets `cargo bundle
      --release` produce `dbboard.app` on a Mac; the release CI wraps it in a
      compressed `.dmg` via `hdiutil` ([ADR-0044](decisions.md), PR #88).
      Sources are in-tree; the build + code-signing/notarization run on a Mac.
- [x] Download page on GitHub Pages — a single static page (`site/`) deployed
      by a first-party Pages workflow (`configure-pages` /
      `upload-pages-artifact` / `deploy-pages`) that links the latest release
      assets, shows the `SHA256SUMS.txt` verification steps, and warns about
      the unsigned-binary SmartScreen/Gatekeeper prompts. The in-app update
      notice's "download page" link now resolves to a real page
      ([ADR-0047](decisions.md), PR #104). The `.exe` is the primary (filled)
      button and the `.msi` the secondary (outline) — a deliberate two-tier
      layout, kept as-is.
- [x] Document cells open as a tree — a Firestore/MongoDB document keeps its
      one-line preview in the grid and expands in the read-only value dialog,
      with collapsed containers showing their size rather than disappearing
      ([ADR-0100](decisions.md), verification sheet 001 No.8).
- [x] Status bar — the last statement's elapsed time (measured nowhere else in
      the app) and the running version, plus a chip that brings back an update
      notice the user dismissed. Connection health and the row count are
      deliberately excluded as filler ([ADR-0101](decisions.md)).
- [x] ENUM columns edit as a dropdown of their declared members, sourced from
      the schema read the browse already performs; an unparseable declaration
      falls back to the text box rather than offering a half-read list
      ([ADR-0102](decisions.md)). MySQL only — Postgres reports the type name,
      not its labels.
- [x] `aurora-dsql-iam` is added and edited in the app, not by hand in
      `connections.toml` — the deployment that needs it has someone other than
      the maintainer rotating the AWS key pair ([ADR-0103](decisions.md)).
- [x] Selective export and overwriting import — the bundle takes an explicit
      list of connections, and import can replace an id it already holds
      instead of only skipping it. Skip stays the default; the keyring-ref
      collision refusal does not relax ([ADR-0105](decisions.md)).
- [x] `DBBOARD_CONFIG_DIR` — an override for the per-user config directory, so
      the app can be screenshotted and demoed without a real profile's hosts
      on screen. All five files move together ([ADR-0097](decisions.md)).
- [x] The mandatory verification commands run in CI, not only in a git hook —
      three jobs (cargo, frontend, site) gate every pull request, on Linux
      because the Windows libSQL teardown segfault (#131) would make a Windows
      job permanently red on green code.
- [ ] Code signing (Authenticode / Apple Developer ID + notarization) —
      removes the SmartScreen / Gatekeeper "unknown publisher" warnings on the
      unsigned artifacts. Needs paid certs + repo secrets; the release
      workflow already has commented `codesign` / `notarytool` / `stapler`
      placeholders (ADR-0044 §Future).
- [ ] Linux packaging (AppImage / `.deb`)

## Phase 6 — Document stores (MongoDB, Firestore) ✅ done (2026-08-11)

Committed, not stretch. Every adapter so far speaks SQL; these two do not, and
the direction is fixed in [ADR-0091](decisions.md): they implement the same
`DatabaseAdapter` trait with their own native JSON query text, and each brings
its own fail-closed read-only classifier rather than sharing the SQL one.

The order matters — the shared piece lands first so a regression in it is
attributable to one change:

- [x] **Nested `Value`** — a variant that can hold a document tree, tagged on
      the wire like `$blob` already is, with `docs/api-contract.md` updated
      before any adapter code exists (the `dbboard-web` sibling reads that
      contract and cannot be edited from this repo). Touches every adapter's
      row construction and the frontend's cell rendering.
- [x] **Firestore adapter** (`dbboard-firestore`) — the cheaper of the two on
      the safety side: the REST API splits `:runQuery` / `:batchGet` from
      `:commit`, so read-only is enforced by which endpoint the adapter is
      allowed to call, with no query string to classify.
- [x] **MongoDB adapter** (`dbboard-mongodb`) — `runCommand` accepts any verb,
      so it needs an explicit allowlist of read commands plus a rejection of
      the writing aggregation stages (`$out`, `$merge`), unit-tested against
      adversarial input to the same bar as `read_only.rs`, before it is exposed
      to the MCP server.
- [x] **Sampled schema** — `describe_table` over a collection reports the field
      union from a bounded sample, together with the sample size and per-field
      frequency, rendered so it is visibly an inference and not a declared
      schema.

PlanetScale, the other half of the old stretch bullet, needs no new adapter —
it is MySQL-compatible and already reachable through `dbboard-mysql`.

## Performance — startup time and everyday responsiveness

Requested 2026-08-19. Not assigned to a version (see *Releases are not
planned here*); it ships in pieces, each one released when it lands.

This is about **dbboard's own speed**, not about analysing the user's
queries — the latter is "Query performance analysis tools" under Phase 7+
and is a separate thing.

**Nothing here is measured yet, and no work starts before it is.** Every
item below is a suspicion, and acting on a suspicion is how you spend a week
optimising something that was never the cost.

- [ ] **Establish the numbers first.** Cold start and warm start to a usable
      window; time to first paint; time from picking a connection to the
      schema tree being populated; time from Run to first row on screen. On
      the maintainer's machine, against a real connection, not a synthetic
      one — the collector's three store databases are the workload that
      matters. **One of the four exists**
      ([startup-measurement.md](startup-measurement.md)): relaunch to a window
      on screen, median 318 ms over nine samples, with two runs at 2× and 3×
      that. The rest need the app to report its own first paint, and a real
      connection with the operator present to choose it — so the item stays
      unticked, because a quarter of a measurement is not one.
- [ ] **Startup.** Where the time actually goes between process start and an
      interactive window: Tauri shell, webview creation, the SvelteKit
      bundle, config and connection-list reads, and whether anything is
      dialled before the user asks for it.
- [ ] **Connecting and browsing.** Whether schema introspection is doing more
      round trips than it needs to, and whether the sidebar waits on all of
      them before showing any of them.
- [ ] **Large result sets.** The grid is virtualised
      ([ADR-0030](decisions.md)), so the suspicion is in what happens before
      it: decoding, allocation, and how much of a result is held at once.
- [ ] **Release-build profile.** Whether the shipped binary's profile is the
      one we would choose if asked, rather than the one we inherited.

Each finding lands as its own change with a `CHANGELOG` entry, so an
improvement reaches the maintainer's installed build as soon as it exists
rather than at the end of the initiative.

## Phase 7+ — Stretch

- Advanced schema visualisation
- Query performance analysis tools
- Plugin system for community extensions
- Agent-based AI workflows

## Out of Scope (for now)

- Mobile clients (the web repo's mobile-friendly UI covers this for now)
- Cloud sync of connections across machines
- Multi-user / sharing features
