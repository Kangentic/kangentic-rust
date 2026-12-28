// The hooks, each in a component of its own that is drawn again when its props or a store it reads change.
//
// A scene starts with the name of a hook, its props and the steps. `result` writes down what the hook gave when it
// was drawn last. What a step gives a store is laid over what the store has.
import { i18n } from '@lingui/core';
import { LinguiContext } from '@lingui/react';
import { createElement, Fragment, type ReactElement } from 'react';
import { drawn } from '../../../../../scripts/port-record-page';
import { page, play, replaceGlobals, type Scene, type Step } from '../../../hooks/fixtures/record/page';
import { mount } from '../../../hooks/fixtures/record/hooks';
import { pieces } from '../../../window-manager/fixtures/record/pieces';
import { withUnhandled } from './unhandled';
import { useNow } from '../../../../../src/renderer/hooks/useNow';
import { useOnboardingProgress } from '../../../../../src/renderer/hooks/useOnboardingProgress';
import { usePrChecks } from '../../../../../src/renderer/hooks/usePrChecks';
import { useProjectBoardPromptFiles, useProjectBoardPrompts } from '../../../../../src/renderer/hooks/useProjectBoardPrompts';
import { useProjectRelocation } from '../../../../../src/renderer/hooks/useProjectRelocation';
import { usePromptSender } from '../../../../../src/renderer/hooks/usePromptSender';
import { useQueuePlace } from '../../../../../src/renderer/hooks/useQueuePlace';
import { useRemoteDetailOwnersSync } from '../../../../../src/renderer/hooks/useRemoteDetailOwnersSync';
import { useSearchPalette } from '../../../../../src/renderer/hooks/useSearchPalette';
import { useSidebarResize } from '../../../../../src/renderer/hooks/useSidebarResize';
import { useSpinnerWait } from '../../../../../src/renderer/hooks/useSpinnerWait';
import { useSshHostsSync } from '../../../../../src/renderer/hooks/useSshHostsSync';
import { useSuggestionMenu } from '../../../../../src/renderer/hooks/useSuggestionMenu';
import { useTaskBoardFacts } from '../../../../../src/renderer/hooks/useTaskBoardFacts';
import { useTaskSplitResize } from '../../../../../src/renderer/hooks/useTaskSplitResize';
import { useUpdateToasts } from '../../../../../src/renderer/hooks/useUpdateToasts';
import { useValuePulse } from '../../../../../src/renderer/hooks/useValuePulse';
import { useViewToggle } from '../../../../../src/renderer/hooks/useViewToggle';
import { useWindowResizing } from '../../../../../src/renderer/hooks/useWindowResizing';
import { useWorkflowAgentWorking } from '../../../../../src/renderer/hooks/useWorkflowAgentWorking';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useSshStore } from '../../../../../src/renderer/stores/ssh-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { useUpdaterStore } from '../../../../../src/renderer/stores/updater-store';
import { setRendererFailureSink, resetRendererFailureReports } from '../../../../../src/renderer/utils/renderer-failure';
import type { AppConfig, Project, Task } from '../../../../../src/shared/types';

type Fields = Record<string, unknown>;
type Store = { getState: () => object; setState: (state: object, replace?: boolean) => void };
const stores = { board: useBoardStore, config: useConfigStore, projects: useProjectStore, sessions: useSessionStore, ssh: useSshStore, toasts: useToastStore, updater: useUpdaterStore } as unknown as Record<string, Store>;
const usual = Object.entries(stores).map(([name, store]) => [name, store.getState()] as const);

const isFields = (value: unknown): value is Fields => typeof value === 'object' && value !== null && !Array.isArray(value);
/** `patch` laid over `base`, group by group. */
function over(base: unknown, patch: unknown): unknown {
  if (!isFields(base) || !isFields(patch)) return patch;
  return { ...base, ...Object.fromEntries(Object.entries(patch).map(([key, value]) => [key, over(base[key], value)])) };
}
const idOf = (row: { id: string } | null | undefined): string | null => row?.id ?? null;

/** What the page's elements are. */
class FakeHtmlElement {}

/** Intervals on the clock of the scene, which has only timeouts. */
const intervals = {
  setInterval: (run: () => void, delay: number) => {
    const interval = { timer: 0 };
    const next = (): void => { interval.timer = setTimeout(() => { next(); run(); }, delay) as unknown as number; };
    next();
    return interval;
  },
  clearInterval: (interval: { timer: number }) => { clearTimeout(interval.timer); },
};

