# DESIGN.md — Visual Direction

This file captures the visual direction of dbboard. It is a living
document: fill in concrete values as the UI phase progresses.

> Status: **locked (v1)** — the palette, spacing, and radius tokens below are
> implemented by `apps/desktop/src/lib/styles/tokens.css`, which is the single
> source of truth; this document mirrors it. The values were carried over
> intact from the retired egui client's `theme` module (ADR-0056, ADR-0089).
> Typography is specced but bundled fonts land in a Phase 2 fast-follow (until
> then the platform system font is used). Update this file and `tokens.css`
> together.

## Vibe

- **Tone**: precise, calm, developer-tool. Closer to a code editor than a
  consumer app.
- **Density**: information-dense by default, with comfortable spacing
  when content is sparse.
- **Motion**: minimal. Animations only where they communicate state
  (e.g. query running, connection status).

## Color Palette

Neutrals are tinted toward the accent (not pure grey) so the ground reads as
chosen. Each token has a **Dark** and a **Light** value, selected per active
theme. Values are the ones in `tokens.css` (ADR-0056).

| Token | Role | Dark | Light |
|---|---|---|---|
| `bg.canvas` | App background (`panel_fill`) | `#0C0E14` | `#F4F5F8` |
| `bg.surface` | Panels, dialogs (`window_fill`) | `#171922` | `#FFFFFF` |
| `bg.surface.alt` | Zebra row, hover, fields | `#1E2130` | `#F0F1F5` |
| `bg.code` | Inline code (`code_bg_color`) | `#12141C` | `#FAFBFC` |
| `border` | Separators, hairlines | `#282C39` | `#E2E4EC` |
| `border.strong` | Hovered edge | `#333849` | `#D3D6E0` |
| `accent` | Primary action, links, selection | `#5D5FE8` | `#4F46E5` |
| `danger` | Destructive, errors | `#F87171` | `#D02424` |
| `warning` | Caution, slow queries | `#FBBF24` | `#A84D08` |
| `success` | Healthy connection, OK | `#34D399` | `#047857` |

The accent is the brand indigo from the logo (light) and a brighter sibling on
the dark ground so it keeps its punch. Semantic colours (danger/warning/
success) are a **separate axis** from the accent and never double as it; they
are exposed as the `--danger` / `--warn` / `--success` custom properties, which
resolve per theme, so a call site names the role and gets the right colour
without knowing the mode.

### Identity colours

