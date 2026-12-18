import { describe, expect, it } from 'vitest';

// Contrast is decided by the tokens, not by each component: every colour of
// text the app draws is one of the text tokens below, on one of the grounds.
// Checking the pairs here holds the whole window to WCAG 2.2 AA in both
// themes, where a look at one screenshot would hold one screen to it once.
//
// Read through `import.meta.glob` for the same reason as scoped-classes:
// no Node types and no assumption about the working directory.

// Comments are dropped first: one of them names `--success:` in prose.
const tokens = (
  Object.values(
    import.meta.glob('./tokens.css', { query: '?raw', import: 'default', eager: true }),
  )[0] as string
).replace(/\/\*[\s\S]*?\*\//g, '');

/** The custom properties declared in the first block that follows `opener`. */
function block(opener: string): Record<string, string> {
  const at = tokens.indexOf(opener);
  if (at < 0) throw new Error(`tokens.css has no ${opener}`);
  const open = tokens.indexOf('{', at + opener.length - 1);
  // A media query wraps its `:root { … }`; take the inner block.
  const inner = opener.startsWith('@media') ? tokens.indexOf('{', open + 1) : open;
  const close = tokens.indexOf('}', inner);
  const out: Record<string, string> = {};
  for (const m of tokens.slice(inner + 1, close).matchAll(/--([\w-]+):\s*([^;]+);/g)) {
    out[m[1]] = m[2].trim();
  }
  return out;
}

const themes = {
  light: block(':root {'),
  dark: block('@media (prefers-color-scheme: dark)'),
  'chosen light': block(":root[data-theme='light']"),
  'chosen dark': block(":root[data-theme='dark']"),
};

type Rgba = [number, number, number, number];

function parse(value: string): Rgba {
  const hex = /^#([0-9a-f]{6})$/i.exec(value);
  if (hex) {
    const n = parseInt(hex[1], 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255, 1];
  }
  const rgba = /^rgba?\(([^)]+)\)$/.exec(value);
  if (rgba) {
    const [r, g, b, a = '1'] = rgba[1].split(',').map((s) => s.trim());
    return [Number(r), Number(g), Number(b), Number(a)];
  }
  throw new Error(`not a colour: ${value}`);
}

/** A translucent fill as it actually shows on the ground beneath it. */
function over(top: Rgba, ground: Rgba): Rgba {
  const a = top[3];
  return [0, 1, 2].map((i) => top[i] * a + ground[i] * (1 - a)).concat(1) as Rgba;
}

function luminance([r, g, b]: Rgba): number {
  const lin = (c: number) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

function ratio(a: Rgba, b: Rgba): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

const GROUNDS = ['bg-canvas', 'bg-surface', 'bg-surface-alt', 'bg-code'];
/** Every token the app writes text in. */
const TEXT = ['text', 'text-muted', 'faint', 'text-accent', 'danger', 'warning', 'success'];
/** Tinted fills text sits on: a selected row, a badge, an error banner. */
const TINTS = ['accent-weak', 'danger-weak', 'warning-weak', 'success-weak'];

describe.each(Object.entries(themes))('the %s palette', (_, t) => {
  const colour = (name: string) => parse(t[name]);

  it.each(GROUNDS.flatMap((g) => TEXT.map((x) => [x, g])))(
    'text in --%s on --%s reaches 4.5:1',
    (text, ground) => {
      expect(ratio(colour(text), colour(ground))).toBeGreaterThanOrEqual(4.5);
    },
  );

  it.each(TINTS.flatMap((tint) => ['text', 'text-accent'].map((x) => [x, tint])))(
    'text in --%s on --%s reaches 4.5:1',
    (text, tint) => {
      const fill = over(colour(tint), colour('bg-surface'));
      expect(ratio(colour(text), fill)).toBeGreaterThanOrEqual(4.5);
    },
  );

  it.each(['accent', 'accent-hover'])('--on-accent on --%s reaches 4.5:1', (fill) => {
    expect(ratio(colour('on-accent'), colour(fill))).toBeGreaterThanOrEqual(4.5);
  });

  // The focus ring is drawn in --accent: a non-text indicator, held to 3:1.
  it.each(GROUNDS)('the focus ring stands out from --%s at 3:1', (ground) => {
    expect(ratio(colour('accent'), colour(ground))).toBeGreaterThanOrEqual(3);
  });
});

describe('a chosen theme', () => {
  // The explicit choice repeats the palette the media query sets; a value
  // changed in one and not the other would pass above and still differ.
  it.each([
    ['chosen light', 'light'],
    ['chosen dark', 'dark'],
  ] as const)('%s is the same palette as %s', (chosen, auto) => {
    // The base block also holds spacing and type; compare what both declare.
    const shared = Object.keys(themes[chosen]).filter((k) => k in themes[auto]);
    expect(shared.length).toBeGreaterThan(20);
    for (const k of shared) expect([k, themes[chosen][k]]).toEqual([k, themes[auto][k]]);
  });
});