let startedAt = 0;
let sender: ReturnType<typeof usePromptSender> | undefined;
let checks: ReturnType<typeof usePrChecks> | undefined;
let palette: ReturnType<typeof useSearchPalette> | undefined;
let takesPlainFind = false;
let note: Scene['note'] = () => undefined;
let pulsed: ReturnType<typeof useValuePulse> | undefined;
let sidebar: ReturnType<typeof useSidebarResize> | undefined;
let split: ReturnType<typeof useTaskSplitResize> | undefined;
let menu: ReturnType<typeof useSuggestionMenu> | undefined;
let relocation: ReturnType<typeof useProjectRelocation> | undefined;
const container: { current: HTMLDivElement | null } = { current: null };
const nowhere = { current: null };

// Each gives what `result` writes down.
const hooks: Record<string, (props: Fields) => unknown> = {
  now: ({ interval, enabled }) => useNow(interval as number, enabled as boolean) - startedAt,
  onboarding: () => useOnboardingProgress(),
  prChecks: ({ task, project }) => {
    checks = usePrChecks(task as Task | null, project as string | null);
    return checks.checks?.checks.map((check) => check.name) ?? null;
  },
  promptFiles: ({ path, active }) => useProjectBoardPromptFiles(path as string | null, active as boolean),
  prompts: ({ path, active }) => useProjectBoardPrompts(path as string | null, active as boolean).map((prompt) => [prompt.id, prompt.name]),
  promptSender: () => { sender = usePromptSender(); return null; },
  queuePlace: ({ session }) => {
    const place = useQueuePlace(session as string | null);
    return place && [place.kind, place.position, place.total];
  },
  relocation: () => {
    relocation = useProjectRelocation((moved) => { note('relocated', moved.id, moved.path); });
    return null;
  },
  remoteOwners: () => { useRemoteDetailOwnersSync(); return useSessionStore((state) => state.remoteDetailTaskIds); },
  searchPalette: () => {
    palette = useSearchPalette({ onPlainFindKey: () => { note('plainFind'); return takesPlainFind; } });
    return palette.isOpen;
  },
  sidebar: ({ visible, width }) => {
    sidebar = useSidebarResize({ sidebarVisible: visible, sidebar: { width } } as AppConfig);
    return [sidebar.open, sidebar.width, sidebar.isResizing, sidebar.ready];
  },
  spinnerWait: () => useSpinnerWait(),
  split: ({ task, place }) => {
    container.current = place ? { getBoundingClientRect: () => place } as HTMLDivElement : null;
    split = useTaskSplitResize(task as string, container);
    return [split.ratio, split.isResizing];
  },
  sshHosts: () => { useSshHostsSync(); return null; },
  suggestions: ({ items, open }) => {
    menu = useSuggestionMenu({
      anchorRef: nowhere, itemCount: items as number, open: open as boolean,
      onChoose: (index) => note('chooses', index), onDismiss: () => note('dismisses'), onReopen: () => note('reopens'),
    });
    return menu.highlight;
  },
  taskBoardFacts: ({ project }) => {
    const facts = useTaskBoardFacts(project as string | null);
    return { ...facts, project: idOf(facts.project), todoLane: idOf(facts.todoLane), boardProfiles: facts.boardProfiles.map((profile) => profile.id) };
  },
  updateToasts: () => { useUpdateToasts(); return useUpdaterStore((state) => state.newUpdateToastId); },
  valuePulse: ({ value, resetKey, className, durationMs }) => {
    pulsed = useValuePulse(value, { resetKey, className: className as string | undefined, durationMs: durationMs as number | undefined });
    return null;
  },
  viewToggle: () => { useViewToggle(); return useBoardStore((state) => state.activeView); },
  windowResizing: ({ settleMs }) => useWindowResizing(settleMs as number | undefined),
  workflowAgent: ({ workflow }) => useWorkflowAgentWorking(workflow as string | null),
};

type Action = { onClick?: () => void; label?: string; icon?: string };
type Toast = Fields & { action?: Action; onDismiss?: () => void };

