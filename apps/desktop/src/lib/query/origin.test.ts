import { describe, expect, it } from 'vitest';

import type { TableInfo, TableSchema } from '$lib/api';
import {
  belongsTo,
  browseReason,
  editContextFor,
  rewriteName,
  rewritesFrom,
  setupFromVerdict,
  type ResultOrigin,
} from './origin';

const products: TableInfo = { schema: 'public', name: 'products' };
const staging: ResultOrigin = { connectionId: 'staging', database: null };

describe('the rows on screen', () => {
  it('belong to the connection they were read from', () => {
    expect(belongsTo(staging, 'staging')).toBe(true);
  });

  it('stop belonging once another connection is selected', () => {
    expect(belongsTo(staging, 'prod')).toBe(false);
    expect(belongsTo(staging, null)).toBe(false);
  });

  it('belong to nothing before anything has run', () => {
    expect(belongsTo(null, 'staging')).toBe(false);
  });
});

describe('the edit context', () => {
  it('sends an edit back to the connection and database the rows came from', () => {
    const origin: ResultOrigin = { connectionId: 'shop-pg', database: 'crm' };
    expect(editContextFor(origin, 'shop-pg', products, ['id'])).toEqual({
      connectionId: 'shop-pg',
      database: 'crm',
      table: products,
      pk: ['id'],
    });
  });

  // The bug this exists for: browse `products` on staging, select prod, edit a
  // cell, save. The context used to take the *selected* connection, so the
  // UPDATE keyed on staging's primary keys landed on prod's rows.
  it('is withheld once a different connection is selected', () => {
    expect(editContextFor(staging, 'prod', products, ['id'])).toBeNull();
  });

  it('is withheld for a table with no primary key', () => {
    expect(editContextFor(staging, 'staging', products, [])).toBeNull();
  });

  it('is withheld for a hand-written query', () => {
    expect(editContextFor(staging, 'staging', null, ['id'])).toBeNull();
  });
});

describe('a hand-written query (ADR-0180)', () => {
  const schema = { primary_key: ['id'], columns: [] } as unknown as TableSchema;

  it('is set up for editing when the server finds its table', () => {
    expect(
      setupFromVerdict({
        verdict: 'editable',
        table: products,
        schema,
        key: ['id'],
        added: [],
        keyed_sql: null,
      }),
    ).toEqual({
      table: products,
      schema,
      key: ['id'],
      added: [],
      keyedSql: null,
      reason: null,
    });
  });

  it('carries the key columns the server added, and the statement that reads them (ADR-0183)', () => {
    const setup = setupFromVerdict({
      verdict: 'editable',
      table: products,
      schema,
      key: ['id'],
      added: ['id'],
      keyed_sql: 'SELECT name, "id" FROM products',
    });
    expect(setup.added).toEqual(['id']);
    expect(setup.keyedSql).toBe('SELECT name, "id" FROM products');
  });

  it('keys its edits on the columns the server chose, not only a primary key (ADR-0181)', () => {
    const unkeyed = { primary_key: [], columns: [] } as unknown as TableSchema;
    const setup = setupFromVerdict({
      verdict: 'editable',
      table: products,
      schema: unkeyed,
      key: ['sku'],
      added: [],
      keyed_sql: null,
    });
    expect(setup.key).toEqual(['sku']);
  });

  it('carries the reason the server gave when it is read-only', () => {
    expect(setupFromVerdict({ verdict: 'read_only', reason: 'several-tables', rewrites: [] })).toEqual({
      table: null,
      schema: null,
      key: [],
      added: [],
      keyedSql: null,
      reason: 'several-tables',
    });
  });

  it('says it could not check, rather than nothing, when asking failed', () => {
    expect(setupFromVerdict(null).reason).toBe('not-checked');
  });
});

describe('a browse', () => {
  it('names the missing key as its reason', () => {
    expect(browseReason(products, [])).toBe('no-primary-key');
  });

  it('has no reason once its key is known, or before it has a table', () => {
    expect(browseReason(products, ['id'])).toBeNull();
    expect(browseReason(null, [])).toBeNull();
  });
});

describe('rewritesFrom', () => {
  const rewrite = { table: products, label: 'p', sql: 'SELECT * FROM products' };

  it('offers what the server built for a read-only result', () => {
    expect(rewritesFrom({ verdict: 'read_only', reason: 'grouped', rewrites: [rewrite] })).toEqual([
      rewrite,
    ]);
  });

  it('offers nothing for editable rows, a failed check, or an older server', () => {
    expect(rewritesFrom(null)).toEqual([]);
    expect(
      rewritesFrom({
        verdict: 'editable',
        table: products,
        schema: { table: products, columns: [], primary_key: ['id'] } as unknown as TableSchema,
        key: ['id'],
        added: [],
        keyed_sql: null,
      }),
    ).toEqual([]);
    const older = { verdict: 'read_only', reason: 'grouped' } as unknown as Parameters<typeof rewritesFrom>[0];
    expect(rewritesFrom(older)).toEqual([]);
  });
});

describe('rewriteName', () => {
  it('names the table, with the alias when the statement used one', () => {
    expect(rewriteName({ table: products, label: 'products', sql: '' })).toBe('products');
    expect(rewriteName({ table: products, label: 'p', sql: '' })).toBe('products (p)');
  });
});
