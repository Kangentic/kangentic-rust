// Parts of the task window that the original has inside `TaskDetailWindow`, played on the whole of it.
// Only what the part does is written down, not what the window asks for as it opens.
import { i18n } from '@lingui/core';
import { LinguiContext } from '@lingui/react';
import { createElement, isValidElement, type ReactElement, type ReactNode } from 'react';
import { drawn as drawnMarkup } from '../../../../../scripts/port-record-page';
import { mount } from '../../../hooks/fixtures/record/hooks';
import { endings, page, play, replaceGlobals, type Step } from '../../../hooks/fixtures/record/page';
import { ArtifactsView } from '../../../../../src/renderer/components/artifacts/view/ArtifactsView';
import { DialogFooterActions } from '../../../../../src/renderer/components/dialogs/DialogFooterActions';
import { ConfirmDialog } from '../../../../../src/renderer/components/dialogs/ConfirmDialog';
import { TaskDetailEditForm, TaskDetailHeader } from '../../../../../src/renderer/components/dialogs/task-detail';
import { TaskArtifactsButton } from '../../../../../src/renderer/components/dialogs/task-detail/ArtifactsHeaderButton';
// @ts-expect-error The original does not export it.
import { TaskDetailHostContext } from '../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { PopOutButton } from '../../../../../src/renderer/pop-out/PopOutButton';
import { TaskWorkflowPanel } from '../../../../../src/renderer/components/workflows/TaskWorkflowPanel';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { TaskDetailWindow } from '../../../../../src/renderer/window-manager/components/TaskDetailWindow';
import { pieces } from './pieces';
import { begin, floating, id, mixed, open, overlayRect, pair, place, small, stack, type Note, type Rect } from './gestures';

const hold = (context: unknown, value: unknown) => { (context as { _currentValue: unknown })._currentValue = value; };

interface Shown { role?: string | null; initialEdit?: boolean; isFocused?: boolean; projectId?: string | null }
/** Opens the window. Its frame and the overlay are on the page when `rect` and `overlay` say where. */
const openTaskWindow = (note: Note, actions: Step[], windowId: string, rect: Rect | null, overlay: Rect | null, { role = null, initialEdit, isFocused = true, projectId = 'p' }: Shown = {}) => {
  const { act, known } = begin(note, actions, small);
  class HTMLElement {}
  replaceGlobals({ HTMLElement, dispatchEvent: () => true });
  const frameName = `window-frame-${windowId}`;
  if (rect) Object.setPrototypeOf(known(frameName, { ...rect, left: rect.left + overlayRect.left, top: rect.top + overlayRect.top }), HTMLElement.prototype);
  if (overlay) Object.setPrototypeOf(known('window-overlay', overlay), HTMLElement.prototype);
  page.querySelector = (selector: string) => {
    if (selector.includes(frameName)) return rect && known(frameName);
    return selector.includes('window-overlay') ? overlay && known('window-overlay') : null;
  };
  hold(LinguiContext, { i18n, _: i18n._.bind(i18n) });
  const config = { labelColors: {}, defaultBaseBranch: 'main', worktreesEnabled: true, agentExecution: {}, browserEnabled: true };
  hold(TaskDetailHostContext, { projectId, projectPath: '/mock/p', swimlanes: [{ id: 'l', role }], shortcuts: [], config, shortcutsSuppressed: false, updateTask: (change: { title: string }) => (globalThis as unknown as { electronAPI: { tasks: { update: (title: string) => unknown } } }).electronAPI.tasks.update(change.title) });
  const task = { id: 't', display_id: 1, title: 'Task', description: '', swimlane_id: 'l', archived_at: null, run_mode: 'default', labels: [], priority: 0, attachment_count: 0, workflow_id: 'w' };
  const window = mount(TaskDetailWindow as never as (props: object) => ReactNode, { task, windowId, isFocused, isMaximized: false, initialEdit, titleBarPointerDown: () => {}, requestClose: () => note('close') });
  return { act, window };
};

const only = (answers: unknown[], ...names: string[]) => (answers as unknown[][][]).map((lines) => lines.filter(([name]) => names.includes(name as string)));