function playHook(name: string, first: Fields, steps: Step[]): Promise<unknown[]> {
  return withUnhandled(() => play(steps, (scene) => {
    const main = (window as unknown as { electronAPI: Record<string, Record<string, (...values: unknown[]) => Promise<unknown>>> }).electronAPI;
    note = scene.note;
    startedAt = Date.now();
    replaceGlobals({ HTMLElement: FakeHtmlElement, ...intervals, dispatchEvent: (event: Event) => { scene.note('sends', event.type); return true; } });
    page.body = { style: new Proxy({}, { set: (_target, property, value) => { scene.note('style', property === 'userSelect' ? 'user-select' : property, value); return true; } }) };
    (LinguiContext as unknown as { _currentValue: unknown })._currentValue = { i18n, _: i18n._.bind(i18n) };
    for (const [store, state] of usual) stores[store].setState(state, true);
    resetRendererFailureReports();
    setRendererFailureSink((_error, tags) => { scene.note('failure', tags.area, tags.op); });
    takesPlainFind = false;
    [sidebar, split, menu, relocation] = [undefined, undefined, undefined, undefined];
    let leaves = false;
    let toastNumber = 0;
    const shown = new Map<string, Toast>();
    stores.ssh.setState({ loadHosts: async () => { scene.note('loadHosts'); } });
    stores.config.setState({
      updateConfig: (patch: object) => main.test.updateConfig(patch),
      leaveSettings: () => { scene.note('leaveSettings'); return leaves; },
    });
    stores.projects.setState({ relocateProject: (...values: unknown[]) => main.test.relocateProject(...values) });
    stores.sessions.setState({
      setDividerRatio: (task: string, ratio: number) => {
        scene.note('ratio', task, ratio);
        useSessionStore.setState((state) => ({ dividerRatio: { ...state.dividerRatio, [task]: ratio } }));
      },
    });
    stores.toasts.setState({
      addToast: (toast: Toast) => {
        toastNumber += 1;
        const id = `toast-${toastNumber}`;
        const { action, onDismiss, reported, ...plain } = toast;
        scene.note('toast', { ...plain, ...(action ? { action: [action.label, action.icon] } : {}), ...(plain.variant === 'error' ? { reported: reported === true } : {}) });
        shown.set(id, toast);
        useToastStore.setState((state) => ({ toasts: [...state.toasts, { id, ...toast } as never] }));
        return id;
      },
    });
    // The last look of `focusTopBoardTerminal` is for the bottom panel's terminal.
    page.activeElement = null;
    page.querySelectorAll = () => [];
    page.querySelector = (selector: string) => {
      if (selector.includes('terminal-panel-container')) scene.note('focuses the top terminal');
      return null;
    };
    const mounted: Array<ReturnType<typeof mount<Fields, unknown>>> = [];
    const more = (props: Fields): void => { mounted.push(mount((next) => hooks[name](next), props)); };
    const last = () => mounted[mounted.length - 1];
    const lay = (store: string, patch: Fields): void => { stores[store].setState(over(stores[store].getState(), patch) as object); };
    const element = { classList: { add: (value: string) => scene.note('adds', value), remove: (value: string) => scene.note('removes', value) } };
    return {
      mount: (props: Fields = first) => { more(props); },
      props: (props: Fields) => { last().update(props); },
      result: () => { scene.note('result', last().result()); },
      // The dialog and the card, as they are drawn first.
      dialog: () => { scene.note('dialog', pieces(drawn(createElement(Fragment, null, relocation?.relocationDialog)))); },
      request: (one: Fields) => { void relocation?.requestMove(one as unknown as Project); },
      question: (answer: 'onConfirm' | 'onCancel') => {
        const [question] = (relocation?.relocationDialog as ReactElement<{ children: Array<ReactElement<Record<string, (value?: boolean) => void>>> }>).props.children;
        question.props[answer](false);
      },
      press: (clientX: number) => { (sidebar ?? split)?.onResizeStart({ clientX, clientY: 0, preventDefault: () => scene.note('prevented') } as never); },
      move: (clientX: number) => { scene.send('mousemove', { clientX, clientY: 0 }); },
      up: () => { scene.send('mouseup', {}); },
      toggle: () => { sidebar?.toggle(); },
      menuKey: (key: string) => { scene.note('takes', menu?.handleMenuKey({ key, preventDefault: () => scene.note('prevented'), stopPropagation: () => scene.note('stopped') } as never)); },
      highlight: (index: number) => { menu?.setHighlight(index); },
      unmount: () => { mounted.shift()?.unmount(); },
      lay,
      push: (method: string, ...values: unknown[]) => { scene.push(method, ...values); },
      resize: () => { scene.dispatch('resize'); },
      key: (fields: Fields) => { scene.send('keydown', { key: '', code: '', ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, repeat: false, target: null, ...fields }); },
      settings: (open: boolean) => { leaves = open; },
      takesPlainFind: (takes: boolean) => { takesPlainFind = takes; },
      refresh: () => { checks?.refresh(); },
      palette: (action: 'open' | 'close') => { palette?.[action](); },
      toTask: (task: string, prompt: string, project: string | null) => { sender?.toTask(task, prompt, project); },
      toTerminal: (session: string, prompt: string) => { sender?.toCommandTerminal(session, prompt); },
      element: (isThere: boolean) => { pulsed?.(isThere ? element as unknown as HTMLElement : null); },
      clickToast: (id: string) => { shown.get(id)?.action?.onClick?.(); scene.note('page', useUpdaterStore.getState().pageOpen); },
      dismissToast: (id: string) => {
        useToastStore.setState((state) => ({ toasts: state.toasts.filter((toast) => toast.id !== id) }));
        shown.get(id)?.onDismiss?.();
      },
      toasts: () => { scene.note('toasts', useToastStore.getState().toasts.map((toast) => [toast.id, toast.message])); },
      landing: () => { scene.note('landing', useUpdaterStore.getState().landing); },
    };
  }));
}

