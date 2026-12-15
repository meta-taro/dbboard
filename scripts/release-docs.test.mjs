import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import {
  changelogSection,
  checkWorkingTree,
  downloadLinkProblems,
  imagePaths,
  installerNameProblems,
  previousTag,
  releaseDocProblems,
  untouchedDocs,
} from "./release-docs.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

test("an installer named for an older version, or by an old prefix, is caught", () => {
  const old = "(Get-FileHash .\\dbboard-desktop_0.17.0_x64-setup.exe).Hash";
  assert.equal(installerNameProblems(old, "0.30.0").length, 1);
  assert.match(installerNameProblems(old, "0.30.0")[0], /dbboard_<version>/);
  assert.equal(installerNameProblems("dbboard_0.29.0_universal.dmg", "0.30.0").length, 1);
});

test("an installer named for this version, or by placeholder, passes", () => {
  assert.deepEqual(installerNameProblems("dbboard_0.30.0_arm64-setup.exe", "0.30.0"), []);
  assert.deepEqual(installerNameProblems("dbboard_<version>_x64-setup.exe", "0.30.0"), []);
  assert.deepEqual(installerNameProblems("dbboard_&lt;version&gt;_x64-setup.exe", "0.30.0"), []);
  // The MCP binaries carry no version in their names.
  assert.deepEqual(installerNameProblems("dbboard-mcp-windows-x86_64.exe", "0.30.0"), []);
});

test("download links go to the latest release, the list, or this one", () => {
  const ok = [
    "https://github.com/meta-taro/dbboard/releases/latest",
    "https://github.com/meta-taro/dbboard/releases",
    "https://github.com/meta-taro/dbboard/releases/tag/v0.30.0",
    "https://github.com/meta-taro/dbboard/releases/download/v0.30.0/SHA256SUMS.txt",
  ].join("\n");
  assert.deepEqual(downloadLinkProblems(ok, "0.30.0"), []);
  const old = "[get it](https://github.com/meta-taro/dbboard/releases/tag/v0.22.2)";
  assert.equal(downloadLinkProblems(old, "0.30.0").length, 1);
});

test("images are found relative to the document, and the site's own URLs map into site/", () => {
  const readme = "![a](docs/screenshots/a.png)\n<img src=\"assets/logo.png\">";
  assert.deepEqual(imagePaths(readme, "README.md"), ["docs/screenshots/a.png", "assets/logo.png"]);
  const ja =
    '<img src="../screenshots/q.png"><meta content="https://meta-taro.github.io/dbboard/screenshots/q.png">' +
    '<img src="https://example.test/x.png">';
  assert.deepEqual(imagePaths(ja, "site/ja/index.html"), ["site/screenshots/q.png"]);
});

const changelog = [
  "# Changelog",
  "",
  "## [Unreleased]",
  "",
  "## [0.30.0] — 2026-12-15 — Headline",
  "",
  "### Added",
  "",
  "- a thing",
  "",
  "## [0.29.0] — 2026-12-14 — Earlier",
  "",
  "### Fixed",
  "",
  "- a bug",
  "",
].join("\n");

test("the section is the version's own once cut, and Unreleased before", () => {
  assert.match(changelogSection(changelog, "0.30.0"), /a thing/);
  assert.doesNotMatch(changelogSection(changelog, "0.30.0"), /a bug/);
  const uncut = changelog.replace("## [Unreleased]\n\n## [0.30.0] — 2026-12-15 — Headline", "## [Unreleased] — Headline");
  assert.match(changelogSection(uncut, "0.30.0"), /a thing/);
});

test("a release that adds something has to touch the README and both pages", () => {
  const section = changelogSection(changelog, "0.30.0");
  assert.deepEqual(untouchedDocs(section, ["README.md", "site/index.html"]), ["site/ja/index.html"]);
  assert.deepEqual(untouchedDocs(section, ["README.md", "site/index.html", "site/ja/index.html"]), []);
});

test("a fix-only release, or one that says why, does not", () => {
  assert.deepEqual(untouchedDocs(changelogSection(changelog, "0.29.0"), []), []);
  const said = "### Added\n\n- an MCP verb\n\n<!-- docs-unchanged: agents only, listed in llms.txt -->\n";
  assert.deepEqual(untouchedDocs(said, []), []);
  assert.equal(untouchedDocs("### Added\n\n- x\n<!-- docs-unchanged: -->", []).length, 3);
});

test("the previous tag is the newest one below the version", () => {
  const tags = ["v0.9.0", "v0.29.0", "v0.30.0", "v0.28.1", "not-a-tag", "v0.3.0"];
  assert.equal(previousTag(tags, "0.30.0"), "v0.29.0");
  assert.equal(previousTag(tags, "0.31.0"), "v0.30.0");
  assert.equal(previousTag(tags, "0.29.0"), "v0.28.1");
  assert.equal(previousTag(["v0.1.0"], "0.1.0"), null);
});

test("problems name the file they are in", () => {
  const docs = {
    "README.md": "![x](docs/screenshots/gone.png)",
    "site/index.html": "dbboard_0.1.0_x64-setup.exe",
    "site/ja/index.html": "",
  };
  const problems = releaseDocProblems({
    version: "0.30.0",
    read: (p) => docs[p],
    exists: () => false,
    changelog,
    changed: ["README.md"],
  });
  assert.ok(problems.some((p) => p.startsWith("README.md: shows docs/screenshots/gone.png")));
  assert.ok(problems.some((p) => p.startsWith("site/index.html: dbboard_0.1.0")));
  assert.ok(problems.some((p) => p.startsWith("site/ja/index.html: not changed")));
});

test("the documents in this repository pass for the version they describe", () => {
  // The working tree's own README and page, checked without the git half
  // (a shallow CI checkout has no tags to compare with).
  const problems = checkWorkingTree(root, readWorkspaceVersion(), () => {}).filter(
    (p) => !/not changed since the previous release/.test(p),
  );
  assert.deepEqual(problems, []);
});

function readWorkspaceVersion() {
  const toml = readFileSync(join(root, "Cargo.toml"), "utf8");
  return /^\[workspace\.package\][\s\S]*?^version = "([^"]+)"/m.exec(toml)[1];
}
