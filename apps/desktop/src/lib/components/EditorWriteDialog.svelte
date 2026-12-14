<script lang="ts">
  // Asks before a statement typed into the editor writes (ADR-0182). It names
  // the connection (with its mark, so a production one looks like itself),
  // shows the statement, and says what it does. Cancel is the default: Esc
  // and a click outside both cancel, and nothing here runs on Enter.
  //
  // The whole dialog is a person's act. The agent cursor can point at it but
  // will not press anything in it, so an agent that typed a write into the
  // editor still has to ask the person to run it.
  import { i18n } from '$lib/i18n/i18n.svelte';
  import type { ConnectionMark, WriteEffect } from '$lib/api';
  import { colorVar, isConnectionColor } from '$lib/connections/marks';
  import { canRun, effectMessage, needsAcknowledgement } from '$lib/query/editorWrite';

  interface Props {
    connectionName: string;
    mark: ConnectionMark | undefined;
    database: string | null;
    sql: string;
    effect: WriteEffect;
    onRun: () => void;
    onCancel: () => void;
  }
  let { connectionName, mark, database, sql, effect, onRun, onCancel }: Props = $props();

  let acknowledged = $state(false);
  const runnable = $derived(canRun(effect, acknowledged));
  const markStyle = $derived(
    mark?.color && isConnectionColor(mark.color) ? `--mark: ${colorVar(mark.color)}` : '',
  );

  function onKeydown(e: KeyboardEvent): void {
    if (e.key === 'Escape') onCancel();
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div
  class="backdrop"
  onclick={(e) => {
    if (e.target === e.currentTarget) onCancel();
  }}
  role="presentation"
>
  <div
    class="dialog"
    role="alertdialog"
    aria-modal="true"
    aria-label={i18n.t('editor-write-title')}
    data-agent-refuse
  >
    <header class="head">
      <h2 class="title">{i18n.t('editor-write-title')}</h2>
      <span class="conn" class:marked={!!markStyle} style={markStyle}>
        {connectionName}{#if database} · {database}{/if}{#if mark?.tag}
          <span class="tag">{mark.tag}</span>{/if}
      </span>
    </header>

    <pre class="sql">{sql}</pre>

    <p class="warn" class:danger={effect === 'irreversible'} role="alert">
      {i18n.t(effectMessage(effect))}
    </p>

    {#if needsAcknowledgement(effect)}
      <label class="confirm">
        <input type="checkbox" bind:checked={acknowledged} />
        {i18n.t('editor-write-acknowledge')}
      </label>
    {/if}

    <div class="actions">
      <!-- svelte-ignore a11y_autofocus -->
      <button type="button" class="ghost" onclick={onCancel} autofocus>
        {i18n.t('editor-write-cancel')}
      </button>
      <button
        type="button"
        class="primary"
        class:danger={effect === 'irreversible'}
        onclick={onRun}
        disabled={!runnable}
      >
        {i18n.t('editor-write-run')}
      </button>
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.4);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: var(--space-6);
    z-index: 50;
  }
  .dialog {
    width: min(520px, 92vw);
    background: var(--bg-surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-window);
    box-shadow: var(--shadow-popover);
    padding: var(--space-4);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .title {
    margin: 0;
    font-size: var(--text-heading);
    font-weight: 600;
    color: var(--text);
  }
  .conn {
    font-size: var(--text-hint);
    color: var(--text-muted);
    font-family: var(--font-mono);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .conn.marked {
    color: var(--mark);
  }
  .tag {
    margin-left: var(--space-1);
    padding: 0 6px;
    border-radius: var(--radius-pill);
    border: 1px solid currentColor;
    font-size: var(--text-hint);
  }
  .sql {
    margin: 0;
    max-height: 200px;
    overflow: auto;
    background: var(--bg-surface-alt);
    border: 1px solid var(--border);
    border-radius: var(--radius-widget);
    padding: var(--space-2) var(--space-3);
    font-family: var(--font-mono);
    font-size: var(--text-small);
    color: var(--text);
    white-space: pre-wrap;
    word-break: break-word;
  }
  .warn {
    margin: 0;
    color: var(--warning, #b7791f);
    background: color-mix(in srgb, var(--warning, #b7791f) 10%, transparent);
    border-radius: var(--radius-widget);
    padding: var(--space-2) var(--space-3);
    font-size: var(--text-small);
    line-height: 1.5;
  }
  .warn.danger {
    color: var(--danger);
    background: color-mix(in srgb, var(--danger) 10%, transparent);
  }
  .confirm {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    color: var(--text);
    font-size: var(--text-small);
    line-height: 1.4;
    cursor: pointer;
  }
  .confirm input {
    margin-top: 2px;
    flex: none;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }
  .primary {
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
    border: none;
    border-radius: var(--radius-widget);
    padding: 7px 20px;
    cursor: pointer;
  }
  .primary.danger {
    background: var(--danger);
  }
  .primary:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .ghost {
    background: transparent;
    color: var(--text-muted);
    border: 1px solid var(--border);
    border-radius: var(--radius-widget);
    padding: 7px 16px;
    cursor: pointer;
  }
  .ghost:hover {
    color: var(--text);
    border-color: var(--border-strong);
  }
</style>
