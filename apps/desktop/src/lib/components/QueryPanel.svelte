<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { workspace } from '$lib/state/workspace.svelte';
  import { uiCommands } from '$lib/ui-command/bus';
  import {
    runReadQuery,
    classifyEditorStatement,
    runEditorWrite,
    browsePage,
    describeForEdit,
    editVerdict,
    configPath,
    type QueryOutput,
    type Rewrite,
    type TableInfo,
    type WriteEffect,
  } from '$lib/api';
  import { i18n } from '$lib/i18n/i18n.svelte';
  import { queryHistory } from '$lib/history/history.svelte';
  import {
    ROW_LIMIT_OPTIONS,
    loadRowLimit,
    saveRowLimit,
    clampLimit,
  } from '$lib/query/limits';
  import {
    advanceTrail,
    firstTrail,
    pageState,
    type Cursor,
  } from '$lib/query/pages';
  import { enumColumns } from '$lib/grid/enum';
  import {
    belongsTo,
    browseReason,
    editContextFor,
    readOnly,
    rewriteName,
    rewritesFrom,
    setupFromVerdict,
    type ReadOnlyReason,
    type ResultOrigin,
  } from '$lib/query/origin';
  import { placePopover, type PopoverPlacement } from '$lib/layout/popover';
  import { runStatus } from '$lib/status/status.svelte';
  import { latency, untilPainted } from '$lib/status/latency.svelte';
  import ResultGrid from './ResultGrid.svelte';
  import EditorWriteDialog from './EditorWriteDialog.svelte';
  import SavedQueries from './SavedQueries.svelte';
  import SqlEditor from './SqlEditor.svelte';

  // Local to the panel: the SQL you typed and the last result persist across
  // tab switches because the shell keeps this panel mounted (display:none),
  // never unmounts it.
  let sql = $state('SELECT 1 AS hello;');
  let editor = $state<SqlEditor | undefined>(undefined);

  // Every write to `sql` that did not come from the keyboard has to reach the
  // editor explicitly; the editor only reads `value` when it builds its view.
  function setSql(next: string) {
    sql = next;
    editor?.setDoc(next);
  }

  let result = $state<QueryOutput | null>(null);
  let error = $state('');
  let busy = $state(false);
  // A typed write waiting for the person's answer (ADR-0182), and the line
  // that reports one that ran. Both belong to the connection they were made
  // on; switching connection clears them with the rest of the result.
  let pendingWrite = $state<{
    connectionId: string;
    database: string | null;
    sql: string;
    effect: WriteEffect;
  } | null>(null);
  let writeNotice = $state('');

  // The row cap actually applied to the *displayed* result, so the grid can
  // report "capped at N" accurately even after the selector later changes.
  let resultLimit = $state<number | undefined>(undefined);

  let rowLimit = $state(loadRowLimit());
  let historyOpen = $state(false);

  // The history popover is positioned with `position: fixed` and explicit
  // coordinates (ADR-0083): the tab pane scrolls, and an absolutely-positioned
  // popover was being clipped by it — upward from a toolbar near the top of the
  // window, the newest entries fell off the screen entirely.
  const HISTORY_POP_HEIGHT = 320;
  const HISTORY_POP_WIDTH = 460;

  let historyBtn = $state<HTMLButtonElement | null>(null);
  let historyPop = $state<PopoverPlacement | null>(null);
  let historyWidth = $state(HISTORY_POP_WIDTH);

  function placeHistory() {
    if (!historyBtn) return;
    historyWidth = Math.min(HISTORY_POP_WIDTH, window.innerWidth * 0.6);
    historyPop = placePopover(
      historyBtn.getBoundingClientRect(),
      { width: window.innerWidth, height: window.innerHeight },
      { width: historyWidth, preferredHeight: HISTORY_POP_HEIGHT },
    );
  }

  function toggleHistory() {
    historyOpen = !historyOpen;
    if (historyOpen) placeHistory();
  }

  const historyStyle = $derived(
    historyPop === null
      ? ''
      : `left:${historyPop.left}px;` +
          (historyPop.top === null
            ? `bottom:${historyPop.bottom}px;`
            : `top:${historyPop.top}px;`) +
          `width:${historyWidth}px;max-height:${historyPop.maxHeight}px`,
  );

  // The table the rows on screen go back to, with its primary key, so the
  // grid can offer inline cell editing (ADR-0042). A browse knows its table;
  // a hand-written query has one only when the server finds that its rows are
  // a single table's, key included (ADR-0180).
  let editTable = $state<TableInfo | null>(null);
  let editPk = $state<string[]>([]);
  // Members of the browsed table's ENUM columns, by column name — read from the
  // same schema call as the primary key, because the member list exists only in
  // the declared type and never in the result-set metadata (ADR-0102).
  let editEnums = $state<Record<string, string[]>>({});
  // Whether the rows came from a browse (paged, rebuilt by the backend) or a
  // statement someone typed (run as written, never paged).
  let browsing = $state(false);
  // Why a hand-written query's rows are read-only, as the server said.
  let handReason = $state<ReadOnlyReason | null>(null);
  // Key columns dbboard read behind a statement that left them out, so its
  // rows can be saved (ADR-0183). In the rows, never on screen.
  let hiddenKey = $state<string[]>([]);
  // Statements that would make a join's or a grouped query's rows editable,
  // one per table behind them (ADR-0185). Shown under the reason; run only
  // when the person picks one.
  let rewrites = $state<Rewrite[]>([]);
  // Read-only rows always say why: without it a refused double-click looks
  // like a bug, and was reported as one.
  const readOnlyReason = $derived(
    browsing ? browseReason(editTable, editPk) : handReason,
  );
  // The connection and database the current result came from (ADR-0162).
  // Captured when the statement starts, so paging and edits keep going there
  // even after the sidebar points somewhere else.
  let resultOrigin = $state.raw<ResultOrigin | null>(null);
  const editContext = $derived(
    editContextFor(resultOrigin, workspace.connectionId, editTable, editPk),
  );
  // Rows from one connection must not sit under another's badge: selecting a
  // different connection clears them, rather than leaving a grid that looks
  // like it belongs to the new one.
  $effect(() => {
    const current = workspace.connectionId;
    untrack(() => {
      if (resultOrigin && !belongsTo(resultOrigin, current)) clearResult();
    });
  });

  function clearResult() {
    resultOrigin = null;
    result = null;
    error = '';
    writeNotice = '';
    pendingWrite = null;
    editTable = null;
    editPk = [];
    editEnums = {};
    handReason = null;
    hiddenKey = [];
    rewrites = [];
  }
  // Keyset paging over a browsed table (ADR-0145). The trail of cursors and
  // what the pager may offer are decided in `$lib/query/pages`, which is where
  // their tests are; this holds the position.
  let cursors = $state<Cursor[]>(firstTrail());
  let pageIndex = $state(0);
  // A hand-written statement is run as written and never paged, so the pager
  // appears only for a browse.
  const paging = $derived(result !== null && browsing && editTable !== null);
  const pager = $derived(pageState(paging ? result : null, pageIndex));

  // First-run guidance: with no connection configured the Run button can only
  // stay disabled, so we explain *why* and *where* to register one. The path
  // is resolved lazily — only fetched while the empty state is actually shown.
  let configFilePath = $state('');
  $effect(() => {
    if (workspace.connections.length === 0 && !configFilePath) {
      configPath()
        .then((p) => (configFilePath = p))
        .catch(() => {
          // Outside a Tauri runtime the command is unavailable; the empty
          // state still explains the situation without the concrete path.
        });
    }
  });

  // Recent queries for the active connection, most-recent-first (reactive).
  const history = $derived(
    workspace.connectionId ? queryHistory.for(workspace.connectionId) : [],
  );

  function onLimitChange(e: Event) {
    const next = clampLimit(Number((e.currentTarget as HTMLSelectElement).value));
    rowLimit = next;
    saveRowLimit(next);
  }

  // Run the current SQL. `table` marks an editable browse of that table (from
  // the sidebar); `null` is an arbitrary query, which is never editable. On a
  // browse we also load the table's primary key so the grid can key its edits.
  async function execute(table: TableInfo | null) {
    const connId = workspace.connectionId;
    if (!connId || busy) return;
    const database = workspace.database;
    const origin: ResultOrigin = { connectionId: connId, database };
    resultOrigin = origin;
    busy = true;
    error = '';
    browsing = table !== null;
    editTable = table;
    editPk = [];
    editEnums = {};
    handReason = null;
    hiddenKey = [];
    rewrites = [];
    const statement = sql;
    cursors = firstTrail();
    pageIndex = 0;
    const limit = rowLimit;
    // Timed around the query alone: the schema read that follows a browse is
    // our own bookkeeping, and charging it to the statement would overstate
    // what the database actually took.
    runStatus.begin();
    // The status bar's clock stops at the reply; this one waits for the grid
    // to paint, which is what a person is actually waiting for.
    const timed = await untilPainted(async () => {
      const rows = await runReadQuery(connId, statement, limit, database);
      runStatus.end(false);
      // The connection changed while the query ran: these rows are not for
      // what is selected now, and the switch has already cleared the grid.
      if (resultOrigin !== origin) return;
      result = rows;
      resultLimit = limit;
    });
    latency.recordFirstRow(timed, workspace.connection?.kind ?? '');
    if (resultOrigin !== origin) {
      if (timed.failed) runStatus.end(true);
      busy = false;
      return;
    }
    try {
      if (timed.failed) throw timed.error;
      queryHistory.record(connId, statement);
      if (!table) {
        await setUpHandEdit(origin, statement);
      } else {
        // A failed schema read just leaves the table read-only (empty PK); the
        // rows still show. Never let it mask a successful query.
        try {
          const { schema, key } = await describeForEdit(connId, table.name, table.schema, database);
          editPk = key;
          editEnums = enumColumns(schema.columns);
        } catch {
          editPk = [];
          editEnums = {};
        }
      }
    } catch (e) {
      runStatus.end(true);
      result = null;
      error = String(e);
      editTable = null;
      editEnums = {};
    } finally {
      busy = false;
    }
  }

  // Ask whether a hand-written query's rows can be edited (ADR-0180). The rows
  // are already on screen; this only decides whether they take edits.
  async function setUpHandEdit(origin: ResultOrigin, statement: string) {
    let verdict = null;
    try {
      verdict = await editVerdict(origin.connectionId, statement, origin.database);
    } catch {
      // Asking failed (the table could not be described, say). The rows stay
      // read-only and say that it could not be checked.
    }
    if (resultOrigin !== origin) return;
    let setup = setupFromVerdict(verdict);
    rewrites = rewritesFrom(verdict);
    if (setup.keyedSql) {
      // The key was only left out of the columns (ADR-0183): read the same
      // rows again with it, and keep it out of sight. If that read fails the
      // rows already on screen stay, read-only for the reason they were.
      try {
        const keyed = await runReadQuery(origin.connectionId, setup.keyedSql, resultLimit, origin.database);
        if (resultOrigin !== origin) return;
        result = keyed;
        hiddenKey = setup.added;
      } catch {
        setup = readOnly('key-not-selected');
      }
    }
    editTable = setup.table;
    editPk = setup.key;
    editEnums = setup.schema ? enumColumns(setup.schema.columns) : {};
    handReason = setup.reason;
  }

  // ADR-0185: the person chose to edit one table's rows behind a read-only
  // result. The rewrite goes into the editor before it runs, so what runs is
  // on screen; the statement they wrote is still in History.
  function runRewrite(rewrite: Rewrite) {
    setSql(rewrite.sql);
    void run();
  }

  // The Run button and history replay run the statement as written; its rows
  // take edits only when the server finds they are one table's (ADR-0180).
  //
  // A statement that writes is not run here: it waits in `pendingWrite` for
  // the person to confirm it (ADR-0182). If asking fails, the read path runs
  // it and reports its own error, which is what happened before writes were
  // possible at all.
  async function run() {
    const connId = workspace.connectionId;
    if (!connId || busy) return;
    const database = workspace.database;
    const statement = sql;
    writeNotice = '';
    let verdict: Awaited<ReturnType<typeof classifyEditorStatement>> = { kind: 'read' };
    try {
      verdict = await classifyEditorStatement(connId, statement, database);
    } catch {
      // Fall through to the read path.
    }
    if (workspace.connectionId !== connId) return;
    if (verdict.kind === 'read') {
      execute(null);
    } else if (verdict.kind === 'refused') {
      error = i18n.t('editor-write-refused', { reason: verdict.reason });
    } else {
      pendingWrite = { connectionId: connId, database, sql: statement, effect: verdict.effect };
    }
  }

  // The person said yes. The rows on screen may no longer match the database,
  // so they go; what is left is the count the engine reported.
  async function confirmWrite() {
    const write = pendingWrite;
    pendingWrite = null;
    if (!write || busy) return;
    busy = true;
    error = '';
    runStatus.begin();
    try {
      const out = await runEditorWrite(write.connectionId, write.sql, write.database);
      runStatus.end(false);
      queryHistory.record(write.connectionId, write.sql);
      result = null;
      editTable = null;
      writeNotice = i18n.t('editor-write-done', { count: out.rows_affected });
    } catch (e) {
      runStatus.end(true);
      error = String(e);
    } finally {
      busy = false;
    }
  }

  // Re-run the same browse after a committed save so the grid reflects what
  // actually landed (a typed/triggered column may differ from the text sent).
  // The *same page*, not the first one: a save on page 7 that dropped the
  // reader back to page 1 would be its own bug report.
  function reloadAfterSave() {
    if (browsing && editTable) {
      readPage(editTable, pageIndex);
    } else {
      execute(null);
    }
  }

  // Read one page of a browsed table. Separate from `execute` because the
  // backend *builds* this statement, which is the whole reason it may add the
  // ORDER BY / WHERE / LIMIT that paging needs (ADR-0145). `index` is the page
  // to land on; its cursor is already in `cursors`.
  async function readPage(table: TableInfo, index: number) {
    const origin = resultOrigin;
    if (!origin || busy) return;
    const connId = origin.connectionId;
    busy = true;
    error = '';
    browsing = true;
    editTable = table;
    handReason = null;
    hiddenKey = [];
    rewrites = [];
    const limit = rowLimit;
    runStatus.begin();
    try {
      const page = await browsePage(connId, table, limit, cursors[index] ?? null, origin.database);
      runStatus.end(false);
      if (resultOrigin !== origin) return;
      result = page;
      resultLimit = limit;
      pageIndex = index;
      cursors = advanceTrail(cursors, index, page.next_cursor);
      // A failed schema read just leaves the table read-only (empty PK); the
      // rows still show. Never let it mask a successful read.
      try {
        const { schema, key } = await describeForEdit(connId, table.name, table.schema, origin.database);
        editPk = key;
        editEnums = enumColumns(schema.columns);
      } catch {
        editPk = [];
        editEnums = {};
      }
    } catch (e) {
      runStatus.end(true);
      if (resultOrigin !== origin) return;
      result = null;
      error = String(e);
      editTable = null;
      editPk = [];
      editEnums = {};
    } finally {
      busy = false;
    }
  }

  // Start a browse at page one, discarding whatever trail a previous one left.
  // The rows come from wherever the sidebar points now, not from wherever the
  // last hand-written query ran: a table opened under another database is read
  // from that database.
  function startBrowse(table: TableInfo) {
    const connId = workspace.connectionId;
    if (!connId || busy) return;
    resultOrigin = { connectionId: connId, database: workspace.database };
    cursors = firstTrail();
    pageIndex = 0;
    editPk = [];
    editEnums = {};
    readPage(table, 0);
  }

  function nextPage() {
    if (browsing && editTable && pager.canNext) readPage(editTable, pageIndex + 1);
  }

  function prevPage() {
    if (browsing && editTable && pager.canPrev) readPage(editTable, pageIndex - 1);
  }

  function loadFromHistory(entry: string) {
    setSql(entry);
    historyOpen = false;
  }

  function clearHistory() {
    if (!workspace.connectionId) return;
    if (!confirm(i18n.t('history-clear-confirm'))) return;
    queryHistory.clear(workspace.connectionId);
  }

  // Claim the two verbs an MCP client can aim at the editor (ADR-0109). This
  // panel stays mounted for the life of the window, so the claim lasts as
  // long as the channel does. Both answer only once the work has finished —
  // an agent that was told "ran" before the rows arrived would read the
  // previous result as this one's.
  onMount(() => {
    const releaseSetSql = uiCommands.on('set_editor_sql', async (command) => {
      setSql(command.sql);
      workspace.setTab('query');
      return `editor set to ${command.sql.length} characters`;
    });
    const releaseRun = uiCommands.on('run_query', async () => {
      if (!workspace.connectionId) {
        throw new Error('no connection is selected');
      }
      if (busy) {
        throw new Error('a query is already running in this window');
      }
      workspace.setTab('query');
      await execute(null);
      // `execute` reports failure by filling `error` rather than throwing, so
      // returning here regardless would call a failed query a success.
      if (error) throw new Error(error);
      const count = result?.row_count ?? 0;
      return `${count} row${count === 1 ? '' : 's'}`;
    });
    return () => {
      releaseSetSql();
      releaseRun();
    };
  });

  // Consume a query the sidebar context menu pushed in ("Select top 100"):
  // load it into the editor and run it, exactly once per request. A request
  // carrying a `table` is an editable browse; otherwise it is arbitrary SQL.
  let lastSeq = 0;
  $effect(() => {
    const req = workspace.queryRequest;
    if (req && req.seq !== lastSeq) {
      lastSeq = req.seq;
      setSql(req.sql);
      // The editor still shows the generated `SELECT * … LIMIT n` — it is a
      // starting point people edit. Paging happens on the result, not on that
      // text, so editing it and pressing Run leaves the paged world and
      // becomes an ordinary hand-written query (ADR-0145).
      if (req.table) {
        startBrowse(req.table);
      } else {
        execute(null);
      }
    }
  });
