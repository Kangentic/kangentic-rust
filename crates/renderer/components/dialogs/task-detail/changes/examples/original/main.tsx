/**
 * The original's diff of a file and its comparison of two pictures, on the stage that `scripts/port-walk.ts` plays on.
 * `../pages/stage.rs` is the port's. TypeScript, because the original is. `node scripts/port-walk-serve.mjs <free port>`
 * serves it at `/crates/renderer/components/dialogs/task-detail/changes/examples/original/index.html`, and `?theme=light` shows another theme.
 */
import { useMemo, useState, type ComponentProps } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../../../src/renderer/index.css';
import '../../../../../../../../src/renderer/monacoConfig';
import { ChangesPanel } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/ChangesPanel';
import { DiffErrorBoundary } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/DiffErrorBoundary';
import { DiffViewer } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/DiffViewer';
import { ImageDiffView } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/ImageDiffView';
import type { DiffContentScope, DiffImageContent, ImageCompareMode } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/diff-content';
import { activateLocale } from '../../../../../../../../src/renderer/i18n';
import { useConfigStore } from '../../../../../../../../src/renderer/stores/config-store';
import { useSessionStore } from '../../../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../../../src/renderer/stores/toast-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../../../src/renderer/utils/renderer-failure';
import type { AppConfig, ChangesFileGroup, GitDiffScope, GitDiffStatus, ThemeMode } from '../../../../../../../../src/shared/types';
import type { Answers, Stage, State, Walk } from '../../../../../../../../scripts/port-walk';

/** The time in both pages. */
const NOW = Date.parse('2026-11-02T09:05:00.000Z');
Date.now = () => NOW;

let heard: unknown[] = [];
let answers: Answers = {};
const note = (name: string, ...given: unknown[]) => { heard.push([name, given.map((value) => value ?? null)]); };
let hearsFolder: ((folder: string) => void)[] = [];

/** The port leaves out what has no value. Both go in the order of their names: the types both ends of the port share have an order of their own. */
const withValues = (value: unknown): unknown => {
  if (Array.isArray(value)) return value.map(withValues);
  if (value === null || typeof value !== 'object') return value;
  const members = Object.entries(value).filter(([, member]) => member !== null && member !== undefined);
  return Object.fromEntries(members.sort(([one], [other]) => (one < other ? -1 : 1)).map(([key, member]) => [key, withValues(member)]));
};

/** The answer for this commit, file or scope, or else the one for every question of the name. */
function answerTo(name: string, first: unknown): Answers[string] | undefined {
  const about = (first ?? {}) as Record<string, unknown>;
  const parts = ['commitOid', 'filePath', 'scope'].map((part) => about[part]).filter((part) => typeof part === 'string');
  return parts.map((part) => answers[`${name}:${part as string}`]).find((answer) => answer) ?? answers[name];
}

/** The bytes of a picture are base64 in a walk. */
function withBytes(answer: unknown): unknown {
  const { original, modified } = answer as Record<string, { bytes?: string } | null>;
  const side = (given: { bytes?: string } | null) => (given?.bytes === undefined ? given : { ...given, bytes: Uint8Array.from(atob(given.bytes), (letter) => letter.charCodeAt(0)) });
  return { original: side(original), modified: side(modified) };
}

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  for (const area of ['analytics', 'git', 'config', 'clipboard', 'popOut', 'shell', 'tasks']) {
    for (const [method, does] of Object.entries(api[area] ?? {})) {
      if (typeof does !== 'function' || method.startsWith('on')) continue;
      const name = `${area}.${method}`;
      api[area][method] = (...given: unknown[]) => {
        // `ui-common` asks about a sign-in through its app.
        if (method !== 'prSignInsMissing') {
          const args = given.map(withValues);
          while (args.length > 0 && (args.at(-1) ?? null) === null) args.pop();
          note(name, ...args);
        }
        const answer = answerTo(name, given[0]);
        if (!answer) return new Promise(() => {});
        const says = () => ('error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve(name === 'git.fileImage' ? withBytes(answer.ok) : structuredClone(answer.ok)));
        return answer.after ? new Promise((resolve) => { setTimeout(resolve, answer.after); }).then(says) : says();
      };
    }
  }
  // Main never lets this open a window. It hands the address to the browser of the system.
  window.open = (url) => { note('shell.openExternal', String(url)); return null; };
  // A window that is no pop-out. The port asks nobody about that.
  api.popOut.getDescriptor = () => null;
  api.git.onDiffChanged = (listener: (folder: string) => void) => {
    hearsFolder.push(listener);
    return () => { hearsFolder = hearsFolder.filter((other) => other !== listener); };
  };
  navigator.clipboard.writeText = (text) => { note('clipboard', text); return Promise.resolve(); };
}

