import { describe, it, expect } from 'vitest';
import {
  quoteIdent,
  qualifiedName,
  selectTopN,
  countRows,
  dialectForKind,
  structuredQuery,
  terminusDocumentQuery,
  datomicBrowseQuery,
  datomicCountQuery,
  mongoFindCommand,
  browseQuery,
  countQuery,
  usesStructuredQuery,
  redisScan,
} from './build';

describe('dialectForKind', () => {
  it('maps the MySQL adapter kind to the back-tick dialect', () => {
    expect(dialectForKind('mysql')).toBe('mysql');
  });

  // A `dolt` connection is the MySQL adapter under its own label (ADR-0191).
  it('maps the Dolt kind to the back-tick dialect too', () => {
    expect(dialectForKind('dolt')).toBe('mysql');
  });

  // Every other adapter we ship (Postgres family, SQLite/libSQL, D1) accepts
  // the ANSI double quote, so they share one dialect.
  it.each(['postgres', 'neon', 'supabase', 'aurora-dsql', 'aurora-dsql-iam', 'turso', 'd1'])(
    'maps %s to the ANSI dialect',
    (kind) => {
      expect(dialectForKind(kind)).toBe('ansi');
    },
  );

  // An unknown or not-yet-loaded connection must not silently produce
  // back-ticks; ANSI is the safe default because it is what most engines take.
  it('falls back to ANSI for an unknown or missing kind', () => {
    expect(dialectForKind('something-new')).toBe('ansi');
    expect(dialectForKind(undefined)).toBe('ansi');
  });
});

describe('quoteIdent', () => {
  it('double-quotes a plain identifier', () => {
    expect(quoteIdent('users')).toBe('"users"');
  });

  // Doubling embedded quotes is what keeps a hostile or odd table name from
  // breaking out of the identifier — the one injection surface here.
  it('escapes embedded double quotes by doubling them', () => {
    expect(quoteIdent('we"ird')).toBe('"we""ird"');
  });

  it('back-quotes for MySQL, which rejects "…" without ANSI_QUOTES', () => {
    expect(quoteIdent('users', 'mysql')).toBe('`users`');
  });

  it('escapes embedded back-ticks by doubling them', () => {
    expect(quoteIdent('we`ird', 'mysql')).toBe('`we``ird`');
  });

  // A double quote is an ordinary character inside a back-quoted MySQL
  // identifier, so it must pass through untouched rather than be doubled.
  it('leaves double quotes alone in the MySQL dialect', () => {
    expect(quoteIdent('we"ird', 'mysql')).toBe('`we"ird`');
  });
});

describe('qualifiedName', () => {
  it('quotes a bare (schemaless) table', () => {
    expect(qualifiedName({ schema: null, name: 'orders' })).toBe('"orders"');
  });

  it('quotes schema and name separately', () => {
    expect(qualifiedName({ schema: 'public', name: 'orders' })).toBe(
      '"public"."orders"',
    );
  });

  // The MySQL adapter schema-qualifies every table with its database name.
  it('back-quotes both parts for MySQL', () => {
    expect(qualifiedName({ schema: 'shop', name: 'orders' }, 'mysql')).toBe(
      '`shop`.`orders`',
    );
  });
});

describe('selectTopN', () => {
  it('builds a LIMIT-bounded SELECT * for a schemaless table', () => {
    expect(selectTopN({ schema: null, name: 'orders' }, 100)).toBe(
      'SELECT * FROM "orders" LIMIT 100;',
    );
  });

  it('qualifies the schema when present', () => {
    expect(selectTopN({ schema: 'public', name: 'orders' }, 50)).toBe(
      'SELECT * FROM "public"."orders" LIMIT 50;',
    );
  });

  it('floors and clamps n to a positive integer', () => {
    expect(selectTopN({ schema: null, name: 't' }, 0)).toBe(
      'SELECT * FROM "t" LIMIT 1;',
    );
    expect(selectTopN({ schema: null, name: 't' }, 3.9)).toBe(
      'SELECT * FROM "t" LIMIT 3;',
    );
  });

  it('uses back-ticks for MySQL', () => {
    expect(selectTopN({ schema: 'shop', name: 'orders' }, 100, 'mysql')).toBe(
      'SELECT * FROM `shop`.`orders` LIMIT 100;',
    );
  });
});

describe('countRows', () => {
  it('counts every row of a schema-qualified table', () => {
    expect(countRows({ schema: 'public', name: 'orders' })).toBe(
      'SELECT COUNT(*) FROM "public"."orders";',
    );
  });

  it('counts every row of a schemaless table', () => {
    expect(countRows({ schema: null, name: 'orders' })).toBe(
      'SELECT COUNT(*) FROM "orders";',
    );
  });

  it('uses back-ticks for MySQL', () => {
    expect(countRows({ schema: 'shop', name: 'orders' }, 'mysql')).toBe(
      'SELECT COUNT(*) FROM `shop`.`orders`;',
    );
  });
});

