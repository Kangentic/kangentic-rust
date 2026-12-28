import { FakeNode, electronAPI, settle, withClock } from './page';
import { Terminal } from '@xterm/headless';
import { activateUnicode11 } from '../../../../../../src/shared/terminal/xterm-unicode11';
import type { LinkClickTarget } from '../../../../../../src/shared/types';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { planLinkActions } from '../../../../../../src/renderer/utils/link-open';
import { terminalFilePlace } from '../../../../../../src/renderer/utils/terminal-file-place';
import { createTerminalLinkHandler } from '../../../../../../src/renderer/utils/terminal-link-handler';
import { cellRangeOf, readLogicalLine, readRangeText, type TerminalBufferLike } from '../../../../../../src/renderer/utils/terminal-links/buffer-line-text';
import { createTerminalLinkGesture, heldPressAfterReport, isButtonReport } from '../../../../../../src/renderer/utils/terminal-links/link-gesture';
import { createLinkPathCache } from '../../../../../../src/renderer/utils/terminal-links/link-path-cache';
import { createTerminalLinkTargets } from '../../../../../../src/renderer/utils/terminal-links/link-targets';
import { createTerminalLinkTip, linkRowAnchor, linkTipContent, osc8Destination, type CellGrid, type LinkHover } from '../../../../../../src/renderer/utils/terminal-links/link-tip';
import { parsePaths, parseUrls } from '../../../../../../src/renderer/utils/terminal-links/parse-links';
import { linkOpensOn, registerTerminalLinks } from '../../../../../../src/renderer/utils/terminal-links/register-terminal-links';
import { claimTip, releaseTip, resetTipStateForTests } from '../../../../../../src/renderer/utils/tooltip';
import { randomTexts, seeded, type Random } from './random';

/** A terminal's rows. A cell is its text, or its text and width, and `blank` cells follow the last one. */
interface Screen { columns: number; lines: { isWrapped: boolean; cells: (string | [string, number])[]; blank: number }[] }

function screen(text: string, columns = 40, rows = 6): Screen {
  const terminal = new Terminal({ cols: columns, rows, allowProposedApi: true });
  activateUnicode11(terminal);
  (terminal as unknown as { _core: { writeSync(text: string): void } })._core.writeSync(text);
  const lines = Array.from({ length: terminal.buffer.active.length }, (_unused, row) => {
    const line = terminal.buffer.active.getLine(row)!;
    const cells = Array.from({ length: line.length }, (_none, column): string | [string, number] => {
      const cell = line.getCell(column)!;
      return cell.getWidth() === 1 ? cell.getChars() : [cell.getChars(), cell.getWidth()];
    });
    const last = cells.findLastIndex((cell) => cell !== '');
    return { isWrapped: line.isWrapped, cells: cells.slice(0, last + 1), blank: cells.length - last - 1 };
  });
  return { columns, lines };
}

function bufferOf({ lines }: Screen): TerminalBufferLike {
  return {
    getLine: (row) => {
      const line = lines[row];
      if (!line) return undefined;
      return {
        isWrapped: line.isWrapped,
        length: line.cells.length + line.blank,
        getCell: (column) => {
          const cell = line.cells[column] ?? '';
          const [chars, width] = typeof cell === 'string' ? [cell, 1] : cell;
          return column < line.cells.length + line.blank ? { getChars: () => chars, getWidth: () => width } : undefined;
        },
      };
    },
  };
}

