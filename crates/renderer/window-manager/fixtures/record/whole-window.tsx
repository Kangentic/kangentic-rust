/**
 * The whole task window, drawn by React and used the way a person does. `tests/task_window/` plays the same steps.
 *
 * Its parts are the real ones of `ui-task-detail`, over the stand-ins that crate records them with. A call of the
 * window's host is a call to `host.<name>`, answered by a step. The cases of `tests/ui/task-detail-save-hotkey.spec.ts`,
 * `task-detail-move-column-hotkeys.spec.ts`, `task-detail-close-on-pause.spec.ts`, `task-detail-maximize.spec.ts` and
 * `artifacts-view.spec.ts` are among them, as far as they need no browser.
 */
import { playDrawn } from '../../../components/dialogs/task-detail/window/fixtures/record/draw';
import { session } from '../../../components/dialogs/task-detail/window/fixtures/record/hooks';
import { HOST, toasts } from '../../../components/dialogs/task-detail/window/fixtures/record/scene';
import { lane, task } from '../../../components/dialogs/task-detail/window/fixtures/record/small';
import { endings, page, type Step } from '../../../hooks/fixtures/record/page';
import { changes, OPEN, TASK, type PanelName } from './changes';
import { TaskDetailHostProvider, type TaskDetailHostValue } from '../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { invalidateGitBranchesCache } from '../../../../../src/renderer/utils/git-branches';
import { createOverlayEntry } from '../../../../../src/renderer/utils/overlay-gate';
import { invalidateProjectProbeCache } from '../../../../../src/renderer/utils/project-probe';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../src/renderer/utils/renderer-failure';
import { openInTaskBrowser } from '../../../../../src/renderer/utils/task-link-browser';
import { TaskDetailWindow } from '../../../../../src/renderer/window-manager/components/TaskDetailWindow';
import { WindowManagerProvider } from '../../../../../src/renderer/window-manager/context';
import { createSnapPreviewController } from '../../../../../src/renderer/window-manager/dnd/snap-preview-controller';
import { requestWindowClose } from '../../../../../src/renderer/window-manager/store/window-close-registry';
import { createWindowManagerStore, type WindowManager } from '../../../../../src/renderer/window-manager/store/window-store';
import type { Session, ShortcutConfig, Task } from '../../../../../src/shared/types';

// The terminals are told of a new size. `manager-resize-gate` has when, so nothing is written down here, and one can come after its scene.
globalThis.dispatchEvent ??= () => true;

const WINDOW = 'w-window-1';
const HOST_CALLS = ['updateTask', 'deleteTask', 'moveTask', 'unarchiveTask', 'sendToBacklog', 'refresh'];

interface Shows {
  task: Task;
  isFocused?: boolean;
  isMaximized?: boolean;
  initialEdit?: boolean;
  retainedProjectId?: string;
  parked?: boolean;
  /** The window is an OS window of its own. */
  ownsOsWindow?: boolean;
  host?: Partial<Pick<TaskDetailHostValue, 'projectId' | 'swimlanes' | 'shortcutsSuppressed' | 'shortcuts'>> & { browserEnabled?: boolean; boards?: object[] };
}

/** What a scene made, for the window that is drawn in it. */
let scene: { manager: WindowManager; host: object; note: (...line: unknown[]) => void };
const snap = createSnapPreviewController();
const drags = () => scene.note('drags');
const closes = () => scene.note('closes');
const LAYER = { minSize: { width: 300, height: 200 } };
const OWN = { ...LAYER, ownsOsWindow: true };

function Shown({ host: { browserEnabled = true, ...change } = {}, ownsOsWindow, isFocused = true, isMaximized = false, ...shown }: Shows) {
  const host = { ...scene.host, ...change, config: { ...HOST.config, browserEnabled } };
  return (
    <TaskDetailHostProvider value={host as unknown as TaskDetailHostValue}>
      <WindowManagerProvider manager={scene.manager} layer={ownsOsWindow ? OWN : LAYER} snap={snap}>
        <TaskDetailWindow {...shown} windowId={WINDOW} isFocused={isFocused} isMaximized={isMaximized} titleBarPointerDown={drags} requestClose={closes} />
      </WindowManagerProvider>
    </TaskDetailHostProvider>
  );
}

const asked = (name: string, ...args: unknown[]) => (window.electronAPI as unknown as Record<string, Record<string, (...args: unknown[]) => unknown>>).host[name](...args);

