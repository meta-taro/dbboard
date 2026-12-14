import { describe, expect, it } from 'vitest';
import { canRun, effectMessage, needsAcknowledgement } from './editorWrite';

describe('editor write confirmation', () => {
  it('asks for a ticked box only when the write cannot be undone', () => {
    expect(needsAcknowledgement('data')).toBe(false);
    expect(needsAcknowledgement('schema')).toBe(false);
    expect(needsAcknowledgement('irreversible')).toBe(true);
  });

  it('keeps Run off for an irreversible write until the box is ticked', () => {
    expect(canRun('irreversible', false)).toBe(false);
    expect(canRun('irreversible', true)).toBe(true);
    expect(canRun('data', false)).toBe(true);
  });

  it('names a message for each effect', () => {
    expect(effectMessage('data')).toBe('editor-write-data');
    expect(effectMessage('schema')).toBe('editor-write-schema');
    expect(effectMessage('irreversible')).toBe('editor-write-irreversible');
  });
});
