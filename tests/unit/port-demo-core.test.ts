/**
 * What stands in for the core under the web demo's page (`demo/core.mts`): the script is run here as the page runs it,
 * over a bridge of a few methods. A message it answers wrongly shows a visitor an empty part of the app.
 */
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { describe, expect, it, vi } from 'vitest';
import { buildCoreScript } from '../../demo/core.mts';
import { buildShapes } from '../../scripts/port-spec/shapes.mjs';
import { readTable } from '../../scripts/port-spec/table.mjs';

const REPO_ROOT = path.resolve(__dirname, '..', '..');

interface Channel {
  onmessage: ((message: ArrayBuffer | string) => void) | null;
}

interface DemoWindow {
  __TAURI__: { core: { invoke: (command: string, members?: Record<string, unknown>) => Promise<unknown>; Channel: new () => Channel } };
  __demoOpenQuestions: () => number;
  __demoUnanswered?: string[];
  __demoStart: { locale: string; computer: string };
  __demoShowLanguage?: (locale: string, texts?: string) => boolean;
  queryLocalFonts: () => Promise<Array<{ family: string }>>;
  __demoLoadLanguage: () => Promise<{ switchLanguage: (locale: string) => Promise<void> }>;
  __demoShowStartLanguage: () => Promise<void>;
}

interface OpenOptions {
  bootLocale?: string;
  clipboard?: { readText: () => Promise<string>; writeText: (text: string) => Promise<void> };
}

function openPage(loadFile: (address: string) => Promise<Response> = async () => { throw new Error('nothing loads here'); }, { bootLocale = 'en', clipboard }: OpenOptions = {}) {
  let exit: (sessionId: string) => void = () => { throw new Error('nobody hears an exit'); };
  const frames: Array<() => void> = [];
  let printOutput: (sessionId: string, data: string) => void = () => { throw new Error('nobody hears the output'); };
  const acknowledged: Array<[string, number]> = [];
  const page = {
    navigator: { clipboard },
    electronAPI: {
      platform: 'win32',
      arch: 'x64',
      language: { getBootLocale: () => bootLocale },
      font: { getAvailable: async () => ['Consolas'] },
      projects: { list: async () => [] },
      boardConfig: { onChanged: () => undefined },
      sessions: {
        onExit: (hear: typeof exit) => { exit = hear; },
        getScrollback: async () => 'before ',
        onData: (hear: typeof printOutput) => { printOutput = hear; },
        ackData: (sessionId: string, length: number) => { acknowledged.push([sessionId, length]); },
      },
    },
  };
  const problems = vi.fn();
  const context = vm.createContext({
    window: page, console: { error: problems, debug: () => undefined }, setTimeout, fetch: loadFile, TextEncoder, EventTarget, MessageEvent, btoa, atob,
    document: { documentElement: { lang: 'en' } }, requestAnimationFrame: (draw: () => void) => { frames.push(draw); },
  });
  vm.runInContext(buildCoreScript(REPO_ROOT, { de: '/assets/texts-de.txt' }), context);
  const demo = page as unknown as DemoWindow;
  const ask = (name: string, params: unknown = {}) => demo.__TAURI__.core.invoke('core_request', { name, params: JSON.stringify(params) });
  const drawFrames = (count: number): void => {
    for (let frame = 0; frame < count; frame += 1) for (const draw of frames.splice(0)) draw();
  };
  const listenForExit = (hear: (sessionId: string) => void): void => {
    (page.electronAPI.sessions.onExit as (hear: (sessionId: string) => void) => void)(hear);
  };
  return { demo, ask, problems, acknowledged, drawFrames, listenForExit, sendExit: (sessionId: string) => exit(sessionId), print: (sessionId: string, data: string) => printOutput(sessionId, data) };
}

/** What a terminal that joins gets, as text. */
async function join({ demo }: ReturnType<typeof openPage>, terminal: number): Promise<string[]> {
  const channel = new demo.__TAURI__.core.Channel();
  const drawn: string[] = [];
  channel.onmessage = (bytes) => { drawn.push(Buffer.from(bytes as ArrayBuffer).toString('utf8')); };
  await demo.__TAURI__.core.invoke('terminal_join', { terminal, updates: channel });
  return drawn;
}