A **third axis**, and the one a call site must never borrow from: these say
*which server this is*, not *how it is going*. Eight names an operator picks
from when marking a connection, so production and a copy of it stop reading
alike in the list (issue #192). A connection stores the **name**, never the
value — that is what lets each theme choose its own, and what keeps a stray
`#1A73E8` out of `connections.toml`.

| Token | Dark | Light |
|---|---|---|
| `conn.red` | `#F28B82` | `#D93025` |
| `conn.orange` | `#FCAD70` | `#E8710A` |
| `conn.yellow` | `#FDD663` | `#F9AB00` |
| `conn.green` | `#81C995` | `#188038` |
| `conn.teal` | `#78D9EC` | `#007B83` |
| `conn.blue` | `#8AB4F8` | `#1A73E8` |
| `conn.purple` | `#D7AEFB` | `#8430CE` |
| `conn.pink` | `#FF8BCB` | `#D01884` |

The dark values are not the light ones lightened: hues tuned for a white chip
go muddy on a dark ground, so each is picked for its own surface.

**Colour is never the only mark.** It fails for a colour-blind reader and in a
greyscale screenshot, so a marked connection also carries a short **tag** the
operator writes — `prod`, `本番`, `staging` — and the swatch and the tag always
travel together. A row that shows the swatch alone is a bug, not a compact
variant.

We offer a **Light**, **Dark**, and **Auto** (follow-OS) theme; Auto is the
default (ADR-0041). Any brand-tinted UI colour (e.g. the accent, or the
staged-edit tint in issue 0013) must be read from a token so it holds up in
both themes rather than hard-coding one RGB.

## Logo

dbboard's logo is a **white database-cylinder mark on an indigo
rounded square** — a stacked-disks "database" glyph, the same silhouette
used for the schema browser.

![dbboard logo](assets/dbboard-logo-256.png)

- **Master / source of truth**: `assets/dbboard.ico` is the multi-resolution
  icon (16–256 px, PNG-based); `assets/dbboard-logo-256.png` is the 256 px
  master used for the docs, the download page, and for re-rendering at other
  sizes. The shipped app icons are generated from these into
  `apps/desktop/src-tauri/icons/` and referenced by `tauri.conf.json`; the
  title bar imports the 256 px master directly, so the mark on screen is the
  same artwork as the mark in the Dock. Reference these files; do not
  copy the image around ad hoc.
- **Palette**: background indigo **`#4F46E5`**, mark **`#FFFFFF`**. The
  indigo is the project's `accent` colour above.
- **Shape**: rounded square (app-icon convention on Windows/macOS), so it
  reads cleanly as a taskbar / Start-menu / dock icon.
- **Origin & licence**: hand-authored for the Windows packaging work
  (ADR-0032) via a throwaway PowerShell + GDI+ script, because no image
  tooling or brand asset existed. It is **fully original** — no
  third-party, traced, or licensed artwork — so it carries **no external
  copyright encumbrance** and is covered by the project's own licence
  (MIT). Downstream users may reuse it under those terms.
- **Future polish** (optional, not required): a hand-drawn SVG master
  would scale better than the GDI+ raster; until then the 256 px PNG is
  the largest clean source.

## Typography

- **UI sans**: **Inter** (OFL) — bundled in a Phase 2 fast-follow. Until then
  the platform system font is used; the palette and spacing carry the look.
- **Code / SQL / results**: **JetBrains Mono** (OFL) — same Phase 2 bundle.
  Numeric columns use tabular figures so digits align.
- **Sizes** (CSS px):
  - body: 13
  - small / hint: 11–12
  - heading: 15

## Spacing & Radius

- Base unit: **4px**. Item spacing `8×6`, button padding `10×6`, menu margin
  `6` (see `theme::apply_spacing`).
- Window / dialog / menu radius: **8px** (`window_corner_radius`).
- Widget radius (buttons, fields, rows): **6px**.

## Components (initial scope)

- **Connection list** (sidebar) — list of configured databases with
  status pills.
- **Schema browser** — tree view of tables / views / functions.
- **SQL editor** — monospace, syntax-aware where feasible.
- **Result table** — virtualised, sortable, copy-friendly.
- **Status bar** — the last statement's elapsed time and the running version,
  plus a chip when an update is waiting. Connection health is deliberately
  *not* here: it is already in the sidebar and the header pill, and a status
  bar that repeats what is two centimetres away is the filler this was
  supposed to avoid (ADR-0101).

Each component will get a small style spec in this file once it is built.

### Built (ADR-0057)

- **Primary button** — the one filled accent button per view, reserved for the
  view's primary action (e.g. **Run**). Accent fill, opaque `ON_ACCENT` label,
  bold. All sibling actions stay neutral secondaries. `theme::primary_button`.
- **Pill** — rounded chip at the widget radius: faint fill, hairline stroke,
  optional leading status dot. Used for the header active-connection pill and
  the sidebar table-count badge. Small text. `theme::pill`.
- **Segmented theme toggle** — inline **Auto | Light | Dark** selectable group
  on the header strip below the menu bar, replacing the old dropdown. Selected
  segment reads active.
- **Header strip** — a slim row under the top bar: active-connection pill on
  the left, theme toggle on the right. Kept out of the top bar so the two never
  overlap on a narrow window.
- **Status dot** — the pill's leading dot signals *active*, not health; there
  is no live connectivity probe, so it never claims a connection is reachable.
- **Count badge** — table-count pill on the Tables heading. Table count only;
  per-table row counts are deferred (they need a heavy per-table `COUNT(*)`).

### Built — grid values and dialogs

- **Document tree** — a nested cell (Firestore, MongoDB) keeps its one-line
  preview in the grid and opens as an indented tree in the read-only value
  dialog. Monospace at the small size, one row per node, `1.25rem` of indent
  per level, a `▸` / `▾` twisty on containers only. Keys take the accent; a
  container's size (`{3}`, `[2]`) and `null` are muted, because they are
  structure rather than data; numbers and booleans take the accent so they
  separate from strings at a glance. Long values wrap rather than scrolling the
  dialog sideways — a long string is common in a document, and losing the tree
  to read one is a poor trade (ADR-0100).
- **ENUM picker** — an ENUM column edits as a dropdown of its declared members
  instead of a text box, in the inline editor and in the full-value dialog
  alike. It reuses the cell editor's box, so the row does not change height
  when the editor opens. The `⤢` wide-editor button is absent here: the choices
  are the whole value space, and none of them needs more room — which is also
  why the dialog variant drops the free-text editor's `40vh` floor (ADR-0102).
- **Connection picker** (export dialog) — a bordered, scrolling list of
  checkbox rows: tick, name, then `kind · id` muted and monospace. Rows keep
  their natural width and every one starts at the same left edge; the box
  scrolls on both axes rather than reflowing, because a wrapped row puts the
  name underneath its own checkbox and the list stops being scannable. Capped
  at `12rem` so the passphrase fields below it stay on the panel (ADR-0105).
- **Drag handle** (connection manager) — a `⠿` grip at the left edge of each
  row, invisible until the row is hovered, so a list that is only ever read
  stays as quiet as it was before reordering existed. Dragging never moves the
  rows themselves: the destination is a 2px inset accent line on the row above
  or below the gap. Opening a real gap would move the midpoints the drop
  position is measured from, and the line would then flicker wherever two rows
  meet (ADR-0127). It is also the **only** reorder control: ▲▼ were removed the
  same day, and the handle takes `↑`/`↓` while focused instead (ADR-0128). It
  shows itself on focus as well as on hover, because a tab stop that cannot be
  seen is worse than none. Rows are laid out so the middle column takes the
  leftover width — otherwise `space-between` splits it either side of the name
  and every row starts at a different indent.

### Built — key browser (ADR-0166)

- **Key browser** — the Structure tab of a Redis-compatible connection, whose
  "tables" are key prefixes with no columns. A fixed `320px` column lists the
  prefix's keys in monospace, one row each, with the same accent-weak fill
  and ring as a selected commit for the picked key; a ghost *Load more* sits
  under the list while the scan has further to go. The rest of the width is
  the picked key: its name at heading size, then a two-column `Type` /
  `Expires` list, then the value — a string in a `bg.code` block that wraps,
  everything else in the same bordered grid the history views use. A value
  that filled its page says it is the first page, rather than looking whole.

### Built — history views (ADR-0165)

- **Commits tab** — a fourth tab, drawn only for a connection that keeps
  history. A bar on top holds the table picker, a two-segment toggle
  (*What changed* / *Last changed by*), a ghost *Reload*, and a muted
  "read only" note pushed to the right edge, so the promise is on screen
  wherever the history is. Picking a table in the sidebar while this tab is
  open keeps the tab and reads that table's history, rather than jumping to
  Structure.
- **Commit list** — a fixed `300px` column: message on the first line,
  `hash · author · date` muted on the second, the hash in the accent and in
  monospace. The selected commit takes the same accent-weak fill and ring as
  a selected tab.
- **Diff grid** — one row per changed row, led by a pill that names the
  change: `+ Added` on success, `~ Modified` on warning, `− Removed` on
  danger, each a weak fill under a hairline in its own colour. The symbol and
  the word travel with the colour, never the colour alone. In a modified row
  only the changed cells are marked: a warning-weak fill, the old value
  struck through and muted, an arrow, then the new value. An added or removed
  row marks no cells, because the pill already says the whole row changed;
  a removed row's values are struck through. A text *History* link at the
  row's end opens that row's history when the table has a primary key.
- **Row history dialog** — the modal frame of the other dialogs, widened to
  `960px`. One row per commit that changed the row, newest first: the commit
  (hash, message, author and date stacked) and then the row's values, each
  cell that differs from the version below it marked as in the diff grid.

## Layout

- Default: three-pane (sidebar / editor / results) inspired by classic
  DB clients.
- Resizable splitters with sensible minimum sizes.
- Responsive only in the sense of "behaves well at 1280×720 and up".

## Accessibility

- Respect OS font scale, and zoom with Ctrl/Cmd and `+` / `−`; the layout
  holds at 200%.
- Keyboard-first navigation for power users. Every action is reachable
  without the mouse, the result grid included: the arrow keys move a cell
  cursor, Enter edits, Space selects the row, and a column header is a button.
- Focus is always visible: the global `:focus-visible` ring, or, inside the
  result grid, an outline on the cursor's cell.
- WCAG 2.2 AA contrast in every theme variant: 4.5:1 for every text token on
  every ground and tint, 3:1 for the focus ring. `contrast.test.ts` computes
  the pairs from `tokens.css`, so a colour that falls short fails the build
  rather than a review. The dark accent is a step deeper than the logo's for
  this reason: white on the brighter sibling read at 4.3:1.
- Every glyph-only button and every field has an accessible name
  (`accessible-names.test.ts`).
- State is never carried by colour alone: an edited cell is also bold, a
  connection's identity colour sits beside its name.
- `prefers-reduced-motion` stops transitions and animations.