/** The keys that snap a window. */
const snapKeys = async (actions: Step[], windowId: string, rect: Rect | null, overlay: Rect | null, steps: Step[]) => only(await play(steps, ({ note, send }) => {
  const { act } = openTaskWindow(note, actions, windowId, rect, overlay);
  return {
    snap: (direction: string) => {
      const key = `Arrow${direction[0].toUpperCase()}${direction.slice(1)}`;
      send('keydown', { key, code: key, ctrlKey: true, shiftKey: true, altKey: false, metaKey: false });
    },
    do: (...step: Step) => act(step),
  };
}), 'windows', 'layout change');

type Props = Record<string, unknown> & { children?: ReactNode };
/** The first element that fits, in what the window drew. */
const find = (drawn: unknown, fits: (element: ReactElement<Props>) => boolean): Props | undefined => {
  if (Array.isArray(drawn)) {
    for (const one of drawn) {
      const found = find(one, fits);
      if (found) return found;
    }
    return undefined;
  }
  if (!isValidElement<Props>(drawn)) return undefined;
  return fits(drawn) ? drawn.props : find(drawn.props.children, fits);
};

type PanelName = 'browser' | 'changes' | 'description' | 'shell' | 'artifacts' | 'workflow';
interface World extends Shown {
  /** What the session store has open. */
  open?: PanelName[];
  /** The task has a shell that runs. */
  shell?: boolean;
  /** The drawer of the Artifacts view can have the task's terminal. */
  drawer?: boolean;
  /** The user asked for the Artifacts view as the window opened. */
  asked?: boolean;
}

/** The panels of a task, toggled by its header or by the bar of its form. */
const panels = async ({ open: wasOpen = [], shell = false, drawer = false, asked = false, ...shown }: World, steps: Step[]) => only(await play(steps, ({ note }) => {
  const tasks = (name: PanelName) => new Set(wasOpen.includes(name) ? ['t'] : []);
  const session = { id: 's', taskId: 't', projectId: 'p', status: 'running' };
  const shellSession = { id: 'sh', taskId: 'sh', projectId: 'p', status: 'running', shellFor: { kind: 'task', taskId: 't' } };
  useSessionStore.setState({
    sessions: shell ? [session, shellSession] : [session],
    _sessionByTaskId: new Map([['t', session]]),
    browserOpenTasks: tasks('browser'), changesOpenTasks: tasks('changes'), shellOpenEntities: tasks('shell'), artifactsOpenTasks: tasks('artifacts'),
    browserHeldTasks: new Set(), browserGuestTasks: new Map(), dialogSessionIds: [], taskEditRequest: null, artifactsViewRequest: asked ? { taskId: 't' } : null,
  } as never);
  (globalThis as { portDrawer?: boolean }).portDrawer = drawer;
  endings.push(() => { delete (globalThis as { portDrawer?: boolean }).portDrawer; });

  const { window } = openTaskWindow(note, open('a'), id(1), floating, overlayRect, shown);
  const drawn = (type: unknown) => find(window.result(), (element) => element.type === type);
  // The page has the body, and with it the terminal, while there is no form.
  let slot: { current: unknown } = { current: null };
  const keepBody = () => {
    slot.current = null;
    const body = find(window.result(), ({ props }) => props['data-testid'] === 'task-detail-body-slot');
    if (body) slot = body.ref as { current: unknown };
    if (body) slot.current = { querySelector: () => ({ focus: () => note('focus') }) };
  };
  keepBody();
  const isOpen = () => {
    const state = useSessionStore.getState();
    return [state.browserOpenTasks.has('t'), state.changesOpenTasks.has('t'), state.shellOpenEntities.has('t'), state.artifactsOpenTasks.has('t')];
  };
  let last = JSON.stringify(isOpen());
  endings.push(useSessionStore.subscribe(() => {
    const now = JSON.stringify(isOpen());
    if (now === last) return;
    last = now;
    note('open', isOpen());
  }));
  const call = (props: Props | undefined, name: string) => {
    keepBody();
    (props![name] as () => void)();
  };
  return {
    toggle: (panel: PanelName) => {
      const header = drawn(TaskDetailHeader);
      if (header) call(header, `onToggle${panel[0].toUpperCase()}${panel.slice(1)}`);
      else if (panel === 'artifacts') call(drawn(TaskArtifactsButton), 'onToggle');
      else call(find(window.result(), ({ props }) => props.testId === 'workflow-toggle'), 'onClick');
    },
    ended: () => call(drawn(ArtifactsView), 'onMotionEnd'),
    closeWorkflow: () => call(drawn(TaskWorkflowPanel), 'onClose'),
    // The first artifact of an agent.
    saved: () => useSessionStore.getState().openArtifacts('t', 'artifact', 'p'),
    edit: () => useSessionStore.getState().requestTaskEdit('t'),
    cancel: () => call(drawn(DialogFooterActions), 'onCancel'),
    asks: () => useSessionStore.setState({ artifactsViewRequest: { taskId: 't' } }),
    look: () => {
      const [header, view] = [drawn(TaskDetailHeader), drawn(ArtifactsView)];
      note('look', { description: header?.descriptionPeekOpen ?? null, workflow: !!drawn(TaskWorkflowPanel), artifacts: view ? { motion: view.motion } : null });
    },
  };
}), 'layout change', 'open', 'focus', 'look', 'call').map((lines) => lines.filter(([name, method]) => name !== 'call' || method === 'sessions.startShell'));

