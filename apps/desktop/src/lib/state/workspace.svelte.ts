// Workspace state shared across the shell: which connection is selected, its
// tables, which table is focused, and the active main-area tab. The sidebar
// and the tab panels all read and drive this one instance, so selecting a
// table in the sidebar and reading it in the Structure tab need no prop
// threading.
//
// Query editor state (the SQL text, the last result) stays local to the Query
// panel — it is specific to that view and preserved by keeping the panel
// mounted, not by living here.
import {
  connectionMarks,
  setConnectionMark,
  listConnections,
  listDatabases,
  listTables,
  reconnectConnection,
  tableKey,
  type ConnectionMark,
  type ConnectionView,
  type TableInfo,
  type DatabaseListing,
} from '$lib/api';
import { drawsDatabaseLevel } from './databases';
import { BROWSE_ROWS } from '$lib/sidebar/menu';
import { browseQuery, usesStructuredQuery } from '$lib/sql/build';
import { latency, untilPainted } from '$lib/status/latency.svelte';

// `versioned` is drawn only for a connection that keeps history (ADR-0165).
export type MainTab = 'query' | 'structure' | 'compare' | 'versioned' | 'review';

class Workspace {
  connections = $state<ConnectionView[]>([]);
  /** The identity mark of each marked connection, keyed by id (ADR-0126).
   *  Unmarked connections are absent. Held here rather than fetched by each
   *  renderer because the sidebar and the connection manager draw the same
   *  mark, and two independent reads would drift for as long as it takes the
   *  slower one to land. */
  marks = $state<Record<string, ConnectionMark>>({});
  connectionId = $state('');
  tables = $state<TableInfo[]>([]);
  selectedTable = $state<TableInfo | null>(null);
  activeTab = $state<MainTab>('query');

  /** Databases drawn above the tables (ADR-0162). Empty means the flat list
   *  every connection had before: one saved with a database, or an engine
   *  that holds one. */
  databases = $state<string[]>([]);
  /** Tables of each database, loaded the first time it is opened. Opening is
   *  what makes the backend connect to it, so fifty listed databases cost
   *  nothing until someone looks inside one. */
  databaseTables = $state<Record<string, TableInfo[]>>({});
  loadingDatabases = $state<Record<string, boolean>>({});
  /** Where table-level calls go: the database last clicked in the tree, or
   *  null for the connection's own. Set by the sidebar on every table click so
   *  a query never runs against a database other than the one in view. */
  database = $state<string | null>(null);

  /** Populated whenever a load fails; surfaced by the shell, cleared on the
   *  next successful action. */
  error = $state('');
  loadingTables = $state(false);
  reconnecting = $state(false);
  /** Moves whenever the connection in view may have changed under the same
   *  id: the list was re-read after an edit, or it was reconnected. What is
   *  asked once per connection (whether it keeps history, ADR-0165) follows
   *  this, so a repaired connection shows its Commits tab without a restart. */
  revision = $state(0);

  /** A request to load SQL into the query editor and run it — raised by the
   *  sidebar context menu ("Select top 100"), consumed by the Query panel.
   *  The seq lets the panel apply each request exactly once, even when the
   *  same SQL text is requested twice in a row. `table`, when present, marks
   *  the request as an editable browse of that table: the panel loads its
   *  primary key so the result grid can offer inline editing (ADR-0042). */
  queryRequest = $state<{ sql: string; seq: number; table?: TableInfo } | null>(
    null,
  );

  /** The currently selected connection, or undefined if none. */
  get connection(): ConnectionView | undefined {
    return this.connections.find((c) => c.id === this.connectionId);
  }

  /** Load connections and auto-select the first, then its tables. */
  async init(): Promise<void> {
    try {
      this.connections = await listConnections();
      await this.#loadMarks();
      if (this.connections.length > 0) {
        await this.selectConnection(this.connections[0].id);
      }
    } catch (e) {
      this.error = String(e);
    }
  }

  /** Reload the connection list after an add/edit/delete. Preserves the
   *  current selection when it survives (re-selecting it so changed
   *  credentials take effect); otherwise falls back to the first connection,
   *  or clears everything when none remain. */
  async refreshConnections(): Promise<void> {
    try {
      this.connections = await listConnections();
      this.revision += 1;
      await this.#loadMarks();
      const survived = this.connections.some((c) => c.id === this.connectionId);
      if (survived) {
        await this.selectConnection(this.connectionId);
      } else if (this.connections.length > 0) {
        await this.selectConnection(this.connections[0].id);
      } else {
        this.connectionId = '';
        this.selectedTable = null;
        this.tables = [];
      }
    } catch (e) {
      this.error = String(e);
    }
  }

