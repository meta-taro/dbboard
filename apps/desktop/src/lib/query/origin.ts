// Where the rows on screen came from, and what that allows. Pure, so the rule
// that an edit goes back to the rows' own connection is unit-tested
// (origin.test.ts) instead of living in a `$derived` in the query panel.
import type { EditVerdict, NotEditable, Rewrite, TableInfo, TableSchema } from '$lib/api';
import type { EditContext } from '$lib/grid/edit';

/** The connection, and the database within it (ADR-0162), that a result was
 *  read from. Captured when the statement starts, never looked up later: the
 *  sidebar may point somewhere else by the time anyone acts on the rows. */
export interface ResultOrigin {
  connectionId: string;
  database: string | null;
}

/** Whether rows read from `origin` still belong to the selected connection. */
export function belongsTo(origin: ResultOrigin | null, current: string | null): boolean {
  return origin !== null && origin.connectionId === current;
}

/** The grid's edit context, or `null` when the rows on screen must not be
 *  edited: no table, no row key (ADR-0181), or rows read from a connection
 *  that is no longer the selected one. A key only identifies a row within the
 *  table it was read from, so an edit sent to any other connection would
 *  rewrite whichever row there has the same key. */
export function editContextFor(
  origin: ResultOrigin | null,
  current: string | null,
  table: TableInfo | null,
  pk: string[],
): EditContext | null {
  if (!origin || !belongsTo(origin, current) || !table || pk.length === 0) return null;
  return { connectionId: origin.connectionId, database: origin.database, table, pk };
}

/** Why the rows on screen cannot be edited: a code the server gave, or
 *  `not-checked` when the question itself failed (ADR-0180). */
export type ReadOnlyReason = NotEditable | 'not-checked';

/** What a hand-written query's verdict sets up: the table, its schema and the
 *  columns to key edits on, or the reason to show instead. Exactly one side is
 *  filled. The key is the primary key, or a unique index standing in for a
 *  missing one (ADR-0181). */
export type EditSetup =
  | {
      table: TableInfo;
      schema: TableSchema;
      key: string[];
      // Key columns the statement left out, and the statement that reads them
      // too, which the panel runs in its place (ADR-0183).
      added: string[];
      keyedSql: string | null;
      reason: null;
    }
  | { table: null; schema: null; key: []; added: []; keyedSql: null; reason: ReadOnlyReason };

/** Turn the server's verdict (or `null` when asking for it failed) into what
 *  the panel holds. A failed question is read-only with a reason, never a
 *  silent read-only: the reason is what stops it looking like a bug. */
export function setupFromVerdict(verdict: EditVerdict | null): EditSetup {
  if (verdict === null) return readOnly('not-checked');
  if (verdict.verdict === 'editable') {
    return {
      table: verdict.table,
      schema: verdict.schema,
      key: verdict.key,
      added: verdict.added,
      keyedSql: verdict.keyed_sql,
      reason: null,
    };
  }
  return readOnly(verdict.reason);
}

/** The editable rewrites offered for a read-only result (ADR-0185): none for
 *  editable rows, a failed check, or a server from before they existed. */
export function rewritesFrom(verdict: EditVerdict | null): Rewrite[] {
  return verdict?.verdict === 'read_only' ? (verdict.rewrites ?? []) : [];
}

/** How a rewrite's button names its table: by name, with the alias the
 *  statement used when it differs, so a self-join's two sides stay apart. */
export function rewriteName(rewrite: Rewrite): string {
  const name = rewrite.table.name;
  return rewrite.label === name ? name : `${name} (${rewrite.label})`;
}

/** A setup that takes no edits, for `reason`. */
export function readOnly(reason: ReadOnlyReason): EditSetup {
  return { table: null, schema: null, key: [], added: [], keyedSql: null, reason };
}

/** The reason a browse is read-only: a table with no primary key and no
 *  unique index to stand in for one (ADR-0181). A browse
 *  still loading its key (or one that has it) has no reason to show. */
export function browseReason(table: TableInfo | null, pk: string[]): ReadOnlyReason | null {
  return table !== null && pk.length === 0 ? 'no-primary-key' : null;
}
