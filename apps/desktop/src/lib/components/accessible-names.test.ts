import { describe, expect, it } from 'vitest';

// Every control a screen reader lands on has to say what it is.
//
// svelte-check does not catch the two cases below. A button whose only
// content is a glyph has an accessible name, and it is the glyph: "✕" is
// read out as "multiplication x", and a `title` beside it becomes the
// description, not the name. A field whose only hint is its placeholder is
// announced as an unnamed edit box once something is typed into it.
//
// Read through `import.meta.glob` for the same reasons as scoped-classes.

/**
 * Markup only: scripts and comments blanked out, so a `<select>` named in a
 * code comment is not taken for one. Newlines stay, so lines still match.
 */
function markup(source: string): string {
  const blank = (s: string) => s.replace(/[^\n]/g, ' ');
  return source
    .replace(/<script\b[\s\S]*?<\/script>/g, blank)
    .replace(/<style\b[\s\S]*?<\/style>/g, blank)
    .replace(/<!--[\s\S]*?-->/g, blank);
}

const sources = {
  ...(import.meta.glob('./*.svelte', { query: '?raw', import: 'default', eager: true }) as Record<
    string,
    string
  >),
  ...(import.meta.glob('../../routes/*.svelte', {
    query: '?raw',
    import: 'default',
    eager: true,
  }) as Record<string, string>),
};

const NAMED = /\baria-label(ledby)?=/;

function lineOf(source: string, index: number): number {
  return source.slice(0, index).split('\n').length;
}

/** Buttons whose content is nothing but a glyph or two, and no aria-label. */
function glyphOnlyButtons(source: string): number[] {
  const out: number[] = [];
  for (const m of source.matchAll(/<button\b([^>]*)>([\s\S]*?)<\/button>/g)) {
    if (NAMED.test(m[1])) continue;
    const text = m[2]
      .replace(/<svg[\s\S]*?<\/svg>/g, '')
      .replace(/<[^>]+>/g, '')
      .trim();
    // Anything interpolated is taken to be words; an <svg> alone is not.
    if (text.includes('{')) continue;
    if (!/\p{L}{3,}/u.test(text)) out.push(lineOf(source, m.index));
  }
  return out;
}

/** Fields with no label of any kind: not wrapped, not `for`-ed, not aria-named. */
function unlabelledFields(source: string): number[] {
  const labelled = new Set(
    [...source.matchAll(/<label[^>]*\bfor=["{]([^"}]+)/g)].map((m) => m[1]),
  );
  const out: number[] = [];
  for (const m of source.matchAll(/<(input|select|textarea)\b([^>]*?)\/?>/g)) {
    const attrs = m[2];
    if (NAMED.test(attrs) || /type="(hidden|file)"/.test(attrs)) continue;
    const id = /\bid=["{]([^"}]+)/.exec(attrs)?.[1];
    if (id && labelled.has(id)) continue;
    const before = source.slice(0, m.index);
    if (before.lastIndexOf('<label') > before.lastIndexOf('</label>')) continue;
    out.push(lineOf(source, m.index));
  }
  return out;
}

describe('accessible names', () => {
  const files = Object.entries(sources).map(([f, s]) => [f, markup(s)] as const);

  it('finds the components', () => {
    expect(files.length).toBeGreaterThan(20);
  });

  it.each(files)('every glyph-only button in %s has an aria-label', (_, source) => {
    expect(glyphOnlyButtons(source)).toEqual([]);
  });

  it.each(files)('every field in %s has a label', (_, source) => {
    expect(unlabelledFields(source)).toEqual([]);
  });

  it('the checks see what they are for', () => {
    expect(glyphOnlyButtons('<button title="Close">✕</button>')).toEqual([1]);
    expect(glyphOnlyButtons('<button aria-label="Close">✕</button>')).toEqual([]);
    expect(glyphOnlyButtons('<button>Save</button>')).toEqual([]);
    expect(unlabelledFields('<input placeholder="Search">')).toEqual([1]);
    expect(unlabelledFields('<label>Name <input></label>')).toEqual([]);
    expect(unlabelledFields('<label for="n">Name</label><input id="n">')).toEqual([]);
  });
});
