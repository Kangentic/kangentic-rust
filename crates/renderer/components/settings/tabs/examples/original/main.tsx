/**
 * The original's tabs, on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the port's. TypeScript,
 * because the original is. `node scripts/port-walk-serve.mjs <port>` serves it at
 * `/crates/renderer/components/settings/tabs/examples/original/index.html`, and `?theme=light` shows another theme.
 */
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../../src/renderer/index.css';
import type { Answers, Stage, Walk } from '../../../../../../../scripts/port-walk';
import { SettingsContent } from '../../../../../../../src/renderer/components/settings/AppSettingsPanel';
import { activateLocale } from '../../../../../../../src/renderer/i18n';
import { useConfigStore } from '../../../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../../../src/renderer/stores/project-store';
import { useToastStore } from '../../../../../../../src/renderer/stores/toast-store';
import { applyBoardPromptChange, type BoardPromptChange, type BoardPromptFiles } from '../../../../../../../src/shared/board/board-prompts';
import { translateText } from '../../../../../../../src/renderer/i18n/translate';
import { invalidateGitBranchesCache } from '../../../../../../../src/renderer/utils/git-branches';
import { invalidateProjectProbeCache } from '../../../../../../../src/renderer/utils/project-probe';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../../src/renderer/utils/renderer-failure';
import { deepMerge, deepMergeConfig } from '../../../../../../../src/shared/config/object-utils';
import { fill, startOver, type TabState } from '../../fixtures/record/state';

const PAGE_CLASS = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'} no-motion`;
/** The time in both pages. */
const NOW = Date.parse('2026-11-02T09:05:00.000Z');
Date.now = () => NOW;
/** A sound is written down and not heard. */
class SilentAudio extends EventTarget {
  constructor(private readonly url: string) { super(); }
  play() { heard.push(['play', [/(\w+)\.wav/.exec(this.url)?.[1] ?? this.url]]); return Promise.resolve(); }
  pause() {}
}
window.Audio = SilentAudio as unknown as typeof Audio;

type Plain = Record<string, unknown>;
let heard: unknown[] = [];
let answers: Answers = {};
/** What main keeps, as `MainProcess` of `../pages/desk.rs` does. */
let global: Plain = {};
const overrides = new Map<string, Plain>();
/** The board files, as `BoardFiles` of `../pages/board_desk.rs` keeps them. */
let shortcuts: { team: Plain[]; local: Plain[] } = { team: [], local: [] };
let prompts: BoardPromptFiles = { team: [], local: [] };
let ids = 0;
crypto.randomUUID = () => `id-${++ids}` as ReturnType<typeof crypto.randomUUID>;
const pushPrompts = () => {
  for (const hear of listeners.get('boardConfig.onPromptsChanged') ?? []) hear(useConfigStore.getState().projectSettingsPath);
};
/** Who listens to what main sends by itself, by the name of the method that began it. */
const listeners = new Map<string, Set<(...given: unknown[]) => void>>();

/** The maps the tabs save that main replaces whole: a part of `CONFIG_DICTIONARY_PATHS` of `config-manager.ts`. */
const REPLACED_WHOLE = ['agent.cliPaths', 'agent.executionServers', 'agent.execution', 'agent.launchOptions', 'hotkeyOverrides', 'terminal.colors'];
const merged = (base: Plain, over: Plain) => deepMergeConfig(base as never, over as never) as Plain;