/** The page of the drawn components forgets who listens on the document. This one tells them of a key, after the window. */
function listenOnDocument(): void {
  let listeners: Array<{ name: string; listener: (event: unknown) => void; capture: boolean }> = [];
  page.addEventListener = (name: string, listener: (event: unknown) => void, capture = false) => { listeners.push({ name, listener, capture }); };
  page.removeEventListener = (name: string, listener: unknown) => { listeners = listeners.filter((known) => known.name !== name || known.listener !== listener); };
  window.addEventListener('keydown', (event) => {
    for (const isFirst of [true, false]) for (const known of listeners.filter(({ name, capture }) => name === 'keydown' && capture === isFirst)) known.listener(event);
  });
}

/** The recorder loads no catalog, so Lingui warns of each text it has to compile. The app has them compiled. */
function hushTexts(): void {
  const warn = console.warn;
  console.warn = (...words: unknown[]) => { if (!String(words[0]).startsWith('Uncompiled message')) warn(...words); };
}

const whole = playDrawn({
  view: (shown: Shows) => <Shown {...shown} />,
  steps: ({ note, send }) => {
    const manager = createWindowManagerStore({ idPrefix: 'w', kind: 'task-detail' });
    manager.store.getState().openWindow({ anchor: TASK, title: 'Task', sessionId: null });
    const host = {
      ...HOST, swimlanes: LANES, isMoveConfirmPending: () => false, archiveTask: (id: string) => note('archived', id), updateAttachmentCount: (id: string, delta: number) => note('count', id, delta),
      ...Object.fromEntries(HOST_CALLS.map((name) => [name, (...args: unknown[]) => asked(name, ...args)])),
    };
    scene = { manager, host, note };
    listenOnDocument();
    hushTexts();
    invalidateGitBranchesCache();
    invalidateProjectProbeCache();
    const overlay = createOverlayEntry();
    endings.push(() => overlay.close());
    const { config } = useConfigStore.getState();
    endings.push(() => useConfigStore.setState({ config }));
    endings.push(() => { delete (globalThis as { portDrawer?: boolean }).portDrawer; });
    // The save of a scene's view waits half a second, and is not for the next scene.
    endings.push(() => useSessionStore.getState().reloadDetailViewState(TASK, undefined));
    setRendererFailureSink((_error, { area, op }) => note('reported', area, op));
    endings.push(() => { setRendererFailureSink(null); resetRendererFailureReports(); });
    return {
      ...changes,
      /** A key of the keyboard, wherever the focus is. */
      hits: (key: string, held: string = '', repeat = false) => send('keydown', {
        key, code: /^[a-z]$/i.test(key) ? `Key${key.toUpperCase()}` : key, ctrlKey: held.includes('Ctrl'), shiftKey: held.includes('Shift'), altKey: held.includes('Alt'), metaKey: false, repeat,
      }),
      overlay: (isOpen: boolean) => { if (isOpen) overlay.open(); else overlay.close(); },
      /** A click outside asks the window to close. */
      dismiss: () => requestWindowClose(WINDOW),
      layer: (name: string, ...values: unknown[]) => { (manager.store.getState() as unknown as Record<string, (...given: unknown[]) => void>)[name](...values); },
      where: () => note('window', manager.store.getState().windows[WINDOW].state),
      open: () => {
        const state = useSessionStore.getState();
        note('open', (Object.keys(OPEN) as PanelName[]).filter((name) => state[OPEN[name]].has(TASK)));
      },
      /** The drawer of the Artifacts view can have the terminal of the task's agent, or cannot. */
      drawer: (has: boolean) => { (globalThis as { portDrawer?: boolean }).portDrawer = has; },
      /** A link that knows the task only by its id, such as the one of its pull request on the card. */
      link: () => note('link', openInTaskBrowser(TASK, 'https://example.com/pull/44', (url) => note('outside', url))),
      claims: () => note('claims', useSessionStore.getState().dialogSessionIds),
      toasts: () => note('toasts', toasts()),
    };
  },
});

