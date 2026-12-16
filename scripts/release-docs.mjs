// Whether the README and the download page have caught up with the version
// about to ship (ADR-0184).
//
// Both are read by people deciding whether to install, and both drifted
// without anyone noticing: the page's checksum example named an installer
// from v0.17.0, with a file-name prefix no release had used since, thirteen
// releases after it stopped being true. Remembering to look did not work, so
// the release refuses to go out until this passes. `release-cut.mjs` runs it
// before it edits anything, and `release.yml` runs it again before publish.
//
// What it can check, it checks:
//
//   - an installer named with a version names this one (or `<version>`), in
//     the shape the release workflow actually produces;
//   - a download link goes to the latest release, the release list, or this
//     version's own release;
//   - every image the README and the page show exists;
//   - a version whose changelog adds or changes something touched the README
//     and both language versions of the page since the previous tag. A
//     release that truly changes nothing a reader sees says so in its
//     section with `<!-- docs-unchanged: why -->`.
//
// What it cannot check — whether a screenshot still shows the current
// screens — it reports: each screenshot with the release it was last taken
// in, so the person cutting the release looks at a list rather than
// remembering to.
//
//   node scripts/release-docs.mjs            # the version in Cargo.toml
//   node scripts/release-docs.mjs 0.31.0     # or say which
//
// See scripts/release-docs.test.mjs.

import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, posix } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

/** The documents a reader sees before installing. */
export const DOCS = ["README.md", "site/index.html", "site/ja/index.html"];

const SITE_URL = "https://meta-taro.github.io/dbboard/";
const RELEASES = "github.com/meta-taro/dbboard/releases";

/**
 * Installer file names with a version in them. `release.yml` publishes
 * `dbboard_<version>_<arch>-setup.exe` and `dbboard_<version>_universal.dmg`;
 * anything else in that shape is a name from an older release.
 */
export function installerNameProblems(text, version) {
  const problems = [];
  const shape = /\b(dbboard[\w-]*?)_((?:\d+\.){2}\d+|<version>|&lt;version&gt;)_([\w-]+)\.(exe|dmg)\b/g;
  for (const m of text.matchAll(shape)) {
    const [name, prefix, named] = m;
    if (prefix !== "dbboard") {
      problems.push(`${name}: release assets are named dbboard_<version>_…, not ${prefix}_…`);
    } else if (/^\d/.test(named) && named !== version) {
      problems.push(`${name}: names v${named}, but this is v${version} (write <version> instead)`);
    }
  }
  return problems;
}

/** Download links that lead somewhere other than what is being released. */
export function downloadLinkProblems(text, version) {
  const problems = [];
  const link = new RegExp(`${RELEASES.replace(/[.]/g, "\\.")}(/[^\\s)"'<>\`]*)?`, "g");
  for (const m of text.matchAll(link)) {
    const rest = (m[1] ?? "").replace(/\/$/, "");
    const ok =
      rest === "" ||
      rest === "/latest" ||
      rest.startsWith("/latest/download/") ||
      rest === `/tag/v${version}` ||
      rest.startsWith(`/download/v${version}/`);
    if (!ok) problems.push(`${m[0]}: links a specific older release; use /releases/latest`);
  }
  return problems;
}

/**
 * Images a document shows, as paths from the repository root. Absolute URLs
 * on the download page's own site are mapped back into `site/`; any other
 * absolute URL is not ours to check.
 */
export function imagePaths(text, file) {
  const refs = [
    ...[...text.matchAll(/!\[[^\]]*\]\(([^)\s]+)\)/g)].map((m) => m[1]),
    ...[...text.matchAll(/\b(?:src|href|content)="([^"]+\.(?:png|jpe?g|gif|webp|svg))"/g)].map(
      (m) => m[1],
    ),
  ];
  const out = new Set();
  for (const ref of refs) {
    if (ref.startsWith(SITE_URL)) out.add(posix.join("site", ref.slice(SITE_URL.length)));
    else if (!/^[a-z]+:/i.test(ref)) out.add(posix.normalize(posix.join(posix.dirname(file), ref)));
  }
  return [...out];
}