const hard = (...rows: string[]) => rows.map((row, index) => `\x1b[${index + 1};1H${row}`).join('');
const repeat = (letter: string, times: number) => letter.repeat(times);
const head = `https://example.com/${repeat('b', 20)}`;
const panel = '┃';
const screens: Screen[] = [
  screen('https://example.com/a'),
  screen('\u2705 https://example.com/a'),
  screen('\u65e5\u672c\u8a9e https://example.com/a src/\u65e5\u672c.ts\u65e5'),
  screen('\u{1f680}\u{1f680} https://example.com/a'),
  screen('e\u0301e\u0301 https://example.com/a'),
  screen(`\u2705 https://example.com/${repeat('a', 50)}`),
  screen(`${repeat('\u65e5', 19)}a\u65e5\u672c wide at the edge`),
  screen(repeat('x', 200)),
  screen(repeat('y', 200), 10, 30),
  screen(hard(head, '  rest-of-it and then prose')),
  screen(hard(head, `  ${repeat('d', 38)}`, '  end')),
  screen(hard(head, `  ${repeat('d', 38)}`, `  ${repeat('e', 38)}`, `  ${repeat('f', 38)}`, `  ${repeat('g', 38)}`, '  end')),
  screen(hard(head.slice(0, 39), '-continued')),
  screen(hard(`see ${head.slice(0, 28)}`, 'Then run it')),
  screen(hard(head, 'tail', 'src/next.ts')),
  screen(hard('https://example.com/a', 'next')),
  screen(hard(repeat('x', 40), 'yyy')),
  screen(hard(head, '  ● next item')),
  screen(hard(head, `${repeat(' ', 12)}aside`)),
  screen(hard(`C:\\work\\${repeat('p', 32)}`, `${repeat(' ', 8)}file.ts:12`)),
  screen(hard(`│ ${head.slice(0, 34)} │`, '│ carried-on-here                    │')),
  screen(hard(`src/${repeat('e', 36)}`, '  file.ts:12 "my dir/a b.ts"')),
  screen(hard(`https://example.com/${repeat('q', 19)}\u65e5`, 'tail\u65e5')),
  screen(hard(
    `   https://code.example.com/docs/en/fullscreen?link-check=this-url-is-deliberately-long-so-it-runs-past-the-right-      ${panel}`,
    `   edge-of-the-terminal-and-breaks-across-rows-then-keeps-going-until-it-has-wrapped-at-least-one-full-row-0123456      ${panel}`,
    `   789-abcdefghij                                                                                                       ${panel}`,
    `   src/app.ts:12                                                                                                        ${panel}`,
  ), 120),
  screen(''),
];
const randomScreens = randomTexts(71, 60, 30, ({ pick }) => pick([
  'https://a.example/', 'src/', 'file.ts', ':12', '/', '\\', ' ', ' ', '  ', 'word', 'longerword', '\u65e5', '\u{1f680}', 'e\u0301', '│', '●', '─', '"', '\r\n', '\r\n', '\x1b[K', '(', ')', '0123456789',
])).map((text) => screen(text, 20, 5));
const everyScreen = [...screens, ...randomScreens];
const rowsOf = (list: Screen[]) => list.flatMap((shown) => shown.lines.slice(0, 7).map((_line, row): [Screen, number] => [shown, row]));