const LANES = [
  lane('todo', 0, { role: 'todo', name: 'To Do' }), lane('executing', 1, { name: 'Executing' }), lane('review', 2, { name: 'Code Review', session_target: 'isolated' }), lane('done', 3, { role: 'done', name: 'Done' }),
];
const fixing = task({ title: 'Fix the login', description: 'It hangs.', labels: ['bug'], display_id: 12 });
const planned = { ...fixing, swimlane_id: 'todo' };
const linked = { ...fixing, workflow_id: 'flow' };
const archived = { ...fixing, swimlane_id: 'done', archived_at: '2026-10-20T17:00:00.000Z' };
/** What a base names is kept for as long as the app runs, so each scene that asks has a base of its own. */
const inWorktree = (base: string) => ({ ...fixing, worktree_path: '/mock/worktree', use_worktree: 1, base_branch: base }) as Task;
const show = (change: Partial<Shows> = {}): Step => ['show', { task: fixing, ...change }];
const live = session('live', 'running');
const paused = session('paused', 'suspended');
const sessions = (...of: Session[]): Step => ['sessions', of, { activity: { live: 'thinking' } }];
/** The task has a shell that runs. `task-panels` has one that starts. */
const shell = session('sh', 'running', { taskId: 'sh', shellFor: { kind: 'task', taskId: TASK } } as Partial<Session>);
const running = sessions(live);
const [UPDATE, DELETE, MOVE, SEND, REFRESH] = ['updateTask', 'deleteTask', 'moveTask', 'sendToBacklog', 'refresh'].map((name) => `host.${name}`);
const [SUSPEND, RESUME] = ['sessions.suspend', 'sessions.resume'];
const click = (name: string): Step => ['click', name];
const typeTitle = (title: string): Step => ['type', '<input', title];
const save: Step = ['hits', 's', 'Ctrl'];
const escape: Step = ['hits', 'Escape'];
const close = click('task-detail-close');
const artifacts: Step = ['hits', 'O', 'Ctrl Shift'];

const [NAVIGATE, CLOSE_PAGE] = ['browser.navigatePopOut', 'browser.closePaneByUser'];
const popOut = click('pop-out-button-task-detail');
const saveAndLeave = click('task-detail-unsaved-confirm-confirm');
const locked: Step = ['fail', UPDATE, 'database is locked'];
const saved: Step = ['answer', UPDATE, fixing];
const shortcut = (label: string, command: string) => ({ label, command, source: 'team' }) as ShortcutConfig & { source: 'team' };
const shortcuts = [shortcut('Folder', 'open "{{cwd}}" --project "{{projectPath}}"'), shortcut('Say', 'say {{taskTitle}} on {{branchName}} and {{taskTitle}}')];
const issue = { url: 'https://example.com/issues/7', tracker: 'github', issue_id: '7', display_id: '#7', repository: 'owner/repo', title: 'Login' };
/** What a click on `AdvancedOverridesSection` and one on `TaskBranchRow` choose. A task that has all but one of them changes in that one. */
const CHOSEN = { run_mode: 'manual', profile_id: 'fast', agent_override: 'codex', model_override: 'large', effort_override: 'high', permission_mode: 'plan' } as Partial<Task>;
/** The click chooses one base, so each of its scenes has a project of its own. See `inWorktree`. */
const BRANCHED = { branch_name: 'fix-login', base_branch: 'develop', use_worktree: 0 } as Partial<Task>;
const allButOne = (all: Partial<Task>): Partial<Task>[] => [all, ...Object.keys(all).map((name) => Object.fromEntries(Object.entries(all).filter(([known]) => known !== name)))];

const faces: Step[][] = [
  // What each state of a session shows, and what each bar has.
  [show()], [running, show()], [sessions(session('live', 'queued')), show()], [sessions(paused), show()], [sessions(session('live', 'exited', { exitCode: 3 })), show()],
  [['sessions', [], { progress: { [TASK]: 'Creating worktree' } }], show()],
  [running, ['label', '/compact'], show(), ['label', null]],
  ...[planned, archived, inWorktree('develop'), linked].map((of): Step[] => [running, show({ task: of })]),
  [show({ task: archived })], [show({ task: planned })], [show({ task: { ...planned, workflow_id: 'flow' } })],
  // Another column, another focus, another size.
  [running, show(), show({ isFocused: false }), show({ isMaximized: true }), show({ task: { ...fixing, swimlane_id: 'review' } }), show({ task: { ...fixing, swimlane_id: 'nowhere' } }), ['gone']],
  // No Browser in this project, no columns yet, and no project.
  // The body gives a Browser pane no project where the original gives it an empty one, so that scene has none open.
  ...[{ browserEnabled: false }, { swimlanes: [] }].map((host): Step[] => [running, ['opens', 'browser'], show({ host }), ['hits', 'B', 'Ctrl Shift'], artifacts, ['open']]),
  // The Browser is switched off while the window has its pane open, and on again.
  [running, ['opens', 'browser'], show(), ['open'], show({ host: { browserEnabled: false } }), ['open'], ['hits', 'B', 'Ctrl Shift'], ['open'], show(), ['open']],
  [running, show({ host: { projectId: '' } }), artifacts, ['open']],
  // A window of its own.
  [running, show({ ownsOsWindow: true }), ['hits', 'M', 'Ctrl Shift'], escape, ['hits', 'W', 'Ctrl Shift'], ['edit'], ['where']],
  [show({ task: planned, ownsOsWindow: true, initialEdit: true })],
];

