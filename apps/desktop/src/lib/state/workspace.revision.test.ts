// Whether a connection keeps history is asked once per connection. An edit
// or a reconnect can change the answer without changing the id, so both
// bump a revision the shell's checks follow.
import { describe, expect, it, vi } from 'vitest';

vi.mock('$lib/api', async (importOriginal) => {
  const real = await importOriginal<typeof import('$lib/api')>();
  return {
    ...real,
    listConnections: vi.fn(async () => [{ id: 'shop', name: 'Shop', kind: 'mysql' }]),
    connectionMarks: vi.fn(async () => ({})),
    listDatabases: vi.fn(async () => ({ databases: [], default: null })),
    listTables: vi.fn(async () => []),
    reconnectConnection: vi.fn(async () => undefined),
  };
});

// The sidebar waits for a paint after loading; there is none to wait for here.
vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => setTimeout(() => cb(0), 0));

const { workspace } = await import('./workspace.svelte');

describe('workspace.revision', () => {
  it('moves when the connection list is re-read, even for the same id', async () => {
    workspace.connectionId = 'shop';
    const before = workspace.revision;
    await workspace.refreshConnections();
    expect(workspace.error).toBe("");
    expect(workspace.connectionId).toBe('shop');
    expect(workspace.revision).toBeGreaterThan(before);
  });

  it('moves when the connection is reconnected', async () => {
    workspace.connectionId = 'shop';
    const before = workspace.revision;
    await workspace.reconnect();
    expect(workspace.revision).toBeGreaterThan(before);
  });
});