const spans = [[0, 1], [0, 0], [2, 9], [19, 60], [59, 61], [70, 90], [300, 400]];
const texts = [
  'see https://example.com/docs.', 'https://example.com/a, then more', '(see https://example.com/a)', 'https://example.com/wiki/Foo_(bar) ok', 'https://example.com/a\u2502',
  'http://localhost:3000/x?a=1&b=2', 'ftp://example.com javascript:alert(1) https:// mailto:a@example.com', 'HTTPS://EXAMPLE.com HttP://x', 'xhttps://a.example/b', 'https://https://a',
  'http\u017f://a.example', 'https://...', 'https://)', 'https://?a', 'https:///a', 'https://a](b)', '{[(https://a.example)]}', 'https://a.example/x)))', '\u{1f680}https://a.example/\u{1f680}.',
  'error in C:\\Users\\dev\\app.ts', 'C:/Users/dev/app.ts', 'wrote /home/dev/app.ts', 'src/renderer/app.ts', './src/app.ts', '..\\src\\app.ts', '~/.config/app.json', 'updated package.json',
  '\\\\wsl.localhost\\Ubuntu\\home\\dev\\a.ts', '//WSL$/Ubuntu/a', '\\\\wsl/x', 'Update(src/app.ts)', 'Update(src/a.ts', 'Read(src/app.ts:4:2)', '--config=config/app.json', '--define=mode=src/app.ts',
  'src/a=b/file.ts', 'a=b', '=', 'x=package.json', 'app/(group)/page.tsx', 'look at src/app.ts.', 'src/app.ts:42', 'src/app.ts:42:7', 'C:\\src\\app.ts:42:7', 'src/a.ts:12345678', 'src/a.ts:12345678:9', ':12', 'a:1:2:3',
  '"C:\\Program Files\\app.exe"', 'C:\\Program Files\\app.exe', "'my dir/a b.ts':3", '"a b" "c/d e"', '"open c/d e', '"a/b c\' d/e f"', '""a/b c""', '\\\\fileserver\\share\\secrets.txt', '//fileserver/share/secrets.txt',
  'https://example.com/src/app.ts', '"see https://example.com/a b/c"', 'The build finished, done / ok', 'a.b', 'a.b1', 'a.1b', '.gitignore', 'a.abcdefghi', 'é.ts', '_.x', '-.x', 'a.', './a', './ab', '../', '..', '/', '/a', '//', '\\', '\\a', '~', '~/', '+/+', 'é/é', 'é/a',
  'C:', 'C:\\', '1:\\a', 'f(a/b)c', 'f(a/b)', '(a/b)', '[a/b]', 'a-b(c(d/e.ts', '())(a/b', '((a/b)', 'a/b,', 'a/b;:!?', 'x://y/z', 'git://a/b', '"x (a/b c.ts)"', '"f(a/b c)"', '\u{1f680} src/\u{1f680}.ts:3',
  Array.from({ length: 40 }, (_unused, index) => `src/file${index}.ts`).join(' '),
  Array.from({ length: 14 }, (_unused, index) => `"a b/${index}"`).join(' '),
  `src/${repeat('a', 1020)}`, `src/${repeat('a', 1021)}`, `"a b/${repeat('c', 1020)}"`, `"a b/${repeat('c', 1021)}"`, `src/${repeat('\u{1f680}', 510)}`, `src/${repeat('\u{1f680}', 511)}`,
];
const textPieces = ['http://', 'https://', 'src/', 'a.ts', '.', ',', ':', ':12', ':3:4', '(', ')', '[', ']', '{', '}', '"', '"', "'", ' ', ' ', '=', '--x=', '/', '\\', '//', 'C:\\', '~/', '../', './', 'f(', 'word', 'é', '\u{1f680}', '\u2502', '\u00a0', '\n', '`', 'wsl$/', '-', '_', '9'];
const randomLines = randomTexts(72, 400, 14, ({ pick }) => pick(textPieces));

const reports = [
  '\x1b[<0;1;1M', '\x1b[<0;1;1m', '\x1b[<64;1;1M', '\x1b[<64;1;1m', '\x1b[<35;1;1M', '\x1b[<96;1;1M', '\x1b[<256;1;1M', '\x1b[<320;1;1M', '\x1b[<99999999999999999999;1;1M', '\x1b[<0064;1;1M',
  '\x1b[<;1;1M', '\x1b[<0;1M', '\x1b[<0;1;1Mx', 'x\x1b[<0;1;1M', '\x1b[<0;1;1M\n', '\x1b[<\u0660;1;1M', '\x1b[M !!', '\x1b[M`!!', '\x1b[M@!!', '\x1b[M\x80!!', '\x1b[M!!', '\x1b[M !!!', '\x1b[M\n\n\n', '\x1b[M\x00!!', '\x1b[M\x1f!!',
  '\x1b[M\u{1f680}!', '\x1b[M\u{1f680}!!', '\x1b[M !m', '\x1b[Mm', '', 'a',
];

interface Click { ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }
const plain: Click = { ctrlKey: false, metaKey: false, altKey: false, shiftKey: false };
const clicks: Click[] = [plain, plain, plain, { ...plain, ctrlKey: true }, { ...plain, metaKey: true }, { ...plain, shiftKey: true }, { ...plain, ctrlKey: true, shiftKey: true }];

type GestureStep =
  | ['hover', 'url' | 'path' | null] | ['leave'] | ['press', number, Click, number, number, boolean]
  | ['move', number, number] | ['release'] | ['turn'];
