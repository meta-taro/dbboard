import { describe, expect, it } from 'vitest';
import type { Cell, Column } from '$lib/api';
import { hiddenIndices, withoutHidden } from './hidden';

const columns = [{ name: 'name' }, { name: 'id' }, { name: 'email' }] as Column[];
const rows: Cell[][] = [
  ['Ada', 1, 'a@example.test'],
  ['Bo', 2, null],
];

describe('columns dbboard read but the statement did not ask for (ADR-0183)', () => {
  it('are found by name', () => {
    expect([...hiddenIndices(columns, ['id'])]).toEqual([1]);
    expect(hiddenIndices(columns, []).size).toBe(0);
  });

  it('are left out of what is copied or saved', () => {
    expect(withoutHidden(columns, rows, ['id'])).toEqual({
      columns: [{ name: 'name' }, { name: 'email' }],
      rows: [
        ['Ada', 'a@example.test'],
        ['Bo', null],
      ],
    });
  });

  it('leave the result as it was when there are none', () => {
    const out = withoutHidden(columns, rows, []);
    expect(out.columns).toBe(columns);
    expect(out.rows).toBe(rows);
  });
});
