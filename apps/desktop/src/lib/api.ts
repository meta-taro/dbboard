// Typed wrappers over the Tauri command surface (src-tauri/src/lib.rs). These
// mirror the McpService return shapes; keeping them here means the Svelte
// components never touch `invoke` string names directly.
//
// The Rust structs derive `Serialize` with default (snake_case) field names,
// so the interfaces below keep snake_case to match the JSON on the wire.
// Command *arguments*, by contrast, follow Tauri's camelCase IPC convention.
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { check, type Update } from '@tauri-apps/plugin-updater';
import { relaunch } from '@tauri-apps/plugin-process';
import type { EditFields } from '$lib/connections/draft';
import type { SavedQueryView } from '$lib/queries/saved';
import type { PendingView, ReviewAnswer } from '$lib/review/view';
import type { ScreenStep } from '$lib/agent/step';
import type { CellEdit, KeyColumn } from '$lib/grid/edit';
import type { DumpPlan, DumpOutcome, DumpProgress } from '$lib/backup/plan';
import type {
  RestorePlan,
  RestoreOutcome,
  RestoreProgress,
  OnError,
} from '$lib/restore/plan';
import type {
  AiStatus,
  AiChunk,
  AiOutcome,
  AiProviderView,
} from '$lib/ai/panel';
import type {
  BlameEntry,
  CommitDiff,
  CommitLogView,
  RowHistory,
} from '$lib/versioned/view';
import type {
  AvailableUpdate,
  DownloadEvent,
  StalledUpdate,
} from '$lib/update/notice';

export interface ConnectionView {
  id: string;
  name: string;
  kind: string;
}

// A table as `list_tables` returns it: `schema` is null on schemaless engines
// (SQLite/libSQL) and set on Postgres-family ones (e.g. "public"). Pass it back
// verbatim to `describeTable`/`listRelationships` — never reconstruct it.
export interface TableInfo {
  schema: string | null;
  name: string;
}

// Address a table for display/keying: "schema.name" when schema-qualified,
// bare name otherwise. Mirrors the backend's `schema.name` match key.
export function tableKey(t: TableInfo): string {
  return t.schema ? `${t.schema}.${t.name}` : t.name;
}

export interface ColumnInfo {
  name: string;
  declared_type: string | null;
  nullable: boolean;
  primary_key: boolean;
  ordinal: number;
  default_value: string | null;
}

export interface TableSchema {
  table: TableInfo;
  columns: ColumnInfo[];
  primary_key: string[];
}

export interface ColumnAnnotation {
  name: string;
  note: string | null;
}

export interface TableAnnotations {
  key: string;
  note: string | null;
  columns: ColumnAnnotation[];
}

export interface AnnotationsView {
  connection_id: string;
  tables: TableAnnotations[];
}

// One table (and/or one of its columns) matched by `search_schema`. The
// backend flags whether the table *name* itself matched; `matched_columns`
// carries the full column info for each column whose name matched (empty on a
// name-only hit).
export interface SchemaMatch {
  table: TableInfo;
  table_name_matched: boolean;
  matched_columns: ColumnInfo[];
}

export interface SchemaSearchView {
  connection_id: string;
  pattern: string;
  matches: SchemaMatch[];
  truncated: boolean;
}

// One foreign-key edge: child (`from`) columns point at parent (`to`) columns,
// aligned 1:1 in key order.
export interface Relationship {
  from_table: TableInfo;
  from_columns: string[];
  to_table: TableInfo;
  to_columns: string[];
  constraint_name: string | null;
}

export interface RelationshipView {
  connection_id: string;
  table: string | null;
  relationships: Relationship[];
  truncated: boolean;
  // Tables the sweep could list but not introspect (a denied PRAGMA, a revoked
  // grant). Their edges are missing from `relationships` — reported rather
  // than swallowed, because "no foreign keys" and "we could not look" differ.
  unreadable_tables: TableInfo[];
}

export interface Column {
  name: string;
  declared_type: string | null;
}

// A row is a positional list of cells aligned to `columns`. dbboard-core maps
// each cell to a native JSON scalar (Null→null, Integer/Real→number,
// Text→string); blobs and documents are the two tagged shapes
// (`{"$blob":"<base64>"}`, `{"$json":<tree>}` — see docs/api-contract.md).
export type Cell = string | number | boolean | null | { $blob: string } | { $json: unknown };

// Whether a cell is a document from a document store (ADR-0091). The tag is
// what keeps it apart from a Text cell that merely looks like JSON.
export function isDocument(cell: Cell): cell is { $json: unknown } {
  return typeof cell === 'object' && cell !== null && '$json' in cell;
}

// Render a cell for the results grid: NULL is explicit, blobs are summarised,
// documents show their JSON so a tree never reaches the grid as
// "[object Object]".
export function displayCell(cell: Cell): string {
  if (cell === null) return 'NULL';
  if (typeof cell === 'object' && '$blob' in cell) return '<blob>';
  if (isDocument(cell)) return JSON.stringify(cell.$json);
  return String(cell);
}

