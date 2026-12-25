// The download page, checked against the page's own rules.
//
//   node --test site/page.test.mjs
//
// Screenshots are the part of this page most likely to break silently. A broken
// `<img>` is invisible in a diff and invisible in review — it only shows up as a
// blank rectangle to the visitor the page was written for. Worse, the page pins
// `img-src 'self'` in its CSP (ADR-0047), so an image pointed at a CDN does not
// degrade into a slow image, it renders as nothing at all, with the reason only
// in a console the visitor will never open.
//
// So: every image the page asks for must exist next to it, and must be asked
// for in a way the page's own CSP allows.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const html = readFileSync(join(HERE, "index.html"), "utf8");

/** Every `<img>` on the page, as `{ src, alt }`. */
function images() {
  return [...html.matchAll(/<img\b[^>]*>/gi)].map((match) => {
    const tag = match[0];
    const attr = (name) => tag.match(new RegExp(`${name}="([^"]*)"`, "i"))?.[1];
    return { tag, src: attr("src"), alt: attr("alt") };
  });
}

test("every image the page loads exists next to it", () => {
  for (const { src } of images()) {
    assert.ok(src, "an <img> has no src at all");
    assert.ok(
      existsSync(join(HERE, src)),
      `${src} is referenced but not present in site/, so it ships as a blank box`,
    );
  }
});

test("every image is loaded from this origin", () => {
  // `img-src 'self'` means an absolute URL is not a slower image, it is no
  // image. Catching it here rather than in a browser console.
  for (const { src } of images()) {
    assert.doesNotMatch(
      src,
      /^(https?:)?\/\//i,
      `${src} is off-origin and the page's own CSP blocks it`,
    );
  }
});

test("every image says what it shows", () => {
  for (const { src, alt } of images()) {
    assert.ok(alt !== undefined, `${src} has no alt attribute`);
    assert.ok(
      alt.trim().length > 0,
      `${src} has an empty alt; it carries meaning here, so it is not decorative`,
    );
  }
});

test("the page shows the app before asking anyone to install it", () => {
  // The reason this section exists: until it did, the only way to find out what
  // dbboard looks like was to download an unsigned binary and run it. Two shots
  // is the floor -- one window could be a mockup, a second showing a different
  // view is the app.
  const shots = images().filter(({ src }) => src.startsWith("screenshots/"));
  assert.ok(
    shots.length >= 2,
    `only ${shots.length} screenshot(s); the page goes back to asking for a download sight-unseen`,
  );
});

test("the page says the binaries are unsigned, and does not call it pending", () => {
  // This paragraph is the whole of what ADR-0106 promises a downloader: the
  // warning they are about to click through is expected, and it is a decision
  // rather than an oversight. Both halves matter. Dropping the disclosure
  // leaves them guessing whether the file is tampered with; calling signing
  // "planned" or a "follow-up" tells them to wait for a build that is not
  // coming, which is the dishonesty the ADR exists to avoid.
  assert.match(
    html,
    /not code-signed/i,
    "the page no longer tells a downloader the binaries are unsigned",
  );
  for (const claim of [/\byet\b/i, /planned/i, /tracked follow-up/i, /coming soon/i]) {
    const paragraph = html.match(/<h2>Before you run it<\/h2>[\s\S]*?<\/p>/i)?.[0] ?? "";
    assert.doesNotMatch(
      paragraph,
      claim,
      `the "Before you run it" note still describes signing as pending (${claim}); ADR-0106 decided against it`,
    );
  }
});

// --- Previous versions (ADR-0155) -------------------------------------------

// The archive starts hidden and is revealed by `renderArchive` only when it has
// rows. Shipping it visible would show an empty table to anyone whose API call
// is rate-limited — an empty "Previous versions" reads as "there are none",
// which is the opposite of true and exactly the wrong thing to tell someone
// trying to roll back.
test("the previous-versions section is hidden until it has rows", () => {
  const section = html.match(/<section id="archive"[^>]*>/i);
  assert.ok(section, "the archive section must exist");
  assert.match(section[0], /\bhidden\b/, "it must ship hidden");
});

