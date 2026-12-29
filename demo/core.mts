/**
 * The script that stands in for the app's core in the web demo. It answers the page's messages from the same mock the
 * screen tests have (`scripts/port-spec/page-core.mjs`), which `demo/boot.js` and the seed have filled by then. So it is
 * the last script ahead of the app's program.
 *
 * JavaScript, because the mock it asks is, and because it stands where the window's own script stands.
 */
import path from 'node:path';
import { readFileSync } from 'node:fs';
import { installScript } from '../scripts/port-spec/page-core.mjs';
import { readTable } from '../scripts/port-spec/table.mjs';

/** The page keeps what nobody answers, and `tests/demo/` fails on any. A member that a row lacks is filled in, and no fault. */
function noteUnanswered(kind: string, about: string): void {
  if (kind === 'filled') return;
  const page = window as unknown as { __demoUnanswered?: string[] };
  page.__demoUnanswered = page.__demoUnanswered ?? [];
  page.__demoUnanswered.push(`${kind}: ${about}`);
  console.error(`[kangentic-demo] the core's stand-in has no answer: ${kind} ${about}`);
}

/**
 * Counts the questions that wait for their answer. `demo/boot.js` calls no frame ready while there is one.
 *
 * And holds back what a scene has pushed at its start. The mock sends it as soon as somebody listens, and the page
 * listens before it knows its projects, so it would drop the push. It hears it once its board is there.
 */
function countQuestions(): void {
  type Invoke = (command: string, members?: { name?: string }) => Promise<unknown>;
  const page = window as unknown as { __TAURI__: { core: { invoke: Invoke } }; electronAPI: Record<'sessions' | 'boardConfig', Record<string, unknown>>; __demoOpenQuestions?: () => number };
  const core = page.__TAURI__.core;
  const invoke = core.invoke;
  let open = 0;
  let hasBoard = false;
  const held: Array<() => void> = [];
  const hearHeld = (quietFrames: number): void => {
    if (quietFrames < 3) {
      requestAnimationFrame(() => hearHeld(open === 0 ? quietFrames + 1 : 0));
      return;
    }
    hasBoard = true;
    for (const hear of held.splice(0)) hear();
  };
  const holdBack = (group: Record<string, unknown>, name: string): void => {
    const listen = group[name] as (hear: (...pushed: unknown[]) => void) => () => void;
    group[name] = (hear: (...pushed: unknown[]) => void) => listen.call(group, (...pushed) => {
      if (hasBoard) hear(...pushed);
      else held.push(() => hear(...pushed));
    });
  };
  holdBack(page.electronAPI.sessions, 'onExit');
  holdBack(page.electronAPI.boardConfig, 'onChanged');
  core.invoke = (command, members) => {
    if (members?.name === 'firstApp.boardCanBeUsed') hearHeld(0);
    open += 1;
    return invoke(command, members).finally(() => { open -= 1; });
  };
  page.__demoOpenQuestions = () => open;
}

/** What a window of the app tells its page at the start, its fonts, and the language switch (`crates/port-tools/demo-page`). */
function installStart(languageFiles: Record<string, string>): void {
  interface DemoPage {
    electronAPI: { platform: string; arch?: string; language: { getBootLocale: () => string }; font: { getAvailable: () => Promise<string[]> } };
    queryLocalFonts?: () => Promise<Array<{ family: string }>>;
    __demoStart?: { locale: string; computer: string };
    __demoShowLanguage?: (locale: string, texts?: string) => boolean;
    __demoLoadLanguage?: () => Promise<{ switchLanguage: (locale: string) => Promise<void> }>;
    __demoProgramRuns?: () => boolean;
  }
  const page = window as unknown as DemoPage;
  page.__demoStart = {
    locale: page.electronAPI.language.getBootLocale(),
    computer: `${page.electronAPI.platform}-${page.electronAPI.arch ?? 'x64'}`,
  };
  // The page asks the browser for the fonts of the computer. A visitor would be asked for leave, and a figure has none.
  page.queryLocalFonts = async () => (await page.electronAPI.font.getAvailable()).map((family) => ({ family }));
  // The program puts the switch there as it draws for the first time.
  page.__demoProgramRuns = () => typeof page.__demoShowLanguage === 'function';
  const switchLanguage = async (locale: string): Promise<void> => {
    // The program has English alone. Another language is a file, which only a visitor who picks it loads.
    let texts: string | undefined;
    if (languageFiles[locale] !== undefined) {
      const answer = await fetch(languageFiles[locale]);
      if (!answer.ok) throw new Error(`the texts of ${locale} did not load (${answer.status})`);
      texts = await answer.text();
    }
    if (!page.__demoShowLanguage?.(locale, texts)) throw new Error(`the page cannot show the language ${locale}`);
  };
  page.__demoLoadLanguage = async () => ({ switchLanguage });
}

/** `languageFiles` has the address of each language's texts, by its code. */
export function buildCoreScript(repoRoot: string, languageFiles: Record<string, string>): string {
  const shapes = JSON.parse(readFileSync(path.join(repoRoot, 'demo', 'from-app', 'core-shapes.json'), 'utf8')) as object;
  const later = `(${countQuestions.toString()})();\n(${installStart.toString()})(${JSON.stringify(languageFiles)});\n`;
  return `${installScript(readTable(repoRoot), shapes, noteUnanswered)}\n${later}`;
}