export interface QueryOutput {
  columns: Column[];
  rows: Cell[][];
  row_count: number;
  // The result was cut and the rest is out of reach from here — ask a
  // narrower question. Not the same as `has_more`, which comes with a way
  // forward (ADR-0145).
  truncated: boolean;
  // Rows exist beyond this page. Always false for a hand-written statement,
  // which is run as written and never paged.
  has_more: boolean;
  // The cursor to pass back as the next page's `after`. Opaque: it is the
  // page's last row's key values, and the only supported use is handing it
  // back. Null when there is no next page — and also when there is one but
  // no stable order to resume from (a table with no primary key), which is
  // why `has_more` can be true while this is null.
  next_cursor: Cell[] | null;
}

export const listConnections = (): Promise<ConnectionView[]> =>
  invoke('list_connections');

// `database` (ADR-0162) picks a database within the connection; omit it for
// the one the connection was saved with. The same holds for the calls below.
export const listTables = (connectionId: string, database?: string | null): Promise<TableInfo[]> =>
  invoke('list_tables', { connectionId, database: database ?? null });

// What a connection was saved with, and the databases it could switch to
// (ADR-0162). `databases` is empty for a connection saved with a database and
// for engines that hold one; either way the sidebar draws no database level.
export interface DatabaseListing {
  configured: string | null;
  databases: string[];
}

export const listDatabases = (connectionId: string): Promise<DatabaseListing> =>
  invoke('list_databases', { connectionId });

export const describeTable = (
  connectionId: string,
  table: string,
  schema?: string | null,
  database?: string | null,
): Promise<TableSchema> =>
  invoke('describe_table', { connectionId, schema: schema ?? null, table, database: database ?? null });

// Why the rows of a hand-written query stay read-only (ADR-0180). Each code
// has an `edit-readonly-<code>` sentence in every catalog.
export type NotEditable =
  | 'no-dialect'
  | 'unparseable'
  | 'not-one-select'
  | 'common-table-expression'
  | 'several-tables'
  | 'not-a-table'
  | 'grouped'
  | 'computed-column'
  | 'no-primary-key'
  | 'key-not-selected';

// Whether a hand-written query's rows can be edited: the table they go back
// to with its schema, or the reason they cannot.
export type EditVerdict =
  | {
      verdict: 'editable';
      table: TableInfo;
      schema: TableSchema;
      key: string[];
      // Key columns the statement left out, read anyway (ADR-0183), and the
      // statement that reads them. `keyed_sql` is null when none were added.
      added: string[];
      keyed_sql: string | null;
    }
  | {
      verdict: 'read_only';
      reason: NotEditable;
      // Statements that read the rows behind a join or a grouped result one
      // table row at a time, so they can be edited (ADR-0185). Offered,
      // never run unasked.
      rewrites: Rewrite[];
    };

// One table behind a read-only result, and the statement whose rows from it
// would take edits. `label` is what the statement called the table.
export type Rewrite = { table: TableInfo; label: string; sql: string };

// A table's schema and the columns an edit to one of its rows keys on: the
// primary key, or a unique index over non-null columns standing in for a
// missing one (ADR-0181). Empty `key` means the rows stay read-only.
export interface EditTable {
  schema: TableSchema;
  key: string[];
}

export const describeForEdit = (
  connectionId: string,
  table: string,
  schema?: string | null,
  database?: string | null,
): Promise<EditTable> =>
  invoke('edit_table', { connectionId, schema: schema ?? null, table, database: database ?? null });

export const editVerdict = (
  connectionId: string,
  sql: string,
  database?: string | null,
): Promise<EditVerdict> =>
  invoke('edit_verdict', { connectionId, sql, database: database ?? null });

export const getAnnotations = (
  connectionId: string,
  table?: string | null,
  column?: string | null,
): Promise<AnnotationsView> =>
  invoke('get_annotations', {
    connectionId,
    table: table ?? null,
    column: column ?? null,
  });

// Set (or clear) a table's local note (ADR-0045). `table` is the
// schema-qualified key from `tableKey()`. A blank `note` deletes it — the
// backend trims and treats empty as delete, so pass raw editor text.
export const setTableNote = (
  connectionId: string,
  table: string,
  note: string,
): Promise<void> => invoke('set_table_note', { connectionId, table, note });

// Set (or clear) one column's local note (ADR-0045). Same key/blank-deletes
// semantics as `setTableNote`.
export const setColumnNote = (
  connectionId: string,
  table: string,
  column: string,
  note: string,
): Promise<void> =>
  invoke('set_column_note', { connectionId, table, column, note });

export const searchSchema = (
  connectionId: string,
  pattern: string,
  database?: string | null,
): Promise<SchemaSearchView> =>
  invoke('search_schema', { connectionId, pattern, database: database ?? null });

export const listRelationships = (
  connectionId: string,
  table?: string | null,
  database?: string | null,
): Promise<RelationshipView> =>
  invoke('list_relationships', { connectionId, table: table ?? null, database: database ?? null });

export const runReadQuery = (
  connectionId: string,
  sql: string,
  maxRows?: number,
  database?: string | null,
): Promise<QueryOutput> =>
  invoke('run_read_query', { connectionId, sql, maxRows: maxRows ?? null, database: database ?? null });

