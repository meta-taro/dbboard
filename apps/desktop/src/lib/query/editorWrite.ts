// The confirmation a typed write gets before it runs (ADR-0182).
//
// Every write is asked about. The ones that cannot be taken back at all — a
// DROP, a TRUNCATE, a privilege change — also need a box ticked, so that the
// key a person presses out of habit for "yes" is not enough on its own.

import type { WriteEffect } from '$lib/api';
import type { MessageKey } from '$lib/i18n/messages';

/** Whether the dialog's Run stays off until the person ticks the box. */
export function needsAcknowledgement(effect: WriteEffect): boolean {
  return effect === 'irreversible';
}

/** The message key that says what this write does. */
export function effectMessage(effect: WriteEffect): MessageKey {
  const keys: Record<WriteEffect, MessageKey> = {
    data: 'editor-write-data',
    schema: 'editor-write-schema',
    irreversible: 'editor-write-irreversible',
  };
  return keys[effect];
}

/** Run is allowed once anything the effect requires has been given. */
export function canRun(effect: WriteEffect, acknowledged: boolean): boolean {
  return !needsAcknowledgement(effect) || acknowledged;
}
