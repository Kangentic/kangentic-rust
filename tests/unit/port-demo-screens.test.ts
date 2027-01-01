/**
 * What the web demo takes for granted of the Rust screens it is built from. `demo/boot.js` and the scenes find an
 * element by its marker and clear what the screens keep in the browser, and `demo/fonts/` holds only the symbols that are
 * drawn. None of that fails to build when a screen changes: a frame would keep the last visitor's choice, take an Escape
 * that is not its own, or draw a symbol in whatever font the visitor has.
 *
 * `demo-renderer-storage`, `scene-registry` and `demo-fonts` hold the same for the original.
 */
import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { SCENES } from '../captures/scenes';
import { demoFontFaces } from '../../scripts/lib/demo-fonts.mjs';
import { DEMO_GLYPH_GAPS } from '../../scripts/lib/demo-glyphs.mjs';

const repoRoot = path.resolve(__dirname, '..', '..');
const KEY_PREFIX = 'kng-';

/** The code of the screens, by its path, without examples and tests. */
function screenSources(...roots: string[]): Map<string, string> {
  const found = new Map<string, string>();
  const walk = (directory: string): void => {
    for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
      const full = path.join(directory, entry.name);
      if (entry.isDirectory()) {
        if (!['tests', 'examples', 'benches', 'fixtures'].includes(entry.name)) walk(full);
      } else if (entry.name.endsWith('.rs') && entry.name !== 'tests.rs') {
        found.set(path.relative(repoRoot, full).split(path.sep).join('/'), withoutTests(fs.readFileSync(full, 'utf8')));
      }
    }
  };
  for (const root of roots) walk(path.join(repoRoot, root));
  return found;
}

/** A file up to its tests, and without its comments. */
function withoutTests(source: string): string {
  const tests = source.search(/^#\[cfg\(test\)\]\r?\nmod \w+ \{/m);
  return (tests < 0 ? source : source.slice(0, tests)).replace(/^\s*\/\/.*$/gm, '');
}

const screens = screenSources('crates/renderer', 'crates/app/src/screen');
const everything = [...screens.values()].join('\n');

describe('what the screens keep in the browser', () => {
  /** The one file that writes under a key it is given, for whoever has one. */
  const TAKES_THE_KEY = 'crates/app/src/screen/between/artifacts.rs';
  /** Who gives it one: the store of the canvas tool. */
  const GIVES_THE_KEY = 'crates/renderer/components/artifacts/src/artifacts/view/agent/artifact_tool_choice.rs';

  /** Keeps the view for the load after a panic, in the tab's storage. boot.js names its keys one by one. */
  const KEEPS_A_PLACE = 'crates/app/src/screen/place_again.rs';

  it('has a key of the tab that boot.js clears', () => {
    const boot = fs.readFileSync(path.join(repoRoot, 'demo', 'boot.js'), 'utf8');
    const keys = [...(screens.get(KEEPS_A_PLACE) ?? '').matchAll(/"(kangentic-[^"]+)"/g)].map((match) => match[1]);
    expect(keys.length).toBeGreaterThan(0);
    for (const key of keys) expect(boot, `demo/boot.js does not clear ${key}`).toContain(`sessionStorage.removeItem('${key}')`);
  });

  it('has a key that boot.js clears', () => {
    const writers = [...screens.keys()].filter((file) => /\bset_item\(|"setItem"/.test(screens.get(file) ?? ''));
    expect(writers).toContain(TAKES_THE_KEY);
    for (const file of writers.filter((writer) => writer !== KEEPS_A_PLACE).map((writer) => (writer === TAKES_THE_KEY ? GIVES_THE_KEY : writer))) {
      expect(screens.get(file), `${file} keeps something under a key that demo/boot.js does not clear. Start it with ${KEY_PREFIX}`)
        .toMatch(new RegExp(`(STORAGE_KEY: &str = |format!\\(|"setItem", &\\[)"${KEY_PREFIX}`));
    }
  });
});

describe('the markers the demo looks for', () => {
  it('are on the screens that boot.js decides an Escape by', () => {
    const boot = fs.readFileSync(path.join(repoRoot, 'demo', 'boot.js'), 'utf8');
    for (const [asked, drawn] of [
      ['[data-dismissable-layer]', '"data-dismissable-layer": "true"'],
      ['[data-testid^="window-frame-"]', '"data-testid": "window-frame-{id}"'],
      ['[data-testid="task-detail-close"]', '"data-testid": "task-detail-close"'],
      ['[data-testid="command-terminal-window"]', '"data-testid": "command-terminal-window"'],
      ["hasAttribute('inert')", '"inert": is_hidden'],
    ]) {
      expect(boot).toContain(asked);
      expect(everything, `no screen draws ${drawn}`).toContain(drawn);
    }
  });

  it('are on what a scene waits for to come to rest', () => {
    const settling = Object.values(SCENES).flatMap((scene) => scene.settle?.split(',') ?? []);
    const testIds = settling.map((part) => /^\[data-testid="([^"]+)"\]$/.exec(part.trim())?.[1] ?? part);
    expect(testIds.length).toBeGreaterThan(0);
    for (const testId of [...testIds, 'knowledge-graph-webgl-unavailable']) {
      expect(everything, `no screen draws ${testId}`).toContain(`"data-testid": "${testId}"`);
    }
  });
});

describe('the symbols the screens draw', () => {
  /** Reads links and draws nothing: its symbols are the ends of the ranges it looks for. */
  const DRAWS_NOTHING = 'crates/renderer/utils/text/src/terminal/terminal_links/parse_links.rs';
  const covered = new Set<number>();
  for (const face of demoFontFaces(repoRoot)) for (const code of codesOf(face.unicodeRange)) covered.add(code);

  it('are in a font the demo ships', () => {
    const missing = new Map<string, string>();
    for (const [file, source] of screens) {
      if (file === DRAWS_NOTHING) continue;
      for (const [literal] of source.matchAll(/"(?:[^"\\]|\\[\s\S])*"/g)) {
        const text = literal.replace(/\\u\{([0-9a-fA-F]+)\}/g, (_, code: string) => String.fromCodePoint(Number.parseInt(code, 16)));
        for (const character of text) {
          const code = character.codePointAt(0) ?? 0;
          if (code < 0x80 || covered.has(code) || code in DEMO_GLYPH_GAPS) continue;
          missing.set(`U+${code.toString(16)} ${character}`, file);
        }
      }
    }
    expect(Object.fromEntries(missing), 'run "node scripts/cut-demo-fonts.mjs" for a symbol that is drawn').toEqual({});
  });
});

/** The characters of a `unicode-range`. */
function codesOf(range: string): number[] {
  return range.split(',').flatMap((part) => {
    const [first, last = first] = part.trim().replace(/^U\+/i, '').split('-').map((code) => Number.parseInt(code, 16));
    return Array.from({ length: last - first + 1 }, (_, index) => first + index);
  });
}