// The script fills these two by id. A rename on either side is silent: the
// table simply never appears, and nothing fails.
test("the ids the script fills are the ids the page has", () => {
  const app = readFileSync(join(HERE, "app.js"), "utf8");
  for (const id of ["archive", "archive-rows"]) {
    assert.ok(
      html.includes(`id="${id}"`),
      `index.html is missing id="${id}", which app.js fills`,
    );
    assert.ok(
      app.includes(`"${id}"`),
      `app.js no longer references ${id}; the markup is then dead`,
    );
  }
});

// The reason the archive exists is the rollback, and a rollback raises one
// question immediately: what happens to my connections? The answer has to be on
// the page, next to the download, not only in a changelog.
test("the page says what a rollback does to the connections file", () => {
  assert.match(
    html,
    /connections\.pre-&lt;version&gt;\.toml/,
    "the page must name the snapshot file a rollback falls back on",
  );
  assert.match(
    html,
    /OS keychain/i,
    "the page must say credentials are not in the file",
  );
});

// --- The Japanese page (ADR pending; skeleton adopted 2026-09-22) ----------
//
// A second page drifts. This repository has already paid for that once — the
// MCP surface said "nine tools" on one page and "twenty-one" on another for
// three releases. These tests do not check the prose (a translation is
// allowed to read differently); they check the things that must not diverge:
// the structure, the images, and the hooks `app.js` fills.

const ja = readFileSync(join(HERE, "ja", "index.html"), "utf8");

test("the Japanese page exists and says it is Japanese", () => {
  assert.match(ja, /<html lang="ja">/);
});

test("both pages point at each other, and English is the default", () => {
  for (const page of [html, ja]) {
    assert.match(page, /hreflang="en" href="https:\/\/meta-taro\.github\.io\/dbboard\/"/);
    assert.match(page, /hreflang="ja" href="https:\/\/meta-taro\.github\.io\/dbboard\/ja\/"/);
    // Without x-default a crawler guesses which page to show a reader whose
    // language it does not recognise. The source text is English.
    assert.match(page, /hreflang="x-default"/);
  }
});

test("each page is the canonical version of itself", () => {
  assert.match(html, /<link rel="canonical" href="https:\/\/meta-taro\.github\.io\/dbboard\/">/);
  assert.match(ja, /<link rel="canonical" href="https:\/\/meta-taro\.github\.io\/dbboard\/ja\/">/);
});

test("the two pages carry the same sections", () => {
  const sections = (page) => (page.match(/<h2[^>]*>/g) ?? []).length;
  assert.equal(
    sections(ja),
    sections(html),
    "one page has gained or lost a section the other does not have",
  );
});

