/**
 * Stands in for what the windows take from other crates. Each component draws one `<other-part>` with its name
 * and its properties, and each function writes down that it was called.
 */
import { createElement, useEffect, type ReactElement, type ReactNode } from 'react';
import { create } from 'zustand';
import { main } from '../../../stores/board/fixtures/record/window';
import { shown, sorted } from '../../../stores/board/fixtures/record/scenario';

type Properties = Record<string, unknown> & { children?: ReactNode };
type AnyFunction = (...values: never[]) => unknown;

/** What a scenario can make a stand-in do, as `<its name>.<the property>`. */
export const acts = new Map<string, AnyFunction>();

/** A value as the messages carry it: what is missing, `null` or a function is left out. */
export function plain(value: unknown): unknown {
  const bare = (part: unknown): unknown => {
    if (Array.isArray(part)) return part.map(bare);
    if (part instanceof Map) return bare(Object.fromEntries(part));
    if (part instanceof Set) return bare([...part]);
    if (typeof part !== 'object' || part === null) return part;
    return Object.fromEntries(Object.entries(part)
      .filter(([, member]) => member !== undefined && member !== null && typeof member !== 'function')
      .map(([key, member]) => [key, bare(member)]));
  };
  return sorted(bare(shown(value, undefined)));
}

const draw = (name: string, { children, ...properties }: Properties = {}): ReactElement => {
  for (const [key, value] of Object.entries(properties)) {
    if (typeof value === 'function') acts.set(`${name}.${key}`, value as AnyFunction);
  }
  return createElement('other-part', { of: name, with: JSON.stringify(plain(properties)) }, children);
};
const part = (name: string) => (properties: Properties) => draw(name, properties);
const note = (name: string) => (...values: unknown[]) => { main.call(name, values); };
/** A hook that belongs to another crate: it says once that it is used. */
const hook = (name: string) => () => { useEffect(() => { main.call(name, []); }, []); };

export const Tooltip = part('Tooltip');
export const ErrorBoundary = part('ErrorBoundary');
export const PanelErrorBoundary = part('PanelErrorBoundary');
export const CenteredSpinner = part('CenteredSpinner');
export const ToastContainer = part('ToastContainer');
export const WindowDictation = part('WindowDictation');
export const BrowserPane = part('BrowserPane');
export const ShellPane = part('ShellPane');
export const LazyStatsDashboard = part('LazyStatsDashboard');
export const LazyMonitor = part('LazyMonitor');
export const MonitorDetailLayer = part('MonitorDetailLayer');
export const MonitorDetailContent = part('MonitorDetailContent');
export const LazyKnowledgeGraph = part('LazyKnowledgeGraph');
export const KnowledgeGraphDetailLayer = part('KnowledgeGraphDetailLayer');
export const WorkflowsPageBody = part('WorkflowsPageBody');
export const WorkflowsDetailLayer = part('WorkflowsDetailLayer');
export const CommandTerminalLayer = part('CommandTerminalLayer');
export const CommandTerminalBrowserBridge = part('CommandTerminalBrowserBridge');
export const CommandTerminalBrowserHost = part('CommandTerminalBrowserHost');
export const CompletedChangesEmpty = part('CompletedChangesEmpty');
export const DiffErrorBoundary = ({ children }: Properties) => children;

/** It is always the focused one in a window of its own, so the port has no property for that. */
const focused = ({ isFocused, ...properties }: Properties): Properties => {
  if (isFocused !== true) throw new Error('not focused');
  return properties;
};
export const ChangesPanel = (properties: Properties) => draw('ChangesPanel', focused(properties));

const LINKS = ['', 'src/a.ts', 'src/b.ts', 'src/gone.ts'];
export const DiffViewer = (properties: Properties) => {
  const { linkedFiles, ...rest } = focused(properties);
  const { isListed, open } = linkedFiles as { isListed: (path: string) => boolean; open: AnyFunction };
  return draw('DiffViewer', { ...rest, open, listed: LINKS.filter(isListed) });
};

