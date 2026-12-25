#!/usr/bin/env node
// Keeps provenance out of the public repository (ADR-0198).
//
// A comment that says who asked for a change, or a commit message that names
// the person or role behind it, is published the moment it is pushed and
// stays in history after the line is fixed. This guard refuses such text at
// the three places it can enter: an agent's Edit/Write (Claude Code
// PreToolUse hook), the staged diff (pre-commit), and the commit message
// (commit-msg). CI runs the same rules over the commits a push introduces.
//
// The word list holds names, so it lives outside the repository:
// $DBBOARD_DENY_WORDS, else ~/.claude/deny-words.txt. One extended regex per
// line. An empty or missing list fails on a clone of the canonical
// repository instead of passing quietly, because a skipped scan that reports
// green is how the words got through before.
//
// Modes:
//   tool               PreToolUse hook; JSON on stdin; exit 2 refuses.
//   staged             pre-commit; added lines of the index.
//   commit-msg <file>  commit-msg; words, attribution, body, comment intent.
//   range <A..B>       CI; the messages and comments of each commit.
//   tree               CI; tracked files at HEAD.
//   require-list       pre-push; fails when the list is empty.
//
// Exit: 0 clean, 1 refused (git and CI), 2 refused (PreToolUse), 3 usage.

import { readFileSync, existsSync, realpathSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { homedir } from "node:os";
import { join, dirname, relative, extname, basename, isAbsolute, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

// These files carry the patterns as definitions, and Lighthouse reports embed
// screenshots as base64 in which short list words occur by chance.
const EXEMPT = [/^scripts\/write-guard(\.test)?\.mjs$/, /^docs\/lighthouse\/.*\.html$/];

const ATTRIBUTION = [
  /の(指示|依頼|要望|指摘)/,
  /\b(maintainer|owner)('s)? (asked|wanted|requested|request)\b/i,
];
const DATE_ONLY = /[（(]\s*\d{4}-\d{2}-\d{2}\s*[)）]/;
const INTENT_HEADING = /^(comment intent|コメントの意図)\s*[:：]\s*$/i;
const TRAILER = /^[A-Za-z][A-Za-z0-9-]*: \S/;

export function listPath(env = process.env) {
  return env.DBBOARD_DENY_WORDS || join(homedir(), ".claude", "deny-words.txt");
}

export function loadDenyWords(path) {
  if (!existsSync(path)) return [];
  return readFileSync(path, "utf8")
    .split("\n")
    .map((s) => s.trim())
    .filter((s) => s && !s.startsWith("#"))
    .map((src, i) => ({ id: `deny#${i + 1}`, re: new RegExp(src) }));
}

/** Hits of the list and the attribution phrases, by line (1-based). */
export function findHits(text, words) {
  const hits = [];
  text.split("\n").forEach((line, i) => {
    for (const w of words) {
      const m = line.match(w.re);
      if (m) hits.push({ line: i + 1, rule: w.id, match: m[0] });
    }
    for (const re of ATTRIBUTION) {
      const m = line.match(re);
      if (m) hits.push({ line: i + 1, rule: "attribution", match: m[0] });
    }
  });
  return hits;
}

const SLASH = new Set([".rs", ".ts", ".mts", ".js", ".mjs", ".cjs", ".svelte", ".vue", ".scss", ".css", ".swift", ".kt", ".go", ".c", ".h"]);
const HASH = new Set([".sh", ".toml", ".yml", ".yaml", ".py", ".rb"]);
const MARKUP = new Set([".svelte", ".vue", ".html", ".xml", ".svg"]);

function hashLanguage(path) {
  const name = basename(path);
  return HASH.has(extname(path)) || path.startsWith(".cargo-husky/hooks/") || path.startsWith(".husky/") || name === ".gitignore" || name === "Dockerfile";
}

/** Whether a whole line of `path` is a comment. Trailing comments are not
 *  counted: `//` inside a string literal cannot be told apart from one. */
export function isCommentLine(path, line) {
  const t = line.trim();
  const ext = extname(path);
  if (SLASH.has(ext) && (t.startsWith("//") || t.startsWith("/*") || /^\*(\s|\/|$)/.test(t))) return true;
  if (MARKUP.has(ext) && t.startsWith("<!--")) return true;
  if (ext === ".sql" && t.startsWith("--")) return true;
  return hashLanguage(path) && t.startsWith("#") && !t.startsWith("#!");
}

/** Added lines of a unified diff, with their path and new line number. */
export function addedLines(diff) {
  const out = [];
  let path = null;
  let next = 0;
  let hunk = 0;
  for (const raw of diff.split("\n")) {
    if (raw.startsWith("+++ ")) {
      path = raw.startsWith("+++ b/") ? raw.slice(6) : null;
      continue;
    }
    const h = raw.match(/^@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
    if (h) {
      next = Number(h[1]);
      hunk += 1;
      continue;
    }
    if (!path) continue;
    if (raw.startsWith("+")) out.push({ path, line: next++, text: raw.slice(1), hunk });
    else if (raw.startsWith(" ")) next++;
  }
  return out;
}

/** One entry per run of consecutive added comment lines. */
export function commentGroups(diff) {
  const groups = [];
  let prev = null;
  for (const a of addedLines(diff)) {
    if (exempt(a.path) || !isCommentLine(a.path, a.text)) {
      prev = null;
      continue;
    }
    const continues = prev && prev.path === a.path && prev.hunk === a.hunk && prev.line + 1 === a.line;
    if (!continues) groups.push({ path: a.path, line: a.line, text: a.text.trim() });
    prev = a;
  }
  return groups;
}

function intentLines(message) {
  const lines = message.split("\n");
  const at = lines.findIndex((l) => INTENT_HEADING.test(l.trim()));
  if (at < 0) return null;
  let n = 0;
  for (const l of lines.slice(at + 1)) {
    if (/^\s*[-*] \S/.test(l)) n++;
    else if (l.trim() === "" && n === 0) continue;
    else break;
  }
  return n;
}

function hasWhyBody(message) {
  const lines = message.split("\n").filter((l) => !l.startsWith("#"));
  const at = lines.findIndex((l) => INTENT_HEADING.test(l.trim()));
  const body = (at < 0 ? lines : lines.slice(0, at)).slice(1);
  return body.some((l) => l.trim() !== "" && !TRAILER.test(l.trim()));
}

/** Problems with a commit message, given the comments its commit adds. */
export function checkMessage(message, { words, comments }) {
  const problems = [];
  const subject = message.split("\n")[0] ?? "";
  for (const h of findHits(message, words)) problems.push({ ...h, what: "message" });
  if (/^(Merge |fixup! |squash! )/.test(subject)) return problems;
  if (!hasWhyBody(message)) {
    problems.push({ rule: "body", what: "the message has no body saying why the change is needed" });
  }
  if (comments.length > 0) {
    const n = intentLines(message) ?? 0;
    if (n !== comments.length) {
      problems.push({
        rule: "intent",
        what: `${comments.length} added comment(s) but ${n} line(s) under "Comment intent:"`,
        comments,
      });
    }
  }
  return problems;
}

function exempt(path) {
  return EXEMPT.some((re) => re.test(path));
}

function git(args, cwd) {
  return execFileSync("git", args, { cwd, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 });
}

function tryGit(args, cwd) {
  try {
    return git(args, cwd).trim();
  } catch {
    return null;
  }
}

function canonical(cwd) {
  const url = tryGit(["remote", "get-url", "origin"], cwd) ?? "";
  return /github\.com[:/]meta-taro\/dbboard(-web)?(\.git)?$/.test(url);
}

/** The list, or a refusal when it is empty on the canonical repository. */
function wordsOrFail(cwd, log) {
  const path = listPath();
  const words = loadDenyWords(path);
  if (words.length > 0) return words;
  if (canonical(cwd)) {
    log(`write-guard: the deny-word list is empty or missing (${path}); refusing rather than skipping.`);
    return null;
  }
  log(`write-guard: note: no deny-word list at ${path}; only the attribution phrases are checked.`);
  return [];
}

function show(h) {
  return process.env.CI ? h.rule : `${h.rule} "${h.match}"`;
}

function report(where, hits, log) {
  for (const h of hits) log(`  ${where}${h.line ? ` line ${h.line}` : ""}: ${h.match ? show(h) : h.what}`);
}

function textHits(path, text, words) {
  const hits = findHits(text, words);
  text.split("\n").forEach((line, i) => {
    if (isCommentLine(path, line) && DATE_ONLY.test(line)) {
      hits.push({ line: i + 1, rule: "date-only", match: line.match(DATE_ONLY)[0] });
    }
  });
  return hits;
}

/** The repository holding `file`, and `file` relative to it, or null. */
function locate(file) {
  let dir = dirname(resolve(file));
  while (!existsSync(dir) && dirname(dir) !== dir) dir = dirname(dir);
  const root = tryGit(["rev-parse", "--show-toplevel"], dir);
  if (!root) return null;
  const real = join(realpathSync(dir), relative(dir, resolve(file)));
  const rel = relative(realpathSync(root), real);
  if (rel.startsWith("..") || isAbsolute(rel)) return null;
  return { root, rel: rel.split(sep).join("/") };
}

function toolTexts(input) {
  if (typeof input.content === "string") return [input.content];
  if (typeof input.new_string === "string") return [input.new_string];
  if (Array.isArray(input.edits)) return input.edits.map((e) => e.new_string ?? "");
  if (typeof input.new_source === "string") return [input.new_source];
  return [];
}

function modeTool(stdin, log) {
  const { tool_input: input = {} } = JSON.parse(stdin || "{}");
  const file = input.file_path ?? input.notebook_path;
  if (!file) return 0;
  const at = locate(file);
  if (!at || exempt(at.rel)) return 0;
  if (tryGit(["check-ignore", "-q", "--", at.rel], at.root) !== null) return 0;
  const words = loadDenyWords(listPath());
  const hits = toolTexts(input).flatMap((t) => textHits(at.rel, t, words));
  if (hits.length === 0) return 0;
  log(`write-guard: ${at.rel} would carry provenance into the public repository.`);
  report(at.rel, hits, log);
  log("Say why the code is this way, not who asked for it; dates belong in the commit message (ADR-0198).");
  return 2;
}

function diffHits(diff, words) {
  const hits = [];
  for (const a of addedLines(diff)) {
    if (exempt(a.path)) continue;
    for (const h of textHits(a.path, a.text, words)) hits.push({ ...h, line: a.line, path: a.path });
  }
  return hits;
}

function modeStaged(cwd, log) {
  const words = wordsOrFail(cwd, log);
  if (!words) return 1;
  const hits = diffHits(git(["diff", "--cached", "-U0", "--no-color", "--no-ext-diff"], cwd), words);
  if (hits.length === 0) return 0;
  log("write-guard: the staged change carries provenance:");
  for (const h of hits) log(`  ${h.path} line ${h.line}: ${show(h)}`);
  return 1;
}

function stagedComments(cwd) {
  const gitDir = tryGit(["rev-parse", "--git-dir"], cwd);
  if (gitDir && existsSync(resolve(cwd, gitDir, "MERGE_HEAD"))) return [];
  return commentGroups(git(["diff", "--cached", "-U0", "--no-color", "--no-ext-diff"], cwd));
}

function explain(problems, log) {
  for (const p of problems) {
    log(`  ${p.match ? `line ${p.line}: ${show(p)}` : p.what}`);
    for (const c of p.comments ?? []) log(`    - ${c.path}:${c.line} ${c.text.slice(0, 60)}`);
  }
  if (problems.some((p) => p.rule === "intent")) {
    log('  Add "Comment intent:" with one "- path:line: why it is needed" per comment, or drop the comment.');
  }
}

function modeCommitMsg(file, cwd, log) {
  const words = wordsOrFail(cwd, log);
  if (!words) return 1;
  const problems = checkMessage(readFileSync(file, "utf8"), { words, comments: stagedComments(cwd) });
  if (problems.length === 0) return 0;
  log("write-guard: the commit message is refused:");
  explain(problems, log);
  return 1;
}

function modeRange(range, cwd, log) {
  const words = wordsOrFail(cwd, log);
  if (!words) return 1;
  let failed = 0;
  for (const sha of git(["rev-list", "--reverse", range], cwd).split("\n").filter(Boolean)) {
    const message = git(["log", "-1", "--format=%B", sha], cwd);
    const parents = git(["rev-list", "--parents", "-n", "1", sha], cwd).trim().split(" ").length - 1;
    // Body and intent apply from the commit that brought this guard in; older
    // history is left as it was written.
    const enforced = parents === 1 && tryGit(["cat-file", "-e", `${sha}:scripts/write-guard.mjs`], cwd) !== null;
    const problems = enforced
      ? checkMessage(message, { words, comments: commentGroups(git(["diff", "-U0", "--no-color", `${sha}^`, sha], cwd)) })
      : findHits(message, words).map((h) => ({ ...h, what: "message" }));
    const diffWords = parents === 1 ? diffHits(git(["diff", "-U0", "--no-color", `${sha}^`, sha], cwd), words) : [];
    if (problems.length === 0 && diffWords.length === 0) continue;
    failed++;
    log(`write-guard: ${sha.slice(0, 10)}:`);
    explain(problems, log);
    for (const h of diffWords) log(`  ${h.path} line ${h.line}: ${show(h)}`);
  }
  return failed ? 1 : 0;
}

function modeTree(cwd, log) {
  const words = wordsOrFail(cwd, log);
  if (!words) return 1;
  let failed = 0;
  for (const path of git(["ls-files"], cwd).split("\n").filter(Boolean)) {
    if (exempt(path) || !existsSync(join(cwd, path))) continue;
    const buf = readFileSync(join(cwd, path));
    if (buf.includes(0)) continue;
    const hits = findHits(buf.toString("utf8"), words);
    for (const h of hits) log(`  ${path} line ${h.line}: ${show(h)}`);
    failed += hits.length;
  }
  return failed ? 1 : 0;
}

function main(argv) {
  const log = (s) => process.stderr.write(s + "\n");
  const cwd = process.cwd();
  const [mode, arg] = argv;
  switch (mode) {
    case "tool":
      return modeTool(readFileSync(0, "utf8"), log);
    case "staged":
      return modeStaged(cwd, log);
    case "commit-msg":
      return arg ? modeCommitMsg(arg, cwd, log) : 3;
    case "range":
      return arg ? modeRange(arg, cwd, log) : 3;
    case "tree":
      return modeTree(tryGit(["rev-parse", "--show-toplevel"], cwd) ?? cwd, log);
    case "require-list":
      return wordsOrFail(cwd, log) ? 0 : 1;
    default:
      log("usage: write-guard.mjs tool|staged|commit-msg <file>|range <A..B>|tree|require-list");
      return 3;
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
