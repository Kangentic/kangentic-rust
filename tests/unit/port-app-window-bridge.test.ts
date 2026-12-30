/**
 * The two scripts that the app's own page calls the app through on Linux and macOS: `bridge.js` and `calls.js` of
 * `crates/main/browser/app-window`. The Rust side has its own tests, and only the real window runs these two. So they are run
 * here as a page runs them, and held to the numbers and names that the Rust side reads.
 *
 * What a command gets is what Tauri's own script for calls (`process-ipc-message-fn.js`) would send it.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { beforeEach, describe, expect, it } from 'vitest';

const SOURCES = path.resolve(__dirname, '../../crates/main/browser/app-window/src');
const read = (name: string) => readFileSync(path.join(SOURCES, name), 'utf8');

/** The numbers of `enum Kind`, by name. */
function kindsOfApp(): Record<string, number> {
  const body = /pub enum Kind \{([\s\S]*?)\n\}/.exec(read('calls.rs'))?.[1] ?? '';
  return Object.fromEntries([...body.matchAll(/^\s*(\w+) = (\d+),/gm)].map((match) => [match[1], Number(match[2])]));
}

/** The names in the head of a call, as serde reads them. */
function headOfApp(): string[] {
  const body = /struct Head \{([\s\S]*?)\n\}/.exec(read('calls.rs'))?.[1] ?? '';
  return [...body.matchAll(/^\s*(\w+):/gm)].map((match) => match[1].replace(/_(\w)/g, (_, letter: string) => letter.toUpperCase()));
}

/** A word of the page that is no call. */
const wordOfApp = (name: string) => new RegExp(`const ${name}: &str = "(\\w+)";`).exec(read('page.rs'))?.[1];

type Hears = (kind: number, number: number, index: number, value: string | ArrayBuffer) => void;

/** A page with what Tauri and the browser put into it, and both scripts run in their order. */
function openPage() {
  const sent: string[] = [];
  const ran: [number, unknown][] = [];
  const onLoad: (() => void)[] = [];
  const context = vm.createContext({
    Headers,
    addEventListener: (event: string, listener: () => void) => {
      if (event === 'load') onLoad.push(listener);
    },
    __TAURI_INTERNALS__: { runCallback: (number: number, value: unknown) => ran.push([number, value]) },
  });
  vm.runInContext('globalThis.window = globalThis;', context);
  const build = vm.runInContext(read('bridge.js'), context) as (call: (text: string) => void) => Hears;
  const hears = build((text) => sent.push(text));
  vm.runInContext(read('calls.js').replace('__INVOKE_KEY__', '"a key"'), context);
  return { context, sent, ran, onLoad, hears };
}

describe('the bridge of the app\'s own page', () => {
  let page: ReturnType<typeof openPage>;
  beforeEach(() => {
    page = openPage();
  });

  /** Calls a command with this payload, written in the page's own words, and reads what left the page. */
  function post(payload: string, options = 'undefined') {
    vm.runInContext(
      `__TAURI_INTERNALS__.postMessage({ cmd: 'save', callback: 4294967295, error: 7, payload: ${payload}, options: ${options} });`,
      page.context,
    );
    const text = page.sent[page.sent.length - 1];
    const end = text.indexOf('\n');
    return { head: JSON.parse(text.slice(0, end)), body: JSON.parse(text.slice(end + 1)) };
  }

  it('says that it begins and that it is loaded, and leaves no way to call the app behind', () => {
    expect(page.sent).toEqual([wordOfApp('BEGINS')]);
    for (const listener of page.onLoad) listener();
    expect(page.sent).toEqual([wordOfApp('BEGINS'), wordOfApp('LOADED')]);
    expect(vm.runInContext('typeof window.__KANGENTIC_CALL__', page.context)).toBe('undefined');
  });

  it('gives each kind of word of the app to the function that waits for it', () => {
    const kinds = kindsOfApp();
    expect(Object.keys(kinds).sort()).toEqual(['ChannelBytes', 'ChannelJson', 'Json', 'Plain', 'Script']);
    const bytes = new ArrayBuffer(3);
    // Tauri's number 4294967295 travels as -1.
    page.hears(kinds.Json, -1, 0, '{"one":[1]}');
    page.hears(kinds.Plain, 2, 0, '{"one":[1]}');
    page.hears(kinds.Plain, 3, 0, bytes);
    page.hears(kinds.ChannelJson, 4, 5, '{"two":2}');
    page.hears(kinds.ChannelBytes, -2147483648, 6, bytes);
    page.hears(kinds.Script, 0, 0, 'globalThis.ran = 1;');
    expect(page.ran).toEqual([
      [4294967295, { one: [1] }],
      [2, '{"one":[1]}'],
      [3, bytes],
      [4, { message: { two: 2 }, index: 5 }],
      [2147483648, { message: bytes, index: 6 }],
    ]);
    expect(vm.runInContext('ran', page.context)).toBe(1);
  });

  it('writes a call as a head that the app reads, a new line, and what the command gets', () => {
    const { head, body } = post('{ text: "a\\nb \\u00e9" }', '{ headers: { "x-own": "1" } }');
    expect(Object.keys(head).sort()).toEqual(headOfApp().sort());
    expect(head).toEqual({ cmd: 'save', callback: 4294967295, error: 7, key: 'a key', headers: [['x-own', '1']], isBytes: false });
    expect(body).toEqual({ text: 'a\nb \u00e9' });
  });

  it.each([
    ['a view into the middle of a buffer', 'new Uint8Array(new Uint8Array([9, 0, 255, 10, 9]).buffer, 1, 3)'],
    ['a buffer', 'new Uint8Array([0, 255, 10]).buffer'],
    ['a list', '[0, 255, 10]'],
  ])('sends the bytes of %s as bytes', (_, payload) => {
    const { head, body } = post(payload);
    expect(head.isBytes).toBe(true);
    expect(body).toEqual([0, 255, 10]);
  });

  it('writes maps, bytes and channels inside a payload as Tauri does', () => {
    const { head, body } = post(
      '{ map: new Map([["a", new Uint8Array([1, 2])]]), raw: new Uint8Array([3]).buffer, channel: { __TAURI_TO_IPC_KEY__: () => "__CHANNEL__:8" }, none: null }',
    );
    expect(head.isBytes).toBe(false);
    expect(body).toEqual({ map: { a: [1, 2] }, raw: [3], channel: '__CHANNEL__:8', none: null });
  });
});
