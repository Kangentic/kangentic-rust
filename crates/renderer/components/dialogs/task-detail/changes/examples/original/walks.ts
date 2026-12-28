/**
 * What `scripts/port-walk.ts` plays in both pages, from the cases of the `tests/ui/` specs of the Changes panel.
 * TypeScript, because a browser runs it.
 */
import type { Step, Walk } from '../../../../../../../../scripts/port-walk';
import { panels } from './panel-walks';

type Paint = (column: number, row: number) => number[];

/** A PNG with nothing packed, so that no library is needed for it. */
function png(width: number, height: number, paint: Paint): string {
  const check = (bytes: number[]) => {
    let value = ~0;
    for (const byte of bytes) {
      value ^= byte;
      for (let bit = 0; bit < 8; bit += 1) value = value & 1 ? (value >>> 1) ^ 0xedb88320 : value >>> 1;
    }
    return ~value >>> 0;
  };
  const four = (value: number) => [24, 16, 8, 0].map((shift) => (value >>> shift) & 255);
  const part = (name: string, bytes: number[]) => { const named = [...name].map((letter) => letter.charCodeAt(0)).concat(bytes); return [...four(bytes.length), ...named, ...four(check(named))]; };
  const rows = Array.from({ length: height }, (_, row) => [0, ...Array.from({ length: width }, (_, column) => paint(column, row)).flat()]).flat();
  const blocks: number[] = [];
  for (let start = 0; start < rows.length; start += 65535) {
    const block = rows.slice(start, start + 65535);
    const [low, high] = [block.length & 255, block.length >> 8];
    blocks.push(start + 65535 >= rows.length ? 1 : 0, low, high, low ^ 255, high ^ 255, ...block);
  }
  let [first, second] = [1, 0];
  for (const byte of rows) { first = (first + byte) % 65521; second = (second + first) % 65521; }
  const bytes = [137, 80, 78, 71, 13, 10, 26, 10, ...part('IHDR', [...four(width), ...four(height), 8, 6, 0, 0, 0]), ...part('IDAT', [120, 1, ...blocks, ...four(((second << 16) | first) >>> 0)]), ...part('IEND', [])];
  return `data:image/png;base64,${btoa(bytes.map((byte) => String.fromCharCode(byte)).join(''))}`;
}

const inside = (column: number, row: number, box: number[]) => column >= box[0] && row >= box[1] && column < box[2] && row < box[3];
/** A light picture with a box of a color in it. */
const boxed = (box: number[], color: number[]): Paint => (column, row) => (inside(column, row, box) ? [...color, 255] : [240, 240, 235, 255]);
const picture = (width: number, height: number, paint: Paint, size = 1200) => ({ kind: 'image', size, dataUrl: png(width, height, paint), width, height });
const drawing = (color: string, size = 300) => ({
  kind: 'image', size, width: 64, height: 64,
  dataUrl: `data:image/svg+xml;base64,${btoa(`<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><circle cx="32" cy="32" r="24" fill="${color}"/></svg>`)}`,
});
const before = picture(80, 60, boxed([10, 10, 40, 30], [30, 90, 200]));
const moved = picture(80, 60, boxed([14, 10, 44, 30], [30, 90, 200]), 2_300_000);
const taller = picture(80, 90, boxed([10, 10, 40, 30], [30, 90, 200]), 900);
const oneOff = picture(80, 60, boxed([10, 10, 40, 31], [30, 90, 200]));
const dot = picture(80, 60, (column, row) => (column === 60 && row === 50 ? [200, 0, 0, 255] : boxed([10, 10, 40, 30], [30, 90, 200])(column, row)));
const none = { original: null, modified: null, fingerprints: {} };
const pair = (original: unknown, modified: unknown) => ({ ...none, original, modified });
const mode = (name: string): Step => ({ click: `diff-image-mode-${name}` });

const image = (name: string, props: Record<string, unknown>, steps: Step[] = [], width = 520): Walk => ({ name: `image/${name}`, draw: 'image', width, props: { height: 420, ...props }, steps, moves: true });

