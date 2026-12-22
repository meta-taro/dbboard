import { describe, expect, it } from 'vitest';

import { pickOption } from './choose';

const kinds = [
  { label: 'Turso / libSQL (local file)', value: 'turso' },
  { label: 'MySQL / MariaDB', value: 'mysql' },
  { label: 'PostgreSQL', value: 'postgres' },
  { label: 'MongoDB', value: 'mongodb' },
];

describe('pickOption', () => {
  it('finds an option by the start of its label, ignoring case', () => {
    expect(pickOption(kinds, 'mysql')).toBe(1);
    expect(pickOption(kinds, 'Postgre')).toBe(2);
  });

  it('prefers an exact name over one that only contains the words', () => {
    expect(pickOption([{ label: 'Neon (Postgres)', value: 'neon' }, ...kinds], 'postgres')).toBe(3);
  });

  it('matches the value too, and a word inside the label', () => {
    expect(pickOption(kinds, 'turso')).toBe(0);
    expect(pickOption(kinds, 'mariadb')).toBe(1);
  });

  it('names nothing for words no option has, or for no words', () => {
    expect(pickOption(kinds, 'oracle')).toBeNull();
    expect(pickOption(kinds, '  ')).toBeNull();
  });
});
