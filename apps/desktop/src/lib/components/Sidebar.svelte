<script lang="ts">
  import { onMount } from 'svelte';
  import { workspace } from '$lib/state/workspace.svelte';
  import { searchSchema, type SchemaMatch, type TableInfo } from '$lib/api';
  import { i18n } from '$lib/i18n/i18n.svelte';
  import { editRequest } from '$lib/connections/edit-request.svelte';
  import ContextMenu, { type MenuItem } from './ContextMenu.svelte';
  import ConnectionManager from './ConnectionManager.svelte';
  import ConnectionMark from './ConnectionMark.svelte';
  import MarkPicker from './MarkPicker.svelte';
  import TableTree from './TableTree.svelte';
  import DatabaseTree from './DatabaseTree.svelte';
  import { tableMenuActions } from '$lib/sidebar/menu';
  import { compare } from '$lib/compare/compare.svelte';
  import { connectionTooltip } from '$lib/connections/label';
  import { markFor, isConnectionColor, colorVar } from '$lib/connections/marks';
  import {
    resolveConnectionsHeight,
    clampConnectionsHeight,
    loadConnectionsHeight,
    saveConnectionsHeight,
    resetConnectionsHeight,
  } from '$lib/layout/panel-split';

  let query = $state('');
  // The horizontal split inside the sidebar (ADR-0131). null means the divider
  // has never been dragged, so the connection list keeps sizing itself to the
  // number of connections; a number is the height the user asked for.
  let chosenHeight = $state<number | null>(null);
  let sidebarHeight = $state(Number.POSITIVE_INFINITY);
  let splitting = $state(false);
  let sidebarEl = $state<HTMLElement | null>(null);
  let listEl = $state<HTMLElement | null>(null);
  let managerOpen = $state(false);
  // Set when the manager is opened for one connection's edit form (#331).
  let managerEditId = $state<string | null>(null);
  $effect(() => {
    if (!editRequest.id) return;
    // Reopen so the manager mounts again and goes straight to that form.
    managerOpen = false;
    managerEditId = editRequest.take();
    queueMicrotask(() => (managerOpen = true));
  });
  let menu = $state<{ x: number; y: number; table: TableInfo } | null>(null);
  // The mark picker, opened on a connection row rather than a table row.
  let markMenu = $state<{ x: number; y: number; id: string; name: string } | null>(
    null,
  );
  // null = not searching (show the full table list); an array = search results.
  let matches = $state<SchemaMatch[] | null>(null);
  let searching = $state(false);
  let searchError = $state('');
  let seq = 0;

  const connectionsHeight = $derived(
    resolveConnectionsHeight(
      chosenHeight,
      workspace.connections.length,
      sidebarHeight,
    ),
  );

  /** How far one arrow-key press moves the divider. */
  const NUDGE = 16;

  onMount(() => {
    chosenHeight = loadConnectionsHeight();
    if (!sidebarEl) return;
    // The ceiling is a share of the sidebar's own height, so it has to be
    // remeasured whenever the window changes shape, not just at startup.
    sidebarHeight = sidebarEl.getBoundingClientRect().height;
    const ro = new ResizeObserver(([entry]) => {
      sidebarHeight = entry.contentRect.height;
    });
    ro.observe(sidebarEl);
    return () => ro.disconnect();
  });

  /** The height the list would have if the divider were dropped here. Measured
   *  from the list's own top, not the sidebar's, so the section heading above
   *  it does not have to be subtracted by hand. */
  function heightAt(clientY: number): number {
    const top = listEl?.getBoundingClientRect().top ?? 0;
    return clampConnectionsHeight(clientY - top, sidebarHeight);
  }

  function startSplit(e: PointerEvent) {
    if (e.button !== 0) return;
    splitting = true;
    // Capture keeps the drag alive when the pointer outruns the handle, which
    // it always does.
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    e.preventDefault();
  }

  function onSplit(e: PointerEvent) {
    if (!splitting) return;
    chosenHeight = heightAt(e.clientY);
  }

  function endSplit(e: PointerEvent) {
    if (!splitting) return;
    splitting = false;
    (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
    if (chosenHeight !== null) saveConnectionsHeight(chosenHeight);
  }

  /** Double-click hands the pane back to the connection count, rather than to
   *  a fixed number: with three connections and with thirty, "the right size"
   *  is not the same height (ADR-0131). */
  function resetSplit() {
    resetConnectionsHeight();
    chosenHeight = null;
  }

  function onSplitKeydown(e: KeyboardEvent) {
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      chosenHeight = clampConnectionsHeight(
        connectionsHeight + (e.key === 'ArrowUp' ? -NUDGE : NUDGE),
        sidebarHeight,
      );
      saveConnectionsHeight(chosenHeight);
    } else if (e.key === 'Home') {
      resetSplit();
    } else {
      return;
    }
    e.preventDefault();
  }

  async function selectConnection(id: string) {
    if (id === workspace.connectionId) return;
    query = '';
    matches = null;
    await workspace.selectConnection(id);
  }

  // Debounced schema search. Blank query shows the plain list (the backend
  // rejects a blank pattern anyway); a token drops stale responses.
  $effect(() => {
    const q = query.trim();
    const connId = workspace.connectionId;
    if (!q || !connId) {
      matches = null;
      searchError = '';
      return;
    }
    const mine = ++seq;
    searching = true;
    const timer = setTimeout(async () => {
      try {
        const view = await searchSchema(connId, q, workspace.database);
        if (mine !== seq) return;
        matches = view.matches;
        searchError = '';
      } catch (err) {
        if (mine !== seq) return;
        matches = [];
        searchError = String(err);
      } finally {
        if (mine === seq) searching = false;
      }
    }, 220);
    return () => clearTimeout(timer);
  });

  // The same schema.table can exist in two databases (ADR-0162), so a row is
  // selected only when its database is the one in use as well.
  function isSelected(t: TableInfo, database: string | null = null): boolean {
    return (
      !!workspace.selectedTable &&
      workspace.database === database &&
      workspace.key(workspace.selectedTable) === workspace.key(t)
    );
  }

  function openMarkPicker(e: MouseEvent, id: string, name: string) {
    e.preventDefault();
    markMenu = { x: e.clientX, y: e.clientY, id, name };
  }

  /** The colour currently stored for `id`, or null. Read raw rather than
   *  through `markFor`, which substitutes the colour name for a missing tag —
   *  useful for rendering, wrong for a picker that has to show what is set. */
  function markColor(id: string) {
    const c = workspace.marks[id]?.color ?? '';
    return isConnectionColor(c) ? c : null;
  }

  function markTag(id: string): string {
    return workspace.marks[id]?.tag ?? '';
  }

  // Lets the failure through rather than swallowing it: the operator just
  // clicked a colour, so a mark that did not stick has to say so.
  async function applyMark(id: string, color: string, tag: string) {
    try {
      await workspace.setMark(id, color, tag);
    } catch (e) {
      workspace.error = String(e);
    }
  }

  /**
   * A table click keeps meaning "browse this table". While a comparison is on
   * screen it *also* moves the report to that table (ADR-0149) — a jump, not
   * a filter: the report stays whole and only the viewport moves. Doing both
   * keeps the sidebar's meaning from depending on which tab is open.
   */
  function selectOrJump(t: TableInfo) {
    workspace.selectTable(t);
    if (compare.active) compare.jumpTo(t);
  }

  function openMenu(e: MouseEvent, table: TableInfo) {
    e.preventDefault();
    menu = { x: e.clientX, y: e.clientY, table };
  }

  // Read-only actions only: inspect, or generate a bounded SELECT to run.
  // Which actions exist and what SQL each generates lives in $lib/sidebar/menu
  // (unit-tested); this only attaches labels and side effects.
  function menuItems(table: TableInfo): MenuItem[] {
    return tableMenuActions(table, workspace.connection?.kind).map((action) => {
      switch (action.id) {
        case 'open-structure':
          return {
            label: i18n.t('menu-open-structure'),
            onSelect: () => workspace.selectTable(table),
          };
        case 'select-top':
          return {
            label: i18n.t('menu-select-top', { n: action.n }),
            onSelect: () => workspace.browse(table),
          };
        case 'count-rows':
          return {
            label: i18n.t('menu-count-rows'),
            onSelect: () => workspace.runInEditor(action.sql),
          };
        case 'copy-name':
          return {
            label: i18n.t('menu-copy-name'),
            separatorBefore: true,
            onSelect: () => navigator.clipboard.writeText(action.text),
          };
      }
    });
  }
