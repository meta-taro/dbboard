# Telling an AI agent in another repository about dbboard

dbboard ships an MCP server, `dbboard-mcp`, so a coding agent working in
*some other* repository can read a database's schema and run queries
without a human pasting `psql` output into the chat.

Getting an agent to actually use it takes one more step than one would
expect. An agent does not go looking for tools it has not been told
about, and a web search for "dbboard" is not enough — one agent that
searched concluded dbboard was "not a publicly available tool". So the
instruction has to be written into the repository the agent works in,
usually its `CLAUDE.md` or `AGENTS.md`.

This page is that instruction, ready to copy. It lives here so it does
not have to be rewritten from memory each time a new repository needs
it.

> **Availability.** The binary is published from **v0.5.0** onward.
> Earlier releases carried no MCP asset at all, so the install steps
> below would have named a file that did not exist.

---

## Copy this into the other repository

````markdown
## dbboard MCP (database access)

Use this MCP server to inspect schemas and run read queries. Do not
shell out to `psql` / `mysql` and do not paste credentials into the
chat — the server reads the credentials dbboard already holds in the OS
keychain.

### One-time setup

1. Download the MCP server from <https://meta-taro.github.io/dbboard/>
   (the *Releases* link) — `dbboard-mcp-windows-x86_64.exe` on Windows,
   `dbboard-mcp-windows-aarch64.exe` on Windows on ARM,
   `dbboard-mcp-macos-universal` on macOS. On Windows, from v0.22.2
   the desktop installer already put it at
   `%LOCALAPPDATA%\dbboard\dbboard-mcp.exe`; if that file exists, skip to
   registering it.

2. Put it somewhere stable, because the path goes into the agent's
   config.

   ```powershell
   # Windows (PowerShell)
   mkdir -Force "$env:LOCALAPPDATA\dbboard"
   Move-Item -Force ~\Downloads\dbboard-mcp-windows-x86_64.exe "$env:LOCALAPPDATA\dbboard\dbboard-mcp.exe"
   ```

   ```sh
   # macOS
   mkdir -p ~/.local/bin
   mv ~/Downloads/dbboard-mcp-macos-universal ~/.local/bin/dbboard-mcp
   chmod +x ~/.local/bin/dbboard-mcp
   xattr -d com.apple.quarantine ~/.local/bin/dbboard-mcp   # unsigned build
   ```

3. Register it. `--scope user` makes it available in every project on
   the machine.

   ```powershell
   # Windows (PowerShell)
   claude mcp add dbboard --scope user -- "$env:LOCALAPPDATA/dbboard/dbboard-mcp.exe"
   ```

   ```sh
   # macOS / Linux
   claude mcp add dbboard --scope user -- "$HOME/.local/bin/dbboard-mcp"
   ```

4. **Restart the agent.** Each client spawns its own `dbboard-mcp`
   process and holds it for the session, so an already-running agent
   keeps talking to the old one. Restarting the dbboard *desktop app*
   does nothing to it — they are separate processes.

### Tools

`about` · `list_connections` · `list_tables` · `describe_table` ·
`search_schema` · `list_relationships` · `run_read_query` ·
`get_annotations` · `dump_database` — all read-only.

`about` is the one that reaches nothing at all: what dbboard is, which
version you are talking to, which engines it speaks, and what a given
version changed. Start there if this server was handed to you without
explanation (ADR-0154).

`get_ui_locale` · `set_ui_locale` change dbboard's display language and
reach no database at all (ADR-0107). Use them only when asked: the effect
lands on someone's screen.

`capture_window` photographs the running dbboard window and returns it as
a PNG (ADR-0108) — the way to check what the app actually renders rather
than assert it. It reads nothing. What it returns is someone's real
screen, real connection names and all, so describe what you see but do not
paste the image anywhere public without asking.

`set_editor_sql` · `run_query` · `open_ai_panel` · `open_ai_settings`
work that same window (ADR-0109): put SQL in the editor, press Run, open
the AI panel, open the provider settings inside it. With `capture_window`
they are how you set up and check what the app *shows*. `run_query` is not
a cheaper `run_read_query` — it runs whatever the editor holds, against
the connection that window has selected, and leaves the rows on the
operator's screen. All four fail outright when dbboard is not running, and
retrying does not open it.