describe('structuredQuery', () => {
  it('builds the bounded StructuredQuery the Firestore adapter runs', () => {
    expect(structuredQuery({ schema: null, name: 'orders' }, 100)).toBe(
      '{\n  "from": [{ "collectionId": "orders" }],\n  "limit": 100\n}',
    );
  });

  // Firestore has no schema layer: `list_tables` reports top-level collection
  // ids, so anything in `schema` is not part of the collection's identity and
  // must not leak into the query.
  it('names the collection alone, ignoring any schema', () => {
    expect(structuredQuery({ schema: 'public', name: 'orders' }, 100)).toBe(
      '{\n  "from": [{ "collectionId": "orders" }],\n  "limit": 100\n}',
    );
  });

  // A collection id is user data, and the query is JSON: an unescaped quote
  // would not be a wrong result but an unparseable request.
  it('escapes a collection id containing JSON-significant characters', () => {
    expect(structuredQuery({ schema: null, name: 'we"ird\\one' }, 1)).toBe(
      '{\n  "from": [{ "collectionId": "we\\"ird\\\\one" }],\n  "limit": 1\n}',
    );
  });

  it('floors the limit to a positive integer, as selectTopN does', () => {
    expect(structuredQuery({ schema: null, name: 't' }, 3.9)).toContain('"limit": 3');
    expect(structuredQuery({ schema: null, name: 't' }, 0)).toContain('"limit": 1');
  });
});

describe('mongoFindCommand', () => {
  // The collection is the whole identity: `list_tables` reports collection
  // names with no schema, exactly as it does for Firestore.
  it('builds a bounded find command', () => {
    expect(mongoFindCommand({ schema: null, name: 'orders' }, 100)).toBe(
      '{\n  "find": "orders",\n  "limit": 100\n}',
    );
  });

  it('escapes a collection name containing JSON-significant characters', () => {
    expect(mongoFindCommand({ schema: null, name: 'we"ird\\one' }, 1)).toBe(
      '{\n  "find": "we\\"ird\\\\one",\n  "limit": 1\n}',
    );
  });

  it('floors the limit to a positive integer, as selectTopN does', () => {
    expect(mongoFindCommand({ schema: null, name: 't' }, 3.9)).toContain('"limit": 3');
    expect(mongoFindCommand({ schema: null, name: 't' }, 0)).toContain('"limit": 1');
  });
});

describe('usesStructuredQuery', () => {
  it('is true for Firestore, whose query text is JSON', () => {
    expect(usesStructuredQuery('firestore')).toBe(true);
  });

  // MongoDB's query text is a command document, also JSON — so the grid must
  // not offer inline editing there either, however many keys the schema has.
  it('is true for MongoDB, whose query text is a command document', () => {
    expect(usesStructuredQuery('mongodb')).toBe(true);
  });

  it.each(['postgres', 'mysql', 'turso', 'd1', 'neon', undefined])(
    'is false for the SQL engine %s',
    (kind) => {
      expect(usesStructuredQuery(kind)).toBe(false);
    },
  );
});

describe('browseQuery', () => {
  it.each(['postgres', 'turso', 'd1', undefined])(
    'generates ANSI SQL for %s',
    (kind) => {
      expect(browseQuery({ schema: 'public', name: 'orders' }, 100, kind)).toBe(
        'SELECT * FROM "public"."orders" LIMIT 100;',
      );
    },
  );

  it('generates MySQL-quoted SQL for MySQL', () => {
    expect(browseQuery({ schema: 'shop', name: 'orders' }, 100, 'mysql')).toBe(
      'SELECT * FROM `shop`.`orders` LIMIT 100;',
    );
  });

  // Firestore takes a StructuredQuery in JSON (ADR-0093); SQL is not a dialect
  // it is bad at, it is a language it does not have.
  it('generates a StructuredQuery for Firestore', () => {
    expect(browseQuery({ schema: null, name: 'orders' }, 100, 'firestore')).toBe(
      structuredQuery({ schema: null, name: 'orders' }, 100),
    );
  });

  // Both are JSON, but not the same JSON: Firestore reads `from`/`collectionId`
  // and MongoDB reads `find`. Sending either shape to the other is a rejected
  // command, so the two must not share a builder.
  it('generates a find command for MongoDB', () => {
    expect(browseQuery({ schema: null, name: 'orders' }, 100, 'mongodb')).toBe(
      mongoFindCommand({ schema: null, name: 'orders' }, 100),
    );
  });
});