/** The gesture on a page that keeps its listeners, as the browser does. */
function driveGesture(withPredicate: boolean, steps: GestureStep[]) {
  return withClock((clock) => {
    const listeners = new Map<string, Set<(event: unknown) => void>>();
    const target = {
      addEventListener: (type: string, listener: (event: unknown) => void) => { listeners.set(type, (listeners.get(type) ?? new Set()).add(listener)); },
      removeEventListener: (type: string, listener: (event: unknown) => void) => { listeners.get(type)?.delete(listener); },
    };
    const dispatch = (type: string, event: unknown) => {
      const called = [...listeners.get(type) ?? []];
      // Only the mouseup listener is added with `once`.
      if (type === 'mouseup') listeners.get(type)?.clear();
      for (const listener of called) listener(event);
    };
    const targets = createTerminalLinkTargets({ getBrowser: () => null, openExternal: () => {}, readClickTarget: () => 'default' });
    const gesture = createTerminalLinkGesture(target as never, withPredicate ? linkOpensOn(targets) : undefined);
    const log: string[] = [];
    let heldKeyboard = true;
    let press: (event: unknown) => void = () => {};
    gesture.onClaimReleased(() => log.push('claim released'));
    gesture.attach(
      { addEventListener: (_type: string, listener: (event: unknown) => void) => { press = listener; }, contains: () => heldKeyboard, ownerDocument: {} } as never,
      { show: (hover) => log.push(`show ${hover.kind}`), leave: () => log.push('leave'), dispose: () => {} },
    );
    return steps.map((step) => {
      log.length = 0;
      if (step[0] === 'hover') gesture.noteLinkHover(step[1] === null ? undefined : { event: { clientY: 5 }, range: { start: { x: 1, y: 1 }, end: { x: 4, y: 1 } }, kind: step[1] });
      else if (step[0] === 'leave') gesture.noteLinkLeave();
      else if (step[0] === 'press') {
        heldKeyboard = step[5];
        press({ button: step[1], ...step[2], clientX: step[3], clientY: step[4] });
      } else if (step[0] === 'move') dispatch('mousemove', { clientX: step[1], clientY: step[2] });
      else if (step[0] === 'release') dispatch('mouseup', {});
      else clock.advance(0);
      return { log: [...log], clicking: gesture.isClickingLink(), plainOpens: gesture.opensOnRelease(plain as never), controlOpens: gesture.opensOnRelease(clicks[3] as never) };
    });
  });
}
function gestureSteps({ below, pick }: Random): GestureStep[] {
  return Array.from({ length: 16 }, (): GestureStep => {
    const kind = below(12);
    if (kind < 3) return ['hover', pick(['url', 'url', 'path', null])];
    if (kind < 4) return ['leave'];
    if (kind < 7) return ['press', pick([0, 0, 0, 2]), pick(clicks), 10, 10, below(4) > 0];
    if (kind < 9) return ['move', 10 + below(5), 10 + below(5)];
    if (kind < 11) return ['release'];
    return ['turn'];
  });
}

