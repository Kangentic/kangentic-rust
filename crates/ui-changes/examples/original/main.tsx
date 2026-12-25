/**
 * The original's diff of a file and its comparison of two pictures, on the stage that `scripts/port-walk.ts` plays on.
 * `../pages/stage.rs` is the port's. TypeScript, because the original is. `node scripts/port-walk-serve.mjs <free port>`
 * serves it at `/crates/ui-changes/examples/original/index.html`, and `?theme=light` shows another theme.
 */
import { useMemo, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../src/renderer/index.css';
import '../../../../src/renderer/monacoConfig';
import { DiffErrorBoundary } from '../../../../src/renderer/components/dialogs/task-detail/changes/DiffErrorBoundary';
import { DiffViewer } from '../../../../src/renderer/components/dialogs/task-detail/changes/DiffViewer';
import { ImageDiffView } from '../../../../src/renderer/components/dialogs/task-detail/changes/ImageDiffView';
import type { DiffContentScope, DiffImageContent, ImageCompareMode } from '../../../../src/renderer/components/dialogs/task-detail/changes/diff-content';
import { activateLocale } from '../../../../src/renderer/i18n';
import { useConfigStore } from '../../../../src/renderer/stores/config-store';
import { useToastStore } from '../../../../src/renderer/stores/toast-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../src/renderer/utils/renderer-failure';
import type { AppConfig, GitDiffStatus } from '../../../../src/shared/types';
import type { Answers, Stage, State, Walk } from '../../../../scripts/port-walk';

/** The time in both pages. */
const NOW = Date.parse('2026-11-02T09:05:00.000Z');
Date.now = () => NOW;

let heard: unknown[] = [];
let answers: Answers = {};
const note = (name: string, ...given: unknown[]) => { heard.push([name, given.map((value) => value ?? null)]); };

/** The bytes of a picture are base64 in a walk. */
function withBytes(answer: unknown): unknown {
  const { original, modified } = answer as Record<string, { bytes?: string } | null>;
  const side = (given: { bytes?: string } | null) => (given?.bytes === undefined ? given : { ...given, bytes: Uint8Array.from(atob(given.bytes), (letter) => letter.charCodeAt(0)) });
  return { original: side(original), modified: side(modified) };
}

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  for (const area of ['git', 'config', 'clipboard']) {
    for (const [method, does] of Object.entries(api[area] ?? {})) {
      if (typeof does !== 'function' || method.startsWith('on')) continue;
      const name = `${area}.${method}`;
      api[area][method] = (...given: unknown[]) => {
        note(name, ...given);
        const answer = answers[name];
        if (!answer) return new Promise(() => {});
        const says = () => ('error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve(name === 'git.fileImage' ? withBytes(answer.ok) : structuredClone(answer.ok)));
        return answer.after ? new Promise((resolve) => { setTimeout(resolve, answer.after); }).then(says) : says();
      };
    }
  }
}

type Props = Record<string, unknown>;
let setProps: (props: Props) => void = () => {};

function fill(state: State) {
  if (state.config) {
    const config = state.config as Partial<AppConfig>;
    useConfigStore.setState((now) => ({ config: { ...now.config, ...config }, globalConfig: { ...now.globalConfig, ...config } }));
  }
  if (state.props) setProps(state.props as Props);
}

const theme = new URLSearchParams(location.search).get('theme') ?? 'night';

function startOver() {
  for (const store of [useConfigStore, useToastStore]) {
    (store as { setState: (state: unknown, replace: true) => void }).setState((store as { getInitialState: () => unknown }).getInitialState(), true);
  }
  resetRendererFailureReports();
  fill({ config: { theme } });
}

/** One field that both sides of the port say alike, whatever the walk leaves out. */
const text = (props: Props, name: string, otherwise = '') => (props[name] as string | undefined) ?? otherwise;

function Viewer({ props }: { props: Props }) {
  const filePath = text(props, 'filePath', 'src/sample.ts');
  const scope = useMemo(() => (props.contentScope as DiffContentScope | undefined) ?? { projectPath: '/project', baseBranch: 'main' }, [props.contentScope]);
  const listed = props.listed as string[] | undefined;
  const linkedFiles = useMemo(() => ({
    isListed: (path: string) => listed?.includes(path) ?? false,
    open: (path: string) => { note('opens', path); },
  }), [listed]);
  const sends = props.comments as boolean | undefined;
  const lineComments = useMemo(() => (sends === undefined ? null : {
    onSend: async (picked: { lines: string; diff: string }, comment: string) => { note('comments', picked, comment); return sends; },
  }), [sends]);
  return (
    <DiffViewer
      original={text(props, 'original')}
      modified={text(props, 'modified')}
      language={text(props, 'language', 'typescript')}
      image={(props.image as DiffImageContent | undefined) ?? null}
      filePath={filePath}
      contentFilePath={props.contentFilePath === undefined ? filePath : (props.contentFilePath as string | null)}
      scrollKey={text(props, 'scrollKey', 'page')}
      status={text(props, 'status', 'M') as GitDiffStatus}
      viewMode={text(props, 'viewMode', 'split') as 'split'}
      onViewModeChange={(viewMode) => { note('viewMode', viewMode); setProps({ viewMode }); }}
      binary={(props.binary as boolean | undefined) ?? false}
      isFocused={(props.isFocused as boolean | undefined) ?? true}
      onCrossFile={(direction) => { note('crosses', direction); }}
      pendingChangeFocus={(props.pendingChangeFocus as 'first' | undefined) ?? null}
      onPendingChangeFocusConsumed={() => { note('focus used'); setProps({ pendingChangeFocus: null }); }}
      worktreePath={scope.worktreePath}
      projectPath={scope.projectPath}
      blameEligible={(props.blameEligible as boolean | undefined) ?? true}
      contentScope={scope}
      linkedFiles={linkedFiles}
      paneSettleCount={(props.paneSettleCount as number | undefined) ?? 0}
      lineComments={lineComments}
    />
  );
}

function Picture({ props }: { props: Props }) {
  return (
    <ImageDiffView
      image={props.image as DiffImageContent}
      layout={text(props, 'layout', 'split') as 'split'}
      mode={text(props, 'mode', 'side-by-side') as ImageCompareMode}
      onModeChange={(mode) => { note('mode', mode); setProps({ mode }); }}
      scalable={(props.scalable as boolean | undefined) ?? false}
    />
  );
}

function Fails({ props }: { props: Props }): null {
  if (props.fails) throw new Error('it broke');
  return null;
}

const DRAWS: Record<string, (props: { props: Props }) => React.ReactNode> = {
  image: Picture,
  viewer: Viewer,
  boundary: ({ props }) => <DiffErrorBoundary><p>{'It shows'}</p><Fails props={props} /></DiffErrorBoundary>,
};

interface Shown { walk: Walk | null; props: Props; turn: number }

function Walked() {
  const [{ walk, props, turn }, setShown] = useState<Shown>({ walk: null, props: {}, turn: 0 });
  setProps = (more) => setShown((shown) => ({ ...shown, props: { ...shown.props, ...more } }));
  const stage: Stage = {
    show: (given) => {
      const next = JSON.parse(given) as Walk | null;
      flushSync(() => setShown((shown) => ({ ...shown, walk: null })));
      heard = [];
      answers = next?.answers ?? {};
      flushSync(() => { startOver(); fill(next?.state ?? {}); });
      flushSync(() => setShown((shown) => ({ walk: next, props: next?.props ?? {}, turn: shown.turn + 1 })));
    },
    set: (state) => flushSync(() => fill(JSON.parse(state) as State)),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message]);
      const { settingsOpen, lastSettingsTab } = useConfigStore.getState();
      return JSON.stringify({ asked: heard.splice(0), toasts, settings: [settingsOpen, lastSettingsTab] });
    },
  };
  Object.assign(window, { stage });
  const Draws = walk && DRAWS[walk.draw];
  return (
    <main data-walk="true">
      {Draws && (
        <div key={turn} style={{ width: `${(props.width as number | undefined) ?? walk.width ?? 900}px`, height: `${(props.height as number | undefined) ?? 560}px`, margin: '24px' }}>
          <Draws props={props} />
        </div>
      )}
    </main>
  );
}

document.documentElement.className = `theme-${theme}`;
holdMain();
setRendererFailureSink((_, { area, op }) => { heard.push(['report', [area, op]]); });
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