const forms: Step[][] = [
  // To Do opens on the form, whoever opens it, and a session lets its face through.
  [show({ task: planned }), typeTitle('Fix the sign-in'), save, ['answer', UPDATE, planned]],
  [sessions(session('live', 'queued')), show({ task: planned })],
  [show({ task: planned, initialEdit: true }), click('"Cancel')],
  // Edit, asked for from outside. An older request is not for this window.
  [['edit'], running, show(), ['edit'], ['edit'], click('"Cancel'), ['edit']],
  [running, show({ retainedProjectId: 'p1' }), ['edit'], show(), ['edit']],
  // The save key: a repeat, a save that runs, and one that failed.
  [running, show({ initialEdit: true }), typeTitle('Fix the sign-in'), ['hits', 's', 'Ctrl', true], save, save, ['answer', UPDATE, fixing]],
  [show({ initialEdit: true }), typeTitle('Fix the sign-in'), save, ['fail', UPDATE, 'database is locked'], ['toasts'], save, ['answer', UPDATE, fixing]],
  // Where the key is not the form's.
  [running, show(), save], [show({ initialEdit: true, isFocused: false }), save], [show({ initialEdit: true, host: { shortcutsSuppressed: true } }), save, escape],
  [show({ initialEdit: true }), ['overlay', true], save, escape, ['overlay', false], save],
  [['opens', 'artifacts'], show({ initialEdit: true }), artifacts, save],
  // It stays the form's while the form cannot be saved.
  [show({ initialEdit: true }), ['type', '<textarea', 'x'.repeat(27_501)], save, close, click('"Discard')],
  // The buttons of the form.
  [show({ initialEdit: true }), typeTitle('Fix the sign-in'), click('"Save'), ['answer', UPDATE, fixing]],
  [show({ task: planned }), click('"Delete'), ['click', '"Cancel', { at: 1 }]], [show({ task: planned }), ['skipDeleteConfirm', true], click('"Delete'), ['answer', DELETE]],
  [show({ task: planned }), click('AdvancedOverridesSection'), click('TaskBranchRow'), click('ArtifactsField'), save, ['answer', UPDATE, planned]],
  // The copy of its number.
  [show({ initialEdit: true }), click('task-display-id'), ['wait', 5000]],
  // An agent starts while the form is up. What was typed is saved, and too much is not.
  [show({ initialEdit: true }), typeTitle('Fix the sign-in'), running, ['answer', UPDATE, fixing]],
  [show({ initialEdit: true }), ['type', '<textarea', 'x'.repeat(27_501)], running],
  [show(), running], [running, show({ initialEdit: true }), sessions(paused)],
  // The page of a Browser pane stays under the form, and goes with it when it ends.
  [running, ['opens', 'browser'], ['guest', true], show(), ['edit'], click('"Cancel'), ['edit'], ['guest', false], click('"Cancel')],
  [running, ['opens', 'browser'], ['guest', true], show(), ['edit'], show({ parked: true }), show(), ['claims']],
];

