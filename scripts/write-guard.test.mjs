import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync, execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

import { commentGroups, checkMessage, findHits, loadDenyWords } from "./write-guard.mjs";

const SCRIPT = join(dirname(fileURLToPath(import.meta.url)), "write-guard.mjs");
const CANONICAL = "https://github.com/meta-taro/dbboard.git";
const ID = {
  GIT_AUTHOR_NAME: "t",
  GIT_AUTHOR_EMAIL: "t@example.invalid",
  GIT_COMMITTER_NAME: "t",
  GIT_COMMITTER_EMAIL: "t@example.invalid",
};

function list(words) {
  const dir = mkdtempSync(join(tmpdir(), "wg-list-"));
  const path = join(dir, "deny-words.txt");
  writeFileSync(path, words.join("\n") + "\n");
  return path;
}

const WORDS = list(["zorblax", "Quux[.]corp"]);

function repo(origin = CANONICAL) {
  const dir = mkdtempSync(join(tmpdir(), "wg-repo-"));
  const git = (...a) => execFileSync("git", a, { cwd: dir, env: { ...process.env, ...ID } });
  git("init", "-q");
  git("remote", "add", "origin", origin);
  writeFileSync(join(dir, ".gitignore"), "notes/\n");
  return { dir, git };
}

function run(args, { cwd, input = "", words = WORDS, env = {} } = {}) {
  const r = spawnSync(process.execPath, [SCRIPT, ...args], {
    cwd,
    input,
    encoding: "utf8",
    env: { ...process.env, ...ID, CI: "", DBBOARD_DENY_WORDS: words, ...env },
  });
  return { code: r.status, out: r.stdout + r.stderr };
}

function tool(dir, tool_name, tool_input, opts = {}) {
  return run(["tool"], { cwd: dir, input: JSON.stringify({ tool_name, tool_input }), ...opts });
}

// ---- the word list ---------------------------------------------------------

test("the list is one regex per line, blanks skipped", () => {
  const words = loadDenyWords(WORDS);
  assert.equal(words.length, 2);
  assert.ok(findHits("mail Quux.corp now", words).length === 1);
  assert.equal(findHits("Quuxxcorp", words).length, 0);
});

test("a missing list loads as empty", () => {
  assert.deepEqual(loadDenyWords("/nonexistent/deny-words.txt"), []);
});

test("an attribution phrase is a hit without any list", () => {
  assert.equal(findHits("// 店長の指示で外した", []).length, 1);
  assert.equal(findHits("// the maintainer asked for this", []).length, 1);
  assert.equal(findHits("// the user asked for a height", []).length, 0);
});

// ---- PreToolUse: Edit / Write / MultiEdit ----------------------------------

test("Write with a listed word into a tracked path is refused with exit 2", () => {
  const { dir } = repo();
  const r = tool(dir, "Write", { file_path: join(dir, "src/a.rs"), content: "fn a() {}\n// zorblax\n" });
  assert.equal(r.code, 2, r.out);
  assert.match(r.out, /line 2/);
});

test("Write without a listed word passes", () => {
  const { dir } = repo();
  const r = tool(dir, "Write", { file_path: join(dir, "src/a.rs"), content: "fn a() {}\n" });
  assert.equal(r.code, 0, r.out);
});

test("Edit new_string with an attribution phrase is refused", () => {
  const { dir } = repo();
  const r = tool(dir, "Edit", { file_path: join(dir, "a.ts"), old_string: "x", new_string: "// 田中の依頼\n" });
  assert.equal(r.code, 2, r.out);
});

test("MultiEdit is checked edit by edit", () => {
  const { dir } = repo();
  const r = tool(dir, "MultiEdit", {
    file_path: join(dir, "a.ts"),
    edits: [{ old_string: "a", new_string: "ok" }, { old_string: "b", new_string: "zorblax" }],
  });
  assert.equal(r.code, 2, r.out);
});

