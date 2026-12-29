// The Datomic connection form (ADR-0199). Kept apart from draft.test.ts,
// which is already long, so the kind's whole contract reads in one place.
import { describe, it, expect } from 'vitest';
import {
  CONNECTION_KINDS,
  buildKindEditInput,
  buildKindInput,
  emptyForm,
  fieldsForKind,
  formForEdit,
  requiredFields,
  secretFields,
  supportsSshTunnel,
  validate,
  type ConnectionForm,
} from './draft';
import { usesDsnFields } from './dsn';

function filled(): ConnectionForm {
  return {
    ...emptyForm(),
    id: 'facts',
    name: 'Facts',
    kind: 'datomic',
    base_url: ' http://localhost:8001 ',
    storage: ' dev ',
    database: '',
  };
}

describe('the datomic kind', () => {
  it('is offered in the picker', () => {
    expect(CONNECTION_KINDS).toContain('datomic');
  });

  it('asks for the REST server, the storage alias and a database', () => {
    expect(fieldsForKind('datomic')).toEqual(['base_url', 'storage', 'database']);
    // The REST API has no login, so nothing is masked or sent to the keychain.
    expect(secretFields('datomic')).toEqual([]);
  });

  it('needs the server and the alias, in both modes', () => {
    expect(requiredFields('datomic', 'add')).toEqual(['id', 'name', 'base_url', 'storage']);
    expect(requiredFields('datomic', 'edit')).toEqual(['name', 'base_url', 'storage']);
    expect(validate(filled(), 'add')).toEqual([]);
    expect(validate({ ...filled(), storage: ' ' }, 'add')).toEqual(['storage']);
    expect(validate({ ...filled(), base_url: '' }, 'edit')).toEqual(['base_url']);
  });

  it('is not a DSN kind and cannot sit behind a bastion', () => {
    expect(usesDsnFields('datomic')).toBe(false);
    expect(supportsSshTunnel('datomic')).toBe(false);
  });

  it('add sends a blank database as absent', () => {
    expect(buildKindInput(filled())).toEqual({
      kind: 'datomic',
      base_url: 'http://localhost:8001',
      storage: 'dev',
      database: null,
    });
  });

  it('edit opens on the stored fields', () => {
    const f = formForEdit('facts', 'Facts', {
      kind: 'datomic',
      base_url: 'http://localhost:8001',
      storage: 'dev',
      database: null,
    });
    expect(f.kind).toBe('datomic');
    expect(f.base_url).toBe('http://localhost:8001');
    expect(f.storage).toBe('dev');
    expect(f.database).toBe('');
  });

  // Add and edit share one payload builder, so they cannot drift.
  it('edit sends exactly what add does', () => {
    const f = { ...filled(), database: 'shop' };
    expect(buildKindEditInput(f)).toEqual(buildKindInput(f));
    expect(buildKindEditInput(f)).toEqual({
      kind: 'datomic',
      base_url: 'http://localhost:8001',
      storage: 'dev',
      database: 'shop',
    });
  });
});