const pr = { id: 't1', pr_url: 'https://example.com/pull/1', pr_number: 1, pr_state: 'open', pr_merge_readiness: null };
const checked = (...all: Array<[string, string]>) => ({ checks: all.map(([name, status], index) => ({ id: `${index}`, name, group: null, url: 'https://ci', status, hasLog: false })), checksPageUrl: null });
const lane = (id: string, more: Fields = {}): Fields => ({ id, name: id, color: '#fff', position: 0, is_ghost: false, is_archived: false, auto_spawn: false, ...more });
const project = (id: string, more: Fields = {}): Fields => ({ id, name: id, default_agent: 'claude', default_model: null, default_effort: null, ...more });
const queued = (sessionId: string | null, id = `task-${sessionId}`): Fields => ({ taskId: id, sessionId, projectId: 'p', projectName: 'p', title: id, displayId: null });
const own = (id: string, name: string): Fields => ({ id, name, message: 'Do it' });
const ready = (version: string, phase = 'ready'): Fields => ({ status: { phase, version, passwordRequired: false, supported: true } });
const result: Step = ['result'];
const dialog: Step = ['dialog'];
/** Moves the pointer there, one after the other, with a look at each. */
const moves = (...all: number[]): Step[] => all.flatMap((at): Step[] => [['move', at], result]);
const moving = project('p', { name: 'Port "one"', path: 'C:\\code\\one\\' });
const progress = (projectId: string, phase: string, copiedEntries: number, totalEntries: number): Step => ['push', 'projects.onMoveProgress', { projectId, phase, copiedEntries, totalEntries }];
const wait = (milliseconds: number): Step => ['wait', milliseconds];
const go: Step = ['mount'];