/** The question before a window goes with edits nobody saved. Its task has no agent, so a save closes the window. */
const leave = async (steps: Step[]) => only(await play(steps, ({ note, send }) => {
  useSessionStore.setState({
    sessions: [], _sessionByTaskId: new Map(), browserOpenTasks: new Set(), changesOpenTasks: new Set(), shellOpenEntities: new Set(), artifactsOpenTasks: new Set(),
    browserHeldTasks: new Set(), browserGuestTasks: new Map(), dialogSessionIds: [], taskEditRequest: null, artifactsViewRequest: null,
  } as never);
  const { window } = openTaskWindow(note, open('a'), id(1), floating, overlayRect, { initialEdit: true });
  const type = (type: unknown) => find(window.result(), (element) => element.type === type);
  const named = (name: string, value: unknown) => find(window.result(), ({ props }) => props[name] === value);
  const question = () => find(window.result(), ({ type: drawn, props }) => drawn === ConfirmDialog && props.testId === 'task-detail-unsaved-confirm');
  const press = (props: Props | undefined, name: string, ...values: unknown[]) => (props![name] as (...given: unknown[]) => void)(...values);
  return {
    title: (title: string) => press(type(TaskDetailEditForm), 'setTitle', title),
    description: (length: number) => press(type(TaskDetailEditForm), 'setDescription', 'x'.repeat(length)),
    close: () => press(named('data-testid', 'task-detail-close'), 'onClick'),
    escape: () => send('keydown', { key: 'Escape' }),
    'pop out': () => press(type(PopOutButton), 'onOpen'),
    'save the form': () => press(type(DialogFooterActions), 'onSubmit'),
    confirm: () => press(question(), 'onConfirm', false),
    discard: () => press(question()!.secondaryAction as Props, 'onClick'),
    keep: () => press(question(), 'onCancel'),
    look: () => {
      const props = question();
      note('look', props ? pieces(drawnMarkup(createElement(ConfirmDialog, props as never))) : null);
    },
  };
}), 'close', 'call', 'look').map((lines) => lines.flatMap(([name, method, ...values]) => {
  if (name !== 'call') return [[name, ...(method === undefined ? [] : [method])]];
  if (method === 'tasks.update') return [['save', values[0]]];
  return method === 'popOut.open' ? [['pop out', (values[1] as { taskTitle: string }).taskTitle]] : [];
}));

const snaps = (...directions: string[]): Step[] => directions.map((direction) => ['snap', direction]);
const every = ['left', 'right', 'up', 'down'];
const whole: Rect = { left: 0, top: 0, width: 1200, height: 800 };
const [leftHalf, rightHalf]: Rect[] = [{ ...whole, width: 600 }, { ...whole, left: 600, width: 600 }];
/** Each place the keys know. */
const places: Rect[] = [
  floating, whole, leftHalf, rightHalf, { ...whole, height: 400 },
  ...[[0, 0], [600, 0], [0, 400], [600, 400]].map(([left, top]) => ({ left, top, width: 600, height: 400 })),
];

