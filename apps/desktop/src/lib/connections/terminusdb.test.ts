// The TerminusDB connection form (ADR-0197). Kept apart from draft.test.ts,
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
import { secretLabelKey } from './repair';

function filled(): ConnectionForm {
  return {
    ...emptyForm(),
    id: 'graph',
    name: 'Graph',
    kind: 'terminusdb',
    base_url: ' http://127.0.0.1:6363 ',
    organization: '',
    database: '',
    username: 'admin',
    password: 'root',
  };
}

describe('the terminusdb kind', () => {
  it('is offered in the picker', () => {
    expect(CONNECTION_KINDS).toContain('terminusdb');
  });

  it('asks for the server, team, database, user and password', () => {
    expect(fieldsForKind('terminusdb')).toEqual([
      'base_url',
      'organization',
      'database',
      'username',
      'password',
    ]);
    expect(secretFields('terminusdb')).toEqual(['password']);
  });

  it('needs the server, the user and, on add, the password', () => {
    expect(requiredFields('terminusdb', 'add')).toEqual([
      'id',
      'name',
      'base_url',
      'username',
      'password',
    ]);
    // On edit a blank password keeps the stored one.
    expect(requiredFields('terminusdb', 'edit')).toEqual(['name', 'base_url', 'username']);
    expect(validate(filled(), 'add')).toEqual([]);
    expect(validate({ ...filled(), base_url: ' ' }, 'add')).toEqual(['base_url']);
  });

  it('is not a DSN kind and cannot sit behind a bastion', () => {
    expect(usesDsnFields('terminusdb')).toBe(false);
    expect(supportsSshTunnel('terminusdb')).toBe(false);
  });

  it('add sends blank team and database as absent', () => {
    expect(buildKindInput(filled())).toEqual({
      kind: 'terminusdb',
      base_url: 'http://127.0.0.1:6363',
      organization: null,
      database: null,
      user: 'admin',
      password: 'root',
    });
  });

  it('edit opens on the stored fields with the password blank', () => {
    const f = formForEdit('graph', 'Graph', {
      kind: 'terminusdb',
      base_url: 'http://127.0.0.1:6363',
      organization: 'team',
      database: null,
      user: 'admin',
    });
    expect(f.kind).toBe('terminusdb');
    expect(f.base_url).toBe('http://127.0.0.1:6363');
    expect(f.organization).toBe('team');
    expect(f.database).toBe('');
    expect(f.username).toBe('admin');
    expect(f.password).toBe('');
  });

  it('edit sends a blank password as keep, and the same fields add does', () => {
    const f = { ...filled(), organization: 'team', database: 'shop', password: '' };
    expect(buildKindEditInput(f)).toEqual({
      kind: 'terminusdb',
      base_url: 'http://127.0.0.1:6363',
      organization: 'team',
      database: 'shop',
      user: 'admin',
      password: null,
    });
    const add = buildKindInput({ ...f, password: 'x' });
    const edit = buildKindEditInput({ ...f, password: 'x' });
    expect(edit).toEqual(add);
  });

  it('names its keychain slot in the repair dialog', () => {
    expect(secretLabelKey('dbboard.graph.password')).toBe('conn-repair-secret-password');
  });
});