const images: Walk[] = [
  image('both', { image: pair(before, moved) }, [
    { moveOn: 'diff-image-info-before' }, { wait: 500 }, { moveOn: 'diff-image-info-after' }, { wait: 500 }, { moveOn: 'diff-image-mode-slider' }, { wait: 500 },
    mode('slider'), { focus: 'diff-image-slider' }, { type: '20' }, { type: '87.5' },
    mode('overlay'), { focus: 'diff-image-overlay-opacity' }, { type: '0' }, { type: '90' },
    mode('diff'), { wait: 900 }, { moveOn: 'diff-image-pixel-stat' }, { wait: 500 }, mode('side-by-side'), mode('diff'), { wait: 60 }, mode('slider'),
  ]),
  image('stacked', { image: pair(before, taller), layout: 'inline' }, [mode('diff'), { wait: 900 }, { set: { props: { layout: 'split' } } }, mode('side-by-side'), { set: { props: { scalable: true } } }]),
  image('one row more', { image: pair(before, oneOff), mode: 'diff' }, [{ wait: 900 }, { set: { props: { image: pair(before, before) } } }, { wait: 900 }, { set: { props: { image: pair(before, oneOff) } } }]),
  image('one pixel', { image: pair(before, dot), mode: 'diff' }, [{ wait: 900 }, { moveOn: 'diff-image-pixel-stat' }, { wait: 500 }]),
  image('same pixels', { image: pair(before, { ...before, size: 1300 }), mode: 'diff' }, [{ wait: 900 }]),
  image('drawings', { image: pair(drawing('#c03030'), drawing('#3030c0', 280)), scalable: true }, [mode('diff'), { wait: 1500 }, mode('overlay'), mode('slider')]),
  image('no picture after all', { image: pair(before, { ...before, dataUrl: 'data:image/png;base64,AAAA' }), mode: 'diff' }, [{ wait: 900 }, { set: { props: { image: pair(before, moved) } } }, { wait: 900 }]),
  image('too many pixels', { image: pair({ ...before, width: 5000, height: 5000 }, before), mode: 'diff' }, [{ wait: 300 }]),
  image('added', { image: pair(null, before) }, [{ moveOn: 'diff-image-info-after' }, { wait: 500 }]),
  image('deleted', { image: pair(taller, null), mode: 'slider' }),
  image('nothing', { image: none }),
  image('both too large', { image: pair({ kind: 'too-large', size: 30_000_000 }, { kind: 'too-large', size: 31_000_000 }) }),
  image('one too large', { image: pair({ kind: 'too-large', size: 30_000_000 }, before), mode: 'diff' }, [{ moveOn: 'diff-image-mode-slider' }, { wait: 500 }, { moveOn: 'diff-image-mode-side-by-side' }, { wait: 500 }]),
  image('one unreadable', { image: pair(before, { kind: 'unreadable' }) }, [{ moveOn: 'diff-image-info-after' }, { wait: 500 }]),
  image('odd ones', { image: pair({ kind: 'lfs-pointer', size: 130 }, { kind: 'undecodable', size: 12 }), layout: 'inline' }),
  image('narrow', { image: pair(before, moved) }, [mode('slider'), mode('diff'), { wait: 900 }, { set: { props: { width: 300 } } }, { set: { props: { width: 299 } } }], 260),
];

const LINES = Array.from({ length: 60 }, (_, index) => `const value${index + 1} = compute(${index + 1});`);
const changed = (changes: Record<number, string | null>, lines = LINES) => lines.flatMap((line, index) => { const now = changes[index + 1]; return now === undefined ? [line] : now === null ? [] : now.split('\n'); });
const text = (lines: string[]) => `${lines.join('\n')}\n`;
const code = {
  original: text(LINES),
  modified: text(changed({ 3: 'const value3 = compute(3, true);', 20: null, 21: null, 40: `${LINES[39]}\nconst added = 1;\nconst another = 2;`, 55: '  const value55 = compute(55);' })),
};
const PICKED = { original: text(['one', 'two', 'three', 'four', 'five', 'six']), modified: text(['one', 'TWO', 'three', 'five', 'six', 'seven', 'last']), language: 'plaintext', filePath: 'src/picked.txt' };
const long = { original: text([`a ${'word '.repeat(60)}`, 'b']), modified: text([`a ${'word '.repeat(60)}end`, 'b']), language: 'plaintext', filePath: 'notes.txt' };

/** Each has a `scrollKey` of its own, because the original keeps the places of a page for good.
 * Of the viewer itself, which `crates/libraries/diff-editor` compares, only where each text and mark stands. */