type Props = Record<string, unknown>;
let setProps: (props: Props) => void = () => {};
/** Which component shows. */
let shownDraw = '';

/** Whose choices the panel's are. */
const ENTITY = 'page';
interface Kept { file: string | null; group: ChangesFileGroup; commit: string | null; scope: GitDiffScope; viewed: string[]; treeWidth: number | null; historyHeight: number | null }

/** What the store of the sessions holds for the panel. */
function kept() {
  const state = useSessionStore.getState();
  const viewed = state.changesViewedFiles[ENTITY];
  return {
    file: state.changesSelectedFile[ENTITY] ?? null,
    group: state.changesSelectedGroup[ENTITY] ?? null,
    commit: state.changesSelectedCommit[ENTITY] ?? null,
    scope: state.changesScope[ENTITY] ?? null,
    viewed: viewed ? [...viewed] : null,
    treeWidth: state.changesFileTreeWidth[ENTITY] ?? null,
    historyHeight: state.changesHistoryHeight[ENTITY] ?? null,
  };
}

/** Puts what a walk says about those in the store, each through its action. */
function keep(more: Partial<Kept>) {
  const state = useSessionStore.getState();
  if (more.file !== undefined) state.setChangesSelectedFile(ENTITY, more.file, more.group);
  if (more.commit !== undefined) state.setChangesSelectedCommit(ENTITY, more.commit);
  if (more.scope) state.setChangesScope(ENTITY, more.scope);
  more.viewed?.forEach((path) => state.toggleChangesFileViewed(ENTITY, path));
  if (more.treeWidth !== undefined) state.setChangesFileTreeWidth(ENTITY, more.treeWidth);
  if (more.historyHeight !== undefined) state.setChangesHistoryHeight(ENTITY, more.historyHeight);
}

function fill(state: State) {
  if (state.config) {
    const config = state.config as Partial<AppConfig>;
    useConfigStore.setState((now) => ({ config: { ...now.config, ...config }, globalConfig: { ...now.globalConfig, ...config } }));
  }
  if (state.themePreview !== undefined) useConfigStore.getState().setThemePreview(state.themePreview as ThemeMode | null);
  if (state.kept) keep(state.kept as Partial<Kept>);
  if (state.changedFolder) [...hearsFolder].forEach((run) => run(state.changedFolder as string));
  if (state.props) setProps(state.props as Props);
}

const theme = new URLSearchParams(location.search).get('theme') ?? 'night';

function startOver() {
  for (const store of [useConfigStore, useSessionStore, useToastStore]) {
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

type PanelProps = ComponentProps<typeof ChangesPanel>;

function Panel({ props }: { props: Props }) {
  const { switches, width: _width, height: _height, ...rest } = props;
  return (
    <ChangesPanel
      entityId={ENTITY}
      projectPath="/mock/project"
      baseBranch="main"
      isFocused
      {...(rest as Partial<PanelProps>)}
      onExpand={switches ? () => { note('expand'); setProps({ panelMode: 'expanded' }); } : undefined}
      onCollapse={switches ? () => { note('collapse'); setProps({ panelMode: 'split' }); } : undefined}
    />
  );
}

const DRAWS: Record<string, (props: { props: Props }) => React.ReactNode> = {
  image: Picture,
  viewer: Viewer,
  panel: Panel,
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
      shownDraw = next?.draw ?? '';
      answers = next?.answers ?? {};
      flushSync(() => { startOver(); fill(next?.state ?? {}); });
      flushSync(() => setShown((shown) => ({ walk: next, props: next?.props ?? {}, turn: shown.turn + 1 })));
    },
    set: (state) => flushSync(() => fill(JSON.parse(state) as State)),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message]);
      const { settingsOpen, lastSettingsTab } = useConfigStore.getState();
      const settings = [settingsOpen, lastSettingsTab];
      // React runs the effects of a child first, and Dioxus those of its parent. So the graph has a list of its own.
      const all = heard.splice(0);
      const ofGraph = (one: unknown) => (one as [string])[0] === 'git.commitGraph';
      const graph = all.filter(ofGraph);
      return JSON.stringify({ asked: all.filter((one) => !ofGraph(one)), graph, toasts, settings, ...(shownDraw === 'panel' ? { kept: kept() } : {}) });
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
