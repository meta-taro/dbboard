# Changelog

All notable changes to **dbboard** are documented here. The format
follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the
project follows [SemVer](https://semver.org/spec/v2.0.0.html), where the
public API is the HTTP contract in
[`docs/api-contract.md`](docs/api-contract.md) (see
[ADR-0011](docs/decisions.md)).

## [Unreleased] — Datomic, read-only, with its history

### Added

- **Datomic connections, read-only, with their transaction history**
  (ADR-0199). Pick *Datomic* in the add-connection form and give the REST
  server's URL (`bin/rest`), its storage alias (`dev`) and a database, or
  none to list the alias's databases. There is no password, because the
  REST server has no login; the form says what that means. An attribute
  namespace is a table and an entity a row, with `:db/id` and the
  namespace's attributes as the columns. A query is Datalog in EDN,
  bounded as `{:query [:find …] :limit 100}`, and "Select top 100" writes
  one for you. Because a Datomic query can call any function on the
  server, Java included, every query is checked against a list of
  Datomic's built-in pure functions before it is sent, and only `GET`s are
  ever sent. The *Commits* tab shows the transactions, the entities two
  transactions apart, every version of one entity and the transaction that
  last touched it. The HTTP contract gains the adapter id `"datomic"`, and
  agents see the kind `datomic`. An agent can register one with
  `add_connection` too, because nothing about it is secret; a URL that
  carries a user and password is refused (ADR-0200).

## [0.34.0] — 2026-12-24 — History of MariaDB system-versioned tables

### Added

- **TerminusDB connections, read-only, with their commit history**
  (ADR-0197). Pick *TerminusDB* in the add-connection form and give the
  server URL, the team (`admin` when blank), a database or none to list
  the team's databases, the user and the password, which is kept in the OS
  keychain. A document class is a table and a document a row; a query is
  TerminusDB's own document query as JSON, and "Select top 100" writes one
  for you. WOQL is refused, because it can write, and the adapter has no
  code that could send a write at all. The *Commits* tab shows the log, the
  documents a commit added, changed or removed, every version of one
  document and who last changed it. Plain `http` is accepted only for this
  machine. The HTTP contract gains the adapter id `"terminusdb"`, and
  agents see the kind `terminusdb`.
- **A MariaDB connection with system-versioned tables gets the Commits
  tab** (ADR-0189). The adapter asks once at connect time whether the login
  can see a table created `WITH SYSTEM VERSIONING`, and when it can, reads
  that history through the same read-only views Dolt fills. MariaDB keeps
  versions, not commits, so each change is an instant: the log lists the
  times at which a row of a versioned table began or stopped being current,
  each with the tables that changed then, and a diff between two instants
  pairs the rows by primary key. A row's history and *Last changed by* work
  as they do for Dolt. A plain table on the same server shows the
  "keeps only its latest value" note. Explicit period columns are found
  through `information_schema.PERIODS` on MariaDB 11.4 and later; older
  servers are read with the implicit `row_start` / `row_end` names.
  Versioned tables are listed in the sidebar with the rest; MariaDB
  reports their type as `SYSTEM VERSIONED`, and the listing used to keep
  only `BASE TABLE`, so they could not be opened. A row is named by its
  primary key without the period's end column, which MariaDB adds to the
  key (ADR-0194).
- **XTDB is recognised over its PostgreSQL wire** (ADR-0193). Add an
  XTDB node as a PostgreSQL connection; the adapter asks the server at
  connect whether it is XTDB and, when it is, reads it the way XTDB
  allows. An agent can query it, including with `FOR SYSTEM_TIME` and
  `FOR VALID_TIME` clauses whose operands are literals; the structure view
  no longer shows errors for keys, indexes and DDL, which XTDB does not
  have; the database list is the one database a node serves; and the
  `_system_from`, `_system_to`, `_valid_from` and `_valid_to` columns are
  left out of the column list. Its system time fills the Commits tab: each
  instant at which a row of a table in `public` changed is one entry, and a
  diff between two instants pairs the rows by `_id`, and a row's history
  and *Last changed by* name the row by `_id` (ADR-0194). Editing cells in place
  stays off for XTDB, because it reports no affected rows and stores a
  quoted number as text. The connection keeps the id `postgres`, and there
  is no XTDB entry in the add-connection form.
- **Dolt has its own entry in the connection list** (ADR-0191). Pick
  *Dolt* in the add-connection form and fill in the server as for MySQL:
  same fields, port 3306, an optional SSH bastion, every database listed
  when *Database* is left blank. It is still the MySQL adapter underneath,
  so the SQL and the Commits tab are what a Dolt server added as MySQL
  already had, and such a connection keeps working unchanged. The HTTP
  contract gains the adapter id `"dolt"`, and agents see the kind `dolt`.
- **An agent can choose an option in a select box** with the `screen`
  tool's `type` action, by the option's name (`type` into "Kind" with
  `MySQL`). A select box opens a menu the operating system draws, which the
  agent's cursor cannot reach, so until now an agent could not fill in the
  add-connection form past its first two fields.
- An instant is shown whole in the Commits tab instead of being cut to
  seven characters, and an author or date the database does not record is
  left out of the line under each change.

### Fixed

- **The Commits and Review tabs follow an edit or a reconnect.** Whether a
  connection keeps history was asked once per connection id, so a
  connection that could not connect, then was repaired from its edit form
  or reconnected, showed no Commits tab until the app was restarted.
- **A connection whose stored secret is gone can be repaired from its edit
  form.** Saving with the password left blank keeps the stored one, and
  when nothing was stored the save failed with *no secret stored for
  reference*, so the one form that could fix the connection refused to.
  Now a missing secret means there is no password to keep, and the
  connection is saved as the form describes it.
- **A second profile no longer touches the first one's keychain item on
  macOS** (ADR-0190). Since v0.27.0 every secret lives in one keychain item,
  and a profile chosen with `DBBOARD_CONFIG_DIR` used that same item: saving
  a demo connection rewrote the item holding every real password, and
  looking up a secret the demo did not have fell back to the real
  profile's per-secret items, each with a keychain prompt. A named profile
  now keeps its secrets in an item of its own, derived from its directory,
  and does not look at, change or remove the default profile's.

## [0.33.0] — 2026-12-22 — Every database a login can read, on MongoDB and D1 too

### Added

- **A MongoDB connection can leave the database blank, and then lists every
  database the login can read.** The sidebar shows them as a tree, each
  listing its collections the first time it is opened, and clicking a
  collection points browsing and queries at its database. The server's own
  databases (`admin`, `local`, `config`) are left out, and a login without
  the cluster-wide `listDatabases` privilege still sees the databases it
  holds a privilege on. A login that can read only one database shows that
  one's collections directly, as before. A connection saved with a database,
  in the field or in the URI's path, looks exactly as it did (ADR-0187).
- **A Cloudflare D1 connection can leave the database id blank, and then
  lists every database in the account.** Each one opens by name the first
  time it is expanded; dbboard finds its id from the same list. The API token
  has to be allowed to read the account's D1 databases; a token limited to
  one database gets Cloudflare's refusal in the sidebar. An account with one
  database shows its tables directly, and a connection saved with an id looks
  exactly as it did (ADR-0188).

## [0.32.0] — 2026-12-18 — Usable from the keyboard, readable at any contrast

### Added

- **The result grid works from the keyboard.** Tab into it and the arrow
  keys move a cell cursor; Home, End, PageUp and PageDown jump, Enter or F2
  edits the cell (or shows its value when it cannot be edited), Space
  selects the row (Shift extends, Ctrl/Cmd toggles), and focus comes back to
  the same cell when the editor closes. Column headers are buttons, so a sort
  is a Tab and an Enter away, and the sorted column says so to a screen
  reader (ADR-0186).
- **Zoom.** Ctrl/Cmd with `+` and `−` scales the whole window.

### Changed

- **Every colour of text meets WCAG 2.2 AA in both themes.** Faint captions,
  the error, warning and success colours on light grounds, and white on the
  dark accent were below 4.5:1; each is now a shade deeper (or lighter, on
  dark) and a test computes every pair from the tokens. The download page's
  link blue moved the same way, and the page gained a visible focus ring and
  honours reduced motion.
- **Close buttons, cell editors, the table search and the note fields have
  accessible names.** A screen reader read the close buttons as the glyph
  on them.

## [0.31.0] — 2026-12-16 — A join or a grouped query offers an editable rewrite

### Added

- **A join or a grouped result offers a statement whose rows can be
  edited.** Under the read-only note, each table the query read gets a
  button: for a grouped query on one table, its rows behind the groups
  (`SELECT * FROM t WHERE …`, without the grouping); for a join, the rows of
  that table the join touched (`… WHERE key IN (SELECT t.key FROM <the same
  joins> …)`). Picking one puts the statement in the editor and runs it, so
  what runs is on screen and the original stays in History. Nothing runs
  until it is picked, and a table without a row key is not offered
  (ADR-0185).

### Fixed

- **The download page's checksum example names the installer that is
  actually published.** It still named a v0.17.0 file under a prefix no
  release has used since; it now reads `dbboard_<version>_x64-setup.exe`.
  A release is now refused while the README or the page names another
  version's installer, links an older release, shows a missing image, or
  was not updated for a release that adds something (ADR-0184).

## [0.30.0] — 2026-12-15 — A query that left out its key is still editable

### Added

- **A typed `SELECT` that leaves out the key is editable anyway.**
  `SELECT name, email FROM customers` used to stay read-only because no
  `WHERE` could name a row without `id`. dbboard now reads the key columns
  as well, keeps them out of the grid and out of what is copied or saved,
  and says above the grid that it did. Only a plain single-table `SELECT`
  qualifies; joins and grouped queries stay read-only (ADR-0183).

## [0.29.0] — 2026-12-14 — You can write from the editor, after confirming

### Added

- **You can write from the query editor.** A statement that changes
  something no longer stops at the read-only check: Run opens a
  confirmation that names the connection and database, shows the statement,
  and says whether it changes rows, changes the shape of the database, or
  cannot be undone. `DROP`, `TRUNCATE` and privilege changes, which agents
  can never run, need a box ticked as well. Batches and transaction control
  are still refused. Agents cannot press the confirmation (ADR-0182).

## [0.28.0] — 2026-12-11 — A query you typed is editable when its rows are one table's

### Added

- **The rows of a hand-written `SELECT` can be edited**, the way a table
  opened from the sidebar can, when each row on screen is one row of one
  table: a single table in `FROM`, no join, no `DISTINCT` / `GROUP BY` /
  `HAVING`, only plain columns or `*`, and every primary-key column among
  them. The statement is read with the SQL parser dbboard already uses for
  its read-only check, and anything it cannot prove stays read-only
  (ADR-0180).
- **A table without a primary key can be edited when a unique index keys
  it**: one over columns that cannot be `NULL`, with no `WHERE` clause and
  no expression. The narrowest such index is used, both for a table opened
  from the sidebar and for a hand-written `SELECT` over it (ADR-0181).

### Changed

- **A read-only result always says why** above the grid: which of the
  conditions above it missed, that the table has no primary key, or that
  dbboard could not check. Before, only a browsed table without a key said
  anything, and a refused double-click on any other result looked like a
  bug.
- **Index listings say whether each index is plain** — no expression part,
  no `WHERE` clause — so a schema read tells a usable key from an index that
  only looks like one (ADR-0181).

### Fixed

- **A MySQL table with an expression index no longer fails to list its
  indexes.** The expression part has no column name, and reading it as text
  stopped the whole listing, which also broke the schema comparison for that
  table. The part is now left out of the index's columns.

## [0.27.0] — 2026-12-09 — One keychain prompt per update on Mac

### Changed

- **On macOS, an update asks for the keychain once, not once per saved
  password.** dbboard is unsigned, so macOS treats every new version as a
  different app and forgets "Always allow". Until now each saved secret was
  its own keychain item, and a person with several connections answered one
  prompt per secret after every update. Every secret now goes in one item,
  so it is one prompt. Secrets saved by earlier versions move over the
  first time each one is read; that first launch still asks once per
  secret, and never again. The old items stay where they were, so going
  back to an older version still works. Windows and Linux are unchanged
  ([ADR-0179](docs/decisions.md)).

## [0.26.0] — 2026-11-30 — Every statement goes in one activity log

### Added

- **Every statement dbboard runs is written to `history.jsonl`**, whether a
  person ran it from the window or an agent ran it over MCP. Each line says
  which (`"via": "app"` or `"via": "mcp"`), along with the connection, the
  statement, how long it took, the row count and, when it failed, why. A
  write an agent was not allowed to make is recorded too, as refused. The
  file is plain JSON Lines in the config directory, so
  `jq 'select(.via == "mcp")' history.jsonl` answers "what did the agent
  run?". It holds the literal text of each statement, string literals
  included, and is created readable by your user only. Nothing had written
  this file since the egui client was retired (ADR-0178).

### Fixed

- **A Firestore or MongoDB connection no longer warns that its
  relationships are incomplete.** These databases have no foreign keys, but
  the structure view asked every collection for them anyway. Each refusal was
  counted as a table it could not read, so the view warned about every
  collection. An engine without foreign keys is no longer asked, and the
  view says nothing.

## [0.25.2] — 2026-11-24 — The agent's cursor leaves when it is done

### Fixed

- **The agent's cursor no longer stays on screen after it has finished.**
  Once an agent had pointed at anything, its arrow stayed in the window for
  good, so it sat in every screenshot the person took and read as the agent
  still working. A tab switch alone also drew the arrow in the top-left
  corner, because the overlay's own layout overrode its `hidden` state. The
  arrow now leaves together with its outline and message.

## [0.25.1] — 2026-11-20 — A failure offers what would fix it

### Fixed

- **A connection whose SSH key cannot be loaded now offers "Edit
  connection" instead of "Reconnect"** (#331). Reconnecting reads the same
  key file and fails the same way every time, so the banner used to offer
  the one button that could never work. It now opens that connection's edit
  form directly, and says which of three things is wrong: the file is not at
  that path, the key is a PuTTY `.ppk` (not read; export it in OpenSSH
  format), or the file is there but could not be read.
- **Umbrachyx 0.2.0's `plain` and `plain-async` tables are recognised as
  keeping no history.** 0.2.0 declares such tables with those two engine
  names, and dbboard only knew the earlier `latest`. A key in one of the
  new tables already showed "keeps only its latest value" for its history,
  because the server says so itself, but its blame came back empty, as if
  nobody had ever written it. Both now get the same answer as a `latest`
  table did.

## [0.25.0] — 2026-11-13 — You can see where the agent is pointing

### Added

- **An agent working the window gets its own cursor** (ADR-0177). The new
  MCP tool `screen` lets an agent point at, click, type into, switch to a
  tab, or say something. It names each target by the words on screen. You
  see a violet "Agent" arrow glide there, an outline around what it means,
  and its message in a yellow bubble, all inside dbboard. Your own mouse
  and keyboard are never touched, so you can keep working while it does.
  Approve, reject, save and delete are your buttons: an agent can point at
  them, but its click is refused.

### Security

- **The SSH tunnel moves to `russh` 0.65.** This clears RUSTSEC-2026-0492
  and -0495: client callbacks could run for channels the client never
  opened, and its agent server signed without asking for confirmation.
  dbboard uses neither path. A server may now present a host
  certificate. known_hosts pins keys, so the key inside the certificate is
  checked, as a bare host key always was.
- **`hickory-net` and `hickory-resolver` move to 0.26.3**, clearing ten
  advisories in DNSSEC validation (RUSTSEC-2026-0506 to -0509 and -0513 to
  -0520). dbboard reaches them only through the MongoDB driver's
  `mongodb+srv://` lookups. Only those two lock-file entries change.


## [0.24.0] — 2026-11-12 — A person approves what an agent wrote

### Added

- **A Review tab for Umbrachyx connections** (ADR-0176). Umbrachyx lets an
  agent write only to its own branch, and only a person can bring that
  branch into `main`. The Review tab lists the changes waiting: who wrote
  each one, why, when, and how many keys it touches in each table. Picking
  one shows exactly what that branch changed, even if `main` has moved on
  since. **Approve** and **Reject** each need a reason.
  - If the agent wrote more after you looked, the diff reloads and you are
    asked to look again.
  - If someone else decided first, or approving would conflict with
    `main`, the screen says so, and nothing is written.
  - Approval uses a person's approve token, saved as the connection's
    password. Agents cannot approve: the MCP server has no tool for it, and
    Umbrachyx refuses an agent's token anyway.

## [0.23.1] — 2026-11-11 — Agents sharing one PC never wait on each other in silence

### Fixed

- **One agent's slow call no longer silently holds up another**
  (ADR-0175). Several AI agents on one PC can use dbboard's MCP server at
  once, and three things could still make one of them wait with no
  explanation:
  - **A stalled connection no longer blocks the others.** If one
    connection was slow to answer its health check or to connect, for
    example behind an SSH bastion that went quiet, table lists and
    queries on the agent's other connections waited behind it.
  - **A busy window is reported at once.** When two agents drove the
    window together, one agent's command could overwrite the other's. The
    loser waited 30 seconds and was told the app was probably not
    running. It now hears at once that another agent is using the window.
  - **Cancelling a call stops it.** A call the agent cancelled kept
    running until it finished on its own. Now it stops and releases its
    connection.

### Security

- **`hickory-proto` moves from 0.26.1 to 0.26.3**, clearing
  RUSTSEC-2026-0487, -0488, -0489 and -0490: panics and an integer
  underflow on malformed DNS records. dbboard reaches it only through the
  MongoDB driver's DNS lookups for `mongodb+srv://` addresses. Only the
  lock file changes.


## [0.23.0] — 2026-11-10 — Every language is a whole translation

### Changed

- **Every language in the language menu is now a whole translation** (#181,
  ADR-0172). Korean, Simplified and Traditional Chinese, German, French,
  Spanish, Brazilian Portuguese, Russian and Italian carried 30 of the
  app's labels each and fell back to English for the rest, so picking one
  gave a window half in that language. All nine now translate every label,
  and a test fails the build when a key, or a placeholder in it, is
  missing from any of them. The translations are machine-made and reviewed
  against the Japanese one; corrections from native speakers are welcome.

### Fixed

- **The MCP server introduces itself by its own name.** Its handshake
  named the SDK it is built on ("rmcp 2.2.0") instead of `dbboard-mcp` and
  its version, so a client that shows who it is talking to showed the
  wrong program. The same change moves that SDK to 3.9, which clears two
  advisories in parts of it dbboard does not use (ADR-0174).
- **The SSH host-key hint shows the Windows path again.** It read
  ".sshknown_hosts" in English and Japanese: the backslash in
  `.ssh\known_hosts` was swallowed as an escape. A test now checks the path
  in every language.

## [0.22.2] — 2026-11-06 — The Windows installer brings the MCP server along

### Fixed

- **Upgrading dbboard on Windows upgrades its MCP server too** (ADR-0169).
  The installer now installs `dbboard-mcp.exe` at
  `%LOCALAPPDATA%\dbboard\dbboard-mcp.exe`, the path agents are already
  registered with, and replaces it on every upgrade, including the in-app
  one. Until now that copy was put there by hand and never updated, so an
  agent could go on talking to a server months older than the app. A server
  an agent has open is moved aside instead of failing the install; restart
  the agent to use the new one.

## [0.22.1] — 2026-11-05 — The update dialog names the whole release

### Fixed

- **The update dialog lists every entry again.** It shows the bolded title of
  each entry, and a title long enough to wrap onto a second line was left out:
  the v0.22.0 dialog named the key browser but not the Redis adapter or the
  SSH bastion. A wrapped title is now read whole.

## [0.22.0] — 2026-11-03 — Redis-compatible stores, read-only

### Added

- **Redis, Valkey, Amazon MemoryDB, Amazon ElastiCache and Upstash connect
  through one read-only adapter** (ADR-0166, ADR-0167). Each is its own entry
  in the connection form; they differ only in the label and the defaults. A
  query is one command line as `redis-cli` takes it (`HGETALL user:1`), and
  only reads from an allowlist of commands and arguments are sent: writes,
  scripts, blocking and pub/sub commands are refused first, and so is `KEYS`,
  which blocks the server. `SCAN` follows its cursor until it has `COUNT`
  keys and reports where to go on; in cluster mode it walks every primary.
  `HGETALL`, `SMEMBERS`, `LRANGE 0 -1` and the like check the collection's
  size first and refuse what would not fit in a result. The sidebar lists key
  prefixes (`user:*`), and *Select top* on one is a bounded `SCAN`. MemoryDB is always
  a cluster and always TLS. The MCP server's `run_read_query` takes the same
  command lines on a `redis` connection.
- **A key browser for Redis-compatible connections** (ADR-0166). Their
  Structure tab lists the keys under the picked prefix a page at a time, and
  shows the picked key's type, how long it has left, and its value laid out
  for its type: a string as text, a hash as field and value, a list numbered
  from zero, a set as members, a sorted set as member and score, and a stream
  newest first. Every read is one bounded page, so the browser never asks for
  a whole collection.
- **Redis, Valkey, MemoryDB and ElastiCache can be reached through an SSH
  bastion** (ADR-0166). The connection form shows the SSH section for them.
  One SSH session is opened, and every node the client connects to — the one
  in the URL, and in cluster mode each node the server names — gets its own
  forward. The URL is not rewritten, so a TLS connection still asks for the
  host its certificate names.

## [0.21.0] — 2026-11-02 — History you can read

### Added

- **A MySQL connection that turns out to be Dolt can read its history**
  (ADR-0165). The adapter asks the server for `dolt_version()` once when it
  connects, and when the answer comes back it reads the commit log, one
  row's past values, the rows that differ between two commits with the
  changed cells marked, and who last changed each row. `/capabilities` gains
  `has_history`, which is `true` only for such a connection. Every read runs
  in the same read-only transaction an agent's query does, and nothing
  commits, checks out or merges.
- **A Commits tab shows that history** (ADR-0165). It appears only on a
  connection that keeps history, and for one table at a time. *What changed*
  lists the commits and, for the one picked, the rows it added, modified or
  removed, each changed cell beside its old value. *Last changed by* shows
  the commit that last touched each row. Either opens the history of a
  single row: its value at every commit that changed it, newest first. A
  change is marked by a symbol and a word as well as a colour. The tab reads
  only; it offers no commit, checkout or merge. It works the same through an
  SSH bastion.

## [0.20.1] — 2026-11-02 — Edits go back where the rows came from

### Fixed

- **An edit is saved to the connection its rows were read from, and nowhere
  else.** Browsing a table on one connection and then selecting another left
  the first connection's rows on screen, still editable, and *Save changes*
  sent the `UPDATE` to the connection now selected. Its primary keys then
  matched whichever rows there had the same keys, so an edit made on staging
  data could land on production. Selecting another connection now clears the
  grid, and the grid stays read-only for rows from any connection other than
  the selected one. A query still running when the connection changes is
  dropped when it returns.
- **"Select top 100" reads the database the table is listed under.** Opened
  from the sidebar on a connection that shows several databases (new in
  0.20.0), a table was read from the database the *last hand-written query*
  ran in, not the one it sits under, so it failed as missing or showed a
  same-named table from elsewhere, and edits followed it there.
- **`SHA256SUMS.txt` verifies with `sha256sum -c` / `shasum -c` again on macOS
  and Linux.** The lines written on the Windows build machines ended in a
  carriage return, which the checker read as part of the file name, so every
  Windows entry failed with "No such file" even though its hash was right. The
  release now strips the carriage returns and checks its own list against the
  files before publishing. Releases up to 0.20.0 have correct hashes; strip the
  `\r` (`tr -d '\r'`) to verify them.

### Security

- **`rustls` moved to 0.23.46**, which fixes four advisories published
  together:
  [RUSTSEC-2026-0346](https://rustsec.org/advisories/RUSTSEC-2026-0346)
  (`Debug` output of client session values included TLS secrets),
  [RUSTSEC-2026-0347](https://rustsec.org/advisories/RUSTSEC-2026-0347)
  (data buffered for an ECH connection was sent to the outer server after ECH
  was rejected),
  [RUSTSEC-2026-0348](https://rustsec.org/advisories/RUSTSEC-2026-0348)
  (Brotli certificate decompression could allocate up to 1 GiB before the
  peer was authenticated) and
  [RUSTSEC-2026-0349](https://rustsec.org/advisories/RUSTSEC-2026-0349)
  (an unauthenticated ServerHello could steer later connections to the same
  host off post-quantum key exchange). This is the TLS under dbboard's own
  outbound connections, and the fix was a lockfile move.

  **The `rustls 0.22.4` that `libsql` pins is still in the tree**, and two of
  the four, 0346 and 0349, name it too. That line has no patched release, and
  `libsql` 0.10.0 still requires the same `hyper-rustls 0.25`, so moving
  `libsql` up would not clear them. Neither is reachable there: the first
  needs a custom session store, which `libsql` does not install, and the
  second needs a post-quantum group to be downgraded from, which 0.22 never
  offers. Both are recorded in `deny.toml` with those reasons.

- **Root certificates and certificate checking moved past the distrusted
  emSign intermediates.** The private keys of those intermediates are now
  public. `rustls-webpki` 0.103.16 rejects paths through them
  ([RUSTSEC-2026-0382](https://rustsec.org/advisories/RUSTSEC-2026-0382)).
  `webpki-roots` and `webpki-root-certs` 1.0.11 no longer bundle trust that
  admits them
  ([RUSTSEC-2026-0381](https://rustsec.org/advisories/RUSTSEC-2026-0381),
  [RUSTSEC-2026-0383](https://rustsec.org/advisories/RUSTSEC-2026-0383)).
  The `rustls-webpki` 0.102 copy that `libsql` pins is again the exception.
  It has no patched release, and a Turso connection does go through it. An
  attack would still need a position on the network path as well as one of
  the leaked keys. It is recorded in `deny.toml` until `libsql` moves.
- **`tokio` 1.54.1, `crypto-bigint` 0.7.10 and `ctutils` 0.4.6**, which fix
  an I/O-safety soundness bug in `AsyncFd`
  ([RUSTSEC-2026-0386](https://rustsec.org/advisories/RUSTSEC-2026-0386)) and
  timing leaks in operations meant to be constant-time
  ([RUSTSEC-2026-0387](https://rustsec.org/advisories/RUSTSEC-2026-0387),
  [RUSTSEC-2026-0385](https://rustsec.org/advisories/RUSTSEC-2026-0385)).
- **Not moved, with the reason recorded in `deny.toml`:**
  - `zip` 4, used by the auto-updater
    ([RUSTSEC-2026-0367](https://rustsec.org/advisories/RUSTSEC-2026-0367),
    [0368](https://rustsec.org/advisories/RUSTSEC-2026-0368),
    [0369](https://rustsec.org/advisories/RUSTSEC-2026-0369)). The updater
    only unpacks a zip on Windows, and only after the release signature has
    been checked. dbboard's updates are `.exe` installers, never zips. The
    fix is in `zip` 9, which the updater does not accept yet.
  - `zvariant`, `zvariant_derive` and `zbus_names`
    ([0370](https://rustsec.org/advisories/RUSTSEC-2026-0370),
    [0371](https://rustsec.org/advisories/RUSTSEC-2026-0371),
    [0372](https://rustsec.org/advisories/RUSTSEC-2026-0372)). These are
    unmaintained, not vulnerable: they were folded into `zbus` 6. They are
    reached only through the Linux window capture, whose latest release still
    uses `zbus` 5.
  - `basic-toml`
    ([0374](https://rustsec.org/advisories/RUSTSEC-2026-0374)). It is
    unmaintained and runs only at build time.

## [0.20.0] — 2026-10-07 — Every database the connection can see

### Added

- **Windows on ARM gets native builds.** Every release now carries
  `dbboard_<version>_arm64-setup.exe` and `dbboard-mcp-windows-aarch64.exe`
  alongside the x64 ones, built on an ARM64 machine rather than
  cross-compiled. The auto-updater serves ARM machines their own build, and
  the download page offers x64 and ARM64 as separate buttons.

- **A MySQL connection can leave the database blank, and then lists every
  database the account can read.** An account was never scoped to one
  database, but dbboard listed only the default one and the form insisted on
  a name. That hid a worse fact: without a name the list came back empty,
  with no error. The server's own databases (`mysql`, `information_schema`,
  `performance_schema`, `sys`) are left out. A connection that names a
  database behaves exactly as before.
- **The sidebar shows tables as a tree, grouped by database or schema.** A
  connection that only ever had one database or schema still gets the flat
  list it had. Groups start open and fold on a click. Postgres connections
  with several schemas now show each schema as a group instead of a
  `schema.table` prefix on every row.
- **Adapters can list the databases a connection can reach**, and
  `/capabilities` gains `has_list_databases`. MySQL lists every database the
  account can see, including ones with no tables yet. Postgres, Neon and
  Supabase list the databases this login may connect to. The desktop app
  can ask already; the tree uses it in a later step.
- **A Postgres, Neon or Supabase connection can leave the database blank, and
  then shows every database the login may open**, each one connecting the
  first time it is expanded. Inside a database, tables are grouped by schema
  as before. Clicking a table points browsing, queries, structure and edits
  at its database, and the query toolbar says where a query will run. A
  connection saved with a database looks exactly as it did. Inside a MySQL
  database node, tables are listed by name alone; the database is the schema
  there, so `shop.orders` under `shop` would say `shop` twice.

## [0.19.0] — 2026-10-04 — The measurement nobody has taken

### Added

- **About now shows how long a real connection made you wait.** *Tables
  listed* runs from choosing a connection until its table list is on screen,
  including opening the connection (SSH tunnel, IAM token). *Run to first row*
  runs from Run until the result grid has painted. Both stop at the paint, not
  at the reply, so they include what the status bar's timer leaves out. Each is
  labelled with the engine, and never the connection's name.

- **A cold start costs nothing you can see.** The first launch after a reboot
  took 522 ms from exec to paint; two warm launches straight afterwards took
  471 and 529 ms. The loading half — exec and the dynamic linker, the part a
  cold disk should slow down — went from 15-21 ms to 22 ms. Nearly all of the
  half-second is spent after the shell starts and before the webview paints.
  Details in [`docs/startup-measurement.md`](docs/startup-measurement.md).

### Fixed

- **The startup number could not see a cold start, which is the one thing it
  was reserved to measure.** The clock starts on the first line of the shell's
  `run()`, and by then the kernel has exec'd a 47 MB binary and the dynamic
  linker has paged it in — the exact work a warm launch skips. It showed: the
  first launch after a reboot reported 451 ms, and the very next launch
  reported 431 ms. A cold disk does not cost 20 ms.

  The reading now also carries the wall-clock instant the clock started, so a
  stopwatch that began before the process existed can subtract and recover the
  loading time. `scripts/measure-cold-start.sh` prints the three numbers: what
  a person waits, what *First paint* shows, and the difference between them.
  Nothing is written to disk unless that script asked for it.

  *About* is unchanged. *First paint* is still the right number for whether a
  change made painting slower; the cold start is a different question.

### Changed

- **The download page opens with the problem instead of the product name.**
  The largest line used to be "dbboard", which tells a first-time visitor
  nothing, and the line under it was a list of ten engines — a spec sheet, not
  a reason to keep reading. It now opens with the thing that brought them:
  *Turso, D1, Aurora DSQL — a different tool for every one of them.* The engine
  list is still there, one line down, where it answers "does it cover mine?"
  instead of asking the question.

  The download buttons moved up into that first screenful as a pair of plain
  buttons, rather than a section of cards further down. They stay *below* the
  screenshot rather than above it: these binaries are unsigned, and the page
  has always shown the app before asking anyone to click through a warning for
  it. The screenshot is cropped so both still fit without scrolling.

### Added

- **The download page recommends sshboard**, with its icon, and says what the
  two are for together. Plenty of systems are still released by hand — someone opens an
  SSH session, copies files up, then opens a client and runs the migration.
  There is no pipeline to hand an agent, and building one is its own project.
  sshboard covers the server half of that the way dbboard covers the database
  half: the agent and the person share one session, and what the agent runs
  appears where the person is already looking.

  The section is explicit that **neither is a way to leave an agent running
  unattended** — sshboard says so on its own page, and dbboard's write policy
  means it the same way. What gets automated is the work, not the watching.

- **A Japanese page**, at `/ja/`. English remains the source text; the two
  pages point at each other and English is the `x-default`. Tests keep them
  from drifting on the parts that must not differ — the sections, the
  screenshots, and the ids `app.js` fills — while leaving the prose free to
  read like its own language.

## [0.18.0] — 2026-09-17 — Going back, and the first number from inside

### Added

- **dbboard can now say when its window first showed something.** The one
  startup number this project had — a median of 318 ms — timed the window
  *existing*, which happens before the interface has drawn anything. That was
  not a gap in the method but its ceiling: from outside, a window either exists
  or it does not, and what the webview is doing inside it is invisible.

  So the app reports it instead. A clock starts on the first line of the
  shell's `run()`, the interface reports after the frame that actually put
  pixels on screen, and `startup_timing` answers both that figure and how long
  the process has been up.

  Two details that decide whether the number means anything. Reporting from
  `onMount` would fire while the screen is still blank — the DOM exists, the
  browser has not presented it — so the report waits for the frame after the
  paint. And a reload paints again: the first report is the launch and later
  ones are ignored, because keeping the latest would quietly turn a startup
  measurement into a reload measurement.

  The figure sits in **About dbboard**, under the version, as *First paint* —
  launch the app, open the dialog, read it. A dash means no figure yet, which
  is the honest answer; a zero would read as "it painted instantly".

  Nothing is written to disk, nothing leaves the machine, and a failure to
  report never stops the app from starting.

### Security

- **`rustls` moved to 0.23.45**, which carries the fix for
  [RUSTSEC-2026-0285](https://rustsec.org/advisories/RUSTSEC-2026-0285):
  TLS 1.3 handshake messages were accepted when they followed a key change
  inside the same record, where RFC 8446 requires the connection to be closed.

  The practical effect is narrow — the handshake transcript stays
  authenticated, so this cannot be used to alter or complete a handshake; a
  peer could merely send in plaintext what should have been encrypted without
  being rejected. It is the same bug as Go's CVE-2025-61730.

  This is the TLS under dbboard's own outbound connections, so it is worth
  having even at that severity, and the fix was a lockfile move.

  **The other `rustls` in the tree is not this.** `rustls 0.22.4` arrives via
  `libsql`'s `hyper-rustls 0.25` and the advisory marks everything below
  0.23.13 unaffected. It stays where it is, still the duplicate that collapses
  when libsql moves up.

### Added

- **Rolling back to an earlier version is a supported move now, and the
  download page will hand you one.** If a release does not work for you, the
  one that did is listed under *Previous versions* rather than buried in the
  Releases page.

  The reason this needed more than a list: an older build that meets a
  connection using a database engine added *after* it refuses **the whole**
  `connections.toml`, not just that one entry. Rolling back to escape a broken
  release could therefore land you on a build with no connections at all.

  So every build now copies `connections.toml` aside the first time it runs —
  as `connections.pre-<version>.toml`, before it has written anything. A copy
  taken at that moment is a file the previous version can certainly read,
  because it is the file that version wrote. Nothing is deleted and the copy
  is never overwritten on later runs.

  Your saved credentials are not involved either way: they live in the OS
  keychain and are found by the same name whichever version is running.

  Two things this deliberately does not do. It does not make older builds
  tolerant of newer connection kinds — that reader has already shipped, and no
  change here can reach it. And it does not yet snapshot saved queries or
  table notes; losing those does not leave the app without connections, so
  they wait.

## [0.17.0] — 2026-09-10 — The half that was deferred

### Added

- **An agent can now ask what dbboard is.** A new `about` tool on the MCP
  server answers in one call: what the product is for, which version of the
  server the agent is talking to, which database engines it speaks, and what
  each released version changed.

  It reaches nothing — no connection, no database, no file of yours. The
  answer is compiled into the build, which also means it describes the build
  that is answering rather than whatever happens to be on disk beside it.

  Ask it about a specific version and you get that version's changelog
  section; ask about one this build does not carry and you get told so, along
  with the versions it does.

- **The schema comparison now includes indexes.** An index one side has and
  the other does not, one over different columns, or one that is unique on
  only one side — all of it shows up beside the columns.

  The primary key's own index is left out on purpose. Every engine creates one
  and the primary key is already compared on its own; listing both would count
  one difference twice. A unique constraint's index *is* listed, because
  nothing else in the report would tell you it went missing.

  Indexes are matched by name, and the order of their columns is compared:
  an index on `(customer_id, created_at)` is not the same as one on
  `(created_at, customer_id)`, and the difference is usually the reason a
  query got slow.

  Postgres, Neon, Supabase, Aurora DSQL, MySQL, Turso and D1 compare indexes.
  Firestore and MongoDB do not, and the "no differences" message says which
  of the three scopes you got.

- **The schema comparison now includes foreign keys.** A key that one side has
  and the other does not, or that points at a different table or different
  columns, shows up beside the column differences.

  Keys are matched on the columns they sit on rather than on their names,
  because engines generate those names and the same migrations run twice can
  produce different ones — matching on the name would have reported every key
  as replaced when only the label moved. A name that differs is still
  reported, just as its own kind of difference, so "this is called something
  else" reads differently from "this points somewhere else".

  Postgres, Neon, Supabase, Aurora DSQL, MySQL, Turso and D1 compare foreign
  keys. Firestore and MongoDB do not have them in this sense, and the
  "no differences" message says which of the two you got. Indexes are still
  not compared.


## [0.16.1] — 2026-09-08 — What 0.16.0 showed on screen

### Fixed

- **The Saved button in the query editor looks like a button again.** It
  shipped in 0.16.0 with none of its styling — a bare browser button sitting
  next to the properly drawn History chip. The rules existed; they just lived
  in a neighbouring component, and the app's styling is per-component, so they
  never reached it.

- **The mark in the title bar is the app's own icon.** It had been a plain
  indigo square — a placeholder from the first mockup that outlived the
  mockup — sitting a few pixels from the real icon in the Dock and the task
  bar. Same artwork in both places now.


## [0.16.0] — 2026-09-08 — Everyday work

### Added

- **Two databases, side by side.** A new **Compare** tab answers the question
  you used to answer by squinting at two Structure tabs: pick another
  connection of the same engine, and dbboard lists what the two schemas
  disagree about — tables one side has and the other does not, columns that
  differ in type, nullability or default, and primary keys that do not match.
  Only what differs is listed; a database with three hundred tables and one
  difference gives you one line.

  It compares types exactly as each engine spells them. `VARCHAR(255)` and
  `varchar` are reported as different even where they may well mean the same
  thing, because the alternative is a tool that quietly decides two columns
  match and lets a real difference through. A second look costs you a moment;
  a missed difference costs you the migration.

  Two connections on different engines cannot be compared, and the app says so
  instead of trying: deciding whether Postgres `text` is MySQL
  `varchar(255)` is a question this does not answer.

  While a comparison is on screen, the sidebar marks every table it mentions,
  and clicking one jumps the report to it. It does not filter the report, and
  switching connection in the sidebar does not replace it — what you are
  reading stays where you left it.

  Indexes and constraints are not compared yet, and the "no differences"
  message says as much rather than implying more than it checked.

- **Queries you want to keep now have somewhere to live.** The editor has
  always remembered what you ran, but that list is disposable on purpose — it
  is capped, it de-duplicates, and there is a Clear button next to it. A query
  you spent an afternoon getting right is not that. Name it, and it stays:
  per connection, listed newest first, one click to put it back in the editor.

  They are kept in `saved-queries.toml`, next to your connections and table
  notes, rather than inside the app window's own storage. That distinction is
  invisible right up until it matters: browser-style storage is emptied by
  "clear site data", no backup of your settings includes it, and it does not
  come with you to a new machine. Renaming a connection keeps its queries, and
  saving over an existing name asks first.

- **Results save as JSON, not only as CSV.** The save dialog offers a third
  format, and the difference is not punctuation: the CSV and TSV exports have
  to flatten every cell to a string, because that is all a spreadsheet cell
  holds. An empty CSV field could always have been either an empty string or
  NULL, a document arrived as text that needed parsing a second time, and a
  blob arrived as the word `<blob>`. JSON keeps NULL as null, numbers as
  numbers, and a document as a document.

  Two details you would otherwise find out the hard way. A query selecting two
  columns of the same name — `SELECT a.id, b.id` — keeps both, the second as
  `id:2`, rather than one overwriting the other in a file that still parses.
  And the file carries no byte-order mark: the CSV export deliberately writes
  one so Excel opens it in the right encoding, and JSON parsers reject exactly
  that byte.

  Saving now also says what the file holds. An export has always written the
  rows on screen, which since paging arrived is routinely one page of several;
  the confirmation names the count instead of leaving a file that gets read
  later as the whole table. **That applies to the CSV export too**, which had
  been quiet about it.

- **A browsed table no longer ends at row 100.** Clicking a table has always
  shown its first rows and stopped; the bound was a truncation, never a first
  page. It is a page now — Previous and Next walk the whole table, one page at
  a time, and no page costs more than the first.

  Pages are keyed, not counted: each one resumes strictly after the previous
  page's last row rather than skipping a running total, so a row inserted
  while you read cannot make a row appear twice or vanish between pages.
  Nothing is held open between pages either, so a dropped connection or a
  window left overnight costs you the click, not the position.

  Two things it deliberately does not do. It does not tell you how many rows
  the table has: that answer costs a full scan per page and goes stale as soon
  as it is given, and "Count rows" on the table's right-click menu already
  answers it when you actually want it. And it does not touch SQL you typed —
  a statement you wrote is run as written, exactly as before.

  A table with **no primary key** still shows one page, and now says so
  instead of implying the table ended there. There is no stable order to
  resume from without a key, and the alternative — counting rows and skipping
  them — is the thing that quietly repeats and drops rows.

### Fixed

- **Updating in place from 0.14.0 or earlier leaves the old name on screen,
  and 0.15.0's notes said otherwise.** They claimed the Dock would show
  `dbboard` because the updated bundle says so inside. It does not: macOS
  names an application after its `.app` file and ignores a display name that
  disagrees with it, which is what stops any bundle from claiming to be any
  application. Measured on a real 0.14.0 → 0.15.0 update — re-registering with
  `lsregister` and restarting the Dock changes nothing, because it is not a
  cache.

  If yours still reads `dbboard-desktop`, it is the current version wearing
  the old label. Either rename it —
  `mv /Applications/dbboard-desktop.app /Applications/dbboard.app`, and the
  updater follows — or install from the `.dmg` again. Nothing is lost either
  way: connections and settings hang off the bundle identifier, which has not
  changed.

## [0.15.0] — 2026-09-03 — The app has its own name

### Changed

- **The application is called dbboard.** It was `dbboard-desktop` everywhere a
  person could see it — the Dock, the `.app`, the installer, the Start menu —
  because that is the cargo package's name, chosen so it could be told apart
  from `dbboard-core` and `dbboard-mcp`. None of that is the user's problem:
  there is one desktop client and it is dbboard. The `.dmg` and the Windows
  setup are now `dbboard_<version>_…`, and the download page recognises both
  spellings so older releases keep offering their builds.

  Two consequences worth knowing. A **Windows** install from v0.14.0 or
  earlier is not upgraded in place — the installer keys on the product name,
  so the new one lands beside it and the old entry needs uninstalling by hand.
  On **macOS** the in-app updater replaces the bundle where it stands, so an
  existing install shows the new name in the Dock while its folder is still
  `dbboard-desktop.app`; installing from the `.dmg` again tidies that.
  **No connection, setting or stored credential is affected** — those hang off
  the bundle identifier, which has not changed. See
  [ADR-0143](docs/decisions.md).

### Fixed

- **A bundle that will not open now says which check refused it.** `.dbbx`
  exists to be carried to another machine, and until now every structural
  failure arrived as the same four words — "bundle is corrupt or was not
  produced by dbboard". Three different things produce that: the bytes are not
  an age file, the key stanza will not unwrap, or the body fails its
  authentication tag. They call for three different next steps, so the error
  now carries the stage that refused the bundle and what `age` itself said.

- **A truncated bundle is no longer reported as an I/O error.** An interrupted
  copy is the most likely way a bundle gets damaged in real use, and `age`
  reports the short read as I/O. But decryption is handed a byte slice — there
  is no device that can fault — so "bundle I/O error: failed to fill whole
  buffer" was a diagnosis of something that cannot have happened, pointing the
  reader at their disk instead of at the copy. A bundle that stops early is
  now reported as corrupt at the stage it stopped.

### Changed

- **A finding from v0.14's baseline is withdrawn.** That release's notes said
  `annotations.toml` parses "six times slower than `connections.toml` for the
  same twenty connections". The two files are not the same document: the
  annotations fixture carries a note per table and per column on top of those
  connections, so it is 38,952 bytes against 2,092 — 18.6x the data parsed in
  6x the time, which makes it the faster of the two per byte. Measured
  directly, `toml` costs 21 ns/byte on one and 19.5 ns/byte on the other.
  Nothing was slow; the comparison was invalid. A test now asserts the two
  fixtures are *not* the same size, so the same wrong reading cannot be taken
  from the same two numbers again.

  The other two leads were checked as well. `truncate_rows` is a
  `Vec::truncate`, and its 570 µs is the cost of freeing 9,900 rows — which
  every adapter already avoids paying by capping at the source. `query_10k`
  splits into 143 ns per row and 37 ns per value, which is what the row
  representation costs rather than a mistake in it. So no optimisation ships
  against the current measurement points, and the effort moves to not building
  ten thousand rows for a grid that shows fifty. See
  [ADR-0142](docs/decisions.md).

## [0.14.0] — 2026-09-02 — Speed, measured

### Added

- **The speed the slot is named after now has numbers behind it.** There were
  no benchmarks in this workspace at all — no `benches/`, no criterion,
  nothing — while the README opened by calling dbboard "high-performance".
  `crates/dbboard-bench` measures the three areas `docs/roadmap.md` reserved
  this slot for and writes
  [`docs/performance-baseline.md`](docs/performance-baseline.md): the config
  work that happens before a window appears, opening a database and reading
  enough of it to show a table, and carrying a 10,000-row result to the
  frontend. Measurement first, on purpose — optimising before it means the
  next regression has nothing to be a regression against.

  The first run says the in-process work is not where the time goes. Every
  browse operation is single-digit microseconds; a full 10,000-row result
  serialises for the Tauri IPC boundary in under a millisecond, while pulling
  the same rows out of the driver costs 4.4 ms — so the JSON hop that looked
  like the obvious suspect is the cheaper half. Two things did stand out:
  `truncate_rows` spends 570 µs discarding 9,900 rows, over half what
  serialising all of them costs, and parsing `annotations.toml` runs six times
  slower than `connections.toml` for the same twenty connections.

  No number here is asserted by a test. A threshold on a timing fails on a busy
  runner rather than on a regression, and this project has already paid for one
  rare intermittent failure (ADR-0125). What is asserted is the *set* of
  measurement points, because deleting one otherwise looks exactly like the
  thing it measured getting faster. See
  [ADR-0141](docs/decisions.md).

- **An agent can pack connections for another machine, without ever holding
  the key.** Moving a set-up to a new laptop has been a bundle file since
  0.4.0, but making one is five steps by hand: pick the connections, pick a
  directory, invent a passphrase, save, and put the passphrase somewhere it
  survives the trip. `dbboard-mcp` gains `export_connections`, which does the
  first four. It seals only the connections you name — there is no form of it
  that exports everything — and answers with the file path, a count, and the
  **name of a credential-manager slot**. Not the passphrase: dbboard generates
  one, files it under `dbboard.export.<name>` on this machine, and wipes its
  copy. A tool result is plaintext in an agent's transcript, so a bundle and
  the key to it must not travel together.

  The switch is a directory, not a flag. Without an `[mcp_export]` table in
  `connections.toml` naming one, the call is refused permanently — and that
  table is in the connection store rather than in an environment variable
  because an agent usually owns the file its own MCP server is launched from,
  and a permission it can grant itself is not a permission. Choosing the
  directory *is* the grant, so there is no "on" left switched on after the
  laptop is provisioned. A directory that is not there is refused rather than
  created. The result reports how many entries carried a secret this machine
  cannot read, but not which ones, so a connection hidden behind an alias
  stays hidden. See [ADR-0140](docs/decisions.md).

### Fixed

- The setup instructions built a different machine than the one CI builds.
  ADR-0139 pinned the toolchain to an exact version because `clippy
  -D warnings` makes the lint set part of the build, but Requirements went on
  asking for "Rust stable (latest)" — and `rustup` reads
  `rust-toolchain.toml` regardless, so anyone following the README by hand
  installed a compiler nothing ever mentioned. The clone URL was still
  `<your-org>`, and the smoke test was `cargo test`, which on Windows tears
  down two in-memory libSQL databases at once and crashes after every
  assertion has passed; `scripts/cargo-test-serialised.sh` exists precisely
  to avoid that and is what the mandatory commands use. A fourth test in
  `toolchain_pin_drift.rs` now reads the pin and fails when the README does
  not name it.

## [0.13.0] — 2026-08-26 — Knowing what changed, and letting an agent tidy up

### Added

- **An agent can tidy the connection list.** The mark and the order that
  arrived in 0.12.0 were editable only by hand, one row at a time — which is
  the wrong shape of work for a person and the right shape for an agent, and
  the operator who most needs twenty connections sorted is the one who has
  twenty. `dbboard-mcp` gains `set_connection_mark` and `move_connection`,
  and `list_connections` now reports each entry's `position` alongside its
  `color` and `tag` so a sort is aimed at the list that exists rather than at
  one read a move ago. Neither tool is behind `mcp_write`: that switch is
  about the data in a database, and putting a sidebar colour behind it would
  mean granting production write access to have a list sorted. See
  [ADR-0136](docs/decisions.md).
- **The About dialog says what each version changed.** The version number was
  all it showed, and the only description a release ever gave came from the
  update dialog — once, at the moment the update was offered. Anyone who took
  an update without reading it, or who skipped a version because two arrived
  as one step, had no way back to the text. About now shows the notes for the
  version it is running, with every earlier version reachable from the same
  picker. They are read from the `CHANGELOG.md` the build was cut from, so
  there is no second list to keep current, and the file travels inside the
  binary rather than being fetched — the dialog works with no network and
  cannot describe a release you are not running. The notes are in English,
  and a line under them says so where the interface is not. See
  [ADR-0137](docs/decisions.md).

## [0.12.0] — 2026-08-25 — A connection list you can steer

### Added

- **The connection list keeps the order you put it in.** Entries were
  rendered in the order they happened to be added, so the ones opened every
  day sat wherever they had landed. A row is now moved by dragging its handle, or
  by focusing the handle and pressing `↑`/`↓`. The order is the order of
  `[[connections]]` in the file: no new key, older builds read it unchanged,
  and it travels inside a `.dbbx` bundle for free. The handle is disabled
  while a filter is hiding rows — "below the next visible row" is a different
  feature, and moving a connection past something the operator cannot see is
  a silent wrong answer. The drag is built on pointer events rather than the
  browser's own drag-and-drop, so the window keeps the OS-level drop that
  dropping a bundle onto it will need. See
  [ADR-0127](docs/decisions.md) and [ADR-0128](docs/decisions.md).
- **A connection can be found by typing instead of by scanning.** The
  manager's list had no way in but the eye, and the app's only search box
  filters tables and columns, one panel below. Name and id are matched, every
  typed word having to match, so a second word narrows. The kind is
  deliberately not matched: typing `my` to reach "my shop" would otherwise
  return every MySQL row, which is the opposite of narrowing. The id is
  matched because it is the one handle that can be pasted in from a log.
  Nothing is persisted — this is a way of finding one row, not a saved view.
- **A connection can be marked with a colour and a short tag.** "Which server
  am I about to run this against?" had only the connection's name to answer
  it, and names are chosen to be descriptive rather than distinguishable at a
  glance: a production store and the copy made to repair it read as the same
  thing when you are already looking at a result grid. The mark is two halves
  and both are required together — a colour from a fixed palette of eight,
  with a value in every theme, and a tag of at most twelve characters that
  the operator writes (`prod`, `本番`, `検証環境`). The tag is the half that
  carries the meaning: colour alone is lost by a colour-blind reader, by a
  greyscale screenshot pasted into an issue, and by a screen reader alike. A
  duplicate inherits neither half, because the mark exists to tell production
  from a copy of it. See [ADR-0126](docs/decisions.md).
- **A mark can be set from the list, and the colour now sits at the head of
  the row.** Marking was only reachable from the edit form, which also holds
  the DSN, the tunnel and the AI-agent permissions: recolouring six
  connections meant six whole-connection saves for a decision about nothing
  but appearance. Right-clicking a row in the sidebar now opens a swatch
  grid — one click paints the row, and the tag is typed beside it. The
  colour renders as a bar at the left edge rather than as a pill after the
  name, because down a list the left edge is the one column the eye can scan
  without reading; the bar holds its width on unmarked rows so that marking
  one does not shift its name sideways. A colour with no tag is accepted
  here, unlike in the form, since the bar sits on a row that already carries
  the connection's name. See [ADR-0130](docs/decisions.md).
- **The line between the connections and the tables can be moved.** It was
  fixed, and the connection list above it had no height of its own: three
  connections left a boundary sitting near the top of the sidebar, and twenty
  pushed the table list off the bottom of the window with no way to bring it
  back. The line is now dragged up and down, and double-clicking it hands the
  split back to the number of connections registered — which is what "back to
  where it belongs" means when the number of rows is not fixed. Until the line
  is dragged for the first time it keeps following that count on its own, so
  adding a connection makes room for itself. The connection list scrolls once
  it reaches its ceiling instead of growing without limit. Arrow keys move the
  line and `Home` resets it. See [ADR-0131](docs/decisions.md).

- **An AI agent can register a local database itself.** Setting up a SQLite
  file and then asking a person to retype its path into a dialog is two jobs
  where there is one. The MCP server gains `add_connection`, which writes the
  entry into `connections.toml` directly. Only the kinds that store *nothing*
  in the keychain can be registered this way — a SQLite/libSQL file on this
  machine, and the local Firestore emulator, which authenticates with a fixed
  token and so has no service account to save. Everything that needs a
  password, a token or a key is refused, and the refusal is in the tool's own
  description rather than in an error, so an agent learns it before sending
  the credential rather than after. The new connection is created read-only:
  agent writes stay off, and only a person can turn them on. See
  [ADR-0134](docs/decisions.md).

### Fixed

- **A half-typed connection is no longer thrown away by a stray click.**
  While the add or edit form was open, clicking anywhere outside the dialog
  closed it and discarded every field, and `Escape` did the same from the
  keyboard the fields were being typed on. On a small window — where the panel
  covers most of what is behind it — reaching past it to see the details being
  copied was the same gesture as deleting the work, so registration could not
  be completed at all. The backdrop now does nothing while any panel is open,
  and `Escape` steps back to the list only from a form that has not been typed
  into. Leaving is unchanged and still one deliberate click: the ✕ in the
  header, or Cancel in the form. Import, export, duplicate and repair are
  covered on the same terms. See [ADR-0132](docs/decisions.md).
- **The connection dialog can be moved off whatever it is covering.** It was
  fixed in the centre of the window with no way to reposition it, so on a
  laptop screen there was no way to read what was behind it. Drag its header
  to move it, double-click the header to put it back in the centre — the same
  gesture the sidebar divider already uses. It cannot be dragged out of reach:
  a strip stays on screen sideways, the header never passes the top or bottom
  edge, and shrinking the window pulls a moved dialog back into view. See
  [ADR-0132](docs/decisions.md).
- **The reorder handle no longer offers a drag it will refuse.** While a
  filter was hiding rows the handle correctly declined to move anything, but
  still brightened under the pointer and answered a press with a closed-fist
  cursor. Both were single-class CSS rules that outranked the disabled state.

- **A connection added outside a running dbboard is no longer erased by it.**
  The window read `connections.toml` once at startup and wrote the whole file
  back on every change, so an entry added by hand — or, now, by an agent —
  while dbboard was open disappeared at the next rename, with no error and no
  conflict. The duplicate-id guard had the same blind spot and let an id
  already taken on disk through. Every write now re-reads the file first. See
  [ADR-0133](docs/decisions.md).
- **An update that does not install now says so on the next launch.** On one
  laptop the 0.10.0 → 0.11.0 update downloaded, dbboard quit, and nothing came
  back; started again by hand it was 0.10.0 with no sign anything had been
  attempted, and the same update was offered again. The attempt is now written
  down before the installer is handed control, and read back at startup: if the
  running build is still the one being replaced, the notice says the last update
  did not finish and offers the download page to install by hand. It reports
  once, is read before the update check so it still appears with no network, and
  says nothing when the update did land. Why that install stalls is a separate
  question and is not answered here. See [ADR-0135](docs/decisions.md).

## [0.11.0] — 2026-08-24 — Connection repair and duplication

### Added

- **A connection can be duplicated.** The connection list gains a
  *Duplicate* action that copies an entry's settings and its saved
  secrets into a new connection with saved-secret slots of its own. Making
  a second connection to the same database no longer means editing
  `connections.toml` by hand — which was also the only way to end up with
  the broken state below. The copy starts with no AI-agent alias and with
  agent writes off.
- **A connection that reads another connection's saved secret can be
  repaired, and is now visible before an export.** Since 0.10.0 dbboard
  could tell that an entry's saved-secret slot had been minted for a
  different connection, but only said so while writing a bundle, and
  offered no way out except editing the file by hand again. The state now
  shows in the connection list, and a *Repair* action gives the entry a
  slot of its own. It asks for the secret rather than copying the other
  connection's: reading a credential that belongs to something else, and
  writing a second copy of it into the keychain without saying so, is the
  thing the import guard already refuses. The other connection keeps its
  slot and its secret untouched. See
  [ADR-0118](docs/decisions.md).

### Fixed

- **Verification no longer crashes on a green branch.** On Windows,
  tearing down two in-memory libSQL databases at the same instant takes the
  whole test binary with it, after every assertion has passed. The
  workaround ran the adapter crate's tests one at a time — but four other
  crates reach that adapter through their dependencies and inherit the same
  hazard, and none of them were covered. The set is now derived from the
  dependency graph and checked by a test, so a crate that starts using the
  adapter cannot quietly drop off it. See
  [ADR-0119](docs/decisions.md).
- **Editing a git hook now takes effect.** The hooks were documented as
  installing themselves on first `cargo test`; the dependency that did that
  was dropped from the workspace some time ago and the documentation was
  not. `sh scripts/install-hooks.sh` installs them, and a test fails when
  the installed copies have fallen behind the ones in the repository. This
  affects contributors only: CI runs the same checks either way
  ([ADR-0104](docs/decisions.md)).
- **Hovering a connection now shows its name, not its internal id.** The
  sidebar cuts a long connection name off with an ellipsis, and the tooltip
  that would have shown the rest was showing the generated id instead — the
  one piece of text about a connection that appears nowhere else and that
  nobody has ever needed. Both the sidebar row and the toolbar pill now name
  the connection and its kind.

### Security

- **The desktop webview now runs under a Content-Security-Policy.** It had
  none: every remote script, style and connection the webview could name
  was allowed. Nothing in the app walks that path today — there is no
  place where a database value, an AI response or an export is rendered as
  HTML — so this changes no behaviour. It is the guard being put in place
  before the feature that needs it, rather than after. Scripts are limited
  to the bundle's own, whose two inline blocks the build hashes; network
  access is limited to Tauri's IPC, since every driver, provider and the
  updater already run in Rust. See [ADR-0120](docs/decisions.md).

## [0.10.0] — 2026-08-20

One database that could not be reached, and four things the program knew
but did not say.

`turso` had always meant a file on disk. The adapter was built with
libSQL's remote transport switched off, so a hosted database was not
awkward to open — it could not be opened at all, and one production
database stayed invisible while its siblings were all reachable.
`turso-remote` closes that hole, and closes it as a second kind rather
than a second meaning for the first, so nothing migrates and no existing
connection changes.

The rest is the same fault in four places. An import refused an entry to
avoid overwriting a live credential and then described the refusal as
"already present", followed by a hint — re-import with overwrite on —
that could not possibly change the outcome. An export wrote a bundle that
would be refused on the next machine and said nothing about it, on the
one machine where the problem could still be fixed. An MCP server several
releases behind answered exactly like a current one, so a bug that had
already been fixed was reported again. An update offered itself without
any account of what it changed. And an export proposed the same file name
twice, quietly asking to overwrite what, for a backup, is the only copy
of the older state.

None of those was wrong behaviour. Each of them left the person in front
of it guessing, and this release stops that.

In the same spirit: reaching a hosted database means a TLS stack, and the
one libSQL pins carries two advisories with no fixed version available.
They are narrow, and each one is listed in `deny.toml` with the reason it
cannot be fixed today and what would clear it, rather than left to be
found later.

### Added

- **Turso Cloud is reachable** — a new `turso-remote` connection kind
  ([ADR-0111](docs/decisions.md)), closing
  [#191](https://github.com/meta-taro/dbboard/issues/191). `turso` has
  always meant a libSQL file on disk, and the adapter was built with
  libSQL's remote transport switched off, so a `libsql://` URL could not
  be opened at all. `turso-remote` takes the endpoint the Turso dashboard
  shows plus an auth token, and also reaches a self-hosted `sqld` over
  `https://`, `http://`, `wss://` or `ws://`. The token is stored in the
  OS credential store like every other secret, never written to
  `connections.toml`, and never sent back to the edit form — blank means
  keep. `turso` is untouched, and nothing migrates: no existing `turso`
  connection can hold a URL, because one could never have been opened.
- **Exports no longer propose the same file name twice** — the save
  dialog now offers `dbboard-connections-20260819-163045.dbbx`,
  `dbboard-result-<stamp>.csv` and `<connection>-dump-<stamp>.sql`.
  Exporting twice used to land on an "overwrite?" prompt over the
  previous export — which, for a backup, is the only copy of the older
  state. The stamp is local time and sorts chronologically, so a
  directory of exports reads as a history.
- **An export says so when a connection carries someone else's saved-secret
  slot** ([ADR-0113](docs/decisions.md)), closing
  [#194](https://github.com/meta-taro/dbboard/issues/194). Importing such
  a bundle elsewhere refuses those entries — that check has existed since
  ADR-0038 — but it only fires on a machine that happens to hold the
  connection being pointed at, and by then the file is already written and
  handed over. The same fault is visible at export from the entry alone,
  because a slot name is always built from its own connection's id and an
  id never changes. The export still writes the bundle: whoever is in this
  state is exactly who needs a backup of it. It now names the entry, the
  slot, and the connection the slot belongs to, on the machine where the
  problem can actually be fixed.
- **The MCP server says which build is answering** — `get_server_info`
  ([ADR-0116](docs/decisions.md)), and the same version now opens the
  handshake instructions. `dbboard-mcp` is a file someone copied into
  place and it never updates itself, so an installed copy can sit several
  releases behind the behaviour expected of it — a bug reported against
  the MySQL path had already been fixed a release earlier, and neither the
  agent nor the operator could tell. The version goes on two channels
  because neither alone is dependable: the instructions arrive without
  anyone asking but some clients drop them, and a tool result always
  arrives but only if something thinks to call it. It reports the build
  and nothing else — no config path, because on Windows that path holds
  the operator's OS username and a tool result is written to the calling
  agent's transcript in plain text.

### Changed

- **The update dialog says what changed** ([ADR-0115](docs/decisions.md)).
  It used to read "dbboard v0.9.0. See the release page for the full
  changelog." — true, and no help to someone deciding whether to restart
  now. It now shows this file's summary of the version being offered: the
  paragraph under the version heading, or the entry titles where a version
  has none. The dialog is the only moment anyone is asked to decide
  something about a release, and until now it was the one place in the
  project where "what changed?" was answered with a pointer.

### Fixed

- **A refused import is no longer reported as "already present"**
  ([ADR-0112](docs/decisions.md)). The import report had one list for
  everything it did not take, and three different conditions went into
  it: the id was listed twice in the file, the id already existed and
  overwrite was off, or the entry named a saved-secret slot belonging to
  a different connection. Only the middle one means "already present",
  and only the middle one is resolved by re-importing with overwrite on
  — so the last one, which is a deliberate refusal to overwrite a live
  credential, was described as a routine skip and followed by a hint
  that could not change the outcome. The three are now reported apart,
  and a refusal names both sides of the collision: which slot the entry
  wanted and which connection holds it. The check itself is unchanged;
  nothing is imported that was not imported before.

### Security

- **The dependency advisory check runs in CI**
  ([ADR-0117](docs/decisions.md)). `cargo deny check` has been configured
  in this repo for a long time and named in `CLAUDE.md` as part of the
  security posture, but no workflow ran it, so nobody found out it was
  red: 21 advisories and four license failures, surfaced only because a
  pre-release review ran it by hand. It is now a `deps` job on every push
  and pull request to `develop` and `main`.
- **`h2` moved to 0.4.17**, past the 0.4.16 that patches
  [RUSTSEC-2026-0258](https://rustsec.org/advisories/RUSTSEC-2026-0258).
- **Known exposure, stated rather than suppressed.** Turning on libSQL's
  remote transport (above) brings `hyper-rustls` 0.25 with it, and that
  pins `rustls-webpki` 0.102 and `h2` 0.3 — versions whose fixes landed
  on major lines they cannot reach. The rest of this project already
  resolves current copies of both. Every advisory that cannot be fixed
  today is listed individually in `deny.toml` with its own reason, and
  the reasons say which are unreachable here, which are reachable and
  narrow, and which clear as soon as libSQL moves up. Four of the six
  clear on that single bump.

## [0.9.0] — 2026-08-19

Seven MCP verbs, and what they are for. Checking a change by hand means
switching the language, typing the SQL, pressing Run, and then looking —
and only the last of those is a judgement. This release moves the other
three off the person's hands and leaves the looking where it belongs. The
one fix that is not documentation came out of exactly that: the query
toolbar had been frozen since some earlier release, and nobody had reported
it.

### Added

- **The UI language can be read and set over MCP** — `get_ui_locale` and
  `set_ui_locale` ([ADR-0107](docs/decisions.md)). The chosen language now
  lives in `ui-settings.toml` instead of only in the webview's
  `localStorage`, and a running window picks up a change within about a
  second without restarting. `get_ui_locale` returns the codes this build
  ships alongside the current one, so an agent has something to pick from;
  matching is exact, and `ja-JP` is refused where `ja` is accepted. They
  exist because verifying eleven locales means switching the language
  eleven times, and the switching — unlike the judging — is mechanical.

- **An agent can see the window it is being asked about** — `capture_window`
  ([ADR-0108](docs/decisions.md)) returns a PNG of the running dbboard
  window, so "did the language change?", "is the grid full of boxes?" and
  "is this error legible?" stop being assertions and become observations.
  It reads no database. The window is found by application name rather than
  title, because a terminal tab called "dbboard" enumerates with exactly
  that title and capturing it would look like a success. Being minimised or
  closed is reported as something only a human can fix, not as a retryable
  failure. The image is the operator's real screen, so the tool says on its
  own surface that it must not be pasted anywhere public without asking.

- **An agent can now work that window, not only watch it** —
  `set_editor_sql`, `run_query`, `open_ai_panel` and `open_ai_settings`
  ([ADR-0109](docs/decisions.md)) put SQL in the query editor, press Run,
  open the AI panel, and open the provider settings inside it. With `capture_window` they close the loop: the
  mechanical half of a UI check — set it up, perform it, photograph the
  result — no longer needs the person's hands, which is what had made the
  remaining CJK rendering checks expensive enough to skip. The instruction
  crosses through two files in the config directory, one written by each
  side, numbered so that "run it again" is a second run rather than a
  no-op, and answered when the window has *finished* rather than when it
  started — a tool that returned early would report the previous run's
  outcome as this one's. A command left behind by a session that ended is
  adopted at startup instead of obeyed. `run_query` is not a cheaper
  `run_read_query`: it runs whatever the editor holds, against the
  connection that window has selected, and leaves the rows on someone's
  screen. All four fail outright when dbboard is not running, and say so
  in those words, because an agent told "timed out" retries.
  `open_ai_settings` is refused for a second reason — the AI panel being
  shut — and that refusal is the useful half of it: there is no top-level
  route to the provider settings, so being told the verb has no owner is
  how the arrangement can be checked rather than taken on trust.

### Fixed

- **The query editor's toolbar stopped responding to anything once a
  connection was selected.** The history count stayed at `(0)` however many
  queries had run, the Run button kept whichever enabled state it had at
  startup, and a language change left that one strip of the window in the
  previous language while the rest of the app switched. One cause: reading
  the per-connection history cached its first disk read into reactive
  state, and Svelte forbids writing reactive state while a `$derived` is
  being evaluated — the resulting error killed the effect that renders the
  toolbar, freezing every binding in it at its last good value. Reading
  history is now a read.

- **The HTTP contract described a payload that stopped being accurate.**
  `docs/api-contract.md` is the public API for SemVer purposes
  ([ADR-0011](docs/decisions.md)), and `dbboard-web` implements against it,
  so being wrong there is worse than being silent. Three things had drifted:
  the `id` list named three adapters when nine ship (`mysql`, `neon`,
  `supabase`, `aurora-dsql`, `firestore`, `mongodb` were all missing),
  `has_foreign_keys` ([ADR-0054](docs/decisions.md)) had been serialized for
  months without appearing in the document, and the `GET /capabilities`
  example disagreed with the `Capabilities` section in the same file.
  Passages describing every flag as `false` "in Phase 2" were rewritten to
  say what is true now. Two tests
  (`crates/dbboard-connect/tests/api_contract_drift.rs`) read the document
  and fail when either set drifts again; the capability check derives its
  list from a serialized `Capabilities`, so a new flag is covered with no
  test edit.
- **The contract now says what a capability flag does and does not
  promise.** It previously read as though every `true` flag came with an
  HTTP endpoint defined in the same document. Several describe capabilities
  the desktop client reaches over Tauri IPC ([ADR-0089](docs/decisions.md)),
  and their endpoints are specified as they land — additively, so a client
  seeing a flag with no endpoint is looking at unfinished surface, not drift.

## [0.8.0] — 2026-08-14

The first release cut from *using* the previous one. No new adapter: every
change here is something that got in the way while running dbboard against
real databases.

### Added

- **A document cell opens as a tree** ([ADR-0100](docs/decisions.md)). A
  Firestore or MongoDB document arrived in the grid as one truncated line of
  JSON — every value present, none of them findable. The cell keeps that
  one-line preview and now opens as an indented, collapsible tree in the
  read-only value dialog. A collapsed container stays visible showing its size
  (`{3}`, `[2]`) rather than vanishing with its children, and those previews
  are digits rather than words so they read the same in all 11 locales.
  Copying still yields the document itself, now pretty-printed.
- **A status bar**, carrying the two things that were not already on screen
  ([ADR-0101](docs/decisions.md)): how long the last statement took, which the
  app measured nowhere, and the running version. Connection health and the row
  count are deliberately absent — both are already two centimetres away, and
  repeating them is the filler this was asked not to be. An available update
  now also survives dismissal: closing the notice used to discard it for the
  rest of the session, and a chip in the bar brings it back.
- **An ENUM column is edited by picking a member**
  ([ADR-0102](docs/decisions.md)). Inline editing gave every column the same
  text box, which turned a closed set of values into a spelling test whose
  failure surfaced only when the `UPDATE` came back rejected — or, on a lax
  server, after a truncated value had already landed. The members come from
  the schema read the browse already performs. A value outside the declared
  members is kept and selected rather than rewritten by the act of opening the
  editor; a declaration that cannot be parsed yields no list at all and the
  column stays free text, because an editor that can only write a wrong value
  is not a safer editor. MySQL only today, and `SET` keeps its text box.
- **`aurora-dsql-iam` connections are added and edited in the app**
  ([ADR-0103](docs/decisions.md)). The kind was config-file-only: the manager
  showed a disabled Edit button and the path to `connections.toml`. That is
  not an answer for the deployment this matters for, where the person who has
  to rotate an AWS key pair is not the maintainer. The keyring field name is
  pinned, so refs written by hand before this change keep resolving. Only the
  secret access key is masked — the access key id stays legible, because the
  operator has to see which pair they are rotating away from.
- **Export takes a selection; import can overwrite**
  ([ADR-0105](docs/decisions.md)). The bundle was all-or-nothing in both
  directions, which made the two ordinary jobs impossible: handing one
  connection to one person, and refreshing a connection someone already has
  after its credentials rotated. Export now takes an explicit list, and an
  empty one is refused rather than read as "all" — the two readings are
  opposites, and an empty bundle decrypts perfectly well and then imports
  nothing, which the recipient reads as a wrong passphrase. Import takes a
  mode, and skip stays the default: skip cannot lose a credential, overwrite
  can. The ADR-0038 keyring-collision refusal does not relax; it now tracks
  which connection owns each ref, so overwriting your own secret is allowed
  while a ref aimed at another connection's slot is still refused in both
  modes. Bundles stay readable by v0.7.0 — the file format did not change.
- **`DBBOARD_CONFIG_DIR`**, an override for the per-user config directory
  ([ADR-0097](docs/decisions.md)). Screenshotting the app meant screenshotting
  a real database host, and on Windows there was no workaround: `directories`
  reads the known-folder API rather than `%APPDATA%`, so redirecting that
  variable still opens the real profile. All five per-user files move together
  — a half-honoured override would put a demo profile's connections beside the
  real profile's query history.

### Fixed

- **A pasted leading space no longer breaks a connection**
  ([ADR-0099](docs/decisions.md)). One stray space in a base URL failed at
  request construction, so the app reported "builder error" while the form on
  screen showed correct values. Non-secret text is now trimmed on both add and
  edit; secrets stay verbatim, where a leading space may be part of the value.
  The Firestore adapter also trims and names an unusable base URL, so a
  connection already saved with stray whitespace works again without being
  re-entered.
- **The export dialog's connection list is legible again.** Every checkbox was
  being stretched to the full width of its field, which pushed each name to
  the right and wrapped it, leaving no two rows starting at the same edge.

### Changed

- **CI runs the mandatory verification commands**, rather than trusting that a
  git hook ran on the contributor's machine. Until now the only checks on a
  pull request were the PII scan and the tag-triggered release build, so a
  branch could prove it leaked no PII and nothing about whether it compiled.
  Three jobs now gate every pull request: `cargo fmt --check` / `clippy -D
  warnings` / `check` / `test` across the workspace, `svelte-check` and vitest
  from `apps/desktop`, and the download site's tests. They run on Linux —
  a Windows job would be permanently red on green code (#131), and a check
  nobody can trust trains people to merge past red.

## [0.7.0] — 2026-08-11

### Added

- **`dbboard-mongodb`**, the second non-SQL adapter
  ([ADR-0095](docs/decisions.md), [ADR-0096](docs/decisions.md), issue
  0020). `ping`, `list_tables`, `query` and `describe_table` against
  MongoDB through the official driver. The query text is a command document
  as JSON — `{"find": "users", "limit": 10}` — which is MongoDB's own native
  form, with no translation layer, and results come back as ordinary rows
  with nested documents in `Value::Json` cells. `describe_table` samples a
  collection and reports each field with the sample it was inferred from
  (`string (12/20 sampled)`), because a collection declares no schema.

  Unlike Firestore, read-only here cannot be structural: every MongoDB
  command travels the same `runCommand` path, so the guarantee is a
  classifier. It allowlists both the commands and, per command, their
  *options* — so `{"find": …, "insert": …}` is refused because `insert` is
  not a `find` option, rather than because someone remembered it writes. It
  walks the whole document for `$out` and `$merge` at any depth, refuses
  server-side JavaScript deliberately, and never quotes the caller's command
  back in a refusal. Verified end-to-end against MongoDB 8, including that a
  refused write leaves the collection untouched.
- **MongoDB is selectable in the desktop client** (issue 0020). The whole
  connection URI is one masked field rather than the five DSN boxes,
  because the password rides in its authority — it goes to the OS keychain
  like every other secret and is never read back. *Database* may be left
  blank when the URI's path already names one. The sidebar generates a
  bounded `{"find": …}` command instead of `SELECT * … LIMIT`, and keeps
  *Count rows*, which MongoDB answers through a command the read allowlist
  already permits.
- **MongoDB connections are usable from the MCP server** (issue 0020). The
  tool descriptions say that `mongodb` takes a command document rather than
  SQL, with an example, so an agent told only "SQL" does not send a
  `SELECT` and read the parse error as its own mistake.

### Changed

- **MongoDB connections refuse an SSH tunnel** ([ADR-0096](docs/decisions.md)).
  One URI may name several hosts and `mongodb+srv://` discovers a whole
  replica set from DNS, so rewriting a single host to a loopback forward
  leaves the driver failing over to members the tunnel never covered — it
  appears to work, then silently stops. Refusing at configuration time is
  the honest failure.

## [0.6.0] — 2026-08-10

The first database that is not a SQL database. A Cloud Firestore
collection is now listable, queryable and describable from the desktop
client and from the MCP server, and the row model grew a nested cell so a
document has somewhere to land.

### Added

- `Value::Json`, a cell variant carrying a nested document tree, encoded on
  the wire as `{ "$json": … }` ([ADR-0091](docs/decisions.md), issue 0018).
  The prerequisite for the Firestore and MongoDB adapters: a document is a
  tree, and the flat variants had nowhere to put one. The payload is opaque
  — a document containing a `"$blob"` key stays that document — and
  `{ "$json": null }` is a document holding JSON null, not a SQL `NULL`.
  Purely additive: no existing adapter emits it, and SQL `JSON`/`JSONB`
  columns still arrive as `Text`. Consumers of the HTTP contract must accept
  the tag; see the `$json` section of [`docs/api-contract.md`](docs/api-contract.md).
- **`dbboard-firestore`**, the first non-SQL adapter
  ([ADR-0093](docs/decisions.md), issue 0019). `ping`, `list_tables`,
  `query` and `describe_table` against Cloud Firestore over its REST API,
  with service-account or emulator credentials. The query text is a
  Firestore `StructuredQuery` in JSON — the same object Google's docs show,
  with no translation layer — and results come back as ordinary rows, with
  nested documents in the new `Value::Json` cells. `describe_table` samples
  a collection and reports each field with the sample it was inferred from
  (`string (12/20 sampled)`), so an inference never renders as a declared
  schema. Read-only is structural rather than parsed: the crate contains no
  code able to build a Firestore write URL. Verified end-to-end against the
  local Firestore emulator, through the same `connect_adapter` path the
  client and the MCP server use, and with the browse query asserted as the
  exact text the sidebar generates.
- **Cloud Firestore is selectable in the desktop client**
  ([ADR-0094](docs/decisions.md), issue 0019). It is the first connection
  whose credential is optional: leaving the service-account box blank and
  ticking *Connect to the local emulator* is a valid configuration, not an
  unfinished form, and the edit form reopens in whichever of the two states
  the connection is actually in. The service-account JSON is stored in the
  OS keychain like every other secret and is never read back. A blank
  *Database ID* means the project's `(default)` database. The sidebar
  generates a bounded `StructuredQuery` instead of `SELECT * … LIMIT`, and
  drops *Count rows*, which Firestore answers through an endpoint this
  adapter does not implement; a browsed collection is read-only in the grid.
  Configurable without the UI through `DBBOARD_FIRESTORE_PROJECT_ID` and
  friends.
- **Firestore connections are usable from the MCP server** (issue 0019). No
  new wiring — every tool already went through the adapter trait — but the
  tool descriptions now say which kinds exist and that `firestore` takes a
  `StructuredQuery` rather than SQL, with an example. An agent that is only
  told "SQL" sends a `SELECT`, gets a parse error, and reads it as its own
  mistake. `list_connections` now names every kind the server can return,
  guarded by a test against the source rather than a hand-kept list: that
  list had already gone stale twice.
### Fixed

- Documentation described a write policy the code does not have. `run_write`
  never accepted `DROP INDEX` or `COMMENT ON`, and `DROP` is permanently
  closed for *every* object including an index — the allowlist is
  `INSERT` / `UPDATE` / `DELETE` / `MERGE` plus `CREATE TABLE` / `VIEW` /
  `INDEX` / `SCHEMA` and `ALTER TABLE`, exactly as ADR-0087 decided. The
  README, `docs/connections.md` and the 0.5.0 entry below said otherwise;
  two tests now pin the behaviour so the wording cannot drift again.
- `crates/dbboard-mcp/README.md` documented handing the MCP server a whole
  connection through `DBBOARD_MYSQL_URL` and friends. Those variables belong
  to `dbboard-server`'s single-connection resolution path; the MCP server
  resolves a tool call's `connection_id` against `connections.toml` and the
  keychain and reads none of them. It honours `--config` / `DBBOARD_CONFIG`,
  which choose *which* store file, and that is now what the section says.
- `docs/compatibility.md` had no MySQL / MariaDB section at all, three
  releases after the adapter shipped (ADR-0068).

## [0.5.1] — 2026-08-06

A patch release with nothing in it but two bugs found by using the thing.
Both broke a real workflow rather than an edge case: a connection through
an SSH bastion would die and stay dead until the app was restarted, and
schema introspection failed against every MySQL 8 table — which also meant
the MCP tool `list_relationships` had been returning an empty result
instead of an error.

No contract change; [`docs/api-contract.md`](docs/api-contract.md) is
unchanged from 0.2.0.

### Fixed

- **A connection through an SSH bastion could die and stay dead until the
  app was restarted** ([ADR-0092](docs/decisions.md)). Every call after it
  failed with `expected to read 4 bytes, got 0 bytes at EOF`. The tunnel now
  sends SSH keepalives (russh sends none by default, so an idle session was
  simply reaped), and a cached connection that has been idle for 30 seconds
  is pinged before it is used again — a failed ping throws it away and dials
  a fresh one, which is what rebuilds the forward.

- MySQL schema introspection failed on every table against MySQL 8, with
  `type conversion failed: … Rust type alloc::string::String (as SQL type
  VARCHAR) is not compatible with SQL type BLOB`. Since 8.0 the
  `information_schema` views are served from the data dictionary, which
  declares `TABLE_NAME` as `VARBINARY` and `DATA_TYPE` as `BLOB`, so
  sqlx's type check rejected bytes that were perfectly good UTF-8. Metadata
  text is now read as bytes and validated here, the way query cells already
  were. This unbreaks `describe_table`, `table_ddl`, `foreign_keys` and —
  through them — the MCP tools `describe_table`, `search_schema` and
  `list_relationships`, the last of which had been failing *quietly*: it
  swallows a per-table introspection error, so it returned an empty set of
  relationships instead of an error.

### Added

- **A reconnect action**: a reload icon on the connection pill, and a
  Reconnect button in the error banner. The app now heals a dead connection
  on its own, so this is for recovering *now* rather than on the next call.

## [0.5.0] — 2026-08-05

Fifth tagged release, and the one that makes dbboard usable by something
other than a person. `dbboard-mcp` gains the ability to **write** behind
a per-connection gate and a fail-closed allowlist, an **alias** that
keeps real connection ids out of an agent's transcript, and — the part
that was silently missing — **a way to be obtained at all**: the MCP
server is now published as a release binary rather than existing only as
a `cargo build` invocation.

This release also **retires the egui client**. Tauri 2 + SvelteKit is
the only client from here. Installs of the egui build stay on v0.4.0,
which is still downloadable and still works; it has no updater, so
moving off it means downloading the app from the
[download page](https://meta-taro.github.io/dbboard/).

The HTTP contract in [`docs/api-contract.md`](docs/api-contract.md) is
unchanged from 0.2.0.

### Added

- `dbboard-mcp` can **write** — `run_write` runs `INSERT` / `UPDATE` /
  `DELETE` / `MERGE` and `CREATE TABLE` / `VIEW` / `INDEX` / `SCHEMA` /
  `ALTER TABLE`
  behind a three-tier policy (ADR-0087): the connection must be opted in
  with `mcp_write = true`, the statement must parse to something on the
  allowlist, and a permanently-closed list — `GRANT` / `REVOKE` / `DENY`,
  user and role DDL, `SET PASSWORD`, `TRUNCATE`, and `DROP` of anything
  at all — is refused whatever the flag says. Classification is on
  the AST and fails closed. Every existing connection stays read-only
  across the upgrade, because an absent flag means `false`.
- `dbboard-mcp` gained `dump_database`, so an agent can take a backup
  before it writes. It never overwrites an existing file.
- **`dbboard-mcp` is a downloadable binary** (ADR-0090). Releases now
  carry `dbboard-mcp-windows-x86_64.exe` and
  `dbboard-mcp-macos-universal` with checksums, from the same tag as the
  app. Until now the only way to get the MCP server was to build it, so
  the documented `claude mcp add dbboard -- /absolute/path/to/dbboard-mcp`
  named a file that could not exist without a Rust toolchain — an AI
  agent told to use it searched, found nothing installable, and gave up.
  The download page still offers only the desktop app; the MCP server is
  a separate download from the release page, and the setup docs now give
  a concrete install path and the exact `claude mcp add` line per OS.
- `dbboard-mcp` documents passing credentials as environment variables
  (`DBBOARD_*` in the agent's `env` block) for agents that operate under
  a rule against writing credentials to a file, and states plainly that
  TLS uses the OS trust store with no flag to pass behind a
  TLS-terminating corporate proxy (ADR-0034).
- Connections carry an `mcp_write` flag, settable in `connections.toml`
  or from the app (*Connections → Edit → AI agent access*). Editing a
  connection without touching the toggle keeps whatever is stored, so a
  rename cannot silently revoke the permission.
- Connections carry an optional `mcp_alias` — the name `dbboard-mcp`
  shows an AI agent **instead of** the connection's id *and* name
  (ADR-0088). Ids and names are whatever you typed, so on a real install
  they leak a host or a store into the agent's transcript and its
  provider's logs. With an alias set, that is the only string the agent
  sees, and the real id stops working as a handle — one learned from an
  older session cannot be handed back. Aliases must be unique across
  every alias and id. Absent by default and settable in the same place
  as the write gate; everything below the MCP boundary
  (`annotations.toml`, `DBBOARD_CONNECTION`, the connection list) keeps
  using the real id.

### Changed

- **The Tauri 2 + SvelteKit app is the only dbboard client** (ADR-0089).
  It reached parity at v0.4.0 and has since led the egui client — the
  connection form edits SSH tunnels, which egui never learned. Building
  every write surface twice was costing more than the second build
  returned.
- The download page picks builds by product name (`dbboard-desktop…`)
  rather than by file extension, so a release that still carries both
  clients' assets — v0.4.0 does — cannot offer the retired one. This
  supersedes #135, where the answer depended on the order the GitHub
  Releases API happened to return assets in.
- Every generated release page now opens with a link to the
  [download page](https://meta-taro.github.io/dbboard/). A release lists
  raw asset filenames; someone arriving from a search result should not
  have to work out which one is theirs.

### Removed

- The egui client: `crates/dbboard-ui`, `apps/dbboard`, and the
  `eframe` / `egui_extras` / `egui_commonmark` dependencies. Releases up
  to and including v0.4.0 still carry its binaries and keep working;
  nothing after v0.4.0 ships them. It has no updater, so an egui install
  stays on v0.4.0 until it is replaced with a download from the page
  above.
- `dbboard-windows-x86_64.exe`, `dbboard-<version>-x86_64.msi`, and
  `dbboard-macos-universal-<version>.dmg` are no longer built or
  published. `SHA256SUMS.txt` still covers everything that is.
- `crates/dbboard-i18n`, whose message catalogues were egui's; the Tauri
  client carries its own under `apps/desktop/src/lib/i18n/`.
  `crates/dbboard-server` is **kept** despite losing its last in-repo
  consumer — it is the executable statement of the HTTP contract
  `dbboard-web` mirrors ([`docs/api-contract.md`](docs/api-contract.md)).

### Fixed

- The Tauri release jobs pinned Node 20 while `apps/desktop` pins pnpm 11,
  which imports `node:sqlite` (Node 22.5+); `pnpm install` died before
  resolving a package. Both jobs now run Node 22.

### Documentation

- `dbboard-mcp`: document registering the server with **Claude Code**
  (`claude mcp add`), which the top-level README claimed was covered but
  was not; correct the tool count in the README (five → seven); and add
  sections on restarting after a config change, running several agents at
  once against a **tunneled** connection, and reading connection-failure
  symptoms.
- Download page: mention the MCP server, and list MySQL/MariaDB among the
  supported engines.
- **dbboard is easier to find.** Publishing it was not the same as making
  it findable: an agent searching the web for dbboard concluded it was
  "not a publicly available tool". The repo now declares its homepage and
  topics, `README.md` leads with the download link, the site carries
  canonical / Open Graph tags plus `robots.txt` and `sitemap.xml`, and
  `CLAUDE.md`, `crates/dbboard-mcp/README.md` and `apps/desktop/README.md`
  all quote the URL so anyone — human or agent — reading the repo can
  answer "where do I get it".
- The top-level docs no longer describe egui as a current client:
  `README.md`, `CLAUDE.md`, `DESIGN.md`, `docs/architecture.md`,
  `docs/api-contract.md`, `docs/compatibility.md` and `docs/roadmap.md`
  were rewritten around the Tauri client, and `docs/desktop-parity.md` is
  marked archived — it tracked a gap that no longer exists.

## [0.4.0] — 2026-08-04

Fourth tagged release, and the largest so far. Headlined by a **new
desktop client** — Tauri 2 + SvelteKit — which starts the release as a
read-only spike (ADR-0059) and ends it at feature parity with the egui
build, then overtakes it with SSH-tunnel editing. Also lands **MySQL /
MariaDB** as the fourth engine and the first genuinely different SQL
dialect, logical **dump and restore**, an **OpenAI** provider, and
automated **PII / secret leak scanning** on every commit.

Both clients ship from the same tag; the egui single-exe build is still
released and still works. The HTTP contract in
[`docs/api-contract.md`](docs/api-contract.md) is unchanged from 0.2.0.

### Added

- **A second desktop client (Tauri 2 + SvelteKit)**, now the primary one.
  It began as an explicitly read-only spike over the egui-free core
  (ADR-0059) — frameless titlebar, sidebar shell, Query/Structure tabs, a
  design-token system with Auto/Light/Dark, a CodeMirror 6 SQL editor
  (ADR-0060), and a result grid with sort, selection, export, and a cell
  popup. Parity with egui then arrived slice by slice:
  - **Connection management write path** (ADR-0062) — create, edit,
    delete, plus passphrase-encrypted bundle import/export. Credentials
    are entered as **parts, never as a hand-written DSN** (ADR-0073); TLS
    is an explicit form choice defaulting to required, with no silent
    plaintext fallback (ADR-0078, ADR-0079); every filesystem path has a
    Browse button (ADR-0077); kinds that only exist in `connections.toml`
    are disabled in the list rather than refused on submit (ADR-0074);
    the edit form asks for exactly the fields the add form does
    (ADR-0080).
  - **Inline cell editing** (ADR-0063) — the first DB-write surface in
    the Tauri app, with an explicit save step.
  - **Logical backup and restore** (ADR-0064, ADR-0065) wired to the same
    core orchestrators the egui build uses.
  - **AI assistant** (ADR-0066) over the existing provider layer.
  - **Auto-update** (ADR-0067) — `tauri-plugin-updater` against a
    `latest.json` manifest assembled by release CI and verified with a
    signing key held only as a repository secret.
- **MySQL / MariaDB adapter** (ADR-0068) — the fourth engine, and the
  first that is not Postgres- or SQLite-shaped. Row-producing paths pin
  the simple/text wire protocol (ADR-0070); generated SQL follows the
  connection's identifier dialect (ADR-0072); the statement-timeout
  variable is **probed rather than assumed**, since MySQL spells it
  `max_execution_time` and MariaDB `max_statement_time` (ADR-0081); a
  listed table nobody can read degrades instead of failing the whole
  sweep (ADR-0071).
- **SSH tunnel** (ADR-0069) — pure-Rust local port forwarding (russh) for
  databases that only listen on a bastion's `localhost`. Host-key
  verification is **mandatory** (fingerprint pin XOR `known_hosts`, never
  blind trust); the connection form can fetch the host key for you to
  confirm instead of demanding you paste it (ADR-0076). Editing lives in
  the Tauri app only — egui users still hand-edit `connections.toml`.
  Passphrases and SSH passwords go to the OS keychain, never to TOML.
- **Logical dump** (ADR-0049) — a plan/threshold pass, keyset paging with
  progress and cancel, SQL literal + `INSERT` rendering, `table_ddl` as
  an adapter capability with Postgres catalog reconstruction and D1
  verbatim DDL, and a user-configurable huge-DB warn threshold
  (ADR-0050).
- **Logical restore / import** (ADR-0051) — a SQL statement splitter, a
  `sqlparser`-backed classifier, an orchestrator with an empty-target
  gate, and per-engine transaction strategy (atomic on Turso, per-
  statement on D1, transaction-or-fallback on Postgres/DSQL).
- **OpenAI (ChatGPT) provider** (ADR-0052) — a `dbboard-openai` Chat
  Completions provider wired through config, admin, UI, and i18n.
- **Two more read-only MCP tools**: `search_schema` for name lookup
  across a connection (ADR-0053) and `list_relationships` for
  foreign-key introspection (ADR-0054), bringing the tool set to seven.
- **PII / secret leak scanning** (ADR-0055) — `scripts/pii-scan.sh` runs
  on every commit, every commit message, and daily in CI, blocking real
  store names, credentials, and maintainer PII from entering a public
  repo. Commit identity is scanned too, because it cannot be edited
  after the fact (ADR-0084).
- **A branded egui design system** (ADR-0056) — palette, tokens, theme
  module — applied to the primary CTA, header identity, and count badge
  (ADR-0057).
- **A download page on GitHub Pages** (ADR-0047), plus Start Menu and
  Desktop shortcuts in the MSI.
- **Sortable result grid**, up to three columns (ADR-0048).

### Changed

- Aurora DSQL no longer receives the read-only transaction preamble; it
  rejects it, so the guard is applied differently there (ADR-0061).
- Long cell values open an editor instead of being read through a
  keyhole (ADR-0082); the sidebar splits and popovers place themselves
  (ADR-0083).
- The desktop lib is `rlib`-only, so its fingerprint can vary per build
  configuration — `cargo build` and `cargo test` no longer evict each
  other's fingerprint and recompile it. Pre-push dropped from ~136s to
  ~58s (ADR-0086).

### Fixed

- Long error messages wrap in the inline error banner instead of
  overflowing.
- The header pill and theme toggle moved off the menu bar, where they
  overlapped (ADR-0057).
- The PII identity allowlist admits GitHub's `web-flow` committer, so
  commits authored through the GitHub web UI no longer fail the scan
  (ADR-0085).

### Security

- SSH host-key verification is mandatory and has no "trust anything"
  path (ADR-0069).
- SSH key passphrases and passwords are stored only in the OS keychain;
  `connections.toml` holds a reference, never a secret. Switching auth
  method no longer persists a keyring reference that was never written.
- PII / secret scanning is wired into the commit path and CI (ADR-0055),
  with a known gap recorded: without a local `.pii-denylist` the
  business-identifying rules cannot fire, so the untracked denylist and
  the `PII_DENYLIST` CI secret are load-bearing.

## [0.3.0] — 2026-07-21

Third tagged release. Headlined by **dbboard as a read-only MCP server**
(ADR-0046) so an external AI agent — Claude Desktop, Claude Code — can
drive the databases dbboard is already configured with, without ever
seeing a secret and without being able to write. Also rolls up local
column/table annotations, the signed-off distribution installers +
Release CI, and a batch of AI-panel and packaging fixes. Desktop-only;
the HTTP contract in [`docs/api-contract.md`](docs/api-contract.md) is
unchanged from 0.2.0.

### Added

- **Read-only MCP server** (`dbboard-mcp`): a standalone stdio binary
  that exposes dbboard's configured connections to an MCP client as five
  read-only tools — `list_connections`, `list_tables`, `describe_table`,
  `run_read_query`, `get_annotations`. Read-only is **engine-enforced**
  (Postgres `BEGIN READ ONLY`, libSQL `PRAGMA query_only`, D1 AST
  classification), not string matching; results are bounded; secrets stay
  in the OS keychain and are never serialized into a tool result or error.
  Connection wiring is factored into a new `dbboard-connect` crate so the
  binary reuses the server's connect path without pulling in axum
  (ADR-0046).
- **Local column and table annotations** (`annotations.toml`): an editable
  Note column on the Structure tab, keyed by connection id / table /
  column. Notes live in the config directory, never touch the database,
  work on read-only connections, and apply uniformly across every adapter
  (ADR-0045).
- **Distribution installers + Release CI** (ADR-0044): a `v*.*.*` tag now
  publishes a GitHub Release carrying Windows (`.exe` + MSI) and macOS
  (`.dmg`) artifacts with a `SHA256SUMS.txt`, via `cargo-wix` /
  `cargo-bundle`. Artifacts are unsigned for now (SmartScreen / Gatekeeper
  warnings remain; code signing is tracked separately).

### Changed

- **AI scope caption** in the assistant panel now reads as a standing,
  emphasised guarantee — the assistant only drafts SQL, it never runs it
  or touches data on its own — instead of dismissible fine print
  (ADR-0045 follow-up).
- **Default Anthropic model** bumped to `claude-sonnet-5`.
- **Help menu** renders update-notice release notes as Markdown and stays
  open on inside clicks so links and change notes are usable (ADR-0043).

### Fixed

- **Anthropic streaming errors** now surface the API response body (e.g.
  insufficient balance, invalid model) instead of a bare `status 400`.

### Security

- `cargo deny` advisory/license drift resolved: three transitive
  build-time advisories (proc-macro-error2 unmaintained, the quick-xml
  DoS pair) documented as ignores with reasons, `MPL-2.0` allowed for
  `option-ext`, and the dead `CDLA-Permissive-2.0` allowance trimmed.
- A `security-reviewer` pass over the MCP crate found no CRITICAL/HIGH
  issues; the five secret/read-only invariants are verified at the source.

### Documentation

- ADR-0043 through ADR-0046 capture the decisions since 0.2.0.
- `crates/dbboard-mcp/README.md` (tool table, security posture, Claude
  Desktop wiring) and the dbboard-connect / dbboard-mcp entries in
  [`docs/architecture.md`](docs/architecture.md).

## [0.2.0] — 2026-07-17

Second tagged release. Rolls up Phase 3 (multi-connection management),
Phase 4 (AI assistant), the Windows internal-distribution work, and the
in-use quality-of-life batch. Desktop-only; the HTTP contract in
[`docs/api-contract.md`](docs/api-contract.md) is unchanged from 0.1.0.

### Added

- **AI assistant** (`dbboard-ai` + Anthropic provider): natural-language
  → SQL with streaming output, cooperative cancel, a token meter, and
  schema-aware prompting via full `describe_table` DDL (ADR-0023 through
  ADR-0028).
- **Inline cell editing with explicit Save** (HeidiSQL-style): double-click
  a cell to edit, blur stages it, a pinned Save row commits every staged
  edit via a primary-key `UPDATE`. Editable only for single-table browse
  results with a resolved primary key (ADR-0042).
- **Multiple named connections** with OS-keychain secrets, live switching,
  and **encrypted `.dbbx` bundle export/import** (passphrase-encrypted,
  carries connections + resolved secrets in one file; ADR-0038).
- **Aurora DSQL** support with self-minted SigV4 IAM auth and timer-based
  token pool-swap so long-lived sessions don't get recycled
  (ADR-0036 / ADR-0037).
- **Query workflow**: persisted history, a Structure tab, an auto-`LIMIT`
  guard for bare `SELECT`s, result export (CSV / JSON), expandable cells,
  and right-click table quick-SQL that runs on pick (ADR-0030 / ADR-0031 /
  ADR-0035).
- **Light / Dark / Auto theme** that follows the OS setting, persists the
  choice, and syncs the Windows title bar (ADR-0041).
- **Startup update check** against GitHub Releases: a non-blocking,
  opt-out (`DBBOARD_NO_UPDATE_CHECK`) notification in the Help menu when a
  newer version is published (ADR-0040).
- **Unified error surface**: copyable, bilingual (Japanese + original
  English) error display (ADR-0039).
- **Localisation** across 11 locales.
- **Windows packaging**: console-suppressed release binary with embedded
  icon and version metadata, statically linked CRT (no VC++ redist), and
  in-tree `cargo-wix` MSI sources (ADR-0032).

### Documentation

- ADR-0012 through ADR-0042 capture every non-trivial decision since 0.1.0.
- Maintainer runbooks and tester onboarding for the internal distribution
  under [`docs/maintainer/`](docs/maintainer/) and
  [`docs/internal-testing.md`](docs/internal-testing.md).

## [0.1.0] — 2026-05-25

First tagged release. Closes Phase 1 (Turso vertical slice) and the
follow-on Phase 1.5 / 1.6 / 1.7 work; see
[`docs/roadmap.md`](docs/roadmap.md).

### Added

- **Database adapters** for the initial scope:
  - `dbboard-turso` — Turso / libSQL (`:memory:` and local file).
  - `dbboard-d1` — Cloudflare D1 via REST `/raw` (Phase 1.6, ADR-0007).
  - `dbboard-postgres` — PostgreSQL-wire (CockroachDB and Neon use the
    same adapter; Phase 1.7, ADR-0008).
- **Local HTTP backend** `dbboard-server` (axum) bound to loopback on
  an OS-assigned port; UI is now an HTTP client (Phase 1.5,
  ADR-0006 / ADR-0009).
- **egui UI** with table sidebar, SQL editor, result grid, and inline
  error surface.
- **HTTP contract** in [`docs/api-contract.md`](docs/api-contract.md) —
  the canonical surface shared with `dbboard-web`.
- **10,000-row cap** per query, uniform across adapters, returned as a
  `query` error (HTTP 400) instead of silently truncating.
- **Versioning & DB-support policy**: SemVer with the HTTP contract as
  the public API; tiered backend support
  ([ADR-0011](docs/decisions.md), [`docs/compatibility.md`](docs/compatibility.md)).
- **`cargo-deny`** configuration gating the dependency graph on
  advisories, licenses, duplicates, and unknown sources.
- **`cargo-husky`** pre-commit and pre-push hooks running fmt, clippy
  (`-D warnings`), check, and tests; pre-push additionally runs release
  build and tests, skipping on deletion-only pushes.

### Security

- TLS hardening for the Postgres adapter: `sslmode=Prefer` is upgraded
  to `Require` (explicit `disable` is respected) to avoid silent
  plaintext fallback.
- D1 transport errors are scrubbed of URL / account ID / database ID
  before surfacing to the user.
- Turso connection errors redact the file path.
- The loopback server is unauthenticated by design; widening the bind
  or persisting the port requires a per-launch secret first (ADR-0009).

### Documentation

- ADR-0001 through ADR-0011 capture every non-trivial decision so far.
- README, `docs/architecture.md`, `docs/api-contract.md`,
  `docs/compatibility.md`, and `docs/roadmap.md` reflect the shipped
  scope.

[Unreleased]: https://github.com/meta-taro/dbboard/compare/v0.10.0...HEAD
[0.10.0]: https://github.com/meta-taro/dbboard/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/meta-taro/dbboard/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/meta-taro/dbboard/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/meta-taro/dbboard/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/meta-taro/dbboard/compare/v0.5.1...v0.6.0
[0.5.1]: https://github.com/meta-taro/dbboard/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/meta-taro/dbboard/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/meta-taro/dbboard/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/meta-taro/dbboard/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/meta-taro/dbboard/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/meta-taro/dbboard/releases/tag/v0.1.0
