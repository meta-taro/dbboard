import { describe, expect, it } from 'vitest';

import { cursorKey, type GridCursor } from './cursor';

const at = (row: number, col: number): GridCursor => ({ row, col });
const size = { rows: 100, cols: 5, page: 20 };
const key = (k: string, cursor: GridCursor | null, mods = {}) =>
  cursorKey({ key: k, shift: false, ctrl: false, ...mods }, cursor, size);

describe('cursorKey', () => {
  it('moves one cell with the arrows and stops at the edges', () => {
    expect(key('ArrowDown', at(3, 2))).toEqual({ kind: 'move', to: at(4, 2) });
    expect(key('ArrowRight', at(3, 2))).toEqual({ kind: 'move', to: at(3, 3) });
    expect(key('ArrowUp', at(0, 2))).toEqual({ kind: 'move', to: at(0, 2) });
    expect(key('ArrowLeft', at(3, 0))).toEqual({ kind: 'move', to: at(3, 0) });
    expect(key('ArrowDown', at(99, 4))).toEqual({ kind: 'move', to: at(99, 4) });
    expect(key('ArrowRight', at(99, 4))).toEqual({ kind: 'move', to: at(99, 4) });
  });

  it('jumps a page, and to the ends of a row or of the grid', () => {
    expect(key('PageDown', at(90, 1))).toEqual({ kind: 'move', to: at(99, 1) });
    expect(key('PageUp', at(30, 1))).toEqual({ kind: 'move', to: at(10, 1) });
    expect(key('Home', at(30, 3))).toEqual({ kind: 'move', to: at(30, 0) });
    expect(key('End', at(30, 1))).toEqual({ kind: 'move', to: at(30, 4) });
    expect(key('Home', at(30, 3), { ctrl: true })).toEqual({ kind: 'move', to: at(0, 0) });
    expect(key('End', at(30, 1), { ctrl: true })).toEqual({ kind: 'move', to: at(99, 4) });
  });

  it('the first key into a grid with no cursor lands on the first cell', () => {
    expect(key('ArrowDown', null)).toEqual({ kind: 'move', to: at(0, 0) });
    expect(key('Enter', null)).toEqual({ kind: 'move', to: at(0, 0) });
  });

  it('opens the cell with Enter or F2, and selects its row with Space', () => {
    expect(key('Enter', at(2, 1))).toEqual({ kind: 'open', at: at(2, 1) });
    expect(key('F2', at(2, 1))).toEqual({ kind: 'open', at: at(2, 1) });
    expect(key(' ', at(2, 1))).toEqual({ kind: 'select', row: 2, extend: false, toggle: false });
    expect(key(' ', at(2, 1), { shift: true })).toEqual({
      kind: 'select',
      row: 2,
      extend: true,
      toggle: false,
    });
    expect(key(' ', at(2, 1), { ctrl: true })).toEqual({
      kind: 'select',
      row: 2,
      extend: false,
      toggle: true,
    });
  });

  it('leaves every other key, and an empty grid, alone', () => {
    expect(key('a', at(2, 1))).toBeNull();
    expect(key('Tab', at(2, 1))).toBeNull();
    expect(key('c', at(2, 1), { ctrl: true })).toBeNull();
    expect(cursorKey({ key: 'ArrowDown', shift: false, ctrl: false }, null, { ...size, rows: 0 })).toBeNull();
  });

  it('pulls a cursor left past the end back inside, as after a re-run', () => {
    expect(cursorKey({ key: 'ArrowDown', shift: false, ctrl: false }, at(50, 9), { rows: 10, cols: 3, page: 5 })).toEqual({
      kind: 'move',
      to: at(9, 2),
    });
  });
});