// How the editor treats a typed statement (ADR-0182): run it read-only as
// before, ask before running a write, or refuse it. Touches no data.
export type WriteEffect = 'data' | 'schema' | 'irreversible';
export type EditorStatement =
  | { kind: 'read' }
  | { kind: 'write'; effect: WriteEffect }
  | { kind: 'refused'; reason: string };

export interface WriteOutput {
  statement: string;
  rows_affected: number;
}

export const classifyEditorStatement = (
  connectionId: string,
  sql: string,
  database?: string | null,
): Promise<EditorStatement> =>
  invoke('classify_editor_statement', { connectionId, sql, database: database ?? null });

// Run a write the person confirmed. The backend reads the statement again
// rather than trusting the answer the dialog was built from.
export const runEditorWrite = (
  connectionId: string,
  sql: string,
  database?: string | null,
): Promise<WriteOutput> =>
  invoke('run_editor_write', { connectionId, sql, database: database ?? null });

// Read one keyset page of a table (ADR-0145). Separate from `runReadQuery`
// because this one lets the backend *build* the statement, which is what
// makes paging safe: there is no author whose LIMIT it could contradict.
// Pass the previous page's `next_cursor` as `after`; omit it for page one.
export const browsePage = (
  connectionId: string,
  table: TableInfo,
  pageRows?: number,
  after?: Cell[] | null,
  database?: string | null,
): Promise<QueryOutput> =>
  invoke('browse_page', {
    connectionId,
    table,
    pageRows: pageRows ?? null,
    after: after ?? null,
    database: database ?? null,
  });

// Apply one row's staged edits as a single UPDATE (ADR-0042) — the app's first
// DB write path, deliberately NOT exposed to MCP agents. `schema` is the
// table's schema (null on SQLite/libSQL); `key` carries the row's primary-key
// columns with their ORIGINAL values, `edits` the changed cells. Resolves only
// when exactly one row changed; otherwise rejects with the backend's message
// (0 rows = the row was changed/deleted under us, >1 = a non-unique key).
export const updateRow = (
  connectionId: string,
  table: TableInfo,
  key: KeyColumn[],
  edits: CellEdit[],
  database?: string | null,
): Promise<void> =>
  invoke('update_row', {
    connectionId,
    schema: table.schema,
    table: table.name,
    key,
    edits,
    database: database ?? null,
  });

// --- History a versioned database keeps (ADR-0165) ------------------------
//
// Read only. `available: false` from `commitLog` means the connection keeps no
// history, and the other three would refuse; the History tab is hidden then.

export const commitLog = (
  connectionId: string,
  database?: string | null,
  limit?: number,
): Promise<CommitLogView> =>
  invoke('commit_log', { connectionId, database: database ?? null, limit: limit ?? null });

// `key` is the row's primary key, columns and values as the diff or blame
// returned them — the same shape `updateRow` takes.
export const rowHistory = (
  connectionId: string,
  table: TableInfo,
  key: KeyColumn[],
  database?: string | null,
): Promise<RowHistory> =>
  invoke('row_history', { connectionId, table, key, database: database ?? null, limit: null });

// `from` and `to` are any ref the database resolves: a hash, a branch, HEAD.
export const commitDiff = (
  connectionId: string,
  table: TableInfo,
  from: string,
  to: string,
  database?: string | null,
): Promise<CommitDiff> =>
  invoke('commit_diff', { connectionId, table, from, to, database: database ?? null });

export const blame = (
  connectionId: string,
  table: TableInfo,
  database?: string | null,
): Promise<BlameEntry[]> =>
  invoke('blame', { connectionId, table, database: database ?? null });

// The columns that name a row in the history when the history names them
// itself, or null for the declared primary key (XTDB's `_id`, ADR-0193).
export const historyRowKey = (
  connectionId: string,
  table: TableInfo,
  database?: string | null,
): Promise<string[] | null> =>
  invoke('history_row_key', { connectionId, table, database: database ?? null });

// --- Changes waiting for a person to approve (ADR-0176) -------------------
//
// `available: false` from `pendingChanges` means the connection keeps no such
// queue, and the Review tab is hidden. Approve and reject are the only writes
// dbboard makes to Umbrachyx; the MCP server has no tool for either.

export const pendingChanges = (connectionId: string): Promise<PendingView> =>
  invoke('pending_changes', { connectionId });

export const approveChange = (
  connectionId: string,
  branch: string,
  head: string,
  reason: string,
): Promise<ReviewAnswer> => invoke('approve_change', { connectionId, branch, head, reason });

export const rejectChange = (
  connectionId: string,
  branch: string,
  head: string,
  reason: string,
): Promise<ReviewAnswer> => invoke('reject_change', { connectionId, branch, head, reason });

// Absolute path of the connections.toml this app reads — shown in the
// first-run empty state and the connection manager's footer.
export const configPath = (): Promise<string> => invoke('config_path');

// Write a UTF-8 text file to a user-chosen `path` (ADR-0035 result export).
// The caller builds the delimited body (BOM-prefixed for the `.csv` form via
// `toDelimitedFile`) and picks `path` with the native save dialog; the write
// happens in Rust so the file lands at the chosen path.
export const saveTextFile = (path: string, contents: string): Promise<void> =>
  invoke('save_text_file', { path, contents });