const parts = { '.monaco-diff-editor': '.view-line > span > span, .line-numbers, [class*="line-pick"], .diff-hidden-lines .center' };
const viewer = (name: string, props: Record<string, unknown> = {}, steps: Step[] = [], more: Partial<Walk> = {}): Walk => ({
  name: `viewer/${name}`, draw: 'viewer', props: { ...code, scrollKey: name, ...props }, steps, starts: 700, moves: true, parts, ...more,
});
const option = (name: string): Step[] => [{ click: 'diff-view-options' }, { click: `diff-${name}` }, { wait: 500 }, { key: 'Escape' }];
const next = { click: 'diff-next-change' };
const previous = { click: 'diff-prev-change' };
const setProps = (props: Record<string, unknown>): Step => ({ set: { props } });
const number = (side: 'original' | 'modified', line: number) => `css:.editor.${side} .margin-view-overlays .line-numbers@${line - 1}`;

const blameLines = [
  ...[1, 2].map((line) => ({ line, hash: 'a1b2c3d4e5f6a7b8c9d0a1b2c3d4e5f6a7b8c9d0', shortHash: 'a1b2c3d', author: 'Dev One', date: '2026-11-01T09:05:00.000Z' })),
  { line: 3, hash: '0'.repeat(40), shortHash: '00000000', author: 'Not Committed Yet', date: '' },
  { line: 4, hash: 'b1b2c3d4e5f6a7b8c9d0a1b2c3d4e5f6a7b8c9d0', shortHash: 'b1b2c3d', author: 'A Developer With A Very Long Name', date: '2025-03-01T09:05:00.000Z' },
];

const MARKDOWN = [
  '# Guide', '', 'See [the setup](./setup.md#install), [here](#more) and [gone](./gone.md).', '', '![Logo](./logo.png)', '![Lost](./lost.png)', '',
  '```ts', 'const a = 1;', '```', '', ...Array.from({ length: 30 }, (_, index) => `Line ${index}.\n`), '## More', '', 'The end.',
].join('\n');
const markdown = { original: '# Guide\n', modified: MARKDOWN, language: 'markdown', filePath: 'docs/guide.md', listed: ['docs/setup.md'] };
/** Its bytes are base64 here, as they cross to the port. The original's stage makes bytes of them. */
const fileImage = { ok: { original: null, modified: { kind: 'bytes', size: 300, bytes: png(8, 8, () => [20, 120, 200, 255]).split(',')[1], fingerprint: 'a' } } };

/** Long enough that a place in it is far from the first change. The second has a deleted block above the lines the wheel goes to. */
const MANY = Array.from({ length: 400 }, (_, index) => `const value${index + 1} = compute(${index + 1});`);
const deep = { original: text(MANY), modified: text(changed({ 5: 'const value5 = 0;' }, MANY)) };
const cut = { original: text(MANY), modified: text(MANY.filter((_, index) => index < 80 || index >= 140)) };
const twin = { original: text(MANY), modified: text(changed({ 250: 'const value250 = 0;' }, MANY)) };
const wheelDown: Step[] = [{ wheel: [0, 1200], on: 'css:.editor.modified .monaco-scrollable-element' }, { wait: 200 }, { wheel: [0, 1200], on: 'css:.editor.modified .monaco-scrollable-element' }, { wait: 300 }];
/** To another file and back, as the panel does it: the name first, and the text a moment later. */
const toFile = (filePath: string, from: string, content: Record<string, unknown>): Step[] => [setProps({ filePath, contentFilePath: from }), { wait: 100 }, setProps({ contentFilePath: filePath, ...content }), { wait: 500 }];
const awayAndBack = (content: Record<string, unknown>): Step[] => [...toFile('src/other.ts', 'src/sample.ts', code), ...toFile('src/sample.ts', 'src/other.ts', content)];