type CacheStep = ['resolve', string[]] | ['answer', number, boolean[] | null] | ['wait', number] | ['peek', string];
async function driveCache(steps: CacheStep[]) {
  let now = 0;
  const asked: { paths: string[]; answer: (value: boolean[] | null) => void }[] = [];
  const cache = createLinkPathCache((paths) => new Promise((resolve, reject) => {
    asked.push({ paths, answer: (value) => (value === null ? reject(new Error('no reply')) : resolve(value)) });
  }), () => now);
  const settled: string[] = [];
  const result = [];
  let resolves = 0;
  for (const step of steps) {
    const before = asked.length;
    settled.length = 0;
    let peeked: boolean | null = null;
    if (step[0] === 'resolve') {
      const index = resolves++;
      cache.resolve(step[1]).then(() => settled.push(`${index} answered`), () => settled.push(`${index} failed`));
    } else if (step[0] === 'answer') asked[step[1]]?.answer(step[2]);
    else if (step[0] === 'wait') now += step[1];
    else peeked = cache.peek(step[1]) ?? null;
    await settle();
    result.push({ asked: asked.slice(before).map((ask) => ask.paths), settled: [...settled].sort(), peeked });
  }
  return result;
}
const many = Array.from({ length: 512 }, (_unused, index) => `path-${index}`);
const cacheScripts: CacheStep[][] = [
  [['resolve', ['there', 'gone', 'there']], ['peek', 'there'], ['answer', 0, [true, false]], ['peek', 'there'], ['peek', 'gone'], ['wait', 2999], ['peek', 'gone'], ['wait', 1], ['peek', 'gone'], ['peek', 'there'], ['wait', 57000], ['peek', 'there'], ['resolve', ['there']]],
  [['resolve', ['a', 'b']], ['resolve', ['b', 'c']], ['resolve', ['a']], ['answer', 0, [true]], ['answer', 1, [true]], ['peek', 'b'], ['resolve', ['a', 'b', 'c']], ['resolve', []]],
  [['resolve', ['a']], ['resolve', ['a', 'b']], ['answer', 0, null], ['resolve', ['a']], ['answer', 1, [true]], ['peek', 'b'], ['answer', 2, [true]], ['peek', 'a']],
  [['resolve', ['oldest']], ['answer', 0, [true]], ['resolve', many], ['answer', 1, many.map(() => true)], ['peek', 'oldest'], ['peek', 'path-0'], ['peek', 'path-511'], ['resolve', ['new']], ['answer', 2, [true]], ['peek', 'path-0'], ['peek', 'path-1']],
];
const cacheSteps = ({ below, pick }: Random): CacheStep[] => {
  let asks = 0;
  return Array.from({ length: 14 }, (): CacheStep => {
    const kind = below(8);
    if (kind < 3) { asks += 1; return ['resolve', Array.from({ length: 1 + below(3) }, () => pick(['a', 'b', 'c', 'd']))]; }
    if (kind < 6) return ['answer', below(asks + 1), below(5) === 0 ? null : [below(2) === 0, below(2) === 0]];
    if (kind < 7) return ['wait', pick([1, 2999, 3000, 60000])];
    return ['peek', pick(['a', 'b', 'c', 'd'])];
  });
};

type TipStep =
  | ['show', number] | ['leave'] | ['press'] | ['wheel'] | ['key', string, boolean] | ['scroll', 'document' | 'around' | 'elsewhere']
  | ['resize'] | ['blur'] | ['wait', number] | ['dispose'] | ['claim'] | ['release', boolean] | ['detach', boolean];