// --- Schema diff (ADR-0148) ---------------------------------------------
//
// Compare two connections' schemas. Read-only on both sides. Refused when the
// two are different engines: deciding whether Postgres `text` is MySQL
// `varchar(255)` needs a type-correspondence table this does not have, and a
// report that guesses would look authoritative while being wrong.
//
// Nothing is normalised — types are compared exactly as each engine spelled
// them — because the one mistake a diff must not make is calling two things
// the same. Column order is not a difference; primary-key order is.

export type ColumnField = 'DeclaredType' | 'Nullable' | 'Default' | 'PrimaryKey';

export interface ColumnDiff {
  name: string;
  left: ColumnInfo;
  right: ColumnInfo;
  fields: ColumnField[];
}

// The wire shape of `dbboard_core::ForeignKey` — deliberately not the
// `Relationship` above, which is the relationship browser's own projection
// (`from_*` / `to_*`) and would misname these fields.
export interface ForeignKeyRef {
  columns: string[];
  referenced_table: TableInfo;
  referenced_columns: string[];
  constraint_name: string | null;
}

export interface IndexInfo {
  name: string;
  // In index order — the order is what the index is for, so it is not sorted.
  columns: string[];
  unique: boolean;
}

export type IndexField = 'Columns' | 'Unique';

export interface IndexDiff {
  // Indexes are matched on their name: it is what somebody wrote in a
  // migration and what they would DROP. (A foreign key is matched on its
  // columns instead, because engines generate those names.)
  name: string;
  left: IndexInfo;
  right: IndexInfo;
  fields: IndexField[];
}

export type ForeignKeyField = 'ReferencedTable' | 'ReferencedColumns' | 'Name';

export interface ForeignKeyDiff {
  // The local columns the key is on — how the two sides were matched, since
  // engines generate constraint names and the same migration can produce
  // different ones.
  columns: string[];
  left: ForeignKeyRef;
  right: ForeignKeyRef;
  fields: ForeignKeyField[];
}

export interface TableDiff {
  table: TableInfo;
  columns_only_in_left: ColumnInfo[];
  columns_only_in_right: ColumnInfo[];
  columns_changed: ColumnDiff[];
  foreign_keys_only_in_left: ForeignKeyRef[];
  foreign_keys_only_in_right: ForeignKeyRef[];
  foreign_keys_changed: ForeignKeyDiff[];
  // Both sides' key columns, in key order, when they differ. `(a, b)` and
  // `(b, a)` index different things, so order is part of the comparison.
  primary_key: [string[], string[]] | null;
  indexes_only_in_left: IndexInfo[];
  indexes_only_in_right: IndexInfo[];
  indexes_changed: IndexDiff[];
}

export interface SchemaDiff {
  tables_only_in_left: TableInfo[];
  tables_only_in_right: TableInfo[];
  // Only tables that differ. The report is what differs, not an inventory.
  tables_changed: TableDiff[];
  // Whether foreign keys were part of the comparison. False when an engine
  // cannot report them (document stores) — so "no differences" never claims
  // more than it checked.
  foreign_keys_compared: boolean;
  // The same, for indexes. The primary key's own index is never included —
  // the key itself is compared, and reporting both would say one thing twice.
  indexes_compared: boolean;
}

export const diffSchemas = (
  leftConnectionId: string,
  rightConnectionId: string,
): Promise<SchemaDiff> =>
  invoke('diff_schemas', { leftConnectionId, rightConnectionId });

// --- Saved queries (ADR-0147) -------------------------------------------
//
// Statements the operator deliberately kept, in `saved-queries.toml` beside
// the rest of the profile — not in the webview's storage, which "clear site
// data" empties and no backup sees. Deliberately NOT MCP tools: an agent can
// already run any statement it can compose, so listing these would add no
// capability, only the operator's private working notes in its context.

export const listSavedQueries = (
  connectionId: string,
): Promise<SavedQueryView[]> => invoke('list_saved_queries', { connectionId });

// `overwrite: false` refuses a name that is taken, rejecting with the string
// `duplicate-name` so the caller can ask before replacing. Replacing silently
// is how a saved query is lost.
export const saveQuery = (
  connectionId: string,
  name: string,
  sql: string,
  overwrite: boolean,
): Promise<void> =>
  invoke('save_query', { connectionId, name, sql, overwrite });

// Resolves to whether a query was actually removed, so a second click on a
// stale list is a no-op rather than an error.
export const deleteSavedQuery = (
  connectionId: string,
  name: string,
): Promise<boolean> => invoke('delete_saved_query', { connectionId, name });

// --- Logical backup / dump (write-to-file path, ADR-0049/0050) ----------
//
// The dump reads the whole database and writes SQL to a user-chosen file. It
// is deliberately NOT an MCP tool — external agents stay read-only; only the
// desktop app can trigger it (mirroring inline cell editing, ADR-0063).