`screen` gives you a cursor of your own inside that window (ADR-0177).
`point`, `click` and `type` name their target by the words on screen — a
button's label, a tab, a field's label or placeholder — never a coordinate;
`go` switches tab (`#query`, `#review`, …) and `say` just speaks. The person
sees an "Agent" arrow and your message in a bubble, and keeps their own
mouse and keyboard: nothing moves the OS pointer. If nothing matches, nothing
is pressed. Approve, reject, save and delete are a person's buttons and
refuse `click`; point at them and ask instead.

`get_server_info` names the build answering you (ADR-0116). This binary is
installed by hand and never updates itself, so it can be older than the
fix for whatever you are looking at — a bug you are about to report may
already have been closed. Call it before reporting anything odd, and put
the version in the report. It reaches no database, reads no configuration,
and returns nothing about the machine it runs on.

`open_ai_settings` is also refused while the AI panel is shut, because the
part of the window that owns that verb is not mounted then. Read that
refusal as an answer rather than an obstacle: it is what tells you the
provider settings are reached *through* the panel and not from the top
level.

`add_connection` registers a new connection, so a database you have just
set up is usable without asking anyone to retype its path (ADR-0134). Only
three kinds: a SQLite/libSQL file on this machine, the local Firestore
emulator, and a Datomic REST server (ADR-0200). They are the three whose
whole configuration is non-secret.
Everything else — Postgres, MySQL, Neon, Supabase, Aurora DSQL, D1,
MongoDB, Turso Cloud — needs a password, a token or a key, and is refused
permanently: no setting turns it on, so do not rephrase and retry, and do
not send the credential. Say that the operator adds it in the dbboard app.
What you register is read-only — `mcp_write` stays off, and only a person
can turn it on.

`export_connections` seals connections into one encrypted bundle file, for
moving a set-up to another machine (ADR-0140). It is refused permanently
unless `connections.toml` has an `[mcp_export]` table naming a directory —
that table is the permission, and only a person adds it, so read the refusal
as "ask the operator", not as something to work around. When it does run you
get the file path and the **name of a keychain slot**, never the passphrase:
dbboard generates one and files it there. Tell the operator that slot name.
If you are asked for the passphrase itself, the honest answer is that you
were never given it and cannot be. Name every connection you mean — there is
no export-everything form.

`run_write` exists but is **refused unless the connection is opted in**
with `mcp_write = true`, and a permanently-closed list (grants, user and
role DDL, `TRUNCATE`, `DROP` of anything but an index) is refused
whatever that flag says. On a `firestore` or `mongodb` connection the
flag opens nothing at all — neither adapter implements a write path, so
those two are read-only for every caller.

Start with `list_connections`; the id it returns is the handle every
other tool takes.

### Where the connection details come from

With no arguments the server reads the same per-user `connections.toml`
the dbboard GUI writes, and pulls secrets from the OS keychain. Pass
`--config` (or set `DBBOARD_CONFIG`) to point at a curated,
least-privilege subset instead.

If writing credentials to a file is not allowed here, pass them as
`DBBOARD_*` environment variables in this repository's own MCP config
block — see *Credentials without writing a file* in the crate README.
````

---

## Two things worth saying out loud when you paste it

**The binary is unsigned.** macOS Gatekeeper blocks it until the
quarantine attribute is removed (step 2 above). On Windows, an
aggressive antivirus may quarantine a freshly downloaded unsigned
executable; the checksums published alongside the release are how to
verify what was downloaded.

**Connection ids reach the model.** `list_connections` returns each
connection's id and name, and those are whatever the person who created
them typed — often a host or a customer name. They end up in the agent's
transcript and in its model provider's logs. If that matters, set
`mcp_alias` on the connection (dbboard: *Connections → Edit → AI agent
access*). The alias then replaces both the id and the name, and the real
id stops working as a handle, so one learned from an older session
cannot be handed back.

## Related

- [`crates/dbboard-mcp/README.md`](../crates/dbboard-mcp/README.md) —
  the full server reference: every tool's arguments, the write policy,
  the environment variables, and connection-failure symptoms.
- [`README.md`](../README.md) — setup for humans.
- [ADR-0090](decisions.md) — why the binary is published at all, and why
  the download page deliberately does not list it.
- [ADR-0087](decisions.md) (write policy), [ADR-0088](decisions.md)
  (`mcp_alias`).