const names: PanelName[] = ['browser', 'changes', 'description', 'shell', 'artifacts', 'workflow'];
/** Steps, with a look after each one. */
const seen = (...steps: Step[]): Step[] => steps.flatMap((step) => [step, ['look'] as Step]);
const toggles = (...panelNames: PanelName[]): Step[] => seen(...panelNames.map((name): Step => ['toggle', name]));

export const taskWindowRecordings = {
  'snap-keys': {
    call: snapKeys,
    inputs: [
      // Each key alone, from each place, on a window that floats.
      ...places.flatMap((rect) => every.map((direction) => [open('a'), id(1), rect, overlayRect, snaps(direction)])),
      // Back to where it was, from what each state remembers.
      [[...open('a'), place(1, 0.1, 0.1, 0.5, 0.6), ['maximizeWindow', id(1)]], id(1), whole, overlayRect, snaps('down')],
      [[...open('a'), place(1, 0.1, 0.1, 0.5, 0.6), ['snapWindow', id(1), { x: 0, y: 0, w: 1, h: 1 }]], id(1), whole, overlayRect, snaps('down')],
      [pair, id(1), whole, overlayRect, snaps('down')],
      // Out of a pair of tiles, and not from side to side in it.
      ...every.map((direction) => [pair, id(1), leftHalf, overlayRect, snaps(direction)]),
      ...every.map((direction) => [pair, id(2), rightHalf, overlayRect, snaps(direction)]),
      [stack, id(2), { ...whole, height: 400 }, overlayRect, snaps('down')],
      [mixed, id(3), { left: 600, top: 400, width: 600, height: 400 }, overlayRect, snaps('up')],
      // Beside a window that has the other half.
      [[...open('a', 'b'), ['dockWindow', id(1), 'left']], id(2), floating, overlayRect, snaps('right')],
      // Not quite in its place.
      [open('a'), id(1), { left: 90, top: 60, width: 520, height: 750 }, overlayRect, snaps('up')],
      [open('a'), id(1), { left: 100, top: 60, width: 520, height: 750 }, overlayRect, snaps('up')],
      // One key after the other, while the page draws the window where it was.
      [open('a'), id(1), floating, overlayRect, snaps('left', 'up', 'right', 'down')],
      // With nothing to measure, and no window any more.
      [open('a'), id(1), null, overlayRect, snaps('left')],
      [open('a'), id(1), floating, null, snaps('left')],
      [open('a'), id(1), floating, { ...overlayRect, width: 0 }, snaps('left')],
      [open('a'), id(1), floating, { ...overlayRect, height: 0 }, snaps('left')],
      [open('a', 'b'), id(1), floating, overlayRect, [['do', 'closeWindow', id(1)], ...snaps('left')]],
    ],
  },
  'unsaved-edits': {
    call: leave,
    inputs: [
      // Nothing to lose.
      [[['close']]],
      [[['escape']]],
      [[['pop out']]],
      [[['title', 'New'], ['title', 'Task'], ['close']]],
      // Each way out, then each answer.
      ...(['close', 'escape', 'pop out'].flatMap((way) => [
        [seen(['title', 'New'], [way], ['keep'], [way], ['discard'])],
        [seen(['title', 'New'], [way], ['confirm'], ['answer', 'tasks.update', {}])],
        [seen(['title', 'New'], [way], ['confirm'], ['fail', 'tasks.update', 'refused'], [way])],
        // Too long to save.
        [seen(['description', 27_501], [way], ['confirm'])],
        [seen(['description', 27_501], [way], ['keep'], ['title', 'New'], ['description', 0], [way])],
        // Asked again while the question is up, for the other way too.
        [seen(['title', 'New'], [way], ['close'], ['escape'], ['pop out'], ['discard'])],
        // While an earlier save still runs.
        [seen(['title', 'New'], ['save the form'], [way], ['confirm'], ['fail', 'tasks.update', 'refused'], ['confirm'], ['answer', 'tasks.update', {}])],
      ])),
    ],
  },
  'task-panels': {
    call: panels,
    inputs: [
      // Each panel after each other one, then away again.
      ...names.flatMap((first) => names.map((second) => [{ shell: true }, toggles(first, second, second)])),
      // A shell that is not there yet, and one that ended while its pane was open.
      [{}, toggles('shell', 'shell')],
      [{ open: ['shell'] }, toggles('shell', 'browser')],
      // More than one that was open when the window came back.
      ...names.map((name) => [{ shell: true, open: ['browser', 'changes', 'shell', 'artifacts'] }, toggles(name)]),
      // The view slides in and away, and is kept while it slides.
      [{}, seen(['toggle', 'artifacts'], ['ended'], ['toggle', 'artifacts'], ['ended'])],
      [{ isFocused: false }, seen(['toggle', 'artifacts'], ['ended'], ['toggle', 'artifacts'], ['ended'])],
      [{ drawer: true }, seen(['toggle', 'artifacts'], ['ended'], ['toggle', 'artifacts'], ['ended'])],
      [{}, seen(['toggle', 'artifacts'], ['toggle', 'artifacts'], ['toggle', 'artifacts'], ['toggle', 'artifacts'], ['ended'])],
      // Another panel comes while it slides away.
      [{ open: ['artifacts'] }, toggles('artifacts', 'changes', 'artifacts', 'artifacts')],
      // Nothing says that the slide ended, so it ends by itself. What changes in the window starts the wait again.
      ...[{}, { isFocused: false }, { drawer: true }].map((world) => [world, seen(['toggle', 'artifacts'], ['wait', 399], ['wait', 1], ['toggle', 'artifacts'], ['wait', 399], ['wait', 1])]),
      [{ open: ['artifacts'] }, seen(['toggle', 'artifacts'], ['wait', 300], ['toggle', 'changes'], ['wait', 399], ['wait', 1], ['toggle', 'artifacts'])],
      [{ open: ['artifacts'] }, seen(['toggle', 'artifacts'], ['wait', 300], ['toggle', 'artifacts'], ['wait', 400], ['toggle', 'artifacts'], ['ended'], ['wait', 400])],
      // A window with no project has no shell and shows no view.
      ...names.map((name) => [{ projectId: null, shell: true, open: ['browser', 'changes', 'shell', 'artifacts'] }, toggles(name, name, name)]),
      [{ projectId: null }, seen(['toggle', 'artifacts'], ['wait', 400], ['toggle', 'artifacts'], ['toggle', 'shell'])],
      [{ projectId: null, initialEdit: true, open: ['artifacts'] }, seen(['cancel'], ['toggle', 'artifacts'])],
      // It opens by itself over what the window alone holds.
      [{}, seen(['toggle', 'workflow'], ['saved'], ['toggle', 'artifacts'], ['ended'])],
      [{}, seen(['toggle', 'description'], ['saved'])],
      [{}, seen(['toggle', 'workflow'], ['closeWorkflow'], ['toggle', 'workflow'])],
      // The form in front of the view, and the view in front of the form.
      [{ open: ['artifacts'] }, seen(['look'], ['edit'], ['toggle', 'artifacts'], ['ended'], ['edit'], ['cancel'])],
      [{ open: ['artifacts'] }, seen(['edit'], ['asks'], ['toggle', 'artifacts'], ['ended'], ['cancel'])],
      [{}, seen(['edit'], ['toggle', 'artifacts'], ['toggle', 'workflow'], ['cancel'])],
      // A task of To Do opens on its form, or on the view that was asked for.
      ...[false, true].flatMap((asked) => [false, true].map((initialEdit) => [
        { role: 'todo', initialEdit, asked, open: ['artifacts'] }, seen(['look'], ['toggle', 'artifacts'], ['ended'], ['toggle', 'artifacts'], ['ended']),
      ])),
      [{ role: 'todo', initialEdit: true }, seen(['toggle', 'artifacts'], ['ended'], ['cancel'], ['edit'], ['saved'])],
    ],
  },
};