// Preflight: count every table so the UI can size the dump and warn before a
// large backup (`DumpPlan` is not serialisable across IPC, so this flat DTO
// stands in). Reads only.
export const planDump = (connectionId: string): Promise<DumpPlan> =>
  invoke('plan_dump', { connectionId });

// Run the dump to a user-chosen `path`, streaming `dump:progress` events. The
// backend re-plans internally. Resolves with the outcome (including any
// per-table failures/truncations and whether it was cancelled); rejects only
// when the output file cannot be opened or written.
export const runDump = (
  connectionId: string,
  path: string,
): Promise<DumpOutcome> => invoke('run_dump', { connectionId, path });

// Request cancellation of the in-flight dump. The run stops at its next
// table/page checkpoint and resolves with a `cancelled` outcome, keeping the
// partial file.
export const cancelDump = (): Promise<void> => invoke('cancel_dump');

// Subscribe to dump progress for the duration of one run. Call the returned
// unlisten when the run ends (or the component unmounts) to detach.
export const onDumpProgress = (
  handler: (progress: DumpProgress) => void,
): Promise<UnlistenFn> =>
  listen<DumpProgress>('dump:progress', (event) => handler(event.payload));

// --- Logical restore / import (write-into-DB path, ADR-0051) ------------
//
// A restore reads a user-chosen `.sql` file and applies it to the target
// database. Like the dump it is deliberately NOT an MCP tool — external agents
// stay read-only; only the desktop app can trigger this write surface.

// Preflight: read and classify the `.sql` file at `path` and list the target's
// existing tables, so the UI can size the restore and decide whether the
// empty-target confirmation is needed (`RestorePlan` is not serialisable across
// IPC, so this flat DTO stands in). Reads only.
export const planRestore = (
  connectionId: string,
  path: string,
): Promise<RestorePlan> => invoke('plan_restore', { connectionId, path });

// Apply the `.sql` file at `path` to `connectionId`, streaming
// `restore:progress` events. The backend re-reads and re-plans internally.
// `confirmed` must be true to write into a non-empty target; `onError`
// (`"stop"` | `"continue"`) only affects the per-statement (non-atomic) path.
// Resolves with the outcome (including per-statement failures and whether it
// was cancelled); rejects only when the file cannot be read or the run errors.
export const runRestore = (
  connectionId: string,
  path: string,
  confirmed: boolean,
  onError: OnError,
): Promise<RestoreOutcome> =>
  invoke('run_restore', { connectionId, path, confirmed, onError });

// Request cancellation of the in-flight restore. On the per-statement path the
// run stops at the next statement boundary and resolves with a `cancelled`
// outcome; on the atomic path the flag is only observed before the batch starts.
export const cancelRestore = (): Promise<void> => invoke('cancel_restore');

// Subscribe to restore progress for the duration of one run. Call the returned
// unlisten when the run ends (or the component unmounts) to detach.
export const onRestoreProgress = (
  handler: (progress: RestoreProgress) => void,
): Promise<UnlistenFn> =>
  listen<RestoreProgress>('restore:progress', (event) =>
    handler(event.payload),
  );

// --- Connection management (write path, ADR-0062) -----------------------
//
// `kind` is a tagged object shaped by `$lib/connections/draft` — its snake_case
// discriminator matches the backend's KindInput/KindEditInput DTOs. These
// mutate `connections.toml` + the OS keyring; callers refresh the connection
// list from `listConnections` afterwards.

// Non-secret editable fields for the edit form (ADR-0016: secrets are never
// read back out of the keyring). The shape lives in the pure `draft` module.
export const connectionEditFields = (id: string): Promise<EditFields> =>
  invoke('connection_edit_fields', { id });

// The identity mark of every marked connection, keyed by id (ADR-0126). Both
// halves in one call because they are rendered together — a swatch with no tag
// beside it is the failure mode the tag exists to prevent.
//
// Unmarked connections are absent, so a lookup returns `undefined` rather than
// a pair of nulls. A connection with only one half set is still marked and does
// appear. Separate from `listConnections` because that projection is the
// agent's view of a connection and a mark is for a human eye.
export interface ConnectionMark {
  color: string | null;
  tag: string | null;
}

export const connectionMarks = (): Promise<Record<string, ConnectionMark>> =>
  invoke('connection_marks');

// Set one connection's identity mark from the list, with no edit form
// (ADR-0130). `updateConnection` can write a mark too, but only alongside the
// whole connection, which means the form has to be open and every secret
// decision re-made; marking is what an operator does while looking at the
// sidebar.
//
// Blank clears: `color: ''` is "no colour", `tag: ''` is "no tag". Unlike the
// form, a colour with no tag is accepted — the sidebar paints it as a stripe
// on a row that already carries the connection's name (ADR-0130).
export const setConnectionMark = (
  id: string,
  color: string,
  tag: string,
): Promise<void> => invoke('set_connection_mark', { id, color, tag });

// Ask the SSH server for its host-key fingerprint (`SHA256:…`) so the form can
// offer it for pinning. Opens a connection to `host`, but never authenticates —
// see the command's doc comment.
export const probeSshHostKey = (host: string, port: number): Promise<string> =>
  invoke('probe_ssh_host_key', { host, port });