/** The changelog section for `version`, or `[Unreleased]` when it has not been cut yet. */
export function changelogSection(changelog, version) {
  const heading = new RegExp(
    `^## \\[(?:${version.replace(/\./g, "\\.")}|Unreleased)\\][^\\n]*$`,
    "gm",
  );
  for (const m of changelog.matchAll(heading)) {
    const rest = changelog.slice(m.index + m[0].length);
    const next = /^## \[/m.exec(rest);
    const body = rest.slice(0, next ? next.index : rest.length);
    if (body.trim() !== "") return body;
  }
  return "";
}

/**
 * Which of the reader-facing documents a release that adds or changes
 * something should have touched, and did not. `changed` is the list of files
 * changed since the previous release's tag.
 */
export function untouchedDocs(section, changed) {
  if (/<!--\s*docs-unchanged:\s*\S[^>]*-->/.test(section)) return [];
  if (!/^### (Added|Changed)\b/m.test(section)) return [];
  return DOCS.filter((d) => !changed.includes(d));
}

/** The newest `v*` tag below `version`, or null for the first release. */
export function previousTag(tags, version) {
  const parse = (v) => v.replace(/^v/, "").split(".").map(Number);
  const below = (a, b) => {
    for (let i = 0; i < 3; i++) if (a[i] !== b[i]) return a[i] < b[i];
    return false;
  };
  const target = parse(version);
  const older = tags
    .filter((t) => /^v\d+\.\d+\.\d+$/.test(t))
    .filter((t) => below(parse(t), target))
    .sort((a, b) => (below(parse(a), parse(b)) ? 1 : -1));
  return older[0] ?? null;
}

/**
 * Every problem with the documents for `version`, as lines to print. Empty
 * means the release may go out.
 */
export function releaseDocProblems({ version, read, exists, changelog, changed }) {
  const problems = [];
  for (const file of DOCS) {
    const text = read(file);
    for (const p of installerNameProblems(text, version)) problems.push(`${file}: ${p}`);
    for (const p of downloadLinkProblems(text, version)) problems.push(`${file}: ${p}`);
    for (const img of imagePaths(text, file)) {
      if (!exists(img)) problems.push(`${file}: shows ${img}, which does not exist`);
    }
  }
  if (changed !== null) {
    for (const d of untouchedDocs(changelogSection(changelog, version), changed)) {
      problems.push(
        `${d}: not changed since the previous release, though this one adds or changes something` +
          " (update it, or say why not with <!-- docs-unchanged: … --> in the changelog section)",
      );
    }
  }
  return problems;
}

/** Run the checks against the working tree. Returns the problems, and prints the screenshot ages. */
export function checkWorkingTree(root, version, log = console.log) {
  // stderr is dropped: `describe --contains` on a commit no tag holds yet
  // prints "fatal:" there, and that case is reported on its own line.
  const git = (...args) =>
    execFileSync("git", args, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  const read = (p) => readFileSync(join(root, p), "utf8");
  const tags = git("tag", "--list", "v*").split("\n").filter(Boolean);
  const prev = previousTag(tags, version);
  const changed = prev
    ? git("diff", "--name-only", prev).split("\n").filter(Boolean)
    : null;
  const problems = releaseDocProblems({
    version,
    read,
    exists: (p) => existsSync(join(root, p)),
    changelog: read("CHANGELOG.md"),
    changed,
  });

  const shots = new Set(DOCS.flatMap((d) => imagePaths(read(d), d)).filter((p) => /screenshots\//.test(p)));
  for (const shot of [...shots].sort()) {
    if (!existsSync(join(root, shot))) continue;
    const commit = git("log", "-1", "--format=%H", "--", shot);
    let since = "";
    try {
      since = git("describe", "--tags", "--contains", "--match", "v*", commit).replace(/[~^].*$/, "");
    } catch {
      since = "(not in a release yet)";
    }
    log(`[docs] ${shot} — last taken for ${since}`);
  }
  return problems;
}

const invokedDirectly =
  process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;

if (invokedDirectly) {
  const root = join(dirname(fileURLToPath(import.meta.url)), "..");
  const cargo = readFileSync(join(root, "Cargo.toml"), "utf8");
  const version =
    process.argv[2]?.replace(/^v/, "") ??
    /^\[workspace\.package\][\s\S]*?^version = "([^"]+)"/m.exec(cargo)?.[1];
  const problems = checkWorkingTree(root, version);
  if (problems.length > 0) {
    for (const p of problems) console.error(`[docs] ${p}`);
    console.error(`[docs] the README and the download page are not ready for v${version}`);
    process.exit(1);
  }
  console.log(`[docs] the README and the download page match v${version}`);
}