describe('the core under the web demo', () => {
  it('knows the shapes the original\'s types have', () => {
    const { types, answers, pushes, missing } = buildShapes(REPO_ROOT, readTable(REPO_ROOT));
    const committed: unknown = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'demo', 'from-app', 'core-shapes.json'), 'utf8'));
    expect(committed, 'run node demo/from-app/record-core-shapes.mjs').toEqual(JSON.parse(JSON.stringify({ types, answers, pushes, missing })));
    // It reads the types of the whole app, which takes some seconds.
  }, 60_000);

  it('tells the page its computer and its language', () => {
    expect(openPage().demo.__demoStart).toEqual({ locale: 'en', computer: 'win32-x64' });
  });

  it('starts a frame of another language in English, and then shows its language', async () => {
    const loadFile = vi.fn(async () => new Response('Abbrechen\0'));
    const { demo } = openPage(loadFile, { bootLocale: 'de' });
    expect(demo.__demoStart.locale).toBe('en');
    const showLanguage = vi.fn(() => true);
    demo.__demoShowLanguage = showLanguage;
    await demo.__demoShowStartLanguage();
    expect(showLanguage.mock.calls).toEqual([['de', 'Abbrechen\0']]);

    const english = openPage(loadFile);
    english.demo.__demoShowLanguage = showLanguage;
    await english.demo.__demoShowStartLanguage();
    expect(showLanguage).toHaveBeenCalledTimes(1);
    expect(loadFile).toHaveBeenCalledTimes(1);
  });

  it('copies and pastes with the clipboard of the browser, where the page asks its window for it', async () => {
    let onComputer = 'from another program';
    const clipboard = { readText: async () => onComputer, writeText: async (text: string) => { onComputer = text; } };
    const { invoke } = openPage(undefined, { clipboard }).demo.__TAURI__.core;
    // The page puts functions of its own there, which ask the window. So these must not be asked again.
    clipboard.readText = async () => { throw new Error('asks itself'); };
    clipboard.writeText = clipboard.readText as unknown as typeof clipboard.writeText;
    expect(await invoke('clipboard_read')).toBe('from another program');
    expect(await invoke('clipboard_write', { text: 'copied' })).toBeNull();
    expect(onComputer).toBe('copied');
  });

  it('tells a refusal of the browser as text, and keeps the copied text itself where there is no clipboard', async () => {
    const refused = async () => { throw new Error('not allowed'); };
    const { invoke } = openPage(undefined, { clipboard: { readText: refused, writeText: refused } }).demo.__TAURI__.core;
    await expect(invoke('clipboard_read')).rejects.toBe('not allowed');
    await expect(invoke('clipboard_write', { text: 'copied' })).rejects.toBe('not allowed');
    const alone = openPage().demo.__TAURI__.core;
    await alone.invoke('clipboard_write', { text: 'copied' });
    expect(await alone.invoke('clipboard_read')).toBe('copied');
  });

  it('answers a page that asks its window for the fonts', async () => {
    expect(await openPage().demo.__TAURI__.core.invoke('font_families')).toEqual(['Consolas']);
  });

  it('names the fonts of the sample install, so that no visitor is asked for the ones of their computer', async () => {
    expect(await openPage().demo.queryLocalFonts()).toEqual([{ family: 'Consolas' }]);
  });

  it('loads a language when somebody picks it, and English never', async () => {
    const loadFile = vi.fn(async () => new Response('Abbrechen\0'));
    const { demo } = openPage(loadFile);
    const showLanguage = vi.fn(() => true);
    demo.__demoShowLanguage = showLanguage;
    const { switchLanguage } = await demo.__demoLoadLanguage();
    expect(loadFile).not.toHaveBeenCalled();
    await switchLanguage('de');
    await switchLanguage('en');
    expect(loadFile.mock.calls).toEqual([['/assets/texts-de.txt']]);
    expect(showLanguage.mock.calls).toEqual([['de', 'Abbrechen\0'], ['en', undefined]]);
  });

  it('refuses a language whose texts did not load, so that the app says so', async () => {
    const { demo } = openPage(async () => new Response('', { status: 404 }));
    demo.__demoShowLanguage = () => true;
    const { switchLanguage } = await demo.__demoLoadLanguage();
    await expect(switchLanguage('de')).rejects.toThrow('did not load (404)');
  });

  it('keeps what a session prints between its snapshot and its terminal', async () => {
    const page = openPage();
    const { data, place } = JSON.parse(String(await page.ask('pty-host:snapshot', { sessionId: 'one' }))) as { data: string; place: { terminal: number } };
    expect(data).toBe('before ');
    page.print('one', 'between ');
    page.print('two', 'of another');
    const drawn = await join(page, place.terminal);
    page.print('one', 'after');
    expect(drawn).toEqual(['between ', 'after']);
    // Nobody draws the other one, and its session would wait for ever.
    expect(page.acknowledged).toEqual([['two', 'of another'.length]]);
  });

  it('lets a session go on whose terminal never came', async () => {
    const page = openPage();
    await page.ask('pty-host:snapshot', { sessionId: 'one' });
    page.print('one', 'lost');
    await page.ask('pty-host:snapshot', { sessionId: 'one' });
    expect(page.acknowledged).toEqual([['one', 4]]);
  });

  it('names a message it has no answer for, so that a demo test can fail on it', async () => {
    const page = openPage();
    await expect(page.ask('no-such:message')).rejects.toBeTruthy();
    await expect(page.demo.__TAURI__.core.invoke('no_such_command')).rejects.toBeTruthy();
    expect(page.demo.__demoUnanswered).toEqual(['no-message: no-such:message', 'no-command: no_such_command']);
    expect(page.problems).toHaveBeenCalledTimes(2);
  });

  it('holds a push of the start back until the page has its board and all it asked for', async () => {
    const page = openPage();
    const heard: string[] = [];
    page.listenForExit((sessionId) => heard.push(sessionId));
    page.sendExit('one');
    page.drawFrames(5);
    expect(heard).toEqual([]);
    const answers = [page.ask('firstApp.boardCanBeUsed'), page.ask('pty-host:snapshot', { sessionId: 'one' })];
    page.drawFrames(5);
    expect(heard).toEqual([]);
    await Promise.all(answers);
    page.drawFrames(3);
    expect(heard).toEqual(['one']);
    page.sendExit('two');
    expect(heard).toEqual(['one', 'two']);
  });

  it('counts the questions that wait, a refused one too', async () => {
    const page = openPage();
    const answers = [page.ask('pty-host:snapshot', { sessionId: 'one' }), page.ask('no-such:message').catch(() => null)];
    expect(page.demo.__demoOpenQuestions()).toBe(2);
    await Promise.all(answers);
    expect(page.demo.__demoOpenQuestions()).toBe(0);
  });
});