// `ssh` is a tagged SshInput (or null for no tunnel) / SshEditInput, shaped by
// `$lib/connections/draft`. The tunnel fronts the connection; its secrets ride
// inline on add and keep-or-overwrite on edit (ADR-0069).
//
// `mcpWrite` is the MCP write gate (ADR-0087) — a permission, not a secret, so
// it rides in plain and comes back out on edit. `mcpAlias` is the agent-facing
// name (ADR-0088); blank means none, and the backend trims it.
//
// `color` and `tag` are the identity mark (ADR-0126): a name from
// `CONNECTION_COLORS`, and up to `CONNECTION_TAG_MAX_CHARS` characters the
// operator writes. Blank means no mark on either — that is what an emptied
// picker and an emptied input send, so on edit each clears rather than keeps,
// the same three states as `mcpAlias`.
export const addConnection = (
  id: string,
  name: string,
  kind: Record<string, unknown>,
  ssh: Record<string, unknown> | null,
  mcpWrite: boolean,
  mcpAlias: string,
  color: string,
  tag: string,
): Promise<void> =>
  invoke('add_connection', {
    id,
    name,
    kind,
    ssh,
    mcpWrite,
    mcpAlias,
    color,
    tag,
  });

// `keepPassword` is the structured-input counterpart of a blank secret: the
// form rebuilt the DSN from the parts it was shown, which never included the
// password, so the backend grafts the stored one back on (ADR-0080).
export const updateConnection = (
  id: string,
  name: string,
  kind: Record<string, unknown>,
  ssh: Record<string, unknown>,
  keepPassword: boolean,
  mcpWrite: boolean,
  mcpAlias: string,
  color: string,
  tag: string,
): Promise<void> =>
  invoke('update_connection', {
    id,
    name,
    kind,
    ssh,
    keepPassword,
    mcpWrite,
    mcpAlias,
    color,
    tag,
  });

// Copy a connection into a new one that owns its own keychain slots, seeded
// with the source's secret values (issue #213). The copy drops the MCP alias
// (it is a unique handle) and leaves MCP writes off (nobody approved writes to
// the copy's database yet).
//
// Rejects a source that itself points at another connection's slot: reading
// that slot to seed a third entry is the thing the import guard refuses. Repair
// it first with `repairConnectionRef`.
export const duplicateConnection = (
  id: string,
  newId: string,
  newName: string,
): Promise<void> => invoke('duplicate_connection', { id, newId, newName });

// Re-point one of `id`'s keychain slots at a slot of its own and store
// `secret` there (issue #213).
//
// The secret is asked for rather than copied out of the slot being abandoned,
// because that value belongs to another connection. That slot is left alone
// for the same reason — this stops referencing it, nothing more.
export const repairConnectionRef = (
  id: string,
  keyRef: string,
  secret: string,
): Promise<void> => invoke('repair_connection_ref', { id, keyRef, secret });

// Every connection pointing at a keychain slot minted for a different one
// (issue #194). Shown in the connection list rather than only at export time
// (issue #213): it is also the reason such a connection cannot be duplicated.
export const foreignConnectionRefs = (): Promise<ForeignRef[]> =>
  invoke('foreign_connection_refs');

export const deleteConnection = (id: string): Promise<void> =>
  invoke('delete_connection', { id });

// Move a connection to position `index` in the stored order (issue #192).
// `index` is a position in the resulting list, so one row up from `i` is
// `moveConnection(id, i - 1)`. The order lives in the connections file
// itself, so it survives a restart and travels inside a `.dbbx` bundle.
export const moveConnection = (id: string, index: number): Promise<void> =>
  invoke('move_connection', { id, index });

// Drop the cached adapter and dial again. The backend already re-checks an
// idle adapter before handing it out, so this is not needed to *recover* — it
// is needed to recover now, without guessing whether the next click will work.
// Resolves only once the fresh connection has answered a ping.
export const reconnectConnection = (id: string): Promise<void> =>
  invoke('reconnect_connection', { id });

// An entry refused because a keychain slot it names belongs to a different
// connection (ADR-0038). Both sides of the collision travel because neither
// alone is actionable: the refused id is absent from the store afterwards, so
// an operator told only the id sees a broken import rather than a deliberate
// refusal (ADR-0112). No field here is a secret value — `key_ref` is the slot
// name, not its contents.
export interface RefusedEntry {
  id: string;
  key_ref: string;
  owner: string;
}

// The five lists partition the bundle's entries (ADR-0038, ADR-0105,
// ADR-0112). `overwritten` is only ever non-empty when the import asked for
// it. The three not-imported reasons stay apart because only
// `skipped_existing` means "already present", and only `skipped_existing` is
// resolved by re-importing with overwrite on.
// Mirrors the backend `ImportReportDto`.
export interface ImportReport {
  imported: string[];
  overwritten: string[];
  skipped_existing: string[];
  duplicate_in_bundle: string[];
  refused: RefusedEntry[];
}