export const useMonitorDetailOwnership = hook('monitor.useDetailOwnership');
export const useWorkflowsDetailOwnership = hook('workflows.useDetailOwnership');
export const useCloseCommandWindowOnRemoval = hook('commandTerminal.useCloseOnRemoval');
export const useDetailOwnershipSync = ({ host }: { host: string }): void => {
  useEffect(() => { main.call('taskWindows.useDetailOwnershipSync', [host]); }, [host]);
};

interface FakeWindow { id: string; anchor: string }
interface FakeWindows {
  windows: Record<string, FakeWindow>;
  openWindow: (input: { anchor: string; title: string }) => string;
  maximizeWindow: (id: string) => void;
}
const windowManager = () => ({
  store: create<FakeWindows>((set) => ({
    windows: {},
    openWindow: ({ anchor, title }) => {
      main.call('taskWindows.open', [anchor, title]);
      set({ windows: { 'window-1': { id: 'window-1', anchor } } });
      return 'window-1';
    },
    maximizeWindow: note('taskWindows.maximize'),
  })),
});
export const commandWindowManager = windowManager();
export const monitorWindowManager = windowManager();
export const requestWindowClose = note('taskWindows.requestClose');
export const DEFAULT_MIN_WIDTH_PX = 1;
export const DEFAULT_MIN_HEIGHT_PX = 1;
interface Layer { ownsOsWindow: boolean; renderTaskDetail: (input: { windowId: string }) => ReactNode }
export const WindowManagerLayer = ({ layer, portalHostId, overlayTestId, overlayClassName }: Properties) => {
  const { ownsOsWindow, renderTaskDetail } = layer as Layer;
  return draw('WindowManagerLayer', { portalHostId, overlayTestId, overlayClassName, ownsOsWindow, children: renderTaskDetail({ windowId: 'window-1' }) });
};

export const escapeOwnedElsewhere = (event: { owned?: boolean }): boolean => event.owned === true;
export const handleArtifactsChanged = note('artifacts.handleChanged');
export const enqueueSessionUpdate = (update: () => void): void => {
  main.call('coalescer.sessionUpdate', []);
  update();
};
export const enqueueUsage = note('coalescer.usage');
export const enqueueEvent = note('coalescer.event');

/** Everything `useTaskChanges` knows, set by a scenario. */
export const taskChanges = create(() => ({ changes: null, loading: true, error: null }));
export const useTaskChanges = () => taskChanges();
export const completedChangesEntityId = (taskId: string): string => `completed-${taskId}`;

interface FakeSeed { filePath: string; content: unknown }
export const diffContentFromSeed = (seed: unknown, filePath: string): unknown =>
  ((seed as FakeSeed | undefined)?.filePath === filePath ? (seed as FakeSeed).content : null);
export const diffContentEqual = (first: unknown, second: unknown): boolean => JSON.stringify(first) === JSON.stringify(second);
export const fetchDiffContent = (input: unknown, binary: boolean, previous: unknown): unknown =>
  main.call('diff.fetch', [input, binary, previous !== null]);
export const openChangesFileWindow = note('diff.openFileWindow');

/** `monaco-editor`, for the diff that nobody sees. */
export const editor = {
  createModel: (text: string) => ({ text, dispose: () => undefined }),
  createDiffEditor: (host: { appendChild: (child: unknown) => void }) => ({
    onDidUpdateDiff: (listener: AnyFunction) => { acts.set('WarmDiff.onDrawn', listener); },
    setModel: (model: { original: { text: string }; modified: { text: string } } | null) => {
      if (model === null) return;
      const shows = document.createElement('other-part');
      shows.setAttribute('of', 'WarmDiff');
      shows.setAttribute('with', JSON.stringify({ modified: model.modified.text, original: model.original.text }));
      host.appendChild(shows);
    },
    dispose: () => undefined,
  }),
};