  /** Re-read the marks. Swallows its failure on purpose: a mark is a
   *  decoration, and a panel that refuses to list connections because it could
   *  not colour them is worse than an uncoloured list. */
  async #loadMarks(): Promise<void> {
    try {
      this.marks = await connectionMarks();
    } catch {
      this.marks = {};
    }
  }

  /** Set one connection's mark and adopt it locally (ADR-0130).
   *
   *  Unlike `#loadMarks`, this one lets its failure through: the operator just
   *  asked for this, so a mark that did not stick has to say so rather than
   *  silently snapping back on the next read. Re-reads rather than patching
   *  `marks` in place, because the backend is what decides how a mark is
   *  trimmed and whether it counts as one at all. */
  async setMark(id: string, color: string, tag: string): Promise<void> {
    await setConnectionMark(id, color, tag);
    await this.#loadMarks();
  }

  async selectConnection(id: string): Promise<void> {
    this.connectionId = id;
    this.selectedTable = null;
    this.tables = [];
    this.databases = [];
    this.databaseTables = {};
    this.loadingDatabases = {};
    this.database = null;
    this.error = '';
    await this.#loadTree();
  }

  /** Open one database of the tree, loading its tables the first time. */
  async openDatabase(database: string): Promise<void> {
    if (this.databaseTables[database] || this.loadingDatabases[database]) return;
    this.loadingDatabases = { ...this.loadingDatabases, [database]: true };
    try {
      const tables = await listTables(this.connectionId, database);
      this.databaseTables = { ...this.databaseTables, [database]: tables };
    } catch (e) {
      this.error = String(e);
    } finally {
      const { [database]: _, ...rest } = this.loadingDatabases;
      this.loadingDatabases = rest;
    }
  }

  /** Point table-level calls at `database` (null: the connection's own). */
  useDatabase(database: string | null): void {
    this.database = database;
  }

  /** Throw away the live connection and open a new one, then reload the table
   *  list.
   *
   *  Needed because a connection can die in a way this process cannot see:
   *  through an SSH bastion the tunnel dies while the adapter holding it stays
   *  cached, and every call then fails with `expected to read 4 bytes, got 0
   *  bytes at EOF` until the app is restarted. The backend now heals that on
   *  its own once the connection has been idle a while, so this button is
   *  about not having to wait — and about not having to guess whether
   *  clicking again would have worked. */
  async reconnect(): Promise<void> {
    if (!this.connectionId || this.reconnecting) return;
    this.reconnecting = true;
    try {
      await reconnectConnection(this.connectionId);
      this.revision += 1;
      this.error = '';
      this.databaseTables = {};
      await this.#loadTree();
    } catch (e) {
      this.error = String(e);
    } finally {
      this.reconnecting = false;
    }
  }

  /** Focus a table and jump to the Structure tab — clicking a table in the
   *  sidebar is a request to inspect it. On the Commits tab it stays put:
   *  there, inspecting a table means reading its history, which that tab
   *  follows the sidebar to do (ADR-0165). */
  selectTable(table: TableInfo): void {
    this.selectedTable = table;
    if (this.activeTab !== 'versioned') this.activeTab = 'structure';
  }

  setTab(tab: MainTab): void {
    this.activeTab = tab;
  }

  /** Load SQL into the Query editor and switch to it; the panel runs it. Used
   *  for arbitrary generated SQL that is not tied to one editable table. */
  runInEditor(sql: string): void {
    const seq = (this.queryRequest?.seq ?? 0) + 1;
    this.queryRequest = { sql, seq };
    this.activeTab = 'query';
  }

  /** Browse a table's first rows in the Query editor as an *editable* result:
   *  a bounded `SELECT *` plus the table identity, so the panel can load the
   *  primary key and the grid can offer inline cell editing (ADR-0042). */
  browse(table: TableInfo): void {
    const seq = (this.queryRequest?.seq ?? 0) + 1;
    const kind = this.connection?.kind;
    const sql = browseQuery(table, BROWSE_ROWS, kind);
    // A StructuredQuery connection (Firestore) browses read-only: the grid's
    // write-back composes an `UPDATE`, so offering inline editing there would
    // put a cursor in a cell whose save can only fail. Withholding the table
    // identity is what marks the result non-editable.
    this.queryRequest = usesStructuredQuery(kind)
      ? { sql, seq }
      : { sql, seq, table };
    this.activeTab = 'query';
  }

  /** Stable key for a table, used for list keying and equality. */
  key(table: TableInfo): string {
    return tableKey(table);
  }

  /** A database level when the connection can see several and was saved
   *  without one; otherwise the table list, exactly as before. A failed
   *  listing falls back to the table list, which reports its own error. */
  async #loadTree(): Promise<void> {
    if (!this.connectionId) return;
    let listing: DatabaseListing | null = null;
    try {
      listing = await listDatabases(this.connectionId);
    } catch {
      listing = null;
    }
    if (listing && drawsDatabaseLevel(listing)) {
      this.databases = listing.databases;
      this.tables = [];
      return;
    }
    this.databases = [];
    await this.#refreshTables();
  }

  async #refreshTables(): Promise<void> {
    if (!this.connectionId) return;
    this.loadingTables = true;
    const kind = this.connection?.kind ?? '';
    const timed = await untilPainted(async () => {
      try {
        this.tables = await listTables(this.connectionId);
      } finally {
        // Cleared inside the timed work so the paint being waited for is the
        // list itself, not a spinner that is about to disappear.
        this.loadingTables = false;
      }
    });
    latency.recordTables(timed, kind);
    if (timed.failed) this.error = String(timed.error);
  }
}

export const workspace = new Workspace();