// An entry in the local store whose keychain slot was minted for a different
// connection (issue #194). A ref only ever comes from `dbboard.{id}.{field}`
// and an id cannot be renamed, so this state is not reachable through the app
// — it means a hand-edited `connections.toml` or an import predating ADR-0038.
// Mirrors the backend `ForeignRefDto`; no field is a secret value.
export interface ForeignRef {
  id: string;
  key_ref: string;
  owner: string;
}

// Mirrors the backend `ExportReportDto`. `foreign_refs` is a warning about the
// bundle that was just written, not a reason it was not written: the export
// succeeds either way.
export interface ExportReport {
  exported: number;
  foreign_refs: ForeignRef[];
}

// Encrypt connections to a passphrase-protected `.dbbx` bundle at `path`
// (chosen via the native save dialog). `ids` names which to include; omit it
// to export the whole store. An empty array is rejected by the backend rather
// than read as "all" — the two readings are opposites.
export const exportConnections = (
  path: string,
  passphrase: string,
  ids?: string[],
): Promise<ExportReport> =>
  invoke('export_connections', { path, passphrase, ids });

// Decrypt and merge a `.dbbx` bundle at `path` into the local store. With
// `overwrite`, an incoming id that already exists replaces it; without, that
// entry is skipped and reported.
export const importConnections = (
  path: string,
  passphrase: string,
  overwrite = false,
): Promise<ImportReport> =>
  invoke('import_connections', { path, passphrase, overwrite });

// --- AI assistant (ADR-0052) --------------------------------------------
//
// The assistant explains SQL and drafts queries from a description. It is
// deliberately NOT an MCP tool — external agents stay read-only. The guardrail
// is enforced in Rust (src-tauri/src/ai.rs): Explain sends only the SQL text;
// Suggest additionally sends table/column *names*; row data never leaves. The
// API key lives only in the OS keyring, never in TOML or the WebView.

// Whether the assistant is usable right now (a provider is active), its label,
// and whether provider management is available on this host. Cheap read; call
// on every panel open.
export const aiStatus = (): Promise<AiStatus> => invoke('ai_status');

// Explain the SQL the user typed. `connectionId` only supplies the dialect tag
// (optional). Streams `ai:chunk` events; resolves with the whole answer.
export const aiExplain = (
  sql: string,
  connectionId?: string | null,
): Promise<AiOutcome> =>
  invoke('ai_explain', { connectionId: connectionId ?? null, sql });

// Draft SQL from a natural-language prompt. The backend attaches the target's
// table/column names; with `includeDetails` it also fans out `describe_table`
// for column metadata (still no row data). Streams `ai:chunk` events.
export const aiSuggest = (
  connectionId: string,
  prompt: string,
  includeDetails: boolean,
): Promise<AiOutcome> =>
  invoke('ai_suggest', { connectionId, prompt, includeDetails });

// Request cancellation of the in-flight AI request. The stream stops at its
// next event and resolves with a `cancelled` outcome holding the partial text.
export const cancelAi = (): Promise<void> => invoke('cancel_ai');

// Subscribe to streaming deltas for the duration of one request. Call the
// returned unlisten when the request ends (or the component unmounts).
export const onAiChunk = (
  handler: (chunk: AiChunk) => void,
): Promise<UnlistenFn> =>
  listen<AiChunk>('ai:chunk', (event) => handler(event.payload));

// List every configured provider (id / name / kind / model / active). Never
// includes the api key. Rejects when provider storage is unavailable.
export const listAiProviders = (): Promise<AiProviderView[]> =>
  invoke('list_ai_providers');

// Add a provider. `kind` is a tagged `AiKindInput` from `$lib/ai/panel`'s
// `buildAddKindInput`; the key is written to the keyring, the rest to
// `ai-providers.toml`. Does not auto-activate — the caller uses `setActive`.
export const addAiProvider = (
  id: string,
  name: string,
  kind: Record<string, unknown>,
): Promise<void> => invoke('add_ai_provider', { id, name, kind });

// Edit a provider's name / model / key (the id and kind are immutable). A
// blank/absent `apiKey` keeps the stored secret. If the edited provider is
// active, the live slot is rebuilt so the change takes effect immediately.
export const updateAiProvider = (
  id: string,
  name: string,
  model?: string,
  apiKey?: string,
): Promise<void> =>
  invoke('update_ai_provider', {
    id,
    name,
    model: model ?? null,
    apiKey: apiKey ?? null,
  });

// Delete a provider and purge its keyring secret. If it was active, the live
// slot is cleared to match.
export const deleteAiProvider = (id: string): Promise<void> =>
  invoke('delete_ai_provider', { id });

// Activate a provider (or clear the active one with `id = null`). The provider
// is built first, so a bad key fails without leaving a broken active id.
export const setActiveAiProvider = (id: string | null): Promise<void> =>
  invoke('set_active_ai_provider', { id });

// --- UI language (ADR-0041) ---------------------------------------------
//
// The chosen language lives in `ui-settings.toml`, not only in localStorage,
// so an MCP client can read it and switch it while the window is open. The
// shell watches that file and emits `ui:locale` when it changes.

// The persisted UI language and the codes the build ships. `locale` is null
// when nothing has been chosen — the caller then falls back to the OS
// language, so null is a state, not a missing value.
export interface UiLocale {
  locale: string | null;
  supported: string[];
}