const inputs: Array<[string, Fields, Step[]]> = [
  ['now', { interval: 1000, enabled: true }, [go, result, wait(999), result, wait(1), result, wait(2500), result, ['props', { interval: 1000, enabled: false }], wait(5000), result, ['props', { interval: 300, enabled: true }], result, wait(300), result, ['unmount'], wait(1000)]],
  ['now', { interval: 1000, enabled: false }, [wait(20), go, wait(3000), result]],
  ['spinnerWait', {}, [wait(10_000), go, result, wait(100), result, wait(100), result, wait(100), result, wait(200), result, ['mount'], result, ['unmount'], ['unmount'], wait(50), ['mount'], result, ['unmount'], wait(5000), ['mount'], result, ['unmount'], wait(1000)]],
  ['queuePlace', { session: 's2' }, [go, result,
    ['lay', 'sessions', { queueSnapshot: { columns: [], global: [queued('s1'), queued('s2')] } }], result,
    ['props', { session: 's1' }], result,
    ['lay', 'sessions', { queueSnapshot: { columns: [{ projectId: 'p', swimlaneId: 'a', columnName: 'A', maxAgents: 1, holders: [queued('s0')], waiting: [queued('s3'), queued('s1')] }], global: [queued('s1'), queued('s2'), queued('s3')] } }], result,
    ['props', { session: 's2' }], result, ['props', { session: null }], result, ['props', { session: '' }], result, ['props', { session: 's9' }], result,
  ]],
  ['windowResizing', {}, [go, result, ['resize'], result, wait(150), ['resize'], wait(150), result, wait(50), result, ['resize'], ['unmount'], wait(500)]],
  ['windowResizing', { settleMs: 50 }, [go, ['resize'], wait(49), result, wait(1), result]],
  ['workflowAgent', { workflow: 'w' }, [go, result,
    ['lay', 'sessions', { sessions: [{ id: 's', status: 'running', workflowId: 'w' }] }], result,
    ['lay', 'sessions', { sessionActivity: { s: 'thinking' } }], result,
    ['lay', 'sessions', { sessionActivity: { s: 'idle' } }], result,
    ['lay', 'sessions', { sessionActivity: { s: 'thinking' }, sessions: [{ id: 's', status: 'suspended', workflowId: 'w' }] }], result,
    ['props', { workflow: null }], result,
    ['lay', 'sessions', { sessions: [{ id: 's', status: 'running', workflowId: 'w' }, { id: 'v', status: 'running', workflowId: 'other' }] }], ['props', { workflow: 'w' }], result,
    ['props', { workflow: 'other' }], result, ['props', { workflow: 'w' }], result, ['props', { workflow: '' }], result,
  ]],
  ['remoteOwners', {}, [go, result,
    ['push', 'taskDetailOwnership.onRemoteOwnersChanged', [{ projectId: 'p', taskId: 'a' }, { projectId: 'p', taskId: 'b' }]], result,
    ['push', 'taskDetailOwnership.onRemoteOwnersChanged', [{ projectId: 'p', taskId: 'b' }, { projectId: 'p', taskId: 'a' }]], result,
    ['push', 'taskDetailOwnership.onRemoteOwnersChanged', [{ projectId: 'p', taskId: 'b' }]], result,
    ['push', 'taskDetailOwnership.onRemoteOwnersChanged', []], result,
    ['unmount'], ['push', 'taskDetailOwnership.onRemoteOwnersChanged', [{ projectId: 'p', taskId: 'c' }]],
  ]],
  ['sshHosts', {}, [go, ['push', 'ssh.onHostsChanged'], ['push', 'ssh.onHostsChanged'], ['unmount'], ['push', 'ssh.onHostsChanged']]],
  ['promptSender', {}, [go,
    ['toTask', 't', 'p', 'project'], ['answer', 'tasks.sendBoardPrompt', { outcome: 'held' }],
    ['toTask', 't', 'p', null], ['answer', 'tasks.sendBoardPrompt', { outcome: 'sent' }],
    ['toTask', 't', 'p', 'project'], ['fail', 'tasks.sendBoardPrompt', 'the agent is gone'],
    ['toTerminal', 's', 'p'], ['answer', 'sessions.sendBoardPrompt', { outcome: 'sent' }],
    ['toTerminal', 's', 'p'], ['answer', 'sessions.sendBoardPrompt', { outcome: 'held' }],
    ['toTerminal', 's', 'p'], ['fail', 'sessions.sendBoardPrompt', "Error invoking remote method 'session:send-board-prompt': Error: no such session"],
  ]],
  ['prompts', { path: '/repo', active: true }, [go, result, ['answer', 'boardConfig.getPrompts', { team: [], local: [own('a', 'Tidy up')] }], result]],
  ['promptFiles', { path: '/repo', active: true }, [go, result,
    ['push', 'boardConfig.onPromptsChanged', '/repo'], ['answer', 'boardConfig.getPrompts', { team: [own('old', 'Old')], local: [] }], result,
    ['answer', 'boardConfig.getPrompts', { team: [own('new', 'New')], local: [] }], result,
    ['push', 'boardConfig.onPromptsChanged', '/other'], ['push', 'boardConfig.onChanged', 'p'], ['push', 'boardConfig.onLocalApplied', 'p'],
    ['fail', 'boardConfig.getPrompts', 'no file'], ['fail', 'boardConfig.getPrompts', 'no file'], result,
    ['props', { path: '/other', active: true }], result, ['props', { path: '/repo', active: true }], result,
    ['answer', 'boardConfig.getPrompts', { team: [], local: [] }], result, ['props', { path: null, active: true }], result,
    ['unmount'], ['answer', 'boardConfig.getPrompts', { team: [], local: [] }],
  ]],
  ['promptFiles', { path: '/repo', active: false }, [go, ['answer', 'boardConfig.getPrompts', { team: [], local: [] }], result,
    ['push', 'boardConfig.onChanged', 'p'], ['props', { path: '/repo', active: true }], ['props', { path: '/repo', active: false }],
    ['props', { path: '/other', active: false }], result, ['props', { path: '', active: false }], result,
  ]],
  ['prChecks', { task: pr, project: 'p' }, [go, result, ['answer', 'tasks.listPrChecks', checked(['build', 'pending'], ['lint', 'passed'])], result,
    wait(29_999), wait(1), ['answer', 'tasks.listPrChecks', checked(['build', 'passed'])], result, wait(60_000),
    ['refresh'], ['answer', 'tasks.listPrChecks', null], result, wait(60_000),
    ['props', { task: { ...pr, pr_merge_readiness: 'conflicting' }, project: 'p' }], result, ['answer', 'tasks.listPrChecks', checked(['build', 'failed'])], result,
    ['props', { task: { ...pr, pr_number: 2 }, project: 'p' }], result, ['answer', 'tasks.listPrChecks', checked(['other', 'failed'])], result,
    ['props', { task: { ...pr, pr_state: 'merged' }, project: 'p' }], result, ['props', { task: null, project: null }], result,
  ]],
  // Two that show the same pull request share an answer for ten seconds.
  ['prChecks', { task: pr, project: null }, [wait(100_000), go, ['mount'], ['answer', 'tasks.listPrChecks', checked(['build', 'passed'])], result,
    wait(9_000), ['mount'], result, wait(1_000), ['mount'], ['fail', 'tasks.listPrChecks', 'offline'], result, ['mount'], ['refresh'],
    ['unmount'], ['unmount'], ['unmount'], ['unmount'], ['unmount'],
  ]],
  ['prChecks', { task: { ...pr, id: 't2' }, project: 'p' }, [go, ['answer', 'tasks.listPrChecks', checked(['build', 'pending'])], ['unmount'], wait(60_000), ['mount'], ['unmount'], ['answer', 'tasks.listPrChecks', checked(['build', 'pending'])], wait(60_000)]],
  // A look again that fails, answers for a pull request that is gone, and an old answer after a newer question.
  ['prChecks', { task: { ...pr, id: 't3' }, project: 'p' }, [go, ['answer', 'tasks.listPrChecks', checked(['build', 'pending'])], wait(30_000), ['fail', 'tasks.listPrChecks', 'offline'], result, wait(60_000),
    ['refresh'], ['props', { task: { ...pr, id: 't4' }, project: 'p' }], result, ['answer', 'tasks.listPrChecks', checked(['late', 'pending'])], result, ['answer', 'tasks.listPrChecks', checked(['mine', 'passed'])], result, wait(60_000),
    ['refresh'], ['refresh'], ['fail', 'tasks.listPrChecks', 'offline'], result, ['mount'], ['answer', 'tasks.listPrChecks', checked(['newer', 'passed'])], result, wait(10_000),
    ['props', { task: { ...pr, id: 't4', pr_state: 'merged' }, project: 'p' }], result, ['refresh'], result, ['props', { task: { ...pr, id: 't4', pr_state: 'draft' }, project: 'p' }], ['answer', 'tasks.listPrChecks', checked(['draft', 'passed'])], result,
    ['props', { task: { ...pr, id: 't4', pr_url: '' }, project: 'p' }], result, ['props', { task: { ...pr, id: 't4', pr_number: null }, project: 'p' }], result,
  ]],
  ['taskBoardFacts', { project: null }, [go, result,
    ['lay', 'projects', { currentProject: project('p'), projects: [project('p'), project('q')] }],
    ['lay', 'board', { swimlanes: [lane('a'), lane('b', { role: 'todo' })], boardProfiles: [{ id: 'fast', name: 'Fast', columns: {} }] }],
    ['lay', 'config', { config: { git: { defaultBaseBranch: 'develop', worktreesEnabled: false }, agent: { permissionMode: 'plan', execution: { codex: { mode: 'remote', workingDirectory: null } } } } }], result,
    ['props', { project: 'p' }], result, ['props', { project: 'q' }], result,
    ['answer', 'boardConfig.getBoardProfiles', [{ id: 'slow', name: 'Slow', columns: {} }]], ['answer', 'swimlanes.list', [lane('c', { role: 'todo' })]], result,
    ['answer', 'config.get', { git: { defaultBaseBranch: 'trunk', worktreesEnabled: true }, agent: { permissionMode: 'auto', execution: {} } }], result,
    ['props', { project: 'gone' }], result, ['fail', 'boardConfig.getBoardProfiles', 'x'], ['fail', 'swimlanes.list', 'x'], ['fail', 'config.get', 'x'], result,
    ['props', { project: 'q' }], ['props', { project: null }], ['answer', 'config.get', {}], ['answer', 'swimlanes.list', []], ['answer', 'boardConfig.getBoardProfiles', []], ['props', { project: 'q' }], result,
  ]],
  ['valuePulse', { value: 1 }, [go, ['element', true], ['props', { value: 1 }], ['props', { value: 2 }], wait(16), wait(349), wait(1),
    ['props', { value: 3 }], ['props', { value: 4 }], wait(16), wait(100), ['props', { value: 5 }], wait(400),
    ['props', { value: 6 }], ['unmount'], wait(1000),
  ]],
  ['valuePulse', { value: 1, resetKey: 'a', className: 'lit', durationMs: 100 }, [go, ['element', true],
    ['props', { value: 2, resetKey: 'a', className: 'lit', durationMs: 100 }], wait(16), ['props', { value: 3, resetKey: 'b', className: 'lit', durationMs: 100 }], wait(500),
    ['props', { value: 3, resetKey: 'b', className: 'lit', durationMs: 50 }], ['element', false],
    ['props', { value: 4, resetKey: 'b', className: 'lit', durationMs: 50 }], ['element', true], ['props', { value: 5, resetKey: 'b', className: 'lit', durationMs: 50 }], wait(66),
  ]],
  ['viewToggle', {}, [go, ['key', { key: 'B', code: 'KeyB', ctrlKey: true, shiftKey: true }], result,
    ['lay', 'projects', { currentProject: project('p') }], ['key', { key: 'B', code: 'KeyB', ctrlKey: true, shiftKey: true }], result,
    ['key', { key: 'B', code: 'KeyB', ctrlKey: true, shiftKey: true }], result, ['key', { key: 'b', code: 'KeyB' }], result,
  ]],
  ['searchPalette', {}, [go, result, ['key', { key: 'F', code: 'KeyF', ctrlKey: true, shiftKey: true }], result, ['key', { key: 'F', code: 'KeyF', ctrlKey: true, shiftKey: true }], result,
    ['key', { key: 'f', code: 'KeyF', ctrlKey: true }], result, ['key', { key: 'f', code: 'KeyF', ctrlKey: true }], result,
    ['takesPlainFind', true], ['key', { key: 'f', code: 'KeyF', ctrlKey: true }], result,
    ['settings', true], ['key', { key: 'F', code: 'KeyF', ctrlKey: true, shiftKey: true }], result, ['key', { key: 'F', code: 'KeyF', ctrlKey: true, shiftKey: true }], result,
    ['palette', 'close'], result, ['palette', 'open'], result, ['palette', 'close'],
  ]],
  ['onboarding', {}, [go, result, ['lay', 'board', { tasks: [{ id: 't', swimlane_id: 'a' }], swimlanes: [lane('a', { auto_spawn: true })] }], result,
    ['lay', 'projects', { currentProject: project('p') }], result,
    ['lay', 'config', { config: { onboardingBaseline: { p: { defaultAgent: 'codex', defaultModel: null, defaultEffort: null, permissionMode: 'default', swimlaneSignature: '' } } } }], result,
    ['lay', 'config', { onboardingStepsCompleted: { p: ['taskDetailOpened'], q: [] } }], result,
    ['lay', 'projects', { currentProject: project('q') }], result,
  ]],
  ['updateToasts', {}, [go, result, ['lay', 'updater', ready('1.0.0')], result, ['lay', 'config', { loading: false }], result, ['toasts'],
    ['answer', 'test.updateConfig', { persisted: true }], ['lay', 'config', { config: { lastSeenReleaseNotesVersion: '1.0.0' } }], ['lay', 'updater', ready('1.0.0', 'waiting')],
    ['lay', 'updater', ready('1.1.0')], ['toasts'], ['fail', 'test.updateConfig', 'disk full'], ['dismissToast', 'toast-1'], result,
    ['lay', 'updater', ready('1.2.0')], result, ['clickToast', 'toast-2'], result, ['toasts'],
    ['lay', 'updater', ready('1.3.0')], ['toasts'], ['lay', 'updater', { pageOpen: false }], result,
  ]],
  ['updateToasts', {}, [['lay', 'config', { loading: false, appVersion: '2.0.0' }], ['lay', 'updater', { landing: true, pageOpen: true, ...ready('2.1.0') }], go,
    ['landing'], ['lay', 'updater', { pageOpen: false }], wait(16), ['landing'], ['fail', 'test.updateConfig', 'disk full'], ['toasts'],
  ]],
  ['updateToasts', {}, [['lay', 'config', { loading: false }], ['lay', 'updater', { landing: true, pageOpen: false, ...ready('3.1.0', 'downloading') }], go, wait(16), ['landing'], ['lay', 'updater', ready('')], ['toasts']]],
  ['updateToasts', {}, [['lay', 'config', { loading: false }], ['lay', 'updater', { landing: true, pageOpen: false, ...ready('3.1.0', 'waiting') }], go, wait(16), ['landing'], ['answer', 'test.updateConfig', { persisted: true }], ['toasts']]],
  // The sidebar: dragged, folded, opened again, and pressed with no drag.
  ['sidebar', { visible: true, width: 300 }, [go, result, wait(16), result, ['press', 300], ...moves(304, 305, 260, 200, 150, 99, 60, 120, 390, 500), ['up'], result, wait(16), ['toggle'], result, ['toggle'], result]],
  ['sidebar', { visible: true, width: 250 }, [go, ['press', 250], ['move', 253], ['up'], result, wait(16), ['press', 250], ...moves(100, 20, 10), ['up'], result, wait(16), ['toggle'], result, ['toggle'], ['toggle'], result]],
  ['sidebar', { visible: true, width: 250 }, [go, ['press', 250], ...moves(20), ['up'], result, ['press', 0], ...moves(230), ['up'], result, wait(16), ['toggle'], result, ['toggle'], result, ['toggle'], ['toggle'], result]],
  ['sidebar', { visible: false, width: 320 }, [go, result, ['press', 0], ...moves(3, 40, 99, 100, 180, 230), ['up'], result, wait(16)]],
  ['sidebar', { visible: false, width: 320 }, [go, ['press', 0], ...moves(40), ['up'], result, ['toggle'], result]],
  ['sidebar', { visible: false, width: 120 }, [go, result, ['toggle'], result, ['props', { visible: true, width: 240 }], result, ['props', { visible: false, width: 240 }], result,
    ['props', { visible: true, width: 199 }], result, ['props', { visible: true, width: 401 }], result, ['props', { visible: true, width: 200 }], result, ['props', { visible: true, width: 400 }], result,
    ['press', 400], ...moves(350), ['props', { visible: true, width: 400 }], result, ['props', { visible: true, width: 220 }], result, ['up'], result, ['unmount'], wait(16),
  ]],
  ['split', { task: 't', place: { left: 100, width: 1000 } }, [go, result, ['press', 600], result, ...moves(700, 100, 50, 1090, 2000, 812), ['up'], result, wait(16),
    ['lay', 'sessions', { dividerRatio: { t: 0.3, u: 0.6 } }], result, ['press', 400], result, ['up'], result, ['press', 400], ['lay', 'sessions', { dividerRatio: { t: 0.4 } }], result, ...moves(650), ['up'], result,
    ['props', { task: 'u', place: { left: 0, width: 0 } }], result, ['press', 10], ...moves(500), ['up'], result, ['props', { task: 'u', place: null }], ['press', 10], result,
  ]],
  ['suggestions', { items: 3, open: true }, [go, result, ['menuKey', 'Enter'], ['menuKey', 'ArrowUp'], result, ['menuKey', 'ArrowDown'], result, ['menuKey', 'ArrowDown'], ['menuKey', 'ArrowDown'], result, ['menuKey', 'ArrowUp'], result, ['menuKey', 'a'], ['menuKey', 'Tab'], result,
    ['menuKey', 'Enter'], result, ['highlight', 2], result, ['props', { items: 2, open: true }], result, ['menuKey', 'Enter'], result, ['menuKey', 'Escape'], result,
    ['props', { items: 2, open: false }], ['menuKey', 'Escape'], ['menuKey', 'ArrowDown'], result, ['menuKey', 'Enter'], result, ['props', { items: 0, open: true }], ['menuKey', 'ArrowDown'], ['menuKey', 'ArrowUp'], ['menuKey', 'Enter'], result, ['menuKey', 'Escape'], result,
  ]],
  ['relocation', {}, [go, dialog, ['request', moving], ['answer', 'dialog.selectFolder', null], dialog, ['request', moving], ['answer', 'dialog.selectFolder', ''], dialog,
    ['request', moving], ['fail', 'dialog.selectFolder', 'no dialog'], dialog, ['request', moving], ['answer', 'dialog.selectFolder', 'D:\\'], dialog, ['question', 'onCancel'], dialog,
    ['request', moving], ['answer', 'dialog.selectFolder', 'D:\\new'], ['lay', 'board', { tasks: [{ id: 'task-one', title: 'Write <it> down' }] }],
    ['lay', 'sessions', { sessions: [
      { id: '1', projectId: 'p', status: 'running', taskId: 'task-one' }, { id: '2', projectId: 'p', status: 'queued', taskId: 'task-without-a-row' }, { id: '3', projectId: 'p', status: 'exited', taskId: 'task-one' },
      { id: '4', projectId: 'q', status: 'running', taskId: 'task-one' }, { id: '5', projectId: 'p', status: 'running', taskId: 'x', workflowId: 'w', transient: true }, { id: '6', projectId: 'p', status: 'running', taskId: 'x', transient: true },
      { id: '7', projectId: 'p', status: 'running', taskId: 'task-one', designAgentFor: 'task-one', transient: true }, { id: '8', projectId: 'p', status: 'suspended', taskId: 'task-one' },
      { id: '9', projectId: 'p', status: 'running', taskId: 'x', shellFor: { kind: 'command-terminal', slot: 'a' }, transient: true },
    ] }], dialog,
    ['question', 'onConfirm'], dialog, progress('q', 'copying', 1, 2), dialog, progress('p', 'moving', 0, 0), dialog, progress('p', 'copying', 1234, 20000), dialog,
    ['answer', 'test.relocateProject', { project: project('p', { name: 'Port "one"', path: 'D:\\new\\one' }), warnings: [] }], dialog, progress('p', 'copying', 3, 4), dialog,
    ['request', project('p', { name: 'one', path: '/home/dev/one' })], ['answer', 'dialog.selectFolder', '/srv/'], dialog, ['question', 'onConfirm'], ['answer', 'test.relocateProject', { project: project('p', { name: 'one', path: '/srv/one' }), warnings: ['source-delete-failed'] }], dialog,
    ['request', project('p', { name: 'one', path: '/' })], ['answer', 'dialog.selectFolder', '/srv'], dialog, ['question', 'onConfirm'], progress('p', 'copying', 5, 9), ['fail', 'test.relocateProject', "Error invoking remote method 'project:relocate': Error: The folder is in use"], dialog,
    ['request', moving], ['answer', 'dialog.selectFolder', 'E:/'], ['question', 'onConfirm'], ['unmount'], ['answer', 'test.relocateProject', { project: project('p', { name: 'one', path: 'E:/one' }), warnings: [] }],
  ]],
];

export default { hooks: { call: playHook, inputs } };
