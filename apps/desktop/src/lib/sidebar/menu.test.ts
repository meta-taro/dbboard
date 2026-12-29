import { describe, it, expect } from 'vitest';
import { tableMenuActions, BROWSE_ROWS } from './menu';

const orders = { schema: 'public', name: 'orders' };

describe('tableMenuActions', () => {
  // Parity with the egui build's table right-click menu, which has always
  // offered "select all rows" *and* "count rows"; the desktop shell shipped
  // without the count. Locking the id list keeps a future edit from silently
  // dropping one again.
  it('offers structure, browse, count and copy — in that order', () => {
    expect(tableMenuActions(orders, 'postgres').map((a) => a.id)).toEqual([
      'open-structure',
      'select-top',
      'count-rows',
      'copy-name',
    ]);
  });

  it('browses a bounded first page', () => {
    const browse = tableMenuActions(orders, 'postgres').find(
      (a) => a.id === 'select-top',
    );
    expect(browse).toEqual({
      id: 'select-top',
      n: BROWSE_ROWS,
      sql: `SELECT * FROM "public"."orders" LIMIT ${BROWSE_ROWS};`,
    });
  });

  it('counts every row', () => {
    expect(
      tableMenuActions(orders, 'postgres').find((a) => a.id === 'count-rows'),
    ).toEqual({
      id: 'count-rows',
      sql: 'SELECT COUNT(*) FROM "public"."orders";',
    });
  });

  // The generated SQL follows the connection's dialect: MySQL rejects the
  // ANSI double quote unless the server runs with ANSI_QUOTES.
  it('generates back-quoted SQL for a MySQL connection', () => {
    const actions = tableMenuActions({ schema: 'shop', name: 'orders' }, 'mysql');
    expect(actions.find((a) => a.id === 'select-top')?.sql).toBe(
      `SELECT * FROM \`shop\`.\`orders\` LIMIT ${BROWSE_ROWS};`,
    );
    expect(actions.find((a) => a.id === 'count-rows')?.sql).toBe(
      'SELECT COUNT(*) FROM `shop`.`orders`;',
    );
  });

  // "Copy name" copies the display key, not a quoted SQL fragment — it is for
  // pasting into a chat or a note, not into an editor.
  it('copies the qualified display key, unquoted', () => {
    expect(
      tableMenuActions(orders, 'postgres').find((a) => a.id === 'copy-name'),
    ).toEqual({ id: 'copy-name', text: 'public.orders' });
    expect(
      tableMenuActions({ schema: null, name: 'orders' }, 'turso').find(
        (a) => a.id === 'copy-name',
      ),
    ).toEqual({ id: 'copy-name', text: 'orders' });
  });

  // The sidebar renders before `list_connections` resolves; an undefined kind
  // must still produce a usable (ANSI) menu rather than throw.
  it('still builds a menu when the connection kind is unknown', () => {
    expect(tableMenuActions(orders, undefined).map((a) => a.id)).toEqual([
      'open-structure',
      'select-top',
      'count-rows',
      'copy-name',
    ]);
  });

  // Firestore's browse is a StructuredQuery, and it has no count at all:
  // counting is `:runAggregationQuery`, which the read-only adapter does not
  // implement. Dropping the entry is better than shipping one that always
  // fails (ADR-0093).
  describe('on a Firestore connection', () => {
    const users = { schema: null, name: 'users' };

    it('offers browse and copy, but no count', () => {
      expect(tableMenuActions(users, 'firestore').map((a) => a.id)).toEqual([
        'open-structure',
        'select-top',
        'copy-name',
      ]);
    });

    it('browses with a bounded StructuredQuery rather than SQL', () => {
      expect(
        tableMenuActions(users, 'firestore').find((a) => a.id === 'select-top'),
      ).toEqual({
        id: 'select-top',
        n: BROWSE_ROWS,
        sql: `{\n  "from": [{ "collectionId": "users" }],\n  "limit": ${BROWSE_ROWS}\n}`,
      });
    });
  });
});

describe('tableMenuActions on a terminusdb connection', () => {
  const product = { schema: null, name: 'Product' };

  it('offers browse and copy, but no count', () => {
    expect(tableMenuActions(product, 'terminusdb').map((a) => a.id)).toEqual([
      'open-structure',
      'select-top',
      'copy-name',
    ]);
  });

  it('browses with a bounded document query rather than SQL', () => {
    expect(tableMenuActions(product, 'terminusdb').find((a) => a.id === 'select-top')).toEqual({
      id: 'select-top',
      n: BROWSE_ROWS,
      sql: `{\n  "type": "Product",\n  "count": ${BROWSE_ROWS}\n}`,
    });
  });
});

describe('tableMenuActions on a datomic connection', () => {
  const product = { schema: null, name: 'product' };

  it('offers browse, count and copy', () => {
    expect(tableMenuActions(product, 'datomic').map((a) => a.id)).toEqual([
      'open-structure',
      'select-top',
      'count-rows',
      'copy-name',
    ]);
  });

  it('browses with a bounded Datalog query rather than SQL', () => {
    const top = tableMenuActions(product, 'datomic').find((a) => a.id === 'select-top');
    expect(top).toMatchObject({ id: 'select-top', n: BROWSE_ROWS });
    expect(top && 'sql' in top ? top.sql : '').toMatch(/^\{:query \[:find \(pull \?e \[\*\]\)/);
    expect(top && 'sql' in top ? top.sql : '').toContain(`:limit ${BROWSE_ROWS}}`);
  });
});

// A Redis "table" is a key prefix (ADR-0166). Its structure is the key
// browser, and counting it would walk every key, so the count is left out.
describe('tableMenuActions on a redis connection', () => {
  it('opens the key browser and the bounded SCAN, and offers no count', () => {
    const actions = tableMenuActions({ schema: null, name: 'user:*' }, 'redis');
    expect(actions.map((a) => a.id)).toEqual(['open-structure', 'select-top', 'copy-name']);
    expect(actions[1]).toMatchObject({ sql: 'SCAN 0 MATCH user:* COUNT 100' });
  });
});