test("the Japanese page shows the same screenshots, reached from one level down", () => {
  const shots = (page) => [...page.matchAll(/src="(?:\.\.\/)?(screenshots\/[^"]+)"/g)].map((m) => m[1]);
  assert.deepEqual(shots(ja), shots(html), "the two pages show different screenshots");
  for (const src of ja.match(/(?:href|src)="([^"]+)"/g) ?? []) {
    const url = src.replace(/^(?:href|src)="/, "").replace(/"$/, "");
    if (/^(https?:|#|mailto:|data:|\.\.\/)/.test(url)) continue;
    assert.fail(`ja/index.html points at ${url}, which does not resolve from one level down`);
  }
});

test("the script's hooks exist on both pages", () => {
  // `app.js` is shared. An id renamed on one page only means that page goes
  // quiet — no error, just a missing download button.
  for (const id of ["status", "cards", "version", "archive", "archive-rows"]) {
    assert.ok(html.includes(`id="${id}"`), `index.html lost id="${id}"`);
    assert.ok(ja.includes(`id="${id}"`), `ja/index.html lost id="${id}"`);
  }
});

test("neither page hard-codes a version number", () => {
  // The skeleton's rule, and the reason for it: a version written into the
  // page is wrong the day after it is written. `#version` is filled from the
  // Releases API, which is why that one is allowed.
  for (const [name, page] of [["index.html", html], ["ja/index.html", ja]]) {
    const body = page.slice(page.indexOf("<body>"));
    const hits = [...body.matchAll(/\b\d+\.\d+\.\d+\b/g)].map((m) => m[0]);
    // The checksum example names a file, which carries a version by nature.
    const outsideTheExample = hits.filter((v) => !body.includes(`dbboard-desktop_${v}_x64-setup.exe`));
    assert.deepEqual(outsideTheExample, [], `${name} prints ${outsideTheExample.join(", ")}`);
  }
});

test("the two pages share one stylesheet, byte for byte", () => {
  // They each carry their own inline <style>, and a rule added to one only is
  // invisible until someone looks at the other page — which is how the
  // sshboard card shipped unstyled on the Japanese side for a few minutes.
  // If these ever need to differ, they need to stop being copies first.
  const block = (page) => page.match(/<style>[\s\S]*?<\/style>/)?.[0];
  assert.ok(block(html), "index.html has no <style> block");
  assert.equal(block(ja), block(html), "the two <style> blocks have drifted apart");
});

// -- What a search engine or an AI answer engine reads (ADR-0171) -----------
//
// Both pages carry structured data, a sentence that says what dbboard is in
// so many words, a FAQ, and the roadmap. The FAQ is written twice, once for
// people and once as FAQPage JSON-LD, and a structured answer nobody can see
// on the page is what search engines penalise, so the two are held equal.

const PAGES = {
  en: html,
  ja: readFileSync(join(HERE, "ja", "index.html"), "utf8"),
};

/** Every JSON-LD block on a page, parsed. */
function jsonLd(page) {
  return [
    ...page.matchAll(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/g),
  ].map((m) => JSON.parse(m[1]));
}

/** The visible FAQ questions, in page order. */
function visibleQuestions(page) {
  const section = page.match(/<section id="faq">([\s\S]*?)<\/section>/)?.[1] ?? "";
  return [...section.matchAll(/<h3>([\s\S]*?)<\/h3>/g)].map((m) =>
    m[1].replace(/<[^>]+>/g, "").replace(/\s+/g, " ").trim(),
  );
}

for (const [lang, page] of Object.entries(PAGES)) {
  test(`${lang}: it describes itself as a free desktop application`, () => {
    const app = jsonLd(page).find((d) => d["@type"] === "SoftwareApplication");
    assert.ok(app, "no SoftwareApplication JSON-LD");
    assert.equal(app.name, "dbboard");
    assert.match(app.operatingSystem, /Windows/);
    assert.match(app.operatingSystem, /macOS/);
    assert.equal(app.offers?.price, "0");
    assert.match(app.license, /MIT/);
  });

  test(`${lang}: the FAQ in the markup is the FAQ on the page`, () => {
    const faq = jsonLd(page).find((d) => d["@type"] === "FAQPage");
    assert.ok(faq, "no FAQPage JSON-LD");
    const marked = faq.mainEntity.map((q) => q.name);
    const shown = visibleQuestions(page);
    assert.ok(shown.length >= 4, `only ${shown.length} visible questions`);
    assert.deepEqual(marked, shown);
    for (const q of faq.mainEntity) assert.ok(q.acceptedAnswer?.text?.length > 20, q.name);
  });

  test(`${lang}: one paragraph says what dbboard is`, () => {
    const what = page.match(/<p class="what">([\s\S]*?)<\/p>/)?.[1];
    assert.ok(what, "no definition paragraph");
    assert.match(what, /dbboard/);
  });

  test(`${lang}: the roadmap is on the page and names no version`, () => {
    const section = page.match(/<section id="roadmap">([\s\S]*?)<\/section>/)?.[1];
    assert.ok(section, "no roadmap section");
    assert.match(section, /docs\/roadmap\.md/);
    // A version number in the body is wrong the day after it is written.
    assert.doesNotMatch(section, /\bv?\d+\.\d+(\.\d+)?\b/);
  });
}

// Accessibility (WCAG 2.2 AA). The stylesheet is shared byte for byte by both
// pages (above), so checking the English page checks both.

/** The page's palette: the light `:root`, and the one the dark media query sets. */
function palettes() {
  const style = html.match(/<style>([\s\S]*?)<\/style>/)[1];
  const vars = (block) =>
    Object.fromEntries([...block.matchAll(/--([\w-]+):\s*(#[0-9a-f]{6})/gi)].map((m) => [m[1], m[2]]));
  const light = style.match(/:root\s*\{([^}]*)\}/)[1];
  const dark = style.match(/prefers-color-scheme:\s*dark\)\s*\{\s*:root\s*\{([^}]*)\}/)[1];
  return { light: vars(light), dark: vars(dark) };
}

function contrast(a, b) {
  const lum = (hex) => {
    const n = parseInt(hex.slice(1), 16);
    const lin = (c) => {
      const s = c / 255;
      return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    };
    return 0.2126 * lin((n >> 16) & 255) + 0.7152 * lin((n >> 8) & 255) + 0.0722 * lin(n & 255);
  };
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

test("every colour of text reaches 4.5:1 on every ground, in both themes", () => {
  const short = [];
  for (const [theme, p] of Object.entries(palettes())) {
    for (const text of ["fg", "muted", "accent"]) {
      for (const ground of ["bg", "card", "code-bg", "warn-bg"]) {
        const r = contrast(p[text], p[ground]);
        if (r < 4.5) short.push(`${theme}: --${text} on --${ground} is ${r.toFixed(2)}:1`);
      }
    }
    const button = contrast(p["accent-fg"], p.accent);
    if (button < 4.5) short.push(`${theme}: a button's text is ${button.toFixed(2)}:1`);
  }
  assert.deepEqual(short, []);
});

test("keyboard focus is always visible", () => {
  assert.match(html, /:focus-visible\s*\{[^}]*outline:\s*\d+px solid/);
});

test("the reduced-motion setting stops movement", () => {
  assert.match(html, /@media \(prefers-reduced-motion: reduce\)/);
});

// --- Analytics (ADR-0195) ---------------------------------------------------
//
// Measurement is one property across every page, so a page that carries a
// different id, or none, is a page whose visits are silently missing. The
// CSP is the other half: a gtag tag the policy blocks loads nothing and says
// so only in a console. And a page that measures says so.

const analytics = readFileSync(join(HERE, "analytics.js"), "utf8");
const MEASUREMENT_ID = analytics.match(/MEASUREMENT_ID = '([^']+)'/)?.[1];

function csp(page) {
  return page.match(/http-equiv="Content-Security-Policy" content="([^"]+)"/)?.[1] ?? "";
}

test("the bootstrap names one measurement id, and both pages load it deferred", () => {
  assert.match(MEASUREMENT_ID ?? "", /^G-[A-Z0-9]+$/);
  assert.ok(
    analytics.includes("https://www.googletagmanager.com/gtag/js?id=${MEASUREMENT_ID}"),
    "analytics.js does not fetch gtag.js for its own id",
  );
  // Fetched from <head>, gtag.js cost the mobile score 21 points.
  assert.match(analytics, /addEventListener\('load', loadLibrary/, "gtag.js must wait for the page to load");
  for (const [name, page, src] of [["index.html", html, "analytics.js"], ["ja/index.html", ja, "../analytics.js"]]) {
    assert.ok(page.includes(`<script defer src="${src}"></script>`), `${name} does not load ${src} deferred`);
    assert.ok(!page.includes("googletagmanager.com/gtag/js"), `${name} fetches gtag.js itself, ahead of the page`);
  }
});

test("the analytics scripts come after the CSP, which lets them run", () => {
  for (const [name, page] of [["index.html", html], ["ja/index.html", ja]]) {
    const policy = csp(page);
    assert.match(policy, /script-src 'self' https:\/\/www\.googletagmanager\.com;/, `${name}: script-src`);
    assert.match(policy, /connect-src [^;]*https:\/\/\*\.google-analytics\.com/, `${name}: connect-src`);
    const scriptSrc = policy.split(";").find((d) => d.trim().startsWith("script-src")) ?? "";
    assert.doesNotMatch(scriptSrc, /'unsafe-inline'/, `${name}: inline script must stay refused`);
    // A meta CSP governs only what is parsed after it.
    assert.ok(
      page.indexOf("Content-Security-Policy") < page.indexOf("analytics.js\"></script>"),
      `${name} loads the analytics bootstrap before the policy that is meant to cover it`,
    );
  }
});

test("both pages prove ownership to Search Console with the same token", () => {
  const token = (page) => page.match(/<meta name="google-site-verification" content="([^"]+)"/)?.[1];
  assert.ok(token(html), "index.html has no Search Console token");
  assert.equal(token(ja), token(html));
});

test("both pages say they measure, and how to stop it", () => {
  for (const [name, page] of [["index.html", html], ["ja/index.html", ja]]) {
    const note = page.match(/<p id="analytics-note"[^>]*>([\s\S]*?)<\/p>/)?.[1] ?? "";
    assert.match(note, /Google/, `${name} does not name the analytics it uses`);
    assert.match(note, /Cookie|cookies/, `${name} does not mention cookies`);
    assert.ok(note.includes("https://tools.google.com/dlpage/gaoptout"), `${name} gives no way to opt out`);
  }
});

test("the sitemap lists both language versions", () => {
  const sitemap = readFileSync(join(HERE, "sitemap.xml"), "utf8");
  for (const url of ["https://meta-taro.github.io/dbboard/", "https://meta-taro.github.io/dbboard/ja/"]) {
    assert.ok(sitemap.includes(`<loc>${url}</loc>`), `${url} is missing from sitemap.xml`);
  }
});

// --- One name, said the same way everywhere ---------------------------------
//
// A search engine and an AI agent each read a different surface — the title,
// the card, the structured data, llms.txt, the README — and a product that
// describes itself five ways is five weaker matches for one question. These
// phrases are the one line; every surface carries it.

const ROOT = join(HERE, "..");
const ONE_LINE = {
  en: "free, open-source desktop database client for Windows and macOS",
  ja: "Windows・macOS 用の無料・オープンソースのデスクトップ用データベースクライアント",
};
const LANG_PAGES = [
  ["index.html", html, "en", "https://meta-taro.github.io/dbboard/"],
  ["ja/index.html", ja, "ja", "https://meta-taro.github.io/dbboard/ja/"],
];

function meta(page, attr, name) {
  const m = page.match(new RegExp(`<meta ${attr}="${name.replace(/[.:]/g, "\\$&")}" content="([^"]*)"`));
  return m?.[1];
}
const unescape = (s) => s?.replaceAll("&amp;", "&").replaceAll("&quot;", '"');

test("every surface of each page carries the one line", () => {
  for (const [name, page, lang] of LANG_PAGES) {
    const line = ONE_LINE[lang];
    const title = page.match(/<title>([^<]*)<\/title>/)?.[1];
    for (const [what, text] of [
      ["title", title],
      ["description", meta(page, "name", "description")],
      ["og:title", meta(page, "property", "og:title")],
      ["og:description", meta(page, "property", "og:description")],
      ["twitter:title", meta(page, "name", "twitter:title")],
      ["twitter:description", meta(page, "name", "twitter:description")],
    ]) {
      assert.ok(unescape(text)?.includes(line), `${name} ${what} does not say "${line}"`);
    }
    assert.equal(meta(page, "property", "og:title"), title, `${name}: og:title differs from the title`);
    assert.equal(meta(page, "name", "twitter:title"), title, `${name}: twitter:title differs from the title`);
    const desc = meta(page, "name", "description");
    assert.equal(meta(page, "property", "og:description"), desc, `${name}: og:description differs`);
    assert.equal(meta(page, "name", "twitter:description"), desc, `${name}: twitter:description differs`);
    for (const node of jsonLd(page).filter((n) => n["@type"] !== "FAQPage")) {
      assert.equal(node.description, unescape(desc), `${name}: the ${node["@type"]} description differs`);
    }
  }
  for (const file of ["README.md", "site/llms.txt", "apps/desktop/package.json"]) {
    const text = readFileSync(join(ROOT, file), "utf8").replace(/\s*\n[>\s]*/g, " ");
    assert.ok(text.includes(ONE_LINE.en), `${file} does not say "${ONE_LINE.en}"`);
  }
});

test("the English description is a sentence about what it does, not the title again", () => {
  for (const [name, page] of LANG_PAGES) {
    const desc = unescape(meta(page, "name", "description"));
    const title = page.match(/<title>([^<]*)<\/title>/)?.[1];
    assert.notEqual(desc, title, `${name}: the description repeats the title`);
    assert.ok(desc.length >= 70, `${name}: the description is ${desc.length} characters`);
  }
});

test("each page names itself as canonical, og:url and in its structured data", () => {
  for (const [name, page, , url] of LANG_PAGES) {
    assert.ok(page.includes(`<link rel="canonical" href="${url}">`), `${name}: canonical`);
    assert.equal(meta(page, "property", "og:url"), url, `${name}: og:url differs from canonical`);
    const website = jsonLd(page).find((n) => n["@type"] === "WebSite");
    assert.equal(website?.url, url, `${name}: WebSite url`);
  }
});

test("the structured data parses, and holds a WebSite, a free application and the FAQ", () => {
  for (const [name, page] of LANG_PAGES) {
    const types = jsonLd(page).map((n) => n["@type"]);
    assert.deepEqual(types.sort(), ["FAQPage", "SoftwareApplication", "WebSite"], name);
    const app = jsonLd(page).find((n) => n["@type"] === "SoftwareApplication");
    assert.equal(app.offers?.price, "0", `${name}: the application is not offered free`);
  }
});

test("each page lets crawlers index it and show its large preview", () => {
  // A project site on github.io cannot place the robots.txt crawlers read,
  // so the page says it for itself.
  for (const [name, page] of LANG_PAGES) {
    assert.equal(meta(page, "name", "robots"), "index,follow,max-image-preview:large", name);
  }
});

test("each page points at the sitemap and at llms.txt", () => {
  for (const [name, page] of LANG_PAGES) {
    assert.ok(page.includes('<link rel="sitemap" type="application/xml" href="https://meta-taro.github.io/dbboard/sitemap.xml">'), `${name}: sitemap link`);
    assert.ok(page.includes('href="https://meta-taro.github.io/dbboard/llms.txt"'), `${name}: llms.txt link`);
  }
});

test("the sitemap's language alternates match the pages' own hreflang links", () => {
  const sitemap = readFileSync(join(HERE, "sitemap.xml"), "utf8");
  for (const [name, page] of LANG_PAGES) {
    for (const [, lang, href] of page.matchAll(/<link rel="alternate" hreflang="([^"]+)" href="([^"]+)">/g)) {
      assert.ok(
        sitemap.includes(`<xhtml:link rel="alternate" hreflang="${lang}" href="${href}"/>`),
        `${name} declares ${lang} → ${href}, which the sitemap does not`,
      );
    }
  }
});

// --- What axe found, held in place (docs/a11y/) ------------------------------
//
// axe itself needs a browser, and this suite runs without one; these are the
// checks it failed on 2026-12-24, written so they cannot come back unseen.

test("a skip link comes first and lands on the one main landmark", () => {
  for (const [name, page] of LANG_PAGES) {
    const body = page.slice(page.indexOf("<body>"));
    const firstLink = body.match(/<a\b[^>]*>/)?.[0] ?? "";
    assert.match(firstLink, /class="skip" href="#main"/, `${name}: the first link is not the skip link`);
    assert.equal((page.match(/<main\b/g) ?? []).length, 1, `${name}: one <main>`);
    assert.ok(page.includes('<main id="main">'), `${name}: the skip link has nowhere to land`);
  }
});

test("a code block that scrolls sideways can be reached by keyboard", () => {
  for (const [name, page] of LANG_PAGES) {
    for (const tag of page.match(/<pre\b[^>]*>/g) ?? []) {
      assert.match(tag, /tabindex="0"/, `${name}: ${tag} cannot be scrolled from the keyboard`);
    }
  }
});

test("no link in running text is told apart by colour alone", () => {
  for (const [name, page] of LANG_PAGES) {
    assert.ok(!/\.pair h3 a \{ text-decoration: none; \}/.test(page), `${name}: the heading link lost its underline`);
  }
});

test("each language has its own preview card, and the card ships", () => {
  const cards = new Set();
  for (const [name, page, lang] of LANG_PAGES) {
    const url = meta(page, "property", "og:image");
    assert.equal(url, `https://meta-taro.github.io/dbboard/og-${lang}.png`, `${name}: og:image`);
    assert.equal(meta(page, "name", "twitter:image"), url, `${name}: twitter:image differs`);
    assert.ok(existsSync(join(HERE, `og-${lang}.png`)), `${name}: og-${lang}.png is missing`);
    assert.ok((meta(page, "property", "og:image:alt") ?? "").length > 20, `${name}: the card has no alt`);
    cards.add(url);
  }
  assert.equal(cards.size, LANG_PAGES.length, "two pages share one card");
});