const leaving: Step[][] = [
  // Every way out, with nothing to lose.
  ...[close, escape, ['hits', 'W', 'Ctrl Shift'] as Step, ['dismiss'] as Step].flatMap((way) => [[running, show(), way], [show({ initialEdit: true }), typeTitle('Fix the sign-in'), way, ['overlay', false], click('task-detail-unsaved-confirm-cancel'), way, click('task-detail-unsaved-discard')]]),
  // Kept for its page: nothing outside reaches it.
  ...[{ parked: true }, { retainedProjectId: 'p1' }].map((of): Step[] => [running, ['opens', 'browser'], ['guest', true], show(), ['claims'], show(of), ['claims'], ['dismiss'], show(), ['claims'], ['dismiss']]),
  // Paused: it closes on the face it had, and shows the new one if it stays.
  [running, show(), click('header-toggle-session-btn'), sessions(paused), ['answer', SUSPEND], ['answer', REFRESH], ['wait', 1000], ['wait', 5000]],
  [running, show(), click('header-toggle-session-btn'), ['fail', SUSPEND, 'The agent did not stop'], ['answer', 'sessions.reconcile', live], ['wait', 5000]],
  [sessions(paused), show(), click('header-toggle-session-btn'), running, ['answer', RESUME, live], ['answer', REFRESH]],
  [running, show(), close, sessions(paused), ['wait', 1000], running],
  [running, ['opens', 'browser'], ['guest', true], show(), close, sessions(paused), show({ parked: true }), show()],
  // The window is gone before the answer comes.
  ...[['answer', UPDATE, fixing] as Step, ['fail', UPDATE, 'database is locked'] as Step].map((ends): Step[] => [running, show({ initialEdit: true }), typeTitle('Fix the sign-in'), save, escape, click('task-detail-unsaved-discard'), ['gone'], ends, ['toasts']]),
  [running, show(), click('header-toggle-session-btn'), ['gone'], ['answer', SUSPEND], ['answer', REFRESH], ['wait', 5000], ['toasts']],
  [sessions(paused), show(), click('header-toggle-session-btn'), ['gone'], ['fail', RESUME, 'no such session'], ['toasts']],
  [running, show(), ['hits', 'ArrowRight', 'Alt Shift'], ['gone'], ['fail', MOVE, 'no such column'], ['toasts']],
  [show({ task: planned }), ['skipDeleteConfirm', true], click('"Delete'), ['gone'], ['answer', DELETE], ['toasts']],
  // Save, in the question. The window closes although an agent runs, and stays when the save fails or an earlier one still runs.
  [running, show({ initialEdit: true }), typeTitle('Fix the sign-in'), close, saveAndLeave, saved],
  [running, show({ initialEdit: true }), typeTitle('Fix the sign-in'), close, saveAndLeave, locked, ['toasts'], close],
  [running, show({ initialEdit: true }), typeTitle('Fix the sign-in'), save, close, saveAndLeave, locked, saveAndLeave, saved],
  // To a window of its own.
  // What it shows is saved first, for the new window to read.
  [running, show(), popOut], [running, show(), ['hits', 'G', 'Ctrl Shift'], popOut, ['answer', 'tasks.setDetailViewState']], [running, ['opens', 'artifacts'], show(), popOut], [show({ initialEdit: true }), popOut],
  [show({ initialEdit: true }), typeTitle('Fix the sign-in'), popOut, popOut, close, click('task-detail-unsaved-confirm-cancel'), popOut, click('task-detail-unsaved-discard')],
  ...[saved, locked].map((ends): Step[] => [running, show({ initialEdit: true }), typeTitle('Fix the sign-in'), popOut, saveAndLeave, ends, ['toasts']]),
  [show({ initialEdit: true }), ['type', '<textarea', 'x'.repeat(27_501)], popOut, click('"Discard')],
  // Each field of the form alone is something to lose.
  ...allButOne(CHOSEN).map((has): Step[] => [show({ task: { ...planned, ...has } }), click('AdvancedOverridesSection'), close]),
  ...allButOne(BRANCHED).map((has, index): Step[] => [show({ task: { ...planned, ...has }, host: { projectId: `branched-${index}` } }), click('TaskBranchRow'), close]),
  ...[['type', 'pr-url-input', 'https://github.com/acme/app/pull/45'] as Step, ['type', '<textarea', 'It hangs for good.'] as Step, click('Remove bug'), click('ArtifactsField'), click('issue-link-remove')]
    .map((change): Step[] => [show({ task: { ...fixing, issue_links: [issue] as Task['issue_links'] }, initialEdit: true }), change, close]),
  [show({ initialEdit: true }), click('task-priority'), ['click', 'task-priority-option', { at: 3 }], close],
  // What a task has already is not.
  ...[{ use_worktree: 1 }, { use_worktree: 0 }, { base_branch: 'develop' }, { pr_url: 'https://github.com/acme/app/pull/44', priority: 2 }].map((has): Step[] => [show({ task: { ...fixing, ...has } as Task, initialEdit: true }), close]),
];