/** The settings, which main remembers. A walk can still say how writing them goes. */
const KEPT: Record<string, (...given: never[]) => unknown> = {
  'config.set': (patch: Plain) => { global = deepMerge(global, patch, { replaceFlatMaps: false, dictionaryPaths: REPLACED_WHOLE }); return { persisted: true }; },
  'localArtifacts.saveDesignGuide': ({ changes }: Plain) => { global = deepMerge(global, { artifacts: { designGuideChanges: changes } }); return { persisted: true }; },
  'boardConfig.setShortcuts': (rows: Plain[], target: 'team' | 'local') => { shortcuts[target] = rows; },
  'boardConfig.applyPromptChange': (_path: string, change: BoardPromptChange) => {
    const result = applyBoardPromptChange(prompts, change, translateText);
    if (result.ok) { prompts = result.files; pushPrompts(); }
    return result;
  },
  'config.setProjectOverridesByPath': (path: string, own: Plain) => { overrides.set(path, own); return { persisted: true }; },
};
const READ: Record<string, (...given: never[]) => unknown> = {
  'config.get': () => merged(global, overrides.get(useProjectStore.getState().currentProject?.path ?? '') ?? {}),
  'config.getGlobal': () => global,
  'boardConfig.getShortcuts': () => (['team', 'local'] as const).flatMap((source) => shortcuts[source].map((row) => ({ ...row, source }))),
  'boardConfig.getPrompts': () => prompts,
  'config.getProjectOverridesByPath': (path: string) => overrides.get(path) ?? null,
};

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  for (const [area, methods] of Object.entries(api)) {
    if (area === 'popOut' || typeof methods !== 'object' || methods === null) continue;
    for (const [method, does] of Object.entries(methods)) {
      if (typeof does !== 'function') continue;
      const name = `${area}.${method}`;
      if (/^on[A-Z]/.test(method)) {
        methods[method] = (hear: (...given: unknown[]) => void) => {
          const hearing = listeners.get(name) ?? new Set();
          listeners.set(name, hearing.add(hear));
          return () => { hearing.delete(hear); };
        };
        continue;
      }
      methods[method] = (...given: unknown[]) => {
        // With a project named it is one of the questions a walk answers.
        if (name in READ && (name !== 'config.get' || given.length === 0)) return Promise.resolve(structuredClone(READ[name](...given as never[])));
        while (given.length > 0 && given.at(-1) === undefined) given.pop();
        heard.push([name, given]);
        const answer = answers[name];
        if (!answer) return name in KEPT ? Promise.resolve(KEPT[name](...given as never[])) : new Promise(() => {});
        const says = () => ('error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve(structuredClone(answer.ok)));
        return answer.after ? new Promise((resolve) => { setTimeout(resolve, answer.after); }).then(says) : says();
      };
    }
  }
}

function fillAll(state: TabState) {
  fill(state);
  global = structuredClone(useConfigStore.getState().globalConfig) as unknown as Plain;
  const { projectSettingsPath, projectOverrides } = useConfigStore.getState();
  if (projectSettingsPath && projectOverrides) overrides.set(projectSettingsPath, structuredClone(projectOverrides) as unknown as Plain);
  if (state.shortcuts) {
    const from = (wanted: string) => state.shortcuts!.filter(({ source }) => source === wanted).map(({ source: _source, ...row }) => row as unknown as Plain);
    shortcuts = { team: from('team'), local: from('local') };
  }
  if (state.prompts) { prompts = state.prompts; pushPrompts(); }
  const { push } = state as { push?: [string, unknown][] };
  for (const [name, told] of push ?? []) for (const hear of listeners.get(name) ?? []) hear(told);
}

function clear() {
  startOver();
  (useToastStore as unknown as { setState: (state: unknown, replace: true) => void }).setState(useToastStore.getInitialState(), true);
  overrides.clear();
  shortcuts = { team: [], local: [] };
  prompts = { team: [], local: [] };
  ids = 0;
  invalidateGitBranchesCache();
  invalidateProjectProbeCache();
  resetRendererFailureReports();
  // A theme that a walk picked was painted.
  document.documentElement.className = PAGE_CLASS;
}

const navigate = (tab: string) => { heard.push(['navigate', [tab]]); };

function Walked() {
  const [shown, setShown] = useState<{ walk: Walk | null; turn: number }>({ walk: null, turn: 0 });
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setShown(({ turn }) => ({ walk: null, turn })));
      clear();
      heard = [];
      answers = walk?.answers ?? {};
      fillAll((walk?.state ?? {}) as TabState);
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1 })));
    },
    set: (state) => flushSync(() => fillAll(JSON.parse(state) as TabState)),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message]);
      return JSON.stringify({ asked: heard.splice(0), toasts });
    },
  };
  Object.assign(window, { stage });
  const { walk, turn } = shown;
  const { shells, fonts } = (walk?.state ?? {}) as { shells?: never[]; fonts?: string[] };
  return (
    <main data-walk="true">
      {walk && (
        <div key={turn} style={{ width: `${walk.width ?? 544}px`, margin: '24px' }}>
          <SettingsContent activeTab={walk.draw} isSearching={false} searchQuery="" matchingTabs={[]} navigateToTab={navigate} shells={shells ?? []} fonts={fonts ?? []} />
        </div>
      )}
    </main>
  );
}

document.documentElement.className = PAGE_CLASS;
holdMain();
setRendererFailureSink((_, { area, op }) => { heard.push(['report', [area, op]]); });
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