</script>

{#snippet dbIcon()}
  <svg class="icon" viewBox="0 0 16 16" aria-hidden="true">
    <ellipse cx="8" cy="3.5" rx="5" ry="2" />
    <path d="M3 3.5v9c0 1.1 2.24 2 5 2s5-.9 5-2v-9" />
    <path d="M3 8c0 1.1 2.24 2 5 2s5-.9 5-2" />
  </svg>
{/snippet}

{#snippet tableIcon()}
  <svg class="icon" viewBox="0 0 16 16" aria-hidden="true">
    <rect x="2" y="3" width="12" height="10" rx="1.5" />
    <line x1="2" y1="6.5" x2="14" y2="6.5" />
    <line x1="6.5" y1="6.5" x2="6.5" y2="13" />
  </svg>
{/snippet}

{#snippet tableRow(t: TableInfo, qualified: boolean, database: string | null)}
  <button
    type="button"
    class="nav-row"
    class:active={isSelected(t, database)}
    onclick={() => {
      workspace.useDatabase(database);
      selectOrJump(t);
    }}
    oncontextmenu={(e) => {
      workspace.useDatabase(database);
      openMenu(e, t);
    }}
    title={workspace.key(t)}
  >
    {@render tableIcon()}
    <span class="nav-name">
      {#if qualified && t.schema}<span class="schema">{t.schema}.</span>{/if}{t.name}
    </span>
    {#if compare.marks.get(workspace.key(t))}
      {@const mark = compare.marks.get(workspace.key(t))}
      {#if mark === 'changed'}
        <span class="diff-dot" title={i18n.t('compare-mark-changed')}></span>
      {:else}
        <span class="diff-side" title={i18n.t('compare-mark-one-side')}>
          {mark === 'left-only' ? '◧' : '◨'}
        </span>
      {/if}
    {/if}
  </button>
{/snippet}

<aside class="sidebar" bind:this={sidebarEl}>
  <div class="section">
    <div class="section-head">
      <div class="eyebrow">{i18n.t('connections-window-title')}</div>
      <button
        type="button"
        class="manage"
        onclick={() => {
          managerEditId = null;
          managerOpen = true;
        }}
      >
        {i18n.t('conn-manage')}
      </button>
    </div>
    <nav
      class="nav-list"
      bind:this={listEl}
      style="height: {connectionsHeight}px"
      aria-label={i18n.t('connections-window-title')}
    >
      {#if workspace.connections.length === 0}
        <p class="hint">{i18n.t('sidebar-connections-empty')}</p>
      {:else}
        {#each workspace.connections as c (c.id)}
          {@const mark = markFor(workspace.marks, c.id)}
          <button
            type="button"
            class="nav-row conn"
            class:active={workspace.connectionId === c.id}
            onclick={() => selectConnection(c.id)}
            oncontextmenu={(e) => openMarkPicker(e, c.id, c.name)}
            title={connectionTooltip(c)}
          >
            <!-- The colour rides at the head of the row, not beside the name:
                 down a list of connections the left edge is the one column
                 the eye can scan without reading (ADR-0130). The bar is
                 rendered even when unmarked, transparent, so marking a row
                 does not shift its name sideways. -->
            <span
              class="mark-bar"
              class:on={!!markColor(c.id)}
              style={markColor(c.id)
                ? `--mark: ${colorVar(markColor(c.id)!)}`
                : undefined}
              aria-hidden="true"
            ></span>
            {@render dbIcon()}
            <span class="nav-name">{c.name}</span>
            <!-- The mark takes the kind's place rather than sitting beside
                 it: the row is one line wide, and "which server is this" is
                 the question being answered here. The kind is still in the
                 tooltip. -->
            {#if mark}
              <!-- The head of the row is the swatch now. -->
              <ConnectionMark {mark} dot={false} />
            {:else}
              <span class="nav-meta">{c.kind}</span>
            {/if}
          </button>
        {/each}
      {/if}
    </nav>
  </div>

  <!-- The same ARIA-sanctioned separator as the window splitter (ADR-0083),
       turned on its side: role=separator takes aria-valuenow and arrow keys,
       and the linter only knows the static, non-interactive kind. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="split"
    class:dragging={splitting}
    role="separator"
    aria-orientation="horizontal"
    aria-label={i18n.t('sidebar-split-resize')}
    aria-valuenow={connectionsHeight}
    title={i18n.t('sidebar-split-resize')}
    tabindex="0"
    onpointerdown={startSplit}
    onpointermove={onSplit}
    onpointerup={endSplit}
    onpointercancel={endSplit}
    ondblclick={resetSplit}
    onkeydown={onSplitKeydown}
  ></div>

  <div class="section tables">
    <div class="search">
      <input
        type="search"
        placeholder={i18n.t('sidebar-search-placeholder')}
        aria-label={i18n.t('sidebar-search-placeholder')}
        bind:value={query}
        disabled={!workspace.connectionId}
        spellcheck="false"
      />
    </div>

    {#if matches === null}
      <!-- Normal browse mode: the full table list. -->
      <div class="heading">
        <span class="eyebrow">{i18n.t('tables-heading')}</span>
        {#if workspace.tables.length > 0}
          <span class="badge">{workspace.tables.length}</span>
        {/if}
      </div>
      <div class="list">
        {#if workspace.databases.length > 0}
          <DatabaseTree row={tableRow} />
        {:else if workspace.loadingTables}
          <p class="hint">{i18n.t('sidebar-loading')}</p>
        {:else if workspace.tables.length === 0}
          <p class="hint">{i18n.t('sidebar-tables-empty')}</p>
        {:else}
          <TableTree tables={workspace.tables} row={tableRow} />
        {/if}
      </div>
    {:else}
      <!-- Search mode. -->
      <div class="heading">
        <span class="eyebrow">{i18n.t('sidebar-matches')}</span>
        {#if !searching}<span class="badge">{matches.length}</span>{/if}
      </div>
      <div class="list">
        {#if searching}
          <p class="hint">{i18n.t('sidebar-searching')}</p>
        {:else if searchError}
          <p class="error">{searchError}</p>
        {:else if matches.length === 0}
          <p class="hint">{i18n.t('sidebar-no-matches')}</p>
        {:else}
          {#each matches as m (workspace.key(m.table))}
            <button
              type="button"
              class="nav-row match"
              class:active={isSelected(m.table)}
              onclick={() => workspace.selectTable(m.table)}
              oncontextmenu={(e) => openMenu(e, m.table)}
              title={workspace.key(m.table)}
            >
              <span class="match-name">
                {@render tableIcon()}
                <span class="nav-name">
                  {#if m.table.schema}<span class="schema"
                      >{m.table.schema}.</span
                    >{/if}{m.table.name}
                </span>
                {#if !m.table_name_matched}<span class="via">col</span>{/if}
              </span>
              {#if m.matched_columns.length > 0}
                <span class="cols">
                  {#each m.matched_columns as c (c.name)}
                    <span class="col-chip">{c.name}</span>
                  {/each}
                </span>
              {/if}
            </button>
          {/each}
        {/if}
      </div>
    {/if}
  </div>
</aside>

{#if menu}
  <ContextMenu
    x={menu.x}
    y={menu.y}
    items={menuItems(menu.table)}
    onClose={() => (menu = null)}
  />
{/if}

{#if markMenu}
  <MarkPicker
    x={markMenu.x}
    y={markMenu.y}
    name={markMenu.name}
    color={markColor(markMenu.id)}
    tag={markTag(markMenu.id)}
    onApply={(color, tag) => applyMark(markMenu!.id, color, tag)}
    onClose={() => (markMenu = null)}
  />
{/if}

{#if managerOpen}
  <ConnectionManager onClose={() => (managerOpen = false)} editId={managerEditId} />
{/if}

<style>
  /* Width is driven by the shell's splitter (ADR-0083); the fallback keeps the
     sidebar usable if this component is ever mounted outside that shell. */
  .sidebar {
    width: var(--sidebar-width, 260px);
    flex: none;
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--bg-surface);
    border-right: 1px solid var(--border);
  }

  .section {
    padding: var(--space-3);
    /* The connections keep the height the divider gave them; the tables below
       take whatever is left (ADR-0131). */
    flex: none;
  }
  .tables {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding-bottom: var(--space-2);
  }

  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }
  /* Quiet text trigger, aligned with the section eyebrow. */
  .manage {
    background: transparent;
    border: none;
    color: var(--text-accent);
    font-size: var(--text-hint);
    font-weight: 600;
    cursor: pointer;
    padding: 2px 4px;
    border-radius: var(--radius-widget);
  }
  .manage:hover {
    background: var(--bg-surface-alt);
  }

  /* Uppercase section label — one step quieter than muted body text. */
  .eyebrow {
    font-size: var(--text-hint);
    font-weight: 700;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--faint);
  }

  input[type='search'] {
    width: 100%;
    background: var(--bg-surface-alt);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: var(--radius-widget);
    padding: 6px 8px;
    font-size: var(--text-body);
  }
  input[type='search']:hover:not(:disabled) {
    border-color: var(--border-strong);
  }
  input[type='search']:disabled {
    opacity: 0.6;
  }
  input[type='search']:focus-visible {
    outline: none;
    border-color: var(--accent);
  }

  .search {
    margin-bottom: var(--space-3);
  }

  /* Height comes from the divider, inline (ADR-0131) — a long connection list
     scrolls here rather than pushing the tables off the bottom of the window,
     which is what it used to do. */
  /* Set only while a comparison is on screen. The dot means "these two
     disagree"; it uses the caution colour, never the danger one — two
     databases differing is an answer, not a fault. */
  .diff-dot {
    width: 6px;
    height: 6px;
    border-radius: var(--radius-pill);
    background: var(--warning);
    flex: none;
    margin-left: auto;
  }
  .diff-side {
    font-size: var(--text-hint);
    color: var(--warning);
    margin-left: auto;
    flex: none;
  }

  .nav-list {
    display: flex;
    flex-direction: column;
    gap: 1px;
    margin-top: var(--space-2);
    overflow-y: auto;
  }

  /* The horizontal twin of the window splitter (ADR-0083): 7px of grab area
     straddling the section boundary, drawn as a hairline. */
  .split {
    position: relative;
    flex: none;
    height: 7px;
    /* Negative margins keep the two lists as close together as the plain
       border used to, while the strip itself stays thick enough to hit. */
    margin: -3px 0;
    z-index: 3;
    cursor: row-resize;
    background: transparent;
    touch-action: none;
  }
  /* The line the sections used to share as a border. Drawn on a child layer so
     the grab area around it can stay invisible. */
  .split::after {
    content: '';
    position: absolute;
    inset: 3px 0;
    background: var(--border);
  }
  .split:hover::after,
  .split:focus-visible::after,
  .split.dragging::after {
    inset: 2px 0;
    background: color-mix(in srgb, var(--accent) 45%, transparent);
  }
  .split:focus-visible {
    outline: none;
  }

  .heading {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-bottom: var(--space-2);
  }
  .badge {
    font-size: var(--text-hint);
    font-weight: 600;
    color: var(--text-accent);
    background: var(--bg-surface-alt);
    border: 1px solid var(--border);
    border-radius: var(--radius-pill);
    padding: 0 8px;
    min-width: 20px;
    text-align: center;
  }

  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  /* Shared navi row: icon + name (+ optional right-aligned meta). Active state
     is an accent-weak fill with a 2px inset accent bar down the left edge. */
  .nav-row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    text-align: left;
    border: none;
    background: transparent;
    color: var(--text);
    font-size: var(--text-body);
    padding: 6px 8px;
    border-radius: var(--radius-widget);
    cursor: pointer;
  }
  .nav-row:hover {
    background: var(--bg-surface-alt);
  }
  .nav-row.active {
    background: var(--accent-weak);
    color: var(--text-accent);
    box-shadow: inset 2px 0 0 var(--accent);
  }

  /* The identity colour, at the head of the row (ADR-0130).
     Always occupies its 3px, coloured or not: a bar that appears only on
     marked rows would indent their names relative to the rest and make the
     list look ragged. The row's own selected-state bar sits further left, at
     the very edge, as an inset shadow — this one starts inside the padding so
     the two never overlap. */
  .mark-bar {
    flex: none;
    width: 3px;
    height: 15px;
    border-radius: 2px;
    background: transparent;
  }
  .mark-bar.on {
    background: var(--mark);
  }

  .icon {
    flex: none;
    width: 15px;
    height: 15px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.3;
    stroke-linecap: round;
    stroke-linejoin: round;
    color: var(--faint);
  }
  .nav-row.active .icon {
    color: var(--accent);
  }

  .nav-name {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .nav-meta {
    flex: none;
    font-size: var(--text-hint);
    color: var(--faint);
    text-transform: capitalize;
  }
  .schema {
    color: var(--text-muted);
  }

  /* A search hit can wrap onto a second line for matched columns. */
  .match {
    flex-direction: column;
    align-items: stretch;
  }
  .match-name {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .via {
    font-size: 9px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-muted);
    border: 1px solid var(--border);
    border-radius: var(--radius-widget);
    padding: 0 4px;
  }
  .cols {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin: 4px 0 0 23px;
  }
  .col-chip {
    font-size: var(--text-hint);
    font-family: var(--font-mono);
    color: var(--text-muted);
    background: var(--bg-surface-alt);
    border-radius: var(--radius-widget);
    padding: 0 6px;
  }

  .hint,
  .error {
    margin: var(--space-2) 0 0;
    font-size: var(--text-small);
  }
  .hint {
    color: var(--text-muted);
  }
  .error {
    color: var(--danger);
    font-family: var(--font-mono);
    white-space: pre-wrap;
  }
</style>
