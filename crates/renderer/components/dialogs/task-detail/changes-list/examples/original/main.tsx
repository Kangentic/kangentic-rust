/**
 * The original's parts around a diff, on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the
 * port's. TypeScript, because the original is. `node scripts/port-walk-serve.mjs <free port>` serves it at
 * `/crates/renderer/components/dialogs/task-detail/changes-list/examples/original/index.html`, and `?theme=light` shows another theme.
 *
 * What the panel around a part would keep, such as the file that shows, is kept in the walk's `props`. Each change is
 * told, and goes back in as a property.
 */
import { useEffect, useMemo, useRef, useState, type ComponentProps, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../../../src/renderer/index.css';
import { ChangesHistorySection } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/ChangesHistorySection';
import { ChangesNextStep, type ChangesNextStepStaging } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/ChangesNextStep';
import { ChangesPanelSkeleton } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/ChangesPanelSkeleton';
import { ChangesPullRequestSection } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/ChangesPullRequestSection';
import { ChangesRailSection } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/ChangesRailSection';
import { CommitSelectionBar } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/CommitSelectionBar';
import { FileTreePanel } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/FileTreePanel';
import { CommitGraphPanel } from '../../../../../../../../src/renderer/components/dialogs/task-detail/graph/CommitGraphPanel';
import { WindowDictation } from '../../../../../../../../src/renderer/components/dictation/WindowDictation';
import type { GitActions } from '../../../../../../../../src/renderer/components/dialogs/git/useGitActions';
import { activateLocale } from '../../../../../../../../src/renderer/i18n';
import { useConfigStore } from '../../../../../../../../src/renderer/stores/config-store';
import { useDictationStore } from '../../../../../../../../src/renderer/stores/dictation-store';
import { useToastStore } from '../../../../../../../../src/renderer/stores/toast-store';
import { registerTerminalAnchor } from '../../../../../../../../src/renderer/utils/terminal-anchor-registry';
import type { Answers, Stage, State, Walk } from '../../../../../../../../scripts/port-walk';

/** The time in both pages. */
const NOW = Date.parse('2026-11-02T09:05:00.000Z');
Date.now = () => NOW;

type Props = Record<string, unknown>;

let heard: unknown[] = [];
let answers: Answers = {};
let diffListeners: (() => void)[] = [];
let change: (props: Props) => void = () => {};
const tell = (name: string, value: unknown = null) => { heard.push(['told', [name, value]]); };

/** The port leaves out what has no value. */
const given = (value: unknown): unknown => {
  if (Array.isArray(value)) return value.map(given);
  if (value === null || typeof value !== 'object') return value;
  return Object.fromEntries(Object.entries(value).filter(([, member]) => member !== null && member !== undefined).map(([key, member]) => [key, given(member)]));
};

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  for (const area of ['config', 'dictation', 'git', 'shell']) {
    for (const [method, does] of Object.entries(api[area] ?? {})) {
      if (typeof does !== 'function' || method.startsWith('on')) continue;
      const name = `${area}.${method}`;
      api[area][method] = (...args: unknown[]) => {
        // The port's window hears nobody speak, and `ui-common` asks about a sign-in through its app.
        if (area !== 'dictation' && method !== 'prSignInsMissing') heard.push([name, args.map(given)]);
        const answer = answers[name];
        if (!answer) return new Promise(() => {});
        const says = () => ('error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve(structuredClone(answer.ok)));
        return answer.after ? new Promise((resolve) => { setTimeout(resolve, answer.after); }).then(says) : says();
      };
    }
  }
  api.git.onDiffChanged = (listener: () => void) => {
    diffListeners.push(listener);
    return () => { diffListeners = diffListeners.filter((other) => other !== listener); };
  };
  navigator.clipboard.writeText = (text) => {
    heard.push(['clipboard', [text]]);
    return Promise.resolve();
  };
}

function fill(state: State) {
  if (state.config) useConfigStore.setState(({ config }) => ({ config: { ...config, ...(state.config as object) } }));
  if (state.diffChanged) [...diffListeners].forEach((run) => run());
  if (state.props) change(state.props as Props);
  if (state.dictation) {
    const { at, ...dictation } = state.dictation as { at?: string };
    const element = at ? document.querySelector(`[data-testid="${at}"]`) : null;
    const target = at === 'rich' ? { contentEditableElement: element } : { targetElement: element };
    useDictationStore.setState({ ...useDictationStore.getInitialState(), ...dictation, ...target } as never, true);
  }
}

function startOver() {
  for (const store of [useConfigStore, useDictationStore, useToastStore]) {
    (store as { setState: (state: unknown, replace: true) => void }).setState((store as { getInitialState: () => unknown }).getInitialState(), true);
  }
}

const NOTHING_TO_DO = {
  nextStep: null, busy: null, disabledReason: null, commitDisabledReason: null, pushDisabledReason: null, pullDisabledReason: null, pushTip: null, pullTip: null, createPullRequestDisabledReason: null,
};

const DRAWS: Record<string, (given: { props: Props }) => ReactNode> = {
  files: function Shown({ props }) {
    const { height, viewedFiles, staging, selection, hasScope, hasHistory, opensWindow, picks, ...rest } = props as {
      height?: number; viewedFiles?: string[]; staging?: { busy: boolean; disabledReason: string | null }; hasScope?: boolean; hasHistory?: boolean; opensWindow?: boolean; picks?: boolean;
      selection?: Pick<ComponentProps<typeof CommitSelectionBar>, 'shortHash' | 'subject' | 'backLabel'> | null;
    };
    const viewed = useMemo(() => new Set(viewedFiles), [viewedFiles]);
    const panel = { files: [], selectedFile: null, totalInsertions: 0, totalDeletions: 0, ...rest } as unknown as Pick<ComponentProps<typeof FileTreePanel>, 'files' | 'selectedFile' | 'totalInsertions' | 'totalDeletions'>;
    return (
      <div style={{ height: `${height ?? 420}px` }}>
        <FileTreePanel
          {...panel}
          viewedFiles={viewed}
          onSelect={(path, group) => { tell('select', [path, group ?? null]); change({ selectedFile: path, selectedGroup: group ?? 'changes' }); }}
          onPickFiles={picks ? (picked) => { tell('pick', picked); change({ pickedFiles: picked }); } : undefined}
          onToggleViewed={(path) => {
            tell('viewed', path);
            change({ viewedFiles: viewed.has(path) ? [...viewed].filter((other) => other !== path) : [...viewed, path] });
          }}
          staging={staging && { ...staging, stage: (paths, staged) => tell('stage', [paths, staged]), requestDiscard: (path, restoresTo) => tell('discard', [path, restoresTo]) }}
          selection={selection ? <CommitSelectionBar {...selection} onClose={() => { tell('close'); change({ selection: null }); }} /> : undefined}
          onScopeChange={hasScope ? (scope) => { tell('scope', scope); change({ scope }); } : undefined}
          onSelectHistoryCommit={hasHistory ? (path, commit) => tell('history', [path, commit.hash]) : undefined}
          onOpenInNewWindow={opensWindow ? (path) => tell('window', path) : undefined}
        />
      </div>
    );
  },
  graph: function Shown({ props }) {
    // A walk says `null` where the panel around it leaves the property out.
    const { height, staticHistory, ...rest } = props as { height?: number; staticHistory?: ComponentProps<typeof CommitGraphPanel>['staticHistory'] | null };
    return (
      <div style={{ height: `${height ?? 300}px` }}>
        <CommitGraphPanel
          staticHistory={staticHistory ?? undefined}
          {...(rest as unknown as Pick<ComponentProps<typeof CommitGraphPanel>, 'projectPath' | 'baseBranch' | 'task' | 'selectedCommit'>)}
          onSelectCommit={(commit) => { tell('commit', commit.hash); change({ selectedCommit: commit.hash }); }}
          onLoaded={(commits, truncated) => tell('loaded', [commits.length, truncated])}
        />
      </div>
    );
  },
  rail: function Shown({ props }) {
    const { hasParts, rows, ...rest } = props as { hasParts?: boolean; rows?: number };
    const section = rest as unknown as Pick<ComponentProps<typeof ChangesRailSection>, 'open' | 'bodyHeight'>;
    return (
      <ChangesRailSection
        {...section}
        onToggle={() => { tell('toggle'); change({ open: !section.open }); }}
        label="Label"
        testIdPrefix="rail"
        trailing={hasParts ? <i>trailing</i> : undefined}
        actions={hasParts ? <b>actions</b> : undefined}
      >
        <div style={{ height: `${(rows ?? 1) * 20}px` }}>body</div>
      </ChangesRailSection>
    );
  },
  history: function Shown({ props }) {
    const section = props as unknown as Pick<ComponentProps<typeof ChangesHistorySection>, 'open' | 'bodyHeight' | 'commitCount' | 'truncated' | 'animateHeight'>;
    return <ChangesHistorySection {...section} onToggle={() => { tell('toggle'); change({ open: !section.open }); }}>body</ChangesHistorySection>;
  },
  bar: ({ props }) => <CommitSelectionBar {...(props as unknown as Pick<ComponentProps<typeof CommitSelectionBar>, 'shortHash' | 'subject' | 'backLabel'>)} onClose={() => tell('close')} />,
  next: function Shown({ props }) {
    const { git, staging } = props as { git: Props; staging?: Omit<ChangesNextStepStaging, 'onStage'> };
    const does = { openCommit: () => tell('commit'), push: () => tell('push'), pullPullRequest: () => tell('pull'), openCreatePullRequest: () => tell('create') };
    return <ChangesNextStep git={{ ...NOTHING_TO_DO, ...git, ...does } as unknown as GitActions} staging={staging ? { ...staging, onStage: (target) => tell('stage', target) } : null} />;
  },
  'pull-request': function Shown({ props }) {
    const section = props as unknown as Pick<ComponentProps<typeof ChangesPullRequestSection>, 'task' | 'checks' | 'open' | 'sending'>;
    return <ChangesPullRequestSection {...section} onToggle={() => { tell('toggle'); change({ open: !section.open }); }} onSend={() => tell('send')} />;
  },
  skeleton: () => <div style={{ height: '300px' }}><ChangesPanelSkeleton /></div>,
  dictation: function Shown({ props }) {
    const { left, top, wide } = props as { left: number; top: number; wide: number };
    const pane = useRef<HTMLDivElement>(null);
    useEffect(() => registerTerminalAnchor('a', pane.current), []);
    const place = { position: 'fixed', left: `${left}px`, top: `${top}px`, width: `${wide}px`, height: '30px' } as const;
    return (
      <>
        <input data-testid="field" style={place} />
        <div data-testid="rich" contentEditable suppressContentEditableWarning style={{ ...place, top: `${top + 60}px` }}>text</div>
        <div data-testid="pane" ref={pane} style={{ ...place, top: `${top + 120}px`, height: '200px' }} />
        <WindowDictation />
      </>
    );
  },
};

function Walked() {
  const [shown, setShown] = useState<{ walk: Walk | null; props: Props; turn: number }>({ walk: null, props: {}, turn: 0 });
  change = (more) => setShown((before) => ({ ...before, props: { ...before.props, ...more } }));
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setShown(({ turn }) => ({ walk: null, props: {}, turn })));
      startOver();
      heard = [];
      answers = walk?.answers ?? {};
      fill(walk?.state ?? {});
      flushSync(() => setShown(({ turn }) => ({ walk, props: walk?.props ?? {}, turn: turn + 1 })));
    },
    set: (state) => flushSync(() => fill(JSON.parse(state) as State)),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message]);
      return JSON.stringify({ asked: heard.splice(0), toasts });
    },
  };
  Object.assign(window, { stage });
  const Draw = shown.walk && DRAWS[shown.walk.draw];
  return (
    <main data-walk="true">
      {Draw && <div key={shown.turn} style={{ width: `${shown.walk?.width ?? 400}px`, margin: '24px' }}><Draw props={shown.props} /></div>}
    </main>
  );
}

document.documentElement.className = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'}`;
holdMain();
// An Escape that no menu kept for itself reaches the window behind, which closes.
document.addEventListener('keydown', (event) => { if (event.key === 'Escape') tell('escape'); });
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