const hovers: LinkHover[] = [
  { event: { clientY: 5 }, range: { start: { x: 1, y: 1 }, end: { x: 4, y: 1 } }, kind: 'url' },
  { event: { clientY: 100 }, range: { start: { x: 30, y: 6 }, end: { x: 6, y: 8 } }, kind: 'url', osc8Uri: 'https://example.com/a' },
  { event: { clientY: 100 }, range: { start: { x: 30, y: 6 }, end: { x: 6, y: 8 } }, kind: 'url', osc8Uri: 'https://example.com/b' },
  { event: { clientY: 150 }, range: { start: { x: 38, y: 10 }, end: { x: 40, y: 10 } }, kind: 'path' },
  { event: { clientY: 5 }, range: { start: { x: 1, y: 40 }, end: { x: 4, y: 40 } }, kind: 'url' },
];
function driveTip(available: boolean, steps: TipStep[]) {
  return withClock((clock) => {
    resetTipStateForTests();
    const body = new FakeNode();
    const windowListeners = new Map<string, Set<(event: unknown) => void>>();
    const elementListeners = new Map<string, (event: unknown) => void>();
    const view = {
      addEventListener: (type: string, listener: (event: unknown) => void) => { windowListeners.set(type, (windowListeners.get(type) ?? new Set()).add(listener)); },
      removeEventListener: (type: string, listener: (event: unknown) => void) => { windowListeners.get(type)?.delete(listener); },
      innerWidth: 1000,
      innerHeight: 800,
    };
    const dispatch = (type: string, event: unknown) => { for (const listener of [...windowListeners.get(type) ?? []]) listener(event); };
    const ownerDocument = { createElement: () => new FakeNode(), body, defaultView: view };
    const element = {
      isConnected: true,
      ownerDocument,
      addEventListener: (type: string, listener: (event: unknown) => void) => { elementListeners.set(type, listener); },
      querySelector: () => ({ getBoundingClientRect: () => ({ left: 0, top: 0, width: 400, height: 160 }) }),
    };
    let described = 0;
    let closedOther = 0;
    const other = () => { closedOther += 1; releaseTip(other, true, clock.now()); };
    const tip = createTerminalLinkTip({ element, cols: 40, rows: 10, buffer: { active: { viewportY: 0 } } } as never, (hover) => {
      described += 1;
      return linkTipContent(hover.kind, planLinkActions('default', available, false).actions, hover.osc8Uri ?? null, false);
    });
    const around = new FakeNode();
    const elsewhere = Object.assign(new FakeNode(), { contains: () => false });
    return steps.map((step) => {
      described = 0;
      closedOther = 0;
      if (step[0] === 'show') tip.show(hovers[step[1]]);
      else if (step[0] === 'leave') tip.leave();
      else if (step[0] === 'press') elementListeners.get('mousedown')?.({});
      else if (step[0] === 'wheel') elementListeners.get('wheel')?.({});
      else if (step[0] === 'key') dispatch('keydown', { key: step[1], isComposing: step[2] });
      else if (step[0] === 'scroll') dispatch('scroll', { target: { document: ownerDocument, around, elsewhere }[step[1]] });
      else if (step[0] === 'resize' || step[0] === 'blur') dispatch(step[0], {});
      else if (step[0] === 'wait') clock.advance(step[1]);
      else if (step[0] === 'dispose') tip.dispose();
      else if (step[0] === 'claim') claimTip(other);
      else if (step[0] === 'detach') element.isConnected = !step[1];
      else releaseTip(other, step[1], clock.now());
      return { described, closedOther, tips: body.children.map(readTip) };
    });
  });
}
/** What a tip in the page shows, read back from its elements. */
function readTip(tip: FakeNode) {
  const isPart = (node: FakeNode, part: string) => node.attributes['data-tooltip-part'] === part;
  const isLabel = tip.attributes['data-shape'] === 'label';
  const cells = isLabel ? tip.children[0].children : tip.children[tip.children.length - 1].children;
  const rows = [];
  for (let index = 0; index < cells.length; index += 2) {
    const [text, keys] = [cells[index], cells[index + 1]];
    rows.push({ label: text.textContent, keys: keys.children.map((chip) => chip.textContent), target: text.attributes['data-link-target'] });
  }
  return {
    shape: tip.attributes['data-shape'],
    className: tip.className,
    destination: tip.children.find((child) => isPart(child, 'destination'))?.textContent ?? null,
    rows,
    left: Number.parseFloat(tip.style.left),
    top: Number.parseFloat(tip.style.top),
    side: tip.dataset.side,
  };
}
const tipSteps = ({ below, pick }: Random): TipStep[] => Array.from({ length: 18 }, (): TipStep => {
  const kind = below(20);
  if (kind < 7) return ['show', below(hovers.length)];
  if (kind < 10) return ['wait', pick([0, 200, 399, 400, 400])];
  if (kind < 13) return ['leave'];
  if (kind < 16) return pick<TipStep>([['press'], ['wheel'], ['key', 'Escape', false], ['key', 'Escape', true], ['key', 'a', false]]);
  if (kind < 18) return pick<TipStep>([['scroll', 'document'], ['scroll', 'around'], ['scroll', 'elsewhere'], ['resize'], ['blur']]);
  if (kind < 19) return pick<TipStep>([['claim'], ['release', true], ['release', false]]);
  return pick<TipStep>([['dispose'], ['detach', true], ['detach', false]]);
});