test("a date-only parenthesis is refused in a code comment, allowed in prose", () => {
  const { dir } = repo();
  const code = tool(dir, "Write", { file_path: join(dir, "a.rs"), content: "// fixed (2026-12-25)\n" });
  assert.equal(code.code, 2, code.out);
  const prose = tool(dir, "Write", { file_path: join(dir, "docs/a.md"), content: "ADR (2026-12-25)\n" });
  assert.equal(prose.code, 0, prose.out);
});

test("ignored and outside paths are not the repository's text", () => {
  const { dir } = repo();
  assert.equal(tool(dir, "Write", { file_path: join(dir, "notes/x.md"), content: "zorblax" }).code, 0);
  const elsewhere = mkdtempSync(join(tmpdir(), "wg-out-"));
  assert.equal(tool(dir, "Write", { file_path: join(elsewhere, "x.md"), content: "zorblax" }).code, 0);
});

test("generated Lighthouse reports are exempt", () => {
  const { dir } = repo();
  const r = tool(dir, "Write", { file_path: join(dir, "docs/lighthouse/a/x.report.html"), content: "zorblax" });
  assert.equal(r.code, 0, r.out);
});

// ---- pre-commit -------------------------------------------------------------

test("staged: a listed word on an added line fails the commit", () => {
  const { dir, git } = repo();
  writeFileSync(join(dir, "a.txt"), "hello zorblax\n");
  git("add", "a.txt");
  assert.equal(run(["staged"], { cwd: dir }).code, 1);
});

test("staged: a clean index passes", () => {
  const { dir, git } = repo();
  writeFileSync(join(dir, "a.txt"), "hello\n");
  git("add", "a.txt");
  assert.equal(run(["staged"], { cwd: dir }).code, 0);
});

test("staged: an empty list on the canonical repository fails rather than skips", () => {
  const { dir, git } = repo();
  writeFileSync(join(dir, "a.txt"), "hello\n");
  git("add", "a.txt");
  const r = run(["staged"], { cwd: dir, words: list([]) });
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /empty|missing/);
});

test("staged: an empty list on a fork's clone is only a note", () => {
  const { dir, git } = repo("https://github.com/someone/dbboard.git");
  writeFileSync(join(dir, "a.txt"), "hello\n");
  git("add", "a.txt");
  assert.equal(run(["staged"], { cwd: dir, words: list([]) }).code, 0);
});

// ---- comment groups ---------------------------------------------------------

test("consecutive added comment lines are one comment; code splits them", () => {
  const diff = [
    "diff --git a/a.rs b/a.rs",
    "+++ b/a.rs",
    "@@ -0,0 +1,6 @@",
    "+// one",
    "+// still one",
    "+fn a() {}",
    "+/// two",
    "+#[test]",
    "+    // three",
    "diff --git a/b.sh b/b.sh",
    "+++ b/b.sh",
    "@@ -0,0 +1,2 @@",
    "+#!/bin/sh",
    "+# four",
    "diff --git a/c.md b/c.md",
    "+++ b/c.md",
    "@@ -0,0 +1 @@",
    "+# a heading, not a comment",
  ].join("\n");
  const groups = commentGroups(diff);
  assert.deepEqual(
    groups.map((g) => `${g.path}:${g.line}`),
    ["a.rs:1", "a.rs:4", "a.rs:6", "b.sh:2"],
  );
});

test("Vue and husky files have comments too", () => {
  const diff = [
    "+++ b/a.vue", "@@ -0,0 +1,2 @@", "+<!-- one -->", "+<div/>",
    "+++ b/.husky/pre-commit", "@@ -0,0 +1 @@", "+# two",
  ].join("\n");
  assert.equal(commentGroups(diff).length, 2);
});

test("the web sibling is a canonical repository too", () => {
  const { dir } = repo("git@github.com:meta-taro/dbboard-web.git");
  assert.equal(run(["require-list"], { cwd: dir, words: list([]) }).code, 1);
});

test("a URL inside code is not a comment", () => {
  const diff = ["+++ b/a.ts", "@@ -0,0 +1 @@", '+const u = "https://x.invalid";'].join("\n");
  assert.equal(commentGroups(diff).length, 0);
});