const panels: Step[][] = [
  // Every key, twice.
  ...['B', 'G', 'K', 'O', 'T'].map((key): Step[] => [key === 'T' ? sessions(live, shell) : running, show(), ['hits', key, 'Ctrl Shift'], ['open'], ['wait', 500], ['hits', key, 'Ctrl Shift'], ['open'], ['wait', 500]]),
  // One puts the other away.
  [running, show({ task: linked }), ['hits', 'B', 'Ctrl Shift'], ['hits', 'G', 'Ctrl Shift'], ['open'], ['hits', 'K', 'Ctrl Shift'], ['open'], artifacts, ['open'], ['ended', 'ArtifactsView'], ['hits', 'B', 'Ctrl Shift'], ['open']],
  // Not while the form is up, except the artifacts.
  [running, show({ initialEdit: true }), ['hits', 'B', 'Ctrl Shift'], ['hits', 'G', 'Ctrl Shift'], ['hits', 'K', 'Ctrl Shift'], ['hits', 'T', 'Ctrl Shift'], ['open'], artifacts, ['ended', 'ArtifactsView'], artifacts, ['ended', 'ArtifactsView'], ['open']],
  // The view slides away by its own button, and is caught on its way.
  [running, ['opens', 'artifacts'], show(), escape, click('ArtifactsView'), artifacts, click('ArtifactsView'), ['wait', 400], ['open'], escape],
  [running, ['opens', 'artifacts'], show({ isFocused: false }), show({ parked: true }), show()],
  // Under the form of a task in To Do, unless the card's own artifacts were clicked.
  [['opens', 'artifacts'], show({ task: planned }), ['asks for artifacts'], ['edit'], click('"Cancel')], [['opens', 'artifacts'], ['asks for artifacts'], show({ task: planned }), ['edit']],
  // The workflow, from the form.
  [show({ task: { ...planned, workflow_id: 'flow' } }), click('workflow-toggle'), click('TaskWorkflowPanel'), click('workflow-toggle'), click('workflow-toggle')],
  [running, show({ task: linked, initialEdit: true }), click('workflow-toggle'), show({ task: linked, initialEdit: true, retainedProjectId: 'p2' }), show({ task: fixing, initialEdit: true })],
  // A link of the terminal opens in the Browser pane.
  [running, show(), ['hits', 'K', 'Ctrl Shift'], click('TerminalTab'), ['open']], [running, show({ host: { browserEnabled: false } }), click('TerminalTab')],
  [running, ['popOuts', ['browser:p1:task-1']], show(), click('TerminalTab'), ['open']],
  // A pane in a window of its own takes it, unless that window is gone by then.
  ...[['answer', NAVIGATE, true] as Step, ['answer', NAVIGATE, false] as Step, ['fail', NAVIGATE, 'no such window'] as Step].map((ends): Step[] => [running, ['popOuts', ['browser:p1:task-1']], show(), click('TerminalTab'), ends, ['open']]),
  // The other links of the task find the browser of its window by the task.
  [show(), ['link'], running, ['link'], ['open']],
  [running, ['opens', 'browser'], ['guest', true], show(), ['link'], show({ parked: true }), ['link'], show(), ['open'], ['wait', 5000]],
  [running, ['popOuts', ['browser:p1:task-1']], show({ retainedProjectId: 'p1' }), ['link'], ['answer', NAVIGATE, false]],
  // Its page is closed from the menu.
  [running, ['opens', 'browser'], ['guest', true], show(), click('Actions'), click('kebab-close-browser'), ['open'], ['answer', CLOSE_PAGE], ['open']],
  // The drawer of the artifacts has the agent's terminal, so the one of the window is down.
  [['drawer', true], running, show(), artifacts, ['ended', 'ArtifactsView'], artifacts, ['ended', 'ArtifactsView']],
  // A shortcut of the header, in the worktree and in the project.
  ...[{ ...inWorktree('short'), branch_name: 'fix;login', title: 'Fix "the" login; now' }, fixing].map((of): Step[] => [running, show({ task: of, host: { shortcuts } }), click('shortcut-pill-folder'), click('shortcut-pill-say')]),
];