const viewers: Walk[] = [
  viewer('split'),
  viewer('inline', { viewMode: 'inline' }, [{ click: 'diff-view-split' }, { wait: 400 }, { click: 'diff-view-inline' }, { wait: 400 }]),
  viewer('narrow', {}, [setProps({ width: 1000 }), { wait: 300 }, { click: 'diff-view-split' }, { wait: 300 }, setProps({ paneSettleCount: 1 }), { wait: 300 }], { width: 700 }),
  viewer('tips', {}, [
    { moveOn: 'diff-prev-change' }, { wait: 500 }, { moveOn: 'diff-next-change' }, { wait: 500 }, { moveOn: 'diff-view-split' }, { wait: 500 }, { moveOn: 'diff-view-inline' }, { wait: 500 },
    { set: { config: { diffUseInlineWhenNarrow: true } } }, { moveOn: 'diff-view-split' }, { wait: 500 }, { moveOn: 'diff-view-options' }, { wait: 500 },
  ]),
  viewer('changes', {}, [next, { wait: 200 }, next, next, next, next, next, previous, previous, { key: 'F7' }, { key: 'Shift+F7' }, setProps({ isFocused: false }), { key: 'F7' }]),
  viewer('back from the first', {}, [previous, previous]),
  viewer('lands on the first change', { pendingChangeFocus: 'first' }, [next]),
  viewer('lands on the last change', { pendingChangeFocus: 'last' }, [previous]),
  viewer('focus without a viewer', { pendingChangeFocus: 'first', filePath: 'a.bin', binary: true }),
  viewer('options', {}, [
    { click: 'diff-view-options' }, { hover: 'diff-blame-toggle' }, { key: 'Escape' },
    ...option('ignore-whitespace'), { set: { config: { diffIgnoreWhitespace: true } } }, { wait: 500 },
    ...option('collapse-unchanged'), { set: { config: { diffCollapseUnchanged: false } } }, { wait: 500 },
    ...option('wrap-lines'), ...option('inline-when-narrow'), { click: 'diff-view-options' }, { click: 'diff-open-settings' },
  ]),
  viewer('folded', {}, [next, { wait: 200 }, { set: { config: { diffCollapseUnchanged: false } } }, { wait: 400 }, { set: { config: { diffCollapseUnchanged: true } } }, { wait: 400 }], { state: { config: { diffCollapseUnchanged: true } } }),
  viewer('wrapped', long, [{ set: { config: { diffWrapLines: true } } }, { wait: 400 }, { set: { config: { diffWrapLines: false } } }, { wait: 400 }]),
  viewer('blame', {}, [
    ...option('blame-toggle'), { wait: 300 }, setProps({ status: 'D' }), { wait: 200 }, { click: 'diff-view-options' }, { moveOn: 'diff-blame-toggle' }, { wait: 500 }, { key: 'Escape' }, setProps({ status: 'M' }), { wait: 200 },
  ], { answers: { 'git.blame': { ok: { lines: blameLines } } } }),
  viewer('blame while the file is written, and off', {}, [
    ...option('blame-toggle'), { wait: 300 }, { answers: { 'git.blame': { ok: { lines: blameLines.slice(0, 2) } } } }, setProps({ modified: text(changed({ 3: 'const value3 = 0;' })) }), { wait: 600 }, ...option('blame-toggle'), { wait: 300 },
  ], { answers: { 'git.blame': { ok: { lines: blameLines } } } }),
  viewer('blame fails', {}, option('blame-toggle'), { answers: { 'git.blame': { error: 'no blame' } } }),
  viewer('no blame', { blameEligible: false }, [{ click: 'diff-view-options' }, { moveOn: 'diff-blame-toggle' }, { wait: 500 }]),
  viewer('another file', {}, [
    next, next, { wait: 200 }, setProps({ filePath: 'src/other.ts', contentFilePath: 'src/sample.ts' }), { wait: 100 },
    setProps({ contentFilePath: 'src/other.ts', original: text(LINES.slice(0, 30)), modified: text(changed({ 2: 'x' }, LINES.slice(0, 30))) }), { wait: 500 },
    setProps({ filePath: 'src/sample.ts', contentFilePath: 'src/other.ts' }), { wait: 100 }, setProps({ contentFilePath: 'src/sample.ts', ...code }), { wait: 500 },
  ]),
  viewer('comes back to its place', deep, [...wheelDown, ...awayAndBack(deep)]),
  viewer('comes back below a deleted block', { ...cut, viewMode: 'inline' }, [...wheelDown, ...awayAndBack(cut)]),
  viewer('comes back to a folded file', twin, [
    ...wheelDown, ...toFile('src/other.ts', 'src/sample.ts', code), { set: { config: { diffCollapseUnchanged: true } } }, { wait: 400 }, ...toFile('src/sample.ts', 'src/other.ts', twin),
  ]),
  viewer('a file with the same text', twin, [...wheelDown, ...toFile('src/other.ts', 'src/sample.ts', twin)]),
  viewer('moved before it is laid out', {}, [
    setProps({ filePath: 'src/long.ts', contentFilePath: 'src/long.ts', ...twin }), { wheel: [0, 400], on: 'css:.editor.modified .monaco-scrollable-element' }, { wait: 700 },
    setProps({ filePath: 'src/next.ts', contentFilePath: 'src/next.ts', ...deep }), previous, { wait: 700 },
  ]),
  viewer('finds', {}, [
    { focus: 'css:.editor.modified .native-edit-context' }, { key: 'Mod+f' }, { wait: 300 }, { type: 'value2' }, { wait: 300 }, { key: 'Enter' }, { wait: 200 }, { key: 'Enter' }, { wait: 200 },
    setProps({ filePath: 'src/other.ts', contentFilePath: 'src/sample.ts' }), { wait: 100 },
    setProps({ contentFilePath: 'src/other.ts', original: text(LINES.slice(0, 30)), modified: text(changed({ 2: 'x' }, LINES.slice(0, 30))) }), { wait: 500 },
    { focus: 'css:.editor.modified .find-widget textarea' }, { key: 'Enter' }, { wait: 200 }, { key: 'Escape' }, { wait: 300 },
  ], { parts: { '.monaco-diff-editor': `${parts['.monaco-diff-editor']}, .find-widget.visible .monaco-findInput, .find-widget .matchesCount, .findMatch, .currentFindMatch` } }),
  viewer('links', { modified: text(changed({ 3: '// see https://a.example/one and b\u0430d', 4: 'const b\u0430d = "\u200B";' })) }, [
    { wait: 400 }, { moveOn: 'css:.editor.modified .detected-link' }, { wait: 900 }, { click: 'css:.editor.modified .monaco-hover a' }, { wait: 200 }, { key: 'Escape' }, { wait: 200 },
  ], { parts: { '.monaco-diff-editor': `${parts['.monaco-diff-editor']}, .detected-link, .unicode-highlight, .monaco-hover .hover-row, .monaco-hover a` } }),
  viewer('nothing read yet', { contentFilePath: null, original: '', modified: '' }, [setProps({ contentFilePath: 'src/sample.ts', ...code }), { wait: 600 }]),
  viewer('written while it shows', {}, [next, { wait: 200 }, setProps({ modified: text(changed({ 3: 'const value3 = 0;' })) }), { wait: 500 }]),
  viewer('added file', { original: '', status: 'A' }, [{ wait: 1500 }]),
  viewer('deleted file', { modified: '', status: 'D' }),
  viewer('nothing changed', { modified: code.original }, [next, previous]),
  viewer('binary', { binary: true, filePath: 'data.bin' }),
  viewer('theme', {}, [{ set: { config: { theme: 'light' } } }, { wait: 300 }, setProps({ modified: code.original }), { wait: 500 }]),
  viewer('a theme under the pointer', {}, [{ set: { themePreview: 'clay' } }, { wait: 300 }, { set: { themePreview: null } }, { wait: 300 }]),
  viewer('picks lines', { ...PICKED, comments: true }, [
    { down: number('modified', 2) }, { up: true }, { wait: 100 }, { type: 'Keep the old casing' }, { key: 'Enter' }, { wait: 100 },
    { down: number('original', 4) }, { up: true }, { wait: 100 }, { key: 'Escape' },
    { down: number('modified', 1) }, { moveTo: [0, 36] }, { up: true }, { wait: 100 },
    { type: 'half a thought that is long enough to need more than the one row that the field has at first, so that it stacks' }, { wait: 100 }, { press: 'page' },
    setProps({ modified: `${PICKED.modified}more\n` }), { wait: 500 }, { focus: 'line-comment-input' }, { type: '' }, { press: 'page' }, { wait: 100 },
  ]),
  viewer('picks more lines', { ...PICKED, comments: true }, [
    { down: number('modified', 1) }, { up: true }, { wait: 100 }, { down: number('modified', 5), holds: 'Shift' }, { up: true }, { wait: 100 },
    { key: 'Shift+Enter' }, { type: 'one\nsecond line' }, { wait: 100 }, { key: 'Enter' }, { wait: 100 }, { down: number('modified', 5) }, { up: true }, { wait: 100 }, { type: '\nsecond line' }, { wait: 100 }, { key: 'Escape' }, { wait: 100 },
  ]),
  viewer('a comment that is kept', { ...PICKED, comments: false }, [{ down: number('modified', 5) }, { up: true }, { wait: 100 }, { type: 'again' }, { click: 'line-comment-send' }, { wait: 100 }]),
  viewer('picks removed lines', { ...PICKED, comments: true, viewMode: 'inline' }, [
    { down: 'css:.editor.modified .inline-deleted-margin-view-zone@1', isReal: true }, { up: true }, { wait: 100 }, { type: 'Why?' }, { key: 'Enter' }, { wait: 100 },
    { down: 'css:.editor.modified .inline-deleted-margin-view-zone@0', isReal: true }, { up: true }, { wait: 100 }, setProps({ modified: `${PICKED.modified}more\n` }), { wait: 500 },
  ]),
  viewer('picks the first line of all', { original: text(['zero', 'one', 'two']), modified: text(['one', 'two']), language: 'plaintext', comments: true, viewMode: 'inline' }, [
    { down: 'css:.editor.modified .inline-deleted-margin-view-zone', isReal: true }, { up: true }, { wait: 100 },
  ]),
  viewer('document', markdown, [
    { moveOn: 'diff-markdown-preview' }, { wait: 500 }, { click: 'diff-markdown-preview' }, { wait: 700 }, { click: 'text:here' }, { wait: 100 }, { click: 'markdown-link-unlisted' }, { click: 'text:the setup' },
    setProps({ filePath: 'docs/setup.md', contentFilePath: 'docs/guide.md' }), { wait: 100 }, setProps({ contentFilePath: 'docs/setup.md', modified: `${'Text.\n\n'.repeat(30)}## Install\n\nRun it.\n\n${'Text.\n\n'.repeat(30)}` }), { wait: 300 },
    { click: 'diff-markdown-preview' }, { wait: 500 },
  ], { answers: { 'git.fileImage': fileImage } }),
  viewer('document whose picture fails', markdown, [{ click: 'diff-markdown-preview' }, { wait: 500 }], { answers: { 'git.fileImage': { error: 'gone' } } }),
  viewer('deleted document', { ...markdown, status: 'D' }, [{ click: 'diff-markdown-preview' }, { wait: 300 }]),
  viewer('drawing', { language: 'xml', filePath: 'icon.svg', original: '<svg/>\n', modified: '<svg></svg>\n', image: pair(drawing('#c03030'), drawing('#3030c0')) }, [
    { moveOn: 'diff-svg-preview' }, { wait: 500 }, { click: 'diff-svg-preview' }, { wait: 100 }, { click: 'diff-view-inline' }, mode('slider'), { click: 'diff-svg-preview' }, { wait: 500 },
  ]),
  viewer('drawing nobody can read', { language: 'xml', filePath: 'icon.svg', original: '<svg/>\n', modified: '<svg></svg>\n', image: null }, [{ click: 'diff-svg-preview' }]),
  viewer('binary drawing', { binary: true, filePath: 'icon.svg', original: '', modified: '', image: pair(null, drawing('#3030c0')) }),
  viewer('picture', { filePath: 'shot.png', original: '', modified: '', language: 'plaintext', binary: true, image: pair(before, moved) }, [
    mode('overlay'), setProps({ filePath: 'other.png', contentFilePath: 'shot.png' }), setProps({ contentFilePath: 'other.png', image: pair(before, taller) }), setProps({ filePath: 'src/sample.ts', contentFilePath: 'src/sample.ts', binary: false, image: null, ...code, language: 'typescript' }), { wait: 600 },
  ]),
  viewer('a picture between two texts', {}, [
    setProps({ filePath: 'shot.png', contentFilePath: 'shot.png', original: '', modified: '', language: 'plaintext', binary: true, image: pair(before, moved) }), { wait: 300 },
    setProps({ filePath: 'src/sample.ts', contentFilePath: 'src/sample.ts', binary: false, image: null, ...code, language: 'typescript' }), { wait: 700 }, next,
  ]),
  viewer('picture that is not read', { filePath: 'shot.png', original: '', modified: '', language: 'plaintext', binary: true, image: null }),
];

const boundary: Walk[] = [
  { name: 'boundary/fails', draw: 'boundary', props: { filePath: 'a.ts' }, steps: [setProps({ fails: true }), { click: 'text:Retry' }, setProps({ fails: false }), { click: 'text:Retry' }] },
];

export const walks: Walk[] = [...images, ...viewers, ...boundary, ...panels];