// ---- commit-msg -------------------------------------------------------------

const WHY = "feat: a thing\n\nBecause the list view had no way to find it.\n";

test("message: a subject with a why body passes", () => {
  assert.deepEqual(checkMessage(WHY, { words: [], comments: [] }), []);
});

test("message: subject only is refused", () => {
  assert.equal(checkMessage("feat: a thing\n", { words: [], comments: [] }).length, 1);
});

test("message: trailers alone are not a body", () => {
  const m = "feat: a thing\n\nCo-Authored-By: x <x@example.invalid>\n";
  assert.equal(checkMessage(m, { words: [], comments: [] }).length, 1);
});

test("message: a merge needs no body", () => {
  assert.deepEqual(checkMessage("Merge branch 'x' into develop\n", { words: [], comments: [] }), []);
});

test("message: listed words and attribution phrases are refused", () => {
  const words = loadDenyWords(WORDS);
  assert.ok(checkMessage(WHY + "zorblax\n", { words, comments: [] }).length > 0);
  assert.ok(checkMessage(WHY + "店長の要望\n", { words: [], comments: [] }).length > 0);
});

test("message: each added comment needs one intent line", () => {
  const comments = [{ path: "a.rs", line: 1, text: "// x" }, { path: "a.rs", line: 9, text: "// y" }];
  const one = WHY + "\nComment intent:\n- a.rs:1 x: the API returns rows unsorted\n";
  const two = one + "- a.rs:9 y: the retry hides a teardown crash\n";
  assert.equal(checkMessage(WHY, { words: [], comments }).length, 1);
  assert.equal(checkMessage(one, { words: [], comments }).length, 1);
  assert.deepEqual(checkMessage(two, { words: [], comments }), []);
});

test("commit-msg: a staged comment without an intent section stops the commit", () => {
  const { dir, git } = repo();
  writeFileSync(join(dir, "a.rs"), "// why\nfn a() {}\n");
  git("add", "a.rs");
  const msg = join(dir, "MSG");
  writeFileSync(msg, WHY);
  assert.equal(run(["commit-msg", msg], { cwd: dir }).code, 1);
  writeFileSync(msg, WHY + "\nComment intent:\n- a.rs:1: the parser needs it\n");
  assert.equal(run(["commit-msg", msg], { cwd: dir }).code, 0);
});

// ---- pre-push and CI ----------------------------------------------------------

test("require-list: empty on the canonical repository fails", () => {
  const { dir } = repo();
  assert.equal(run(["require-list"], { cwd: dir, words: list([]) }).code, 1);
  assert.equal(run(["require-list"], { cwd: dir }).code, 0);
});

test("range: once the guard exists, a commit without a body is refused", () => {
  const { dir, git } = repo();
  mkdirSync(join(dir, "scripts"));
  writeFileSync(join(dir, "scripts/write-guard.mjs"), "\n");
  git("add", ".");
  git("commit", "-q", "-m", "chore: seed", "-m", "Gives the range a base.");
  const base = git("rev-parse", "HEAD").toString().trim();
  writeFileSync(join(dir, "b.txt"), "b\n");
  git("add", "b.txt");
  git("commit", "-q", "-m", "chore: no body");
  assert.equal(run(["range", `${base}..HEAD`], { cwd: dir }).code, 1);
});

test("range in CI redacts the matched word", () => {
  const { dir, git } = repo();
  writeFileSync(join(dir, "a.txt"), "a\n");
  git("add", ".");
  git("commit", "-q", "-m", "chore: seed", "-m", "Gives the range a base.");
  const base = git("rev-parse", "HEAD").toString().trim();
  writeFileSync(join(dir, "b.txt"), "b\n");
  git("add", ".");
  git("commit", "-q", "-m", "chore: b", "-m", "Mentions zorblax.");
  const r = run(["range", `${base}..HEAD`], { cwd: dir, env: { CI: "true" } });
  assert.equal(r.code, 1, r.out);
  assert.doesNotMatch(r.out, /zorblax/);
  assert.match(r.out, /deny#1/);
});