</script>

<div class="panel">
  {#if workspace.connections.length === 0}
    <div class="empty" role="note">
      <h2 class="empty-title">{i18n.t('empty-no-connection-title')}</h2>
      <p class="empty-body">{i18n.t('empty-no-connection-body')}</p>
      <div class="empty-path">
        <span class="empty-path-label">{i18n.t('empty-config-path-label')}</span>
        <code class="empty-path-value"
          >{configFilePath || i18n.t('empty-config-path-loading')}</code
        >
      </div>
    </div>
  {/if}

  <div class="editor">
    <SqlEditor bind:this={editor} bind:value={sql} onRun={run} />
    <div class="editor-bar">
      <div class="left-tools">
        <SavedQueries
          connectionId={workspace.connectionId ?? null}
          {sql}
          onLoad={setSql}
        />
        <div class="history">
          <button
            type="button"
            class="chip"
            bind:this={historyBtn}
            onclick={toggleHistory}
            disabled={!workspace.connectionId}
            aria-expanded={historyOpen}
            title={i18n.t('history-heading')}
          >
            🕘 {i18n.t('history-title', { count: history.length })}
          </button>

          {#if historyOpen}
            <div class="history-pop" role="menu" style={historyStyle}>
              <div class="history-head">
                <span class="history-title">{i18n.t('history-heading')}</span>
                {#if history.length > 0}
                  <button type="button" class="linkish" onclick={clearHistory}>
                    {i18n.t('history-clear')}
                  </button>
                {/if}
              </div>
              {#if history.length === 0}
                <p class="history-empty">{i18n.t('history-empty')}</p>
              {:else}
                <ul class="history-list">
                  {#each history as entry (entry.at + entry.sql)}
                    <li>
                      <button
                        type="button"
                        class="history-item"
                        onclick={() => loadFromHistory(entry.sql)}
                        title={entry.sql}
                      >
                        {entry.sql}
                      </button>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>
          {/if}
        </div>
      </div>

      <div class="right-tools">
        <!-- With a database level in the tree (ADR-0162), a typed query goes to
             the database last clicked there, and nothing else on screen says
             which one that is. -->
        {#if workspace.databases.length > 0}
          <span class="target-db" title={i18n.t('query-target-hint')}>
            {i18n.t('query-target', {
              name: workspace.database ?? i18n.t('query-target-default'),
            })}
          </span>
        {/if}
        <label class="limit">
          <span class="limit-label">{i18n.t('result-row-limit')}</span>
          <select value={rowLimit} onchange={onLimitChange}>
            {#each ROW_LIMIT_OPTIONS as opt (opt)}
              <option value={opt}>{opt}</option>
            {/each}
          </select>
        </label>
        <span class="kbd-hint">⌘/Ctrl + Enter</span>
        <button
          class="run"
          onclick={run}
          disabled={!workspace.connectionId || busy}
        >
          {busy ? i18n.t('query-run-busy') : `▸ ${i18n.t('sql-run-button')}`}
        </button>
      </div>
    </div>
  </div>

  {#if error}
    <p class="error">{error}</p>
  {/if}
  {#if writeNotice}
    <p class="write-notice" role="status">{writeNotice}</p>
  {/if}
  {#if pendingWrite}
    <EditorWriteDialog
      connectionName={workspace.connections.find((c) => c.id === pendingWrite?.connectionId)?.name ??
        pendingWrite.connectionId}
      mark={workspace.marks[pendingWrite.connectionId]}
      database={pendingWrite.database}
      sql={pendingWrite.sql}
      effect={pendingWrite.effect}
      onRun={confirmWrite}
      onCancel={() => (pendingWrite = null)}
    />
  {/if}

  {#if result}
    <div class="result">
      {#if readOnlyReason}
        <p class="readonly-note" role="note">
          {i18n.t(`edit-readonly-${readOnlyReason}`)}
          {#if !browsing && rewrites.length > 0}
            <span class="rewrites">
              {i18n.t('edit-rewrite-offer')}
              {#each rewrites as rewrite (rewrite.label)}
                <button
                  type="button"
                  class="rewrite"
                  title={rewrite.sql}
                  disabled={busy}
                  onclick={() => runRewrite(rewrite)}
                >
                  {i18n.t('edit-rewrite-run', { table: rewriteName(rewrite) })}
                </button>
              {/each}
            </span>
          {/if}
        </p>
      {:else if hiddenKey.length > 0 && editContext}
        <p class="readonly-note" role="note">
          {i18n.t('edit-key-added', { columns: hiddenKey.join(', ') })}
        </p>
      {/if}
      <ResultGrid
        columns={result.columns}
        rows={result.rows}
        rowCount={result.row_count}
        truncated={result.truncated}
        limit={resultLimit}
        edit={editContext}
        enums={editEnums}
        partial={result.truncated || result.has_more || pageIndex > 0}
        hidden={hiddenKey}
        onSaved={reloadAfterSave}
      />
      {#if paging}
        <div class="pager">
          <button
            type="button"
            class="chip"
            onclick={prevPage}
            disabled={!pager.canPrev || busy}>{i18n.t('result-page-prev')}</button
          >
          <span class="pager-position"
            >{i18n.t('result-page-position', { page: pageIndex + 1 })}</span
          >
          <button
            type="button"
            class="chip"
            onclick={nextPage}
            disabled={!pager.canNext || busy}>{i18n.t('result-page-next')}</button
          >
          {#if pager.stranded}
            <span class="pager-note" role="note"
              >{i18n.t('result-page-no-cursor')}</span
            >
          {:else if pager.atEnd}
            <span class="pager-note">{i18n.t('result-page-end')}</span>
          {/if}
        </div>
      {/if}
    </div>
  {/if}
</div>

<!-- Click-away closes the history popover; a resize re-places it, since its
     fixed coordinates were measured against the old window. -->
<svelte:window
  onclick={(e) => {
    if (historyOpen && !(e.target as HTMLElement).closest('.history')) {
      historyOpen = false;
    }
  }}
  onresize={() => historyOpen && placeHistory()}
/>

<style>
  .panel {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-4);
    min-height: 0;
  }

  .editor {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  /* First-run empty state: quiet, explanatory card above the (inert) editor. */
  .empty {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-4);
    background: var(--bg-surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-window);
  }
  .empty-title {
    margin: 0;
    font-size: var(--text-heading);
    font-weight: 600;
    color: var(--text);
  }
  .empty-body {
    margin: 0;
    max-width: 68ch;
    color: var(--text-muted);
    font-size: var(--text-small);
    line-height: 1.6;
  }
  .empty-path {
    display: flex;
    flex-direction: column;
    gap: 3px;
    margin-top: var(--space-1);
  }
  .empty-path-label {
    font-size: var(--text-hint);
    font-weight: 700;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--faint);
  }
  .empty-path-value {
    font-family: var(--font-mono);
    font-size: var(--text-small);
    color: var(--text-accent);
    user-select: all;
    word-break: break-all;
  }

  .editor-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
  }
  .right-tools {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }

  .history {
    position: relative;
  }
  .chip {
    background: var(--bg-surface);
    color: var(--text-muted);
    border: 1px solid var(--border);
    border-radius: var(--radius-widget);
    padding: 5px 12px;
    font-size: var(--text-hint);
    font-weight: 600;
    cursor: pointer;
  }
  .chip:hover:not(:disabled) {
    border-color: var(--border-strong);
    color: var(--text);
  }
  .chip:disabled {
    opacity: 0.5;
    cursor: default;
  }

  /* Fixed, not absolute: the tab pane scrolls and would otherwise clip the
     popover. Position, width and height all come from `placePopover`
     (ADR-0083), which flips it below the button when there is no room above. */
  .history-pop {
    position: fixed;
    display: flex;
    flex-direction: column;
    background: var(--bg-surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-window);
    box-shadow: var(--shadow-popover);
    overflow: hidden;
    z-index: 20;
  }
  .history-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--border);
  }
  .history-title {
    font-size: var(--text-hint);
    font-weight: 700;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--faint);
  }
  .linkish {
    background: transparent;
    border: none;
    color: var(--text-muted);
    font-size: var(--text-hint);
    font-weight: 600;
    cursor: pointer;
    padding: 0;
  }
  .linkish:hover {
    color: var(--danger);
  }
  .history-empty {
    margin: 0;
    padding: var(--space-3);
    color: var(--text-muted);
    font-size: var(--text-small);
  }
  .history-list {
    list-style: none;
    margin: 0;
    padding: 4px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .history-item {
    display: block;
    width: 100%;
    text-align: left;
    background: transparent;
    border: none;
    color: var(--text);
    font-family: var(--font-mono);
    font-size: var(--text-small);
    padding: 6px 8px;
    border-radius: var(--radius-widget);
    cursor: pointer;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .history-item:hover {
    background: var(--bg-surface-alt);
  }

  .target-db {
    font-size: var(--text-hint);
    color: var(--text-muted);
    max-width: 16rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .limit {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .limit-label {
    font-size: var(--text-hint);
    color: var(--text-muted);
  }
  .limit select {
    background: var(--bg-surface);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: var(--radius-widget);
    padding: 4px 8px;
    font-size: var(--text-hint);
    font-weight: 600;
    cursor: pointer;
  }
  .limit select:hover {
    border-color: var(--border-strong);
  }

  .kbd-hint {
    font-size: var(--text-hint);
    color: var(--text-muted);
  }

  .run {
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
    border: none;
    border-radius: var(--radius-widget);
    padding: 7px 22px;
    cursor: pointer;
  }
  .run:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .error {
    margin: 0;
    color: var(--danger);
    font-family: var(--font-mono);
    font-size: var(--text-small);
    white-space: pre-wrap;
  }
  .write-notice {
    margin: 0;
    color: var(--success);
    font-size: var(--text-small);
  }

  /* The result grid owns its own scroll/height; give it room to grow. */
  .result {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-height: 0;
  }

  /* Why a browsed table isn't editable — a table with no declared primary key
     has no safe row key, so it stays read-only (parity with the egui editor). */
  .rewrites {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-left: 6px;
  }
  .rewrite {
    padding: 1px 8px;
    font-size: var(--text-hint);
  }
  .readonly-note {
    margin: 0;
    padding: 6px 10px;
    background: var(--bg-surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-widget);
    color: var(--text-muted);
    font-size: var(--text-hint);
  }

  /* Page controls for a browsed table (ADR-0145). Below the grid, because
     that is where a reader arrives when they run out of rows. */
  .pager {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    flex-wrap: wrap;
  }

  .pager-position {
    color: var(--text-muted);
    font-size: var(--text-hint);
    font-variant-numeric: tabular-nums;
  }

  .pager-note {
    color: var(--text-muted);
    font-size: var(--text-hint);
  }
</style>