const moves: Step[][] = [
  // One column on, one back. A second press waits for nothing, and a key that repeats does nothing.
  ...['Left', 'Right'].map((to): Step[] => [running, show(), ['hits', `Arrow${to}`, 'Alt Shift'], ['hits', `Arrow${to}`, 'Alt Shift'], ['answer', MOVE, { ok: true }], ['hits', `Arrow${to}`, 'Alt Shift', true], ['hits', `Arrow${to}`, 'Alt Shift'], ['fail', MOVE, 'no such column'], ['toasts'], ['hits', `Arrow${to}`, 'Alt Shift']]),
  // At an edge, in a form, finished, and in a window that has not the keys.
  [show({ task: planned }), ['hits', 'ArrowRight', 'Alt Shift']], [running, show({ task: { ...fixing, swimlane_id: 'done' } }), ['hits', 'ArrowRight', 'Alt Shift']], [show({ task: archived }), ['hits', 'ArrowLeft', 'Alt Shift']],
  [running, show({ isFocused: false }), ['hits', 'ArrowRight', 'Alt Shift']], [running, show({ initialEdit: true }), ['hits', 'ArrowRight', 'Alt Shift']],
  // Its size and its place.
  [running, show(), ['hits', 'M', 'Ctrl Shift'], ['where'], ['hits', 'M', 'Ctrl Shift'], ['where'], click('task-detail-maximize'), ['where']],
  [show({ initialEdit: true }), click('task-detail-maximize'), ['where']],
  [running, ['layer', 'openWindow', { anchor: 'other', title: 'Other', sessionId: null }], ['layer', 'dockWindow', WINDOW, 'left'], ['layer', 'dockWindow', 'w-window-2', 'right'], show(), ['where'], ['layer', 'untileWindow', WINDOW], ['where']],
  // To the backlog, which asks first when there is an agent.
  [show({ task: { ...inWorktree('next'), session_id: 'live' } }), click('Actions'), click('"Send to Backlog'), click('"Cancel')],
  [show({ task: { ...inWorktree('later'), session_id: 'live' } }), click('Actions'), click('"Send to Backlog'), click('send-to-backlog-dialog-confirm'), ['answer', SEND]],
  [running, show(), click('Actions'), click('"Delete'), click('"Cancel')], [show(), click('Actions'), click('"Delete'), ['click', '"Delete', { at: 1 }], ['answer', DELETE], ['toasts']],
];
/** Where a finished task can go, in a project of one board and of two. The rows are drawn in another way since 0.74.0, so `../newer` records these. */
const onTwoBoards = [...LANES.map((lane) => ({ ...lane, board_id: 'home' })), { ...LANES[0], id: 'bugs-todo', board_id: 'bugs' }] as typeof LANES;
const finished: Step[][] = [{}, { swimlanes: onTwoBoards, boards: [{ id: 'home', name: null }, { id: 'bugs', name: 'Bugfix' }] }].map((host) => [show({ task: archived, host }), click('Actions'), click('"Move to')]);

/** The first Changes panel of a run waits for its code, which the port has in its page. So one is drawn before the scenes. */
let warmed: Promise<unknown> | undefined;
const warm = async (steps: Step[]) => {
  warmed ??= whole([running, ['opens', 'changes'], show(), ['wait', 500], ['gone']]);
  await warmed;
  return whole(steps);
};
const scenes = (inputs: Step[][]) => ({ call: warm, inputs: inputs.map((steps): [Step[]] => [steps]) });
/** The Designer of this task works. Since 0.74.0 its badge is gone while the view is open, so `../newer` records these. Without a project there is no Designer. */
const hasOpenView = (steps: Step[]) => steps.some(([name, value, held]) => (name === 'hits' && value === 'O' && held === 'Ctrl Shift') || (name === 'opens' && value === 'artifacts') || name === 'asks for artifacts')
  && !steps.some(([name, value]) => name === 'show' && (value as Shows).host?.projectId === '');
const closed = (inputs: Step[][]) => scenes(inputs.filter((steps) => !hasOpenView(steps)));
export const finishedRecordings = { 'moves-of-a-finished-task': scenes(finished) };
export const openViewRecordings = { 'open-artifacts': scenes([...faces, ...forms, ...leaving, ...panels, ...moves].filter(hasOpenView)) };
export const wholeWindowRecordings = {
  'window-faces': closed(faces), 'window-forms': closed(forms), 'window-leaving': closed(leaving), 'window-panels': closed(panels), 'window-moves': closed(moves),
};