export const getUiLocale = (): Promise<UiLocale> => invoke('get_ui_locale');

// Persist the UI language. Rejects on a code this build cannot display, so a
// typo surfaces instead of leaving the window in a language nobody asked for.
export const setUiLocale = (locale: string): Promise<void> =>
  invoke('set_ui_locale', { locale });

// Subscribe to language changes made outside this window (an MCP client, or a
// hand edit of `ui-settings.toml`). A null payload means the choice was
// cleared and the OS language applies again.
export const onUiLocale = (
  handler: (locale: string | null) => void,
): Promise<UnlistenFn> =>
  listen<string | null>('ui:locale', (event) => handler(event.payload));

// --- UI commands (ADR-0109) ---------------------------------------------
//
// The language channel above lets an agent *change a setting*. This one lets
// it work the window: type into the editor, run what is there, open the AI
// panel. The shell watches `ui-command.toml` and emits `ui:command`; whoever
// carried the instruction out answers with `reportUiCommandResult`, and the
// caller is blocked until that answer arrives.

/** An instruction from an MCP client. The verbs the shell can send. */
export type UiCommand =
  | { kind: 'set_editor_sql'; sql: string }
  | { kind: 'run_query' }
  | { kind: 'open_ai_panel' }
  | { kind: 'open_ai_settings' }
  | { kind: 'screen'; step: ScreenStep };

/** A command and the number its answer must carry back. */
export interface UiCommandEvent {
  seq: number;
  command: UiCommand;
}

export const onUiCommand = (
  handler: (event: UiCommandEvent) => void,
): Promise<UnlistenFn> =>
  listen<UiCommandEvent>('ui:command', (event) => handler(event.payload));

// Answer one command. Called when the work has *finished* — reporting on
// start would let an agent read the previous result as this one's.
export const reportUiCommandResult = (
  seq: number,
  ok: boolean,
  error: string | null,
  detail: string | null,
): Promise<void> =>
  invoke('report_ui_command_result', { seq, ok, error, detail });

// --- Auto-update (ADR-0067) ---------------------------------------------
//
// The updater plugin fetches the signed `latest.json` from the GitHub release,
// verifies the minisign signature against the embedded pubkey, then downloads
// and installs the newer bundle. The egui client only *informs* (ADR-0040);
// here we go one step further and install in-place, then relaunch.
//
// `check()` returns a stateful `Update` handle that `downloadAndInstall` must
// act on, so we stash it module-side rather than surfacing the plugin type to
// the components — they see only our flat `AvailableUpdate` DTO.

let pendingUpdate: Update | null = null;

// Whether the startup check is disabled via DBBOARD_NO_UPDATE_CHECK (opt-out
// parity with the egui client, ADR-0040). Cheap; call once before checking.
export const updateOptOut = (): Promise<boolean> => invoke('update_opt_out');

// Report an update that was started on a previous run and never landed, and
// clear the record so it is said once rather than on every launch after.
export const takeStalledUpdate = (): Promise<StalledUpdate | null> =>
  invoke('take_stalled_update');

const recordUpdateAttempt = (to: string): Promise<void> =>
  invoke('record_update_attempt', { to });

// Check the release endpoint for a newer signed bundle. Resolves to the mapped
// update (version + notes) or null when already current. Applies the same
// strictly-newer guard the egui client uses, so a same/older endpoint entry
// never surfaces a phantom notice. Best-effort: a transport/verify failure
// rejects and the caller swallows it (an update check must never break launch).
export const checkForUpdate = async (): Promise<AvailableUpdate | null> => {
  const update = await check();
  pendingUpdate = update;
  if (!update) return null;
  // Defensive: the plugin already gates on version, but a misconfigured
  // endpoint could still hand back a non-newer build — never nag for one.
  const { isNewer } = await import('$lib/update/notice');
  if (!isNewer(update.currentVersion, update.version)) {
    pendingUpdate = null;
    return null;
  }
  return {
    version: update.version,
    currentVersion: update.currentVersion,
    notes: update.body ?? '',
    date: update.date ?? null,
  };
};

// Download and install the update found by the last `checkForUpdate`, reporting
// progress through `onEvent`. Rejects if no update is pending or the transfer
// fails. On success the app is installed but still running — call `relaunchApp`.
export const installUpdate = async (
  onEvent: (event: DownloadEvent) => void,
): Promise<void> => {
  if (!pendingUpdate) throw new Error('no pending update to install');
  // Written down before control leaves this process. The installer replaces
  // the binary and relaunches it (ADR-0067); when that relaunch never comes
  // there is nothing left running to note it afterwards. A failure here is
  // not worth cancelling the update over: it costs the diagnostic, not the
  // install.
  try {
    await recordUpdateAttempt(pendingUpdate.version);
  } catch {
    /* best effort */
  }
  await pendingUpdate.downloadAndInstall((event) =>
    onEvent(event as DownloadEvent),
  );
};

// Relaunch the app so the freshly installed bundle takes over (ADR-0067).
export const relaunchApp = (): Promise<void> => relaunch();
