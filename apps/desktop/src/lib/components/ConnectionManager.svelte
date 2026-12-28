<script lang="ts">
  import { onMount } from 'svelte';
  import { open } from '@tauri-apps/plugin-dialog';
  import { workspace } from '$lib/state/workspace.svelte';
  import { i18n } from '$lib/i18n/i18n.svelte';
  import type { MessageKey } from '$lib/i18n/messages';
  import {
    addConnection,
    updateConnection,
    deleteConnection,
    moveConnection,
    foreignConnectionRefs,
    connectionEditFields,
    configPath,
    type ConnectionView,
    type ForeignRef,
  } from '$lib/api';
  import {
    emptyForm,
    formForEdit,
    keepStoredPassword,
    fieldsForKind,
    secretFields,
    validate,
    buildKindInput,
    buildKindEditInput,
    supportsSshTunnel,
    validateSsh,
    validateDsnFields,
    isEditableInApp,
    buildSshInput,
    buildSshEditInput,
    CONNECTION_KINDS,
    isRedisKind,
    alwaysCluster,
    type ConnectionForm,
    type ConnectionKind,
    type FormField,
    type SshFormField,
    type EditorMode,
  } from '$lib/connections/draft';
  import {
    usesDsnFields,
    type DsnField,
  } from '$lib/connections/dsn';
  import {
    isPathField,
    pickerFilters,
    pickerTitle,
    type PathField,
  } from '$lib/connections/file-picker';
  import { foreignRefFor } from '$lib/connections/repair';
  import { moveTarget } from '$lib/connections/order';
  import { dropTarget, gapForPointer } from '$lib/connections/reorder';
  import { filterConnections } from '$lib/connections/filter';
  import {
    CONNECTION_COLORS,
    CONNECTION_TAG_MAX_CHARS,
    colorVar,
    isConnectionColor,
    markFor,
    markNeedsTag,
    type ConnectionColor,
  } from '$lib/connections/marks';
  import { refreshConnectionList } from '$lib/connections/refresh';
  import DsnFieldset from './DsnFieldset.svelte';
  import SshFieldset from './SshFieldset.svelte';
  import ExportPanel from './ExportPanel.svelte';
  import ImportPanel from './ImportPanel.svelte';
  import DuplicatePanel from './DuplicatePanel.svelte';
  import RepairPanel from './RepairPanel.svelte';
  import ConnectionMark from './ConnectionMark.svelte';
  import {
    dismissAction,
    clampDialogOffset,
    centredOffset,
    type DialogOffset,
  } from '$lib/layout/dialog-move';
  import '$lib/styles/connection-dialog.css';

  interface Props {
    onClose: () => void;
    /** Open straight into this connection's edit form (#331). */
    editId?: string | null;
  }
  let { onClose, editId = null }: Props = $props();

  type Mode = 'list' | 'form' | 'export' | 'import' | 'duplicate' | 'repair';
  let mode = $state<Mode>('list');
  let editorMode = $state<EditorMode>('add');
  let form = $state<ConnectionForm>(emptyForm());
  let invalid = $state<FormField[]>([]);
  let invalidSsh = $state<SshFormField[]>([]);
  let invalidDsn = $state<DsnField[]>([]);
  // The one mark combination the form will not save: a colour with no tag
  // (ADR-0126). A boolean rather than a field list — there is only one field
  // it can be about.
  let invalidMark = $state(false);
  let busy = $state(false);
  let error = $state('');
  let info = $state('');

  // Narrow the list by typing (issue #192, criterion 2). Not persisted: it is
  // a way of finding one row, not a saved view — the order below *is* saved.
  let filter = $state('');
  const visible = $derived(filterConnections(workspace.connections, filter));
  // ▲▼ move an entry within the stored list, so while rows are hidden the
  // buttons would move a connection past something the operator cannot see.
  // Disabled rather than remapped: "below the next visible row" is a different
  // feature, and a silent wrong answer is worse than a disabled button.
  const filtering = $derived(visible.length !== workspace.connections.length);

  // Drag to reorder (issue #192, criterion 1). ▲▼ came first and were removed
  // the same day drag landed (ADR-0128); the keyboard path moved onto this
  // handle, which takes ↑↓ when focused.
  //
  // Pointer events rather than HTML5 drag-and-drop. Tauri hands the OS-level
  // drag-drop to the window before the webview sees it, so the HTML5 events
  // only arrive with `dragDropEnabled: false` — and that is the same switch a
  // later "drop a .dbbx onto the window" would need left on. Nothing uses it
  // today, but turning it off to save code here would spend it.
  let dragFrom = $state<number | null>(null);
  let dragGap = $state<number | null>(null);
  let listEl: HTMLDivElement | undefined = $state();

  // Rows do not move while a drag is in flight — only the insertion line does.
  // Reordering under the pointer would move the midpoints this reads, and the
  // gap would oscillate wherever two rows meet.
  function rowMidpoints(): number[] {
    if (!listEl) return [];
    return [...listEl.querySelectorAll('.row')].map((el) => {
      const r = el.getBoundingClientRect();
      return r.top + r.height / 2;
    });
  }

  function beginDrag(e: PointerEvent, index: number) {
    if (busy || filtering) return;
    // Capture so the drag survives the pointer leaving the handle, which it
    // does immediately — the handle is a few pixels tall.
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    e.preventDefault();
    dragFrom = index;
    dragGap = index;
  }

  function trackDrag(e: PointerEvent) {
    if (dragFrom === null) return;
    dragGap = gapForPointer(e.clientY, rowMidpoints());
  }

  async function finishDrag() {
    const from = dragFrom;
    const gap = dragGap;
    dragFrom = null;
    dragGap = null;
    if (from === null || gap === null) return;
    const target = dropTarget(from, gap, workspace.connections.length);
    if (target === null) return;
    const c = workspace.connections[from];
    busy = true;
    error = '';
    try {
      await moveConnection(c.id, target);
      await refreshAll();
    } catch (err) {
      error = String(err);
    } finally {
      busy = false;
    }
  }

  function cancelDrag() {
    dragFrom = null;
    dragGap = null;
  }

  // What the form held when it opened. A stray backdrop click or Escape
  // used to close the dialog and take a half-typed connection with it
  // (ADR-0132); comparing against this is how we know there was one.
  let formOpenedAs = $state('');
  const formDirty = $derived(mode === 'form' && JSON.stringify(form) !== formOpenedAs);

  function dismiss(source: 'backdrop' | 'escape') {
    const action = dismissAction(source, mode, formDirty);
    if (action === 'close') onClose();
    else if (action === 'back') goList();
  }

  // Dragging the dialog itself, by its header. The centred position is a
  // good default and a bad prison: on a short window the panel covers the
  // very thing being copied from, and reaching past it used to close it.
  let offset = $state<DialogOffset>(centredOffset());
  let dialogEl: HTMLDivElement | undefined = $state();
  let moveFrom: { x: number; y: number; dx: number; dy: number } | null = null;

  function geometry() {
    const r = dialogEl?.getBoundingClientRect();
    return {
      viewportWidth: window.innerWidth,
      viewportHeight: window.innerHeight,
      dialogWidth: r?.width ?? 0,
      dialogHeight: r?.height ?? 0,
    };
  }

  function beginMove(e: PointerEvent) {
    // The header also holds the close button and the title text; only bare
    // header space starts a move, so ✕ stays a single click.
    if ((e.target as HTMLElement).closest('button')) return;
    // No preventDefault here, unlike the row handle: cancelling pointerdown
    // costs the compatibility mouse events, and the double-click that
    // re-centres is built out of them. `user-select: none` on .head does
    // the only job preventDefault would have done.
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    moveFrom = { x: e.clientX, y: e.clientY, dx: offset.dx, dy: offset.dy };
  }

  function trackMove(e: PointerEvent) {
    if (!moveFrom) return;
    offset = clampDialogOffset(
      {
        dx: moveFrom.dx + (e.clientX - moveFrom.x),
        dy: moveFrom.dy + (e.clientY - moveFrom.y),
      },
      geometry(),
    );
  }

  function endMove() {
    moveFrom = null;
  }

  // Same gesture as the sidebar divider and the sidebar split: double-click
  // the handle to put it back where it started (ADR-0083, ADR-0131).
  function recentre(e: MouseEvent) {
    if ((e.target as HTMLElement).closest('button')) return;
    offset = centredOffset();
  }

  // A window resized smaller can strand a dialog that was legal when it was
  // dropped, so the clamp is re-applied rather than only checked on drag.
  function onResize() {
    if (offset.dx === 0 && offset.dy === 0) return;
    offset = clampDialogOffset(offset, geometry());
  }

  // The handle is also the keyboard path. ▲▼ used to be that, one pair per
  // row; with drag in place they were a second control saying the same thing,
  // and three buttons plus two arrows is what made the row wide enough to
  // notice. The arrows the operator presses are now the ones on the keyboard.
  function gripKeydown(e: KeyboardEvent, index: number) {
    if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
    e.preventDefault();
    void move(index, e.key === 'ArrowUp' ? -1 : 1);
  }

  // Entries whose saved-secret slot was minted for a *different* connection
  // (issue #213). dbboard never writes that state itself, so this is only ever
  // a hand-edited or pre-ADR-0038 file — but it is silent until an export
  // refuses, which is too late. The list shows it instead.
  let foreignRefs = $state<ForeignRef[]>([]);
  let copySource = $state<ConnectionView | null>(null);
  let repairTarget = $state<{ name: string; ref: ForeignRef } | null>(null);

  const KIND_LABEL: Record<ConnectionKind, MessageKey> = {
    turso: 'conn-kind-turso',
    turso_remote: 'conn-kind-turso_remote',
    d1: 'conn-kind-d1',
    postgres: 'conn-kind-postgres',
    mysql: 'conn-kind-mysql',
    dolt: 'conn-kind-dolt',
    neon: 'conn-kind-neon',
    supabase: 'conn-kind-supabase',
    aurora_dsql: 'conn-kind-aurora_dsql',
    aurora_dsql_iam: 'conn-kind-aurora_dsql_iam',
    firestore: 'conn-kind-firestore',
    mongodb: 'conn-kind-mongodb',
    terminusdb: 'conn-kind-terminusdb',
    datomic: 'conn-kind-datomic',
    redis: 'conn-kind-redis',
    valkey: 'conn-kind-valkey',
    memorydb: 'conn-kind-memorydb',
    elasticache: 'conn-kind-elasticache',
    upstash: 'conn-kind-upstash',
  };

  // Spelled out rather than built from the colour name, so that adding a
  // colour without naming it fails to compile instead of showing a raw key.
  const COLOR_LABEL: Record<ConnectionColor, MessageKey> = {
    red: 'conn-color-red',
    orange: 'conn-color-orange',
    yellow: 'conn-color-yellow',
    green: 'conn-color-green',
    teal: 'conn-color-teal',
    blue: 'conn-color-blue',
    purple: 'conn-color-purple',
    pink: 'conn-color-pink',
  };

  const FIELD_LABEL: Record<FormField, MessageKey> = {
    id: 'conn-field-id',
    name: 'conn-field-name',
    path: 'conn-field-path',
    account_id: 'conn-field-account-id',
    database_id: 'conn-field-database-id',
    base_url: 'conn-field-base-url',
    token: 'conn-field-token',
    url: 'conn-field-url',
    project_id: 'conn-field-project-id',
    service_account: 'conn-field-service-account',
    uri: 'conn-field-uri',
    database: 'conn-field-database',
    endpoint: 'conn-field-endpoint',
    region: 'conn-field-region',
    username: 'conn-field-username',
    access_key_id: 'conn-field-access-key-id',
    secret_access_key: 'conn-field-secret-access-key',
    organization: 'conn-field-organization',
    password: 'conn-field-db-password',
    storage: 'conn-field-storage',
  };

  // "Not editable here" is only half an answer; the other half is *where*. The
  // path is resolved lazily and only when a row actually needs it, so the
  // common case (every connection editable) costs nothing.
  let configFilePath = $state('');
  $effect(() => {
    const needsPath = workspace.connections.some((c) => !isEditableInApp(c.kind));
    if (needsPath && !configFilePath) {
      configPath()
        .then((p) => (configFilePath = p))
        .catch(() => {
          // Without the path the note still says the entry lives in
          // connections.toml — less helpful, but not wrong.
        });
    }
  });

  // Not reactive on purpose: the list is fetched once per open of this dialog,
  // then refreshed explicitly by whatever changed it.
  let refsLoaded = false;
  $effect(() => {
    if (refsLoaded) return;
    refsLoaded = true;
    void loadForeignRefs();
  });

  async function loadForeignRefs() {
    try {
      foreignRefs = await foreignConnectionRefs();
    } catch {
      // A list we cannot check is shown without badges rather than not at all.
      // Export still refuses a bundle that carries one, so nothing slips out.
    }
  }

  async function refreshAll() {
    await refreshConnectionList({
      connections: () => workspace.refreshConnections(),
      foreignRefs: loadForeignRefs,
    });
  }

  // Fill a path field from the native open dialog. The user is looking at the
  // file in Explorer while filling this form; asking them to transcribe the
  // path is how a stray quote or the wrong slash gets in.
  async function browseFor(field: PathField) {
    const filters = pickerFilters(field);
    try {
      const picked = await open({
        title: i18n.t(pickerTitle(field)),
        multiple: false,
        directory: false,
        ...(filters.length > 0 ? { filters } : {}),
      });
      if (typeof picked !== 'string') return; // cancelled
      form[field] = picked;
      invalid = invalid.filter((f) => f !== field);
      invalidSsh = invalidSsh.filter((f) => f !== field);
    } catch (e) {
      error = String(e);
    }
  }

  function resetTransient() {
    error = '';
    info = '';
    invalid = [];
    invalidSsh = [];
    invalidDsn = [];
    invalidMark = false;
    // The host-key probe's error is not listed: it lives in SshFieldset,
    // which is unmounted at every point this runs — each of the seven
    // callers is either leaving the form or entering it from the list.
    //
    // Nor are the panels' passphrases, ids and secrets: each panel below owns
    // its own, and leaving unmounts it. A buffer that empties because the
    // markup went away cannot be forgotten here the way these once could.
    copySource = null;
    repairTarget = null;
  }

  /** Leave a panel for the list, carrying one sentence of confirmation. */
  function finishPanel(message: string) {
    goList();
    // goList clears the banners, so the confirmation is set after it.
    info = message;
  }

  /** As `finishPanel`, for the three panels that changed the list itself. */
  async function finishPanelAfterRefresh(message: string) {
    await refreshAll();
    finishPanel(message);
  }

  function setBusy(value: boolean) {
    busy = value;
  }

  function goList() {
    resetTransient();
    mode = 'list';
  }

  function startAdd() {
    resetTransient();
    form = emptyForm();
    formOpenedAs = JSON.stringify(form);
    editorMode = 'add';
    mode = 'form';
  }

  async function startEdit(c: ConnectionView) {
    resetTransient();
    busy = true;
    try {
      const fields = await connectionEditFields(c.id);
      form = formForEdit(c.id, c.name, fields);
      formOpenedAs = JSON.stringify(form);
      editorMode = 'edit';
      mode = 'form';
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  // Opened from a failure that only an edit can fix: go to the form at once.
  onMount(() => {
    const target = editId ? workspace.connections.find((c) => c.id === editId) : undefined;
    if (target) void startEdit(target);
  });

  function isSecret(f: FormField): boolean {
    return secretFields(form.kind).includes(f);
  }

  function setField(f: FormField, value: string) {
    form[f] = value;
  }

  // Switching modes clears the other side's stale highlights: the fields it
  // flagged are no longer on screen, so keeping them would strand a red border
  // the user cannot reach.
  function setUrlMode(useUrl: boolean) {
    form.use_url = useUrl;
    invalid = invalid.filter((f) => f !== 'url');
    invalidDsn = [];
  }

  async function saveForm() {
    invalid = validate(form, editorMode);
    invalidSsh = validateSsh(form, editorMode);
    invalidDsn = validateDsnFields(form);
    invalidMark = markNeedsTag(form.color, form.tag);
    if (
      invalid.length > 0 ||
      invalidSsh.length > 0 ||
      invalidDsn.length > 0 ||
      invalidMark
    )
      return;
    busy = true;
    error = '';
    try {
      if (editorMode === 'add') {
        await addConnection(
          form.id,
          form.name,
          buildKindInput(form),
          buildSshInput(form),
          form.mcp_write,
          form.mcp_alias,
          form.color,
          form.tag,
        );
      } else {
        await updateConnection(
          form.id,
          form.name,
          buildKindEditInput(form),
          buildSshEditInput(form),
          keepStoredPassword(form, editorMode),
          form.mcp_write,
          form.mcp_alias,
          form.color,
          form.tag,
        );
      }
      await refreshAll();
      goList();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function remove(c: ConnectionView) {
    if (!confirm(i18n.t('conn-delete-confirm', { name: c.name }))) return;
    busy = true;
    error = '';
    try {
      await deleteConnection(c.id);
      await refreshAll();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  // Reorder the list the sidebar renders (issue #192). The order lives in the
  // connections file, so this is not a view preference: it is saved, and it
  // travels inside a `.dbbx` bundle.
  async function move(index: number, delta: number) {
    const target = moveTarget(index, delta, workspace.connections.length);
    if (target === null) return;
    const c = workspace.connections[index];
    busy = true;
    error = '';
    try {
      await moveConnection(c.id, target);
      await refreshAll();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  function startDuplicate(c: ConnectionView) {
    resetTransient();
    copySource = c;
    mode = 'duplicate';
  }

  function startRepair(c: ConnectionView) {
    const ref = foreignRefFor(foreignRefs, c.id);
    if (!ref) return;
    resetTransient();
    repairTarget = { name: c.name, ref };
    mode = 'repair';
  }

  function startExport() {
    resetTransient();
    mode = 'export';
  }

  function startImport() {
    resetTransient();
    mode = 'import';
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      // A drag with no way out would make Escape close the dialog mid-move,
      // which is the one moment the operator most wants to take it back.
      if (dragFrom !== null) cancelDrag();
      else dismiss('escape');
    }
  }
</script>

<svelte:window onkeydown={onKeydown} onresize={onResize} />

<div
  class="backdrop conn-dialog"
  onclick={(e) => {
    if (e.target === e.currentTarget) dismiss('backdrop');
  }}
  role="presentation"
>
  <div
    class="dialog"
    style:translate="{offset.dx}px {offset.dy}px"
    bind:this={dialogEl}
    role="dialog"
    aria-modal="true"
    aria-label={i18n.t('conn-manager-title')}
  >
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <header
      class="head"
      title={i18n.t('conn-move-hint')}
      onpointerdown={beginMove}
      onpointermove={trackMove}
      onpointerup={endMove}
      onpointercancel={endMove}
      ondblclick={recentre}
    >
      <h2 class="title">{i18n.t('conn-manager-title')}</h2>
      <button type="button" class="icon-btn" onclick={onClose} title={i18n.t('conn-close')} aria-label={i18n.t('conn-close')}>
        ✕
      </button>
    </header>

    {#if error}<p class="banner error">{error}</p>{/if}
    {#if info && mode === 'list'}<p class="banner info">{info}</p>{/if}

    {#if mode === 'list'}
      {#if workspace.connections.length > 0}
        <input
          class="filter"
          type="search"
          bind:value={filter}
          placeholder={i18n.t('conn-filter-placeholder')}
          aria-label={i18n.t('conn-filter-placeholder')}
        />
      {/if}
      <div class="list" bind:this={listEl}>
        {#if workspace.connections.length === 0}
          <p class="empty">{i18n.t('conn-empty')}</p>
        {:else if visible.length === 0}
          <p class="empty">{i18n.t('conn-filter-none')}</p>
        {:else}
          {#each visible as c (c.id)}
            {@const i = workspace.connections.indexOf(c)}
            {@const mark = markFor(workspace.marks, c.id)}
            <div
              class="row"
              class:dragging={dragFrom === i}
              class:drop-before={dragGap === i && dragFrom !== null}
              class:drop-after={dragGap === workspace.connections.length &&
                i === workspace.connections.length - 1 &&
                dragFrom !== null}
            >
              <button
                type="button"
                class="grip"
                disabled={busy || filtering}
                title={filtering ? i18n.t('conn-move-filtered') : i18n.t('conn-drag-handle')}
                aria-label={i18n.t('conn-drag-handle')}
                onpointerdown={(e) => beginDrag(e, i)}
                onpointermove={trackDrag}
                onpointerup={finishDrag}
                onpointercancel={cancelDrag}
                onkeydown={(e) => gripKeydown(e, i)}
              >
                ⠿
              </button>
              <div class="row-main">
                <span class="row-name-line">
                  <span class="row-name">{c.name}</span>
                  {#if mark}<ConnectionMark {mark} />{/if}
                </span>
                <span class="row-meta">{c.kind} · {c.id}</span>
                {#if foreignRefFor(foreignRefs, c.id)}
                  {@const fr = foreignRefFor(foreignRefs, c.id)}
                  <span
                    class="row-warn"
                    title={i18n.t('conn-foreign-note', {
                      ref: fr?.key_ref ?? '',
                      owner: fr?.owner ?? '',
                    })}
                  >
                    {i18n.t('conn-foreign-badge')}
                  </span>
                {/if}
                {#if !isEditableInApp(c.kind)}
                  <span class="row-note">
                    {i18n.t('conn-edit-toml-only')}
                    {#if configFilePath}
                      <code class="row-path">{configFilePath}</code>
                    {/if}
                  </span>
                {/if}
              </div>
              <div class="row-actions">
                <button
                  type="button"
                  class="ghost"
                  disabled={busy || !isEditableInApp(c.kind)}
                  title={isEditableInApp(c.kind) ? undefined : i18n.t('conn-edit-toml-only')}
                  onclick={() => startEdit(c)}
                >
                  {i18n.t('conn-edit')}
                </button>
                {#if foreignRefFor(foreignRefs, c.id)}
                  <button type="button" class="ghost" disabled={busy} onclick={() => startRepair(c)}>
                    {i18n.t('conn-repair')}
                  </button>
                {:else}
                  <button
                    type="button"
                    class="ghost"
                    disabled={busy}
                    onclick={() => startDuplicate(c)}
                  >
                    {i18n.t('conn-duplicate')}
                  </button>
                {/if}
                <button type="button" class="ghost danger" data-agent-refuse disabled={busy} onclick={() => remove(c)}>
                  {i18n.t('conn-delete')}
                </button>
              </div>
            </div>
          {/each}
        {/if}
      </div>

      <footer class="foot">
        <div class="foot-left">
          <button type="button" class="ghost" onclick={startImport}>{i18n.t('conn-import')}</button>
          <button
            type="button"
            class="ghost"
            disabled={workspace.connections.length === 0}
            onclick={startExport}
          >
            {i18n.t('conn-export')}
          </button>
        </div>
        <button type="button" class="primary" onclick={startAdd}>{i18n.t('conn-add')}</button>
      </footer>
    {:else if mode === 'form'}
      <div class="form">
        <h3 class="sub">
          {editorMode === 'add' ? i18n.t('conn-add-title') : i18n.t('conn-edit-title')}
        </h3>

        {#if editorMode === 'add'}
          <label class="field">
            <span class="label">{i18n.t('conn-field-id')}</span>
            <input
              class:bad={invalid.includes('id')}
              value={form.id}
              oninput={(e) => setField('id', e.currentTarget.value)}
              spellcheck="false"
            />
            <span class="hint">{i18n.t('conn-field-id-hint')}</span>
          </label>
        {/if}

        <label class="field">
          <span class="label">{i18n.t('conn-field-name')}</span>
          <input
            class:bad={invalid.includes('name')}
            value={form.name}
            oninput={(e) => setField('name', e.currentTarget.value)}
          />
        </label>

        <label class="field">
          <span class="label">{i18n.t('conn-field-kind')}</span>
          {#if editorMode === 'add'}
            <select value={form.kind} onchange={(e) => (form.kind = e.currentTarget.value as ConnectionKind)}>
              {#each CONNECTION_KINDS as k (k)}
                <option value={k}>{i18n.t(KIND_LABEL[k])}</option>
              {/each}
            </select>
          {:else}
            <input class="readonly" value={i18n.t(KIND_LABEL[form.kind])} readonly />
          {/if}
        </label>

        <!-- The DSN kinds render their credential in the Server fieldset below,
             either as parts or as one URL; every other field is plain. -->
        {#each fieldsForKind(form.kind) as f (f)}
          <!-- The emulator toggle sits directly above the credential it
               replaces, and hides it: a blank credential box already means
               "keep the stored one" on edit, so leaving both visible would
               offer two contradictory ways to say the same thing. Rendered
               inside the loop so add and edit cannot drift apart. -->
          {#if f === 'service_account'}
            <label class="check">
              <input
                type="checkbox"
                checked={form.use_emulator}
                onchange={(e) => (form.use_emulator = e.currentTarget.checked)}
              />
              <span>{i18n.t('conn-firestore-emulator')}</span>
            </label>
            <span class="hint">{i18n.t('conn-firestore-emulator-hint')}</span>
          {/if}
          <!-- Cluster mode sits above the URL it changes how to read. MemoryDB
               only runs as a cluster, so there the box is ticked and fixed,
               and says why, rather than offering a choice that cannot work. -->
          {#if f === 'url' && isRedisKind(form.kind)}
            <label class="check">
              <input
                type="checkbox"
                checked={form.cluster || alwaysCluster(form.kind)}
                disabled={alwaysCluster(form.kind)}
                onchange={(e) => (form.cluster = e.currentTarget.checked)}
              />
              <span>{i18n.t('conn-redis-cluster')}</span>
            </label>
            <span class="hint">
              {i18n.t(alwaysCluster(form.kind) ? 'conn-memorydb-cluster-hint' : 'conn-redis-cluster-hint')}
            </span>
          {/if}
          {#if !(f === 'url' && usesDsnFields(form.kind)) && !(f === 'service_account' && form.use_emulator)}
            <label class="field">
              <!-- A TerminusDB or Datomic connection is its server, so its base
                   URL is not the optional override D1 and Firestore call by
                   that name. -->
              <span class="label">
                {i18n.t(
                  f === 'base_url' && form.kind === 'terminusdb'
                    ? 'conn-terminusdb-field-url'
                    : f === 'base_url' && form.kind === 'datomic'
                      ? 'conn-datomic-field-url'
                      : FIELD_LABEL[f],
                )}
              </span>
              {#if f === 'service_account'}
                <!-- A textarea, not a masked input: the service-account key is
                     a multi-line JSON document, and a paste nobody can read
                     back is a paste nobody can tell went wrong. It still never
                     leaves the keychain once saved. -->
                <textarea
                  class:bad={invalid.includes(f)}
                  rows="4"
                  value={form[f]}
                  oninput={(e) => setField(f, e.currentTarget.value)}
                  spellcheck="false"
                  autocomplete="off"
                ></textarea>
                <span class="hint">{i18n.t('conn-field-service-account-hint')}</span>
              {:else}
                <div class="with-action">
                  <input
                    class:bad={invalid.includes(f)}
                    type={isSecret(f) ? 'password' : 'text'}
                    value={form[f]}
                    oninput={(e) => setField(f, e.currentTarget.value)}
                    spellcheck="false"
                    autocomplete="off"
                  />
                  {#if isPathField(f)}
                    <button
                      type="button"
                      class="ghost"
                      disabled={busy}
                      onclick={() => browseFor(f)}
                    >
                      {i18n.t('conn-browse')}
                    </button>
                  {/if}
                </div>
              {/if}
              {#if f === 'database_id' && form.kind === 'firestore'}
                <span class="hint">{i18n.t('conn-firestore-database-hint')}</span>
              {/if}
              {#if f === 'database_id' && form.kind === 'd1'}
                <span class="hint">{i18n.t('conn-d1-database-hint')}</span>
              {/if}
              <!-- `uri` belongs to MongoDB alone, so it needs no kind guard. It
                   is masked like any other secret; the hint says why the
                   password is in it rather than in its own box. -->
              {#if f === 'uri'}
                <span class="hint">{i18n.t('conn-field-uri-hint')}</span>
              {/if}
              {#if f === 'url' && isRedisKind(form.kind)}
                <span class="hint">{i18n.t('conn-redis-url-hint')}</span>
                <span class="hint">{i18n.t('conn-redis-read-only-hint')}</span>
              {/if}
              <!-- `database` is shared with Aurora DSQL (IAM), where it is
                   required and means something else entirely — hence the guard. -->
              {#if f === 'database' && form.kind === 'mongodb'}
                <span class="hint">{i18n.t('conn-mongodb-database-hint')}</span>
              {/if}
              <!-- Aurora DSQL (IAM) fields belong to that kind alone. -->
              {#if f === 'endpoint'}
                <span class="hint">{i18n.t('conn-field-endpoint-hint')}</span>
              {/if}
              {#if f === 'username' && form.kind === 'aurora_dsql_iam'}
                <span class="hint">{i18n.t('conn-field-username-hint')}</span>
              {/if}
              <!-- TerminusDB's fields; `base_url` and `database` are shared
                   with D1, Firestore and MongoDB, hence the kind guards. -->
              {#if f === 'base_url' && form.kind === 'terminusdb'}
                <span class="hint">{i18n.t('conn-terminusdb-url-hint')}</span>
              {/if}
              {#if f === 'organization'}
                <span class="hint">{i18n.t('conn-terminusdb-organization-hint')}</span>
              {/if}
              {#if f === 'database' && form.kind === 'terminusdb'}
                <span class="hint">{i18n.t('conn-terminusdb-database-hint')}</span>
              {/if}
              <!-- Datomic's fields (ADR-0199). The URL hint carries the warning
                   that the REST server has no login. -->
              {#if f === 'base_url' && form.kind === 'datomic'}
                <span class="hint">{i18n.t('conn-datomic-url-hint')}</span>
              {/if}
              {#if f === 'storage'}
                <span class="hint">{i18n.t('conn-datomic-storage-hint')}</span>
              {/if}
              {#if f === 'database' && form.kind === 'datomic'}
                <span class="hint">{i18n.t('conn-datomic-database-hint')}</span>
              {/if}
              {#if f === 'access_key_id'}
                <span class="hint">{i18n.t('conn-field-access-key-id-hint')}</span>
              {/if}
              {#if f === 'secret_access_key'}
                <span class="hint">{i18n.t('conn-field-secret-access-key-hint')}</span>
              {/if}
              {#if isSecret(f) && editorMode === 'edit'}
                <span class="hint">{i18n.t('conn-secret-keep-hint')}</span>
              {/if}
            </label>
          {/if}
        {/each}

        {#if usesDsnFields(form.kind)}
          <DsnFieldset {form} {invalid} {invalidDsn} {editorMode} {setField} {setUrlMode} />
        {/if}

        {#if supportsSshTunnel(form.kind)}
          <SshFieldset
            {form}
            {invalidSsh}
            {editorMode}
            {busy}
            {browseFor}
            clearInvalid={(f) => (invalidSsh = invalidSsh.filter((x) => x !== f))}
          />
        {/if}

        <!-- The identity mark (ADR-0126). Above the agent section on
             purpose: this one is about the human sitting here, and it is the
             thing they will come back to change. -->
        <fieldset class="ssh">
          <legend>{i18n.t('conn-mark-section')}</legend>
          <p class="note">{i18n.t('conn-mark-lead')}</p>
          <div class="mark-row">
            <label class="field">
              <span class="label">{i18n.t('conn-mark-color')}</span>
              <select
                class="mark-color"
                style={isConnectionColor(form.color)
                  ? `--mark: ${colorVar(form.color)}`
                  : undefined}
                value={form.color}
                onchange={(e) => {
                  form.color = e.currentTarget.value;
                  invalidMark = false;
                }}
              >
                <option value="">{i18n.t('conn-mark-color-none')}</option>
                {#each CONNECTION_COLORS as name (name)}
                  <option value={name}>{i18n.t(COLOR_LABEL[name])}</option>
                {/each}
              </select>
            </label>
            <label class="field">
              <span class="label">{i18n.t('conn-mark-tag')}</span>
              <input
                class:bad={invalidMark}
                value={form.tag}
                maxlength={CONNECTION_TAG_MAX_CHARS}
                oninput={(e) => {
                  form.tag = e.currentTarget.value;
                  invalidMark = false;
                }}
                placeholder={i18n.t('conn-mark-tag-placeholder')}
                spellcheck="false"
              />
            </label>
            <!-- Only once there is a tag. A colour with no tag previews as
                 the colour's own name, which is what a hand-edited config
                 renders as but not what this form will save — showing it
                 would advertise a state the save then refuses. -->
            {#if form.tag.trim()}
              {@const preview = markFor({ p: { color: form.color, tag: form.tag } }, 'p')}
              {#if preview}
                <span class="mark-preview"><ConnectionMark mark={preview} /></span>
              {/if}
            {/if}
          </div>
          <span class="hint" class:bad-text={invalidMark}>
            {invalidMark
              ? i18n.t('conn-mark-tag-required')
              : i18n.t('conn-mark-tag-hint', { max: String(CONNECTION_TAG_MAX_CHARS) })}
          </span>
        </fieldset>

        <!-- Rendered in both modes on purpose: an edit form without this
             toggle would send no opinion and the gate would look absent,
             which is the opposite of what a permission screen should do. -->
        <fieldset class="ssh">
          <legend>{i18n.t('conn-mcp-section')}</legend>
          <label class="check">
            <input
              type="checkbox"
              checked={form.mcp_write}
              onchange={(e) => (form.mcp_write = e.currentTarget.checked)}
            />
            <span>{i18n.t('conn-mcp-write')}</span>
          </label>
          <p class="note">{i18n.t('conn-mcp-write-hint')}</p>
          <label class="field">
            <span class="label">{i18n.t('conn-mcp-alias')}</span>
            <input
              value={form.mcp_alias}
              oninput={(e) => (form.mcp_alias = e.currentTarget.value)}
              placeholder={i18n.t('conn-mcp-alias-placeholder')}
              spellcheck="false"
            />
            <span class="hint">{i18n.t('conn-mcp-alias-hint')}</span>
          </label>
        </fieldset>

        <div class="actions">
          <button type="button" class="ghost" disabled={busy} onclick={goList}>
            {i18n.t('conn-cancel')}
          </button>
          <button type="button" class="primary" data-agent-refuse disabled={busy} onclick={saveForm}>
            {i18n.t('conn-save')}
          </button>
        </div>
      </div>
    {:else if mode === 'export'}
      <ExportPanel
        {busy}
        {setBusy}
        onError={(m) => (error = m)}
        onDone={finishPanel}
        onCancel={goList}
      />
    {:else if mode === 'import'}
      <ImportPanel
        {busy}
        {setBusy}
        onError={(m) => (error = m)}
        onDone={finishPanelAfterRefresh}
        onCancel={goList}
      />
    {:else if mode === 'duplicate' && copySource}
      <DuplicatePanel
        source={copySource}
        {busy}
        {setBusy}
        onError={(m) => (error = m)}
        onDone={finishPanelAfterRefresh}
        onCancel={goList}
      />
    {:else if mode === 'repair' && repairTarget}
      <RepairPanel
        target={repairTarget}
        {busy}
        {setBusy}
        onError={(m) => (error = m)}
        onDone={finishPanelAfterRefresh}
        onCancel={goList}
      />
    {/if}
  </div>
</div>