/** Every link of a screen, and what each click on it and a hover over it does. */
async function driveLinks(shown: Screen, session: string | null, clickOpens: LinkClickTarget, hasBrowser: boolean, claims: boolean, existing: string[] | null, revealed: boolean | null) {
  const log: string[] = [];
  useToastStore.setState({ toasts: [] });
  electronAPI.sessions = {
    resolveLinkPaths: async (sessionId: string, paths: string[]) => {
      log.push(`ask ${sessionId} ${paths.join(' ')}`);
      if (existing === null) throw new Error('no reply');
      return paths.map((path) => existing.includes(path));
    },
    revealLinkPath: async (sessionId: string, path: string) => {
      log.push(`reveal ${sessionId} ${path}`);
      if (revealed === null) throw new Error('failed');
      return revealed;
    },
  };
  const targets = createTerminalLinkTargets({
    getBrowser: () => (hasBrowser ? { open: (url) => { log.push(`kangentic ${url}`); } } : null),
    openExternal: (url) => { log.push(`default ${url}`); },
    readClickTarget: () => clickOpens,
  });
  const gesture = {
    noteLinkHover: (hover?: LinkHover) => { log.push(`hover ${JSON.stringify({ clientY: hover?.event.clientY, range: hover?.range, kind: hover?.kind, osc8Uri: hover?.osc8Uri })}`); },
    noteLinkLeave: () => { log.push('leave'); },
    attach: () => {},
    isClickingLink: () => false,
    opensOnRelease: (event: Click) => event.ctrlKey || event.metaKey || claims,
    onClaimReleased: () => {},
  };
  const providers: { provideLinks(row: number, callback: (links: undefined | { range: unknown; text: string; activate(event: unknown, text: string): void; hover?(event: unknown, text: string): void }[]) => void): void }[] = [];
  const buffer = bufferOf(shown);
  registerTerminalLinks({
    cols: shown.columns, buffer: { active: buffer }, element: undefined, registerLinkProvider: (provider: never) => { providers.push(provider); },
  } as never, gesture as never, session, targets);
  const rows = [];
  for (let row = 1; row <= Math.min(shown.lines.length, 4); row += 1) {
    for (const [index, provider] of providers.entries()) {
      const links = await new Promise<Parameters<Parameters<typeof provider.provideLinks>[1]>[0]>((resolve) => provider.provideLinks(row, resolve));
      for (const link of links ?? []) {
        link.hover?.({ clientY: row }, link.text);
        for (const click of [plain, clicks[3], clicks[5]]) link.activate(click, link.text);
        await settle();
      }
      rows.push({ row, provider: index, links: links?.map(({ range, text }) => ({ range, text })) ?? null, log: log.splice(0) });
    }
  }
  const handler = createTerminalLinkHandler(targets, gesture as never);
  for (const uri of ['https://example.com/x', 'file:///etc/hosts', 'nothing', 'javascript:alert(1)', 'vscode://file/etc/hosts', 'https://', '']) {
    for (const click of [plain, clicks[3], clicks[5]]) handler.activate(click as never, uri, {} as never);
  }
  handler.hover?.({ clientY: 7 } as never, 'https://example.com/x', { start: { x: 1, y: 2 }, end: { x: 3, y: 4 } });
  handler.leave?.({} as never, '', {} as never);
  return { rows, handler: log, toasts: useToastStore.getState().toasts.map(({ title, message, variant }) => ({ title, message, variant })) };
}
const linkScreens = [screens[2], screens[9], screens[21], screens[14], screen('src/real.ts:42 src/gone.ts https://example.com/a "my dir/b c.ts"')];
const existing = ['src/real.ts', `src/${repeat('e', 36)}file.ts`, 'my dir/a b.ts', 'src/next.ts', 'src/\u65e5\u672c.ts\u65e5'];

async function driveFilePlace(platform: string, copy: { path: string; shellName: string } | null | 'fails', sessionId: string | null, filePath: string, shellName: string | undefined) {
  const before = electronAPI.platform;
  const calls: string[][] = [];
  electronAPI.platform = platform;
  electronAPI.sessions = {
    copyFileToHost: async (...values: string[]) => {
      calls.push(values);
      if (copy === 'fails') throw new Error('The host is not connected.');
      return copy;
    },
  };
  useToastStore.setState({ toasts: [] });
  const place = await terminalFilePlace(sessionId, filePath, shellName);
  electronAPI.platform = before;
  const toasts = useToastStore.getState().toasts as unknown as Record<string, unknown>[];
  return { place, calls, toasts: toasts.map(({ title, message, reported, variant }) => ({ title, message, reported, variant })) };
}

