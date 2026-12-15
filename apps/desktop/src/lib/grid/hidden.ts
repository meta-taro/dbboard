// Columns the grid holds but does not show: the key columns dbboard read
// behind a hand-written statement that left them out, so its rows could be
// saved (ADR-0183). They stay in `rows` because an edit's WHERE is built from
// them; they stay out of sight, and out of what is copied or saved, because
// the person did not ask for them.
import type { Cell, Column } from '$lib/api';

/** The positions of the `hidden` columns among `columns`. */
export function hiddenIndices(columns: Column[], hidden: string[]): Set<number> {
  const out = new Set<number>();
  if (hidden.length === 0) return out;
  columns.forEach((c, i) => {
    if (hidden.includes(c.name)) out.add(i);
  });
  return out;
}

/** The result as the statement asked for it, without the `hidden` columns. */
export function withoutHidden(
  columns: Column[],
  rows: Cell[][],
  hidden: string[],
): { columns: Column[]; rows: Cell[][] } {
  const drop = hiddenIndices(columns, hidden);
  if (drop.size === 0) return { columns, rows };
  const keep = (_: unknown, i: number) => !drop.has(i);
  return { columns: columns.filter(keep), rows: rows.map((r) => r.filter(keep)) };
}
