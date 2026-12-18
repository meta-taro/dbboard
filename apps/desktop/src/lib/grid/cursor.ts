// The result grid's keyboard cursor: which cell a key press acts on, and what
// it does there. Pure, so the grid component only applies the answer
// (unit-tested in cursor.test.ts).
//
// Without this the grid took the mouse for everything — sorting, selecting a
// row, opening a cell to edit it — and a person working from the keyboard
// could read the rows but not touch them.

/** A cell by its position on screen: display row, and index among the
 *  columns that are shown (hidden ones are not counted). */
export interface GridCursor {
  row: number;
  col: number;
}

export interface GridKey {
  key: string;
  shift: boolean;
  /** Ctrl, or Cmd on macOS. */
  ctrl: boolean;
}

export interface GridSize {
  rows: number;
  cols: number;
  /** Rows a PageUp / PageDown moves. */
  page: number;
}

export type CursorAction =
  | { kind: 'move'; to: GridCursor }
  /** Edit the cell, or show its value when it cannot be edited. */
  | { kind: 'open'; at: GridCursor }
  /** Select the cursor's row: alone, added to the range from the anchor, or toggled. */
  | { kind: 'select'; row: number; extend: boolean; toggle: boolean };

const clamp = (n: number, max: number) => Math.max(0, Math.min(n, max));

/** What `key` does with the cursor at `cursor`; null when the key is not the grid's. */
export function cursorKey(
  key: GridKey,
  cursor: GridCursor | null,
  size: GridSize,
): CursorAction | null {
  if (size.rows === 0 || size.cols === 0) return null;
  const last = { row: size.rows - 1, col: size.cols - 1 };
  const move = (row: number, col: number): CursorAction => ({
    kind: 'move',
    to: { row: clamp(row, last.row), col: clamp(col, last.col) },
  });

  const handled = ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'PageUp', 'PageDown', 'Home', 'End', 'Enter', 'F2', ' '];
  if (!handled.includes(key.key)) return null;
  // The first key into the grid only puts the cursor somewhere to start from.
  if (cursor === null) return move(0, 0);
  // A grid re-run with fewer rows or columns can leave it past the end.
  const { row, col } = { row: clamp(cursor.row, last.row), col: clamp(cursor.col, last.col) };

  switch (key.key) {
    case 'ArrowUp':
      return move(row - 1, col);
    case 'ArrowDown':
      return move(row + 1, col);
    case 'ArrowLeft':
      return move(row, col - 1);
    case 'ArrowRight':
      return move(row, col + 1);
    case 'PageUp':
      return move(row - size.page, col);
    case 'PageDown':
      return move(row + size.page, col);
    case 'Home':
      return key.ctrl ? move(0, 0) : move(row, 0);
    case 'End':
      return key.ctrl ? move(last.row, last.col) : move(row, last.col);
    case 'Enter':
    case 'F2':
      return { kind: 'open', at: { row, col } };
    default:
      return { kind: 'select', row, extend: key.shift, toggle: key.ctrl && !key.shift };
  }
}