// TerminusDB takes a document query in JSON (ADR-0197): the class is `type`,
// and the bound is `count`. Its adapter cannot count, so the menu has no count.
describe('terminusdb', () => {
  it('browses with a bounded document query', () => {
    expect(browseQuery({ schema: null, name: 'Product' }, 100, 'terminusdb')).toBe(
      terminusDocumentQuery({ schema: null, name: 'Product' }, 100),
    );
    expect(terminusDocumentQuery({ schema: null, name: 'Product' }, 100)).toBe(
      '{\n  "type": "Product",\n  "count": 100\n}',
    );
  });

  it('escapes the class name and bounds the count', () => {
    expect(terminusDocumentQuery({ schema: null, name: 'we"ird' }, 0)).toBe(
      '{\n  "type": "we\\"ird",\n  "count": 1\n}',
    );
  });

  it('is not SQL, so the grid stays read-only and there is no count', () => {
    expect(usesStructuredQuery('terminusdb')).toBe(true);
    expect(countQuery({ schema: null, name: 'Product' }, 'terminusdb')).toBeNull();
  });
});

// Datomic takes Datalog in EDN (ADR-0199). Datalog has no limit, so the
// browse is the client API's arg-map with `:limit`; counting is an aggregate.
describe('datomic', () => {
  const product = { schema: null, name: 'product' };

  it('browses with a bounded arg-map query over the namespace', () => {
    expect(browseQuery(product, 100, 'datomic')).toBe(datomicBrowseQuery(product, 100));
    expect(datomicBrowseQuery(product, 100)).toBe(
      '{:query [:find (pull ?e [*])\n' +
        '         :where [?a :db/ident ?ident]\n' +
        '         [?a :db/valueType]\n' +
        '         [(namespace ?ident) ?ns]\n' +
        '         [(= ?ns "product")]\n' +
        '         [?e ?a]]\n' +
        ' :limit 100}',
    );
  });

  it('escapes the namespace and bounds the limit', () => {
    const q = datomicBrowseQuery({ schema: null, name: 'we"ird' }, 0);
    expect(q).toContain('[(= ?ns "we\\"ird")]');
    expect(q).toContain(':limit 1}');
  });

  it('counts with an aggregate, and is not SQL', () => {
    expect(countQuery(product, 'datomic')).toBe(datomicCountQuery(product));
    expect(datomicCountQuery(product)).toMatch(/^\[:find \(count \?e\) \.\n :where /);
    expect(usesStructuredQuery('datomic')).toBe(true);
  });
});

describe('countQuery', () => {
  it('counts rows with SQL on the SQL engines', () => {
    expect(countQuery({ schema: 'public', name: 'orders' }, 'postgres')).toBe(
      'SELECT COUNT(*) FROM "public"."orders";',
    );
    expect(countQuery({ schema: 'shop', name: 'orders' }, 'mysql')).toBe(
      'SELECT COUNT(*) FROM `shop`.`orders`;',
    );
  });

  // Counting in Firestore is `:runAggregationQuery`, a different endpoint the
  // read-only adapter does not implement. Offering the action anyway would put
  // a menu entry there that can only ever fail.
  it('has no counterpart on Firestore', () => {
    expect(countQuery({ schema: null, name: 'orders' }, 'firestore')).toBeNull();
  });

  // MongoDB does have one — `count` is on the adapter's read allowlist — so
  // dropping the action for every structured-query kind would remove a
  // working affordance, not an impossible one.
  it('counts documents with a count command on MongoDB', () => {
    expect(countQuery({ schema: null, name: 'orders' }, 'mongodb')).toBe(
      '{ "count": "orders" }',
    );
  });
});

// A Redis "table" is a key prefix, named by the MATCH pattern that finds its
// keys (ADR-0166), so browsing it is a bounded SCAN.
describe('redis', () => {
  it('browses a prefix with a bounded SCAN', () => {
    expect(browseQuery({ schema: null, name: 'user:*' }, 100, 'redis')).toBe(
      'SCAN 0 MATCH user:* COUNT 100',
    );
  });

  it('quotes a pattern the command line would otherwise split or mangle', () => {
    expect(redisScan({ schema: null, name: 'my key:*' }, 10)).toBe(
      'SCAN 0 MATCH "my key:*" COUNT 10',
    );
    // A glob escape survives the quoting: `\*` in the pattern reaches the
    // server as a literal asterisk.
    expect(redisScan({ schema: null, name: 'a\\*b:*' }, 10)).toBe(
      'SCAN 0 MATCH "a\\\\*b:*" COUNT 10',
    );
  });

  it('keeps the count inside what one call may ask for', () => {
    expect(redisScan({ schema: null, name: 'k' }, 5000)).toBe('SCAN 0 MATCH k COUNT 1000');
    expect(redisScan({ schema: null, name: 'k' }, 0)).toBe('SCAN 0 MATCH k COUNT 1');
  });

  // Counting the keys under a prefix means walking all of them, which is the
  // cost SCAN's paging exists to avoid; the action is dropped instead.
  it('offers no count, and reads as not-SQL', () => {
    expect(countQuery({ schema: null, name: 'user:*' }, 'redis')).toBeNull();
    expect(usesStructuredQuery('redis')).toBe(true);
  });
});