const grid: CellGrid = { left: 100, top: 50, cellWidth: 8, cellHeight: 16, rows: 10, cols: 40, viewportY: 0 };
const ranges = [
  { start: { x: 5, y: 3 }, end: { x: 14, y: 3 } }, { start: { x: 30, y: 2 }, end: { x: 6, y: 4 } }, { start: { x: 1, y: 103 }, end: { x: 4, y: 103 } }, { start: { x: 1, y: 1 }, end: { x: 40, y: 12 } },
];
const grids = [grid, { ...grid, viewportY: 100 }, { ...grid, viewportY: 5 }, { ...grid, cellWidth: 0 }, { ...grid, cellHeight: 0 }, { ...grid, cellHeight: 15.5, cellWidth: 7.8 }];

const random = seeded(73);
const scripts = <Step>(count: number, make: (random: Random) => Step[]) => Array.from({ length: count }, () => make(random));

export default {
  'read-logical-line': {
    call: (shown: Screen, row: number) => {
      const line = readLogicalLine(bufferOf(shown), row, shown.columns);
      return {
        text: line.text,
        cells: line.cellOf.map((cell) => `${cell.row}:${cell.column}:${cell.width}`).join(' '),
        ranges: spans.map(([start, end]) => cellRangeOf(line, start, end)),
      };
    },
    inputs: rowsOf(everyScreen),
  },
  'read-range-text': {
    call: (shown: Screen, range: { start: { x: number; y: number }; end: { x: number; y: number } }) => readRangeText(bufferOf(shown), range, shown.columns),
    inputs: screens.slice(0, 7).flatMap((shown) => [[1, 1, 5, 1], [4, 1, 9, 2], [2, 6, 50, 9]].map(([x, y, endX, endY]) => [shown, { start: { x, y }, end: { x: endX, y: endY } }])),
  },
  'parse-links': { call: (text: string) => ({ urls: parseUrls(text), paths: parsePaths(text) }), inputs: [...texts, ...randomLines].map((text) => [text]) },
  'mouse-reports': { call: (report: string) => [isButtonReport(report), heldPressAfterReport(report, null), heldPressAfterReport(report, 'held')], inputs: reports.map((report) => [report]) },
  'link-gesture': {
    call: driveGesture,
    inputs: scripts(200, gestureSteps).map((steps, index) => [index % 2 === 0, steps]),
  },
  'link-path-cache': { call: driveCache, inputs: [...cacheScripts, ...scripts(100, cacheSteps)].map((steps) => [steps]) },
  'link-tip': { call: driveTip, inputs: scripts(250, tipSteps).map((steps, index) => [index % 3 !== 0, steps]) },
  'link-row-anchor': {
    call: (...values: Parameters<typeof linkRowAnchor>) => {
      const anchor = linkRowAnchor(...values);
      return anchor && [anchor.left, anchor.top, anchor.bottom, anchor.width];
    },
    inputs: ranges.flatMap((range) => grids.flatMap((of) => [40, 53, 69, 90, 100, 300].map((pointer) => [range, of, pointer]))),
  },
  'osc8-destination': {
    call: osc8Destination,
    inputs: [['https://a.example/x', 'canvas'], ['https://example.com/', ' https://example.com '], ['https://example.com', 'https://example.com/'], ['https://example.com//', 'https://example.com/'], ['/', ''], ['a', '\ufeffa\u0085']],
  },
  'terminal-links': {
    call: driveLinks,
    inputs: linkScreens.flatMap((shown, index) => [
      [shown, 'session-1', 'default', true, true, existing, index % 2 === 0],
      [shown, 'session-1', 'kangentic', true, false, existing, null],
      [shown, 'session-1', 'kangentic', false, true, null, true],
      [shown, null, 'default', false, true, existing, true],
      [shown, '', 'default', false, true, existing, true],
    ]),
  },
  'terminal-file-place': {
    call: driveFilePlace,
    inputs: ['win32', 'linux'].flatMap((platform) => [null, 'fails' as const, { path: '/srv/app/shot.png', shellName: 'bash' }].flatMap((copy) =>
      ['session-1', '', null].flatMap((session) => ['bash', 'powershell', '', undefined].map((shell) => [platform, copy, session, 'C:\\Users\\dev\\my shot.png', shell])))),
  },
};
