<script lang="ts">
  import { save } from '@tauri-apps/plugin-dialog';
  import { timestampedFileName } from '$lib/export/filename';
  import { toJsonFile } from '$lib/export/json';
  import {
    displayCell,
    isDocument,
    saveTextFile,
    updateRow,
    type Cell,
    type Column,
  } from '$lib/api';
  import { i18n } from '$lib/i18n/i18n.svelte';
  import {
    nextSortKeys,
    sortedIndices,
    toDelimited,
    toDelimitedFile,
    type SortKey,
  } from '$lib/grid/format';
  import {
    buildRowUpdates,
    cellKey,
    needsWideEditor,
    type EditContext,
    type StagedValue,
  } from '$lib/grid/edit';
  import { enumOptions } from '$lib/grid/enum';
  import { hiddenIndices, withoutHidden } from '$lib/grid/hidden';
  import { cursorKey, type GridCursor } from '$lib/grid/cursor';
  import { tick } from 'svelte';
  import CellViewer from './CellViewer.svelte';
  import ExpandedCellEditor from './ExpandedCellEditor.svelte';
  import '$lib/styles/result-grid.css';

  interface Props {
    columns: Column[];
    rows: Cell[][];
    rowCount: number;
    truncated: boolean;
    // The row cap that was applied for this run, so a truncated result can say
    // exactly where it stopped ("capped at 1000") instead of a vague suffix.
    limit?: number;
    // Present when the result is an editable table browse: enables inline cell
    // editing keyed on the table's primary key (ADR-0042). Null = read-only.
    edit?: EditContext | null;
    // Members of every ENUM column of the browsed table, by column name. An
    // enum edited as free text is a spelling test; with this the editor offers
    // the declared members instead (ADR-0102). Empty for a non-enum table, and
    // for any result that is not an editable browse.
    enums?: Record<string, string[]>;
    // Whether rows exist outside this grid — a truncated run, or one page of a
    // paged browse (ADR-0145). An export can only write what the grid holds, so
    // the confirmation says which of the two it just wrote.
    partial?: boolean;
    // Columns held for saving edits but not shown: the key dbboard read behind
    // a statement that left it out (ADR-0183). Never copied or saved either.
    hidden?: string[];
    // Called after a save commits, so the parent can re-run the browse and show
    // engine-normalised values.
    onSaved?: () => void;
  }
  let {
    columns,
    rows,
    rowCount,
    truncated,
    limit,
    edit = null,
    enums = {},
    partial = false,
    hidden = [],
    onSaved,
  }: Props = $props();

  const hiddenCols = $derived(hiddenIndices(columns, hidden));
  // The columns on screen, in order: the keyboard cursor counts these.
  const shownCols = $derived(columns.map((_, i) => i).filter((i) => !hiddenCols.has(i)));
  // The keyboard cursor (display row, shown column), or null until the grid
  // is first used from the keyboard.
  let cursor = $state<GridCursor | null>(null);
  let table = $state<HTMLTableElement | null>(null);
  const cursorId = `grid-cursor-${Math.random().toString(36).slice(2)}`;

  let sortKeys = $state<SortKey[]>([]);
  // Selection is keyed by ORIGINAL row index so it survives re-sorting.
  let selected = $state<Set<number>>(new Set());
  let anchor = $state<number | null>(null); // last-clicked display position
  let copied = $state('');
  // The read-only value dialog. `doc` is set only for a document cell, and is
  // wrapped so that a document whose value is literally `null` stays
  // distinguishable from "this is not a document" (ADR-0100).
  let popup = $state<{ col: string; value: string; doc: { value: unknown } | null } | null>(
    null,
  );
  // Inline editing (ADR-0042). Staged edits are keyed by cellKey(origRow, col)
  // — original row index, so they survive re-sorting — mapping to the new value
  // (text, or null for SQL NULL). `editing` is the one open inline editor.
  let staged = $state<Map<string, StagedValue>>(new Map());
  let editing = $state<{ row: number; col: number; draft: string } | null>(null);
  // The full editor dialog (ADR-0082): the same staging, on a surface big
  // enough for a varchar(500). Mutually exclusive with `editing`.
  let expanded = $state<{ row: number; col: number; draft: string } | null>(null);
  let saving = $state(false);
  let saveError = $state('');

  // Reset transient state when a new result arrives.
  $effect(() => {
    rows; // track
    sortKeys = [];
    selected = new Set();
    anchor = null;
    cursor = null;
    popup = null;
    staged = new Map();
    editing = null;
    expanded = null;
    saveError = '';
  });

  // A column is editable when the result is an editable browse and the column
  // is NOT part of the primary key (the key identifies the row and drives the
  // WHERE clause, so it is held fixed — parity with the egui editor).
  function columnEditable(ci: number): boolean {
    return !!edit && !edit.pk.includes(columns[ci].name);
  }

  // Neither a blob nor a document has a sensible single-line text editor — one
  // is bytes, the other a tree that a free-text edit could leave unparseable —
  // so editing skips both even in an otherwise-editable column.
  function isUneditable(cell: Cell): boolean {
    return (
      (typeof cell === 'object' && cell !== null && '$blob' in cell) ||
      isDocument(cell)
    );
  }

  function stagedAt(origIdx: number, ci: number): StagedValue | undefined {
    return staged.get(cellKey(origIdx, ci));
  }

  function isDirty(origIdx: number, ci: number): boolean {
    return staged.has(cellKey(origIdx, ci));
  }

  // The text a cell shows: its staged edit (NULL rendered explicitly) if any,
  // otherwise the original value.
  function cellText(origIdx: number, ci: number, cell: Cell): string {
    const s = stagedAt(origIdx, ci);
    if (s !== undefined) return s === null ? 'NULL' : s;
    return displayCell(cell);
  }

  function cellIsNull(origIdx: number, ci: number, cell: Cell): boolean {
    const s = stagedAt(origIdx, ci);
    return s !== undefined ? s === null : cell === null;
  }

  // The text an editor starts from: the staged edit if there is one, else the
  // stored value. A NULL starts as empty text — typing over it means "this is
  // now a value"; the ∅ button is how NULL is chosen deliberately.
  function draftFor(origIdx: number, ci: number, cell: Cell): string {
    const s = stagedAt(origIdx, ci);
    const current = s !== undefined ? s : cell;
    return current === null ? '' : displayCell(current as Cell);
  }

  // The declared members of column `ci`, or null when it is not an enum — in
  // which case every editor falls back to free text.
  function variantsFor(ci: number): string[] | null {
    return enums[columns[ci].name] ?? null;
  }

  function beginEdit(origIdx: number, ci: number, cell: Cell) {
    if (!columnEditable(ci) || isUneditable(cell)) return;
    editing = { row: origIdx, col: ci, draft: draftFor(origIdx, ci, cell) };
  }

  function openExpanded(origIdx: number, ci: number, cell: Cell) {
    if (!columnEditable(ci) || isUneditable(cell)) return;
    editing = null;
    expanded = { row: origIdx, col: ci, draft: draftFor(origIdx, ci, cell) };
  }

  // Hand the inline editor's current text to the dialog, so a value that turned
  // out to need more room is not retyped.
  function expandEditor() {
    if (!editing) return;
    expanded = { ...editing };
    editing = null;
  }

  function commitExpanded() {
    if (!expanded) return;
    setStaged(expanded.row, expanded.col, expanded.draft);
    expanded = null;
  }

  function nullExpanded() {
    if (!expanded) return;
    setStaged(expanded.row, expanded.col, null);
    expanded = null;
  }

  function cancelExpanded() {
    expanded = null;
  }

  function setStaged(origIdx: number, ci: number, value: StagedValue) {
    const next = new Map(staged);
    next.set(cellKey(origIdx, ci), value);
    staged = next;
  }

  // Commit the open editor's text as the cell's new value.
  function commitEditor() {
    if (!editing) return;
    setStaged(editing.row, editing.col, editing.draft);
    editing = null;
    refocus();
  }

  // Stage an explicit SQL NULL for the cell being edited.
  function nullEditor() {
    if (!editing) return;
    setStaged(editing.row, editing.col, null);
    editing = null;
  }

  function cancelEditor() {
    editing = null;
    refocus();
  }

  // An editor opened from the keyboard hands focus back to the grid when it
  // closes, so the next arrow key moves on from the same cell.
  function refocus() {
    if (cursor !== null) void tick().then(() => table?.focus({ preventScroll: true }));
  }

  function onEditorKeydown(e: KeyboardEvent) {
    if (e.key === 'Enter') {
      e.preventDefault();
      commitEditor();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      cancelEditor();
    }
  }

  function onCellDblClick(origIdx: number, ci: number, cell: Cell) {
    if (!columnEditable(ci) || isUneditable(cell)) {
      openCell(columns[ci].name, cell);
      return;
    }
    // A value the inline box cannot hold goes straight to the dialog. Opening a
    // 40-character slot onto 500 characters of prose is not an editor.
    if (needsWideEditor(draftFor(origIdx, ci, cell))) {
      openExpanded(origIdx, ci, cell);
    } else {
      beginEdit(origIdx, ci, cell);
    }
  }

  function discardEdits() {
    staged = new Map();
    editing = null;
    expanded = null;
    saveError = '';
  }

  // Save every staged edit as one UPDATE per touched row. Stops at the first
  // failure, keeping the remaining edits staged so the user can fix and retry;
  // on full success clears staging and asks the parent to reload.
  async function saveEdits() {
    if (!edit || saving) return;
    commitEditor(); // flush an open editor into the staging map first
    if (staged.size === 0) return;
    let updates;
    try {
      updates = buildRowUpdates(staged, rows, columns, edit.pk);
    } catch (e) {
      saveError = String(e);
      return;
    }
    saving = true;
    saveError = '';
    try {
      for (const u of updates) {
        await updateRow(edit.connectionId, edit.table, u.key, u.edits, edit.database);
      }
      staged = new Map();
      flash(i18n.t('edit-saved', { count: updates.length }));
      onSaved?.();
    } catch (e) {
      saveError = String(e);
    } finally {
      saving = false;
    }
  }

  const displayOrder = $derived(sortedIndices(rows, sortKeys));

  function sortIndicator(col: number): string {
    const pos = sortKeys.findIndex((k) => k.col === col);
    if (pos === -1) return '';
    const arrow = sortKeys[pos].dir === 'asc' ? '↑' : '↓';
    // Show the priority number only when more than one key is active.
    return sortKeys.length > 1 ? `${arrow}${pos + 1}` : arrow;
  }

  function ariaSort(col: number): 'ascending' | 'descending' | undefined {
    // Only the first key is the column the rows are sorted by.
    const first = sortKeys[0];
    if (!first || first.col !== col) return undefined;
    return first.dir === 'asc' ? 'ascending' : 'descending';
  }

  function onHeaderClick(col: number, e: MouseEvent) {
    sortKeys = nextSortKeys(sortKeys, col, e.shiftKey);
  }

  function onRowClick(displayPos: number, e: MouseEvent) {
    if (cursor !== null) cursor = { row: displayPos, col: cursor.col };
    selectRow(displayPos, e.shiftKey, e.ctrlKey || e.metaKey);
  }

  function selectRow(displayPos: number, extend: boolean, toggle: boolean) {
    const origIdx = displayOrder[displayPos];
    const next = new Set(selected);

    if (extend && anchor !== null) {
      const [lo, hi] = [anchor, displayPos].sort((a, b) => a - b);
      for (let p = lo; p <= hi; p++) next.add(displayOrder[p]);
    } else if (toggle) {
      next.has(origIdx) ? next.delete(origIdx) : next.add(origIdx);
      anchor = displayPos;
    } else {
      next.clear();
      next.add(origIdx);
      anchor = displayPos;
    }
    selected = next;
  }

  // Rows to export: the selection (in display order) if any, else everything.
  function rowsForExport(): Cell[][] {
    const idxs =
      selected.size > 0
        ? displayOrder.filter((i) => selected.has(i))
        : displayOrder;
    return idxs.map((i) => rows[i]);
  }

  async function copy(sep: ',' | '\t') {
    const out = withoutHidden(columns, rowsForExport(), hidden);
    const text = toDelimited(out.columns, out.rows, sep);
    try {
      await navigator.clipboard.writeText(text);
      flash(i18n.t('result-copied', { fmt: sep === ',' ? 'CSV' : 'TSV' }));
    } catch {
      flash(i18n.t('result-copy-failed'));
    }
  }

  // Save the export (selection or all rows) to a file the user names in the
  // native "Save As" dialog. The chosen extension picks the format: .json keeps
  // every cell's type (ADR-0146), .tsv is tab-delimited, anything else is CSV.
  // Both delimited forms carry a UTF-8 BOM so Excel on a non-UTF-8 code page
  // opens them without mojibake (ADR-0035); JSON must not, because parsers
  // reject it. Cancelling the dialog is a silent no-op.
  async function saveFile() {
    const path = await save({
      defaultPath: timestampedFileName('dbboard-result', 'csv'),
      filters: [
        { name: 'CSV', extensions: ['csv'] },
        { name: 'TSV', extensions: ['tsv'] },
        { name: 'JSON', extensions: ['json'] },
      ],
    });
    if (!path) return;
    const lower = path.toLowerCase();
    const out = withoutHidden(columns, rowsForExport(), hidden);
    const exported = out.rows;
    const text = lower.endsWith('.json')
      ? toJsonFile(out.columns, exported)
      : toDelimitedFile(out.columns, exported, lower.endsWith('.tsv') ? '\t' : ',');
    try {
      await saveTextFile(path, text);
      // Say what the file holds when it is not the whole result. The export has
      // always written only what the grid has; since paging shipped that is
      // routinely one page of many, and a file that does not say so gets read
      // later as the whole table.
      flash(
        partial && selected.size === 0
          ? i18n.t('result-saved-partial', { name: baseName(path), count: exported.length })
          : i18n.t('result-saved', { name: baseName(path) }),
      );
    } catch {
      flash(i18n.t('result-save-failed'));
    }
  }

  // Last path segment for the success toast — the dialog returns an absolute
  // path, and only the file name is worth surfacing.
  function baseName(path: string): string {
    return path.split(/[\\/]/).pop() ?? path;
  }

  let flashTimer: ReturnType<typeof setTimeout> | undefined;
  function flash(msg: string) {
    copied = msg;
    clearTimeout(flashTimer);
    flashTimer = setTimeout(() => (copied = ''), 1600);
  }

  function openCell(col: string, cell: Cell) {
    // A document always opens, however short its serialisation: the row shows
    // it as one line of JSON, and one line is exactly what a tree is not.
    if (isDocument(cell)) {
      popup = { col, value: JSON.stringify(cell.$json, null, 2), doc: { value: cell.$json } };
      return;
    }
    // Otherwise only worth a popup for text the cell could not show in full —
    // the same display-width test the editor uses, so a truncated Japanese
    // value opens at the same point a truncated Latin one does.
    const value = displayCell(cell);
    if (cell === null || !needsWideEditor(value)) return;
    popup = { col, value, doc: null };
  }

  // Keys on the grid itself; an open editor inside it handles its own.
  function onGridKeydown(e: KeyboardEvent) {
    if (e.target !== e.currentTarget) return;
    const action = cursorKey(
      { key: e.key, shift: e.shiftKey, ctrl: e.ctrlKey || e.metaKey },
      cursor,
      { rows: displayOrder.length, cols: shownCols.length, page: 20 },
    );
    if (!action) return;
    e.preventDefault();
    if (action.kind === 'move') {
      cursor = action.to;
      void tick().then(() =>
        document.getElementById(cursorId)?.scrollIntoView({ block: 'nearest', inline: 'nearest' }),
      );
    } else if (action.kind === 'open') {
      const origIdx = displayOrder[action.at.row];
      const ci = shownCols[action.at.col];
      onCellDblClick(origIdx, ci, rows[origIdx][ci]);
    } else {
      selectRow(action.row, action.extend, action.toggle);
    }
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key !== 'Escape') return;
    popup = null;
    // Closing the editor dialog discards its draft: the destructive reading of
    // Escape is the one every other dialog in the app uses.
    expanded = null;
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="wrap result-grid">
  <div class="toolbar">
    <span class="count">
      {#if selected.size > 0}
        {i18n.t('result-selected', { sel: selected.size, total: rowCount })}
      {:else}
        {i18n.t('result-rows', { count: rowCount })}{truncated
          ? ` (${i18n.t('result-truncated-suffix', { max: limit ?? rowCount })})`
          : ''}
      {/if}
    </span>

    <div class="tools">
      {#if copied}<span class="flash">{copied}</span>{/if}
      <button type="button" onclick={() => copy('\t')} title={i18n.t('result-copy-tsv-title')}>
        {i18n.t('result-copy-tsv')}
      </button>
      <button type="button" onclick={() => copy(',')} title={i18n.t('result-copy-csv-title')}>
        {i18n.t('result-copy-csv')}
      </button>
      <button type="button" class="ghost" onclick={saveFile} title={i18n.t('result-save-title')}>
        {i18n.t('result-save')}
      </button>
    </div>
  </div>

  {#if edit && (staged.size > 0 || saveError)}
    <div class="edit-bar" role="region" aria-label={i18n.t('edit-bar-label')}>
      <span class="edit-count">{i18n.t('edit-pending', { count: staged.size })}</span>
      {#if saveError}<span class="edit-error">{saveError}</span>{/if}
      <div class="edit-actions">
        <button type="button" onclick={discardEdits} disabled={saving}>
          {i18n.t('edit-discard')}
        </button>
        <button
          type="button"
          class="primary"
          onclick={saveEdits}
          disabled={saving || staged.size === 0}
        >
          {saving ? i18n.t('edit-saving') : i18n.t('edit-save')}
        </button>
      </div>
    </div>
  {/if}

  <div class="grid-wrap">
    <table
      bind:this={table}
      role="grid"
      tabindex="0"
      aria-label={i18n.t('result-grid-label')}
      aria-rowcount={displayOrder.length + 1}
      aria-multiselectable="true"
      aria-activedescendant={cursor !== null ? cursorId : undefined}
      onkeydown={onGridKeydown}
      onfocus={() => {
        // Arriving by Tab shows where the arrow keys will start.
        if (cursor === null && displayOrder.length > 0 && shownCols.length > 0)
          cursor = { row: 0, col: 0 };
      }}
    >
      <thead>
        <tr>
          {#each columns as col, ci (col.name)}
            {#if !hiddenCols.has(ci)}
            <th
              class:sorted={sortKeys.some((k) => k.col === ci)}
              aria-sort={ariaSort(ci)}
              onclick={(e) => onHeaderClick(ci, e)}
            >
              <!-- A button, so a sort is one Tab and Enter away. It has no
                   handler of its own: its click bubbles to the header cell,
                   which also takes clicks on its padding around the button. -->
              <button type="button" class="th-inner" title={i18n.t('result-sort-hint')}>
                <span class="th-name">{col.name}</span>
                <span class="th-sort" aria-hidden="true">{sortIndicator(ci)}</span>
              </button>
            </th>
            {/if}
          {/each}
        </tr>
      </thead>
      <tbody>
        {#each displayOrder as origIdx, displayPos (origIdx)}
          <tr
            class:selected={selected.has(origIdx)}
            aria-selected={selected.has(origIdx)}
            onclick={(e) => onRowClick(displayPos, e)}
          >
            {#each rows[origIdx] as cell, ci (ci)}
              {#if !hiddenCols.has(ci)}
              {@const isEditing =
                !!editing && editing.row === origIdx && editing.col === ci}
              {@const isCursor =
                !!cursor && cursor.row === displayPos && shownCols[cursor.col] === ci}
              <td
                id={isCursor ? cursorId : undefined}
                class:cursor={isCursor}
                class:null-cell={cellIsNull(origIdx, ci, cell)}
                class:num-cell={typeof cell === 'number' && !isDirty(origIdx, ci)}
                class:dirty={isDirty(origIdx, ci)}
                class:editable={columnEditable(ci) && !isUneditable(cell)}
                class:editing={isEditing}
                title={columnEditable(ci) && !isUneditable(cell)
                  ? i18n.t('edit-cell-hint')
                  : cellIsNull(origIdx, ci, cell)
                    ? 'NULL'
                    : cellText(origIdx, ci, cell)}
                ondblclick={() => onCellDblClick(origIdx, ci, cell)}
              >
                <!-- The value stays in the flow even while editing (hidden, not
                     removed) so the column keeps its width: an editor that
                     shrinks the column it sits in is why this was unusable. -->
                <span class="cell-value">{cellText(origIdx, ci, cell)}</span>
                {#if isEditing && editing}
                  {@const variants = variantsFor(ci)}
                  <div class="cell-editor" role="presentation" onclick={(e) => e.stopPropagation()}>
                    {#if variants}
                      <!-- svelte-ignore a11y_autofocus -->
                      <select
                        class="cell-input"
                        bind:value={editing.draft}
                        autofocus
                        onchange={commitEditor}
                        onkeydown={onEditorKeydown}
                        onblur={commitEditor}
                        title={i18n.t('edit-enum-editing')}
                        aria-label={columns[ci].name}
                      >
                        {#each enumOptions(variants, editing.draft) as v (v)}
                          <option value={v}>{v === '' ? i18n.t('edit-enum-blank') : v}</option>
                        {/each}
                      </select>
                    {:else}
                      <!-- svelte-ignore a11y_autofocus -->
                      <input
                        class="cell-input"
                        aria-label={columns[ci].name}
                        bind:value={editing.draft}
                        autofocus
                        spellcheck="false"
                        onkeydown={onEditorKeydown}
                        onblur={commitEditor}
                        title={i18n.t('edit-cell-editing')}
                      />
                      <!-- No wide editor for an enum: the choices are the whole
                           value space, and none of them needs more room. -->
                      <button
                        type="button"
                        class="cell-btn"
                        onmousedown={(e) => {
                          // mousedown fires before the input's blur, so the draft
                          // has to move to the dialog before the blur commits it.
                          e.preventDefault();
                          e.stopPropagation();
                          expandEditor();
                        }}
                        title={i18n.t('edit-cell-expand')}>⤢</button
                      >
                    {/if}
                    <button
                      type="button"
                      class="cell-btn"
                      onmousedown={(e) => {
                        // Same ordering: NULL must win over the blur's commit.
                        e.preventDefault();
                        e.stopPropagation();
                        nullEditor();
                      }}
                      title={i18n.t('edit-null-title')}>∅</button
                    >
                  </div>
                {/if}
              </td>
              {/if}
            {/each}
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
</div>

{#if expanded && columns[expanded.col]}
  <ExpandedCellEditor
    col={columns[expanded.col].name}
    bind:draft={expanded.draft}
    variants={variantsFor(expanded.col)}
    onCommit={commitExpanded}
    onNull={nullExpanded}
    onCancel={cancelExpanded}
  />
{/if}

{#if popup}
  <CellViewer col={popup.col} value={popup.value} doc={popup.doc} onClose={() => (popup = null)} />
{/if}
