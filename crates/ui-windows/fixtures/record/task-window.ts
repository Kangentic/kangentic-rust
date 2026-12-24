// Parts of the task window that the original has inside `TaskDetailWindow`, played on the whole of it.
// Only what the part does is written down, not what the window asks for as it opens.
import { i18n } from '@lingui/core';
import { LinguiContext } from '@lingui/react';
import { isValidElement, type ReactElement, type ReactNode } from 'react';
import { mount } from '../../../ui-hooks/fixtures/record/hooks';
import { endings, page, play, replaceGlobals, type Step } from '../../../ui-hooks/fixtures/record/page';
import { ArtifactsView } from '../../../../src/renderer/components/artifacts/view/ArtifactsView';
import { DialogFooterActions } from '../../../../src/renderer/components/dialogs/DialogFooterActions';
import { TaskDetailHeader } from '../../../../src/renderer/components/dialogs/task-detail';
import { TaskArtifactsButton } from '../../../../src/renderer/components/dialogs/task-detail/ArtifactsHeaderButton';
// @ts-expect-error -- the original does not export it
import { TaskDetailHostContext } from '../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { TaskWorkflowPanel } from '../../../../src/renderer/components/workflows/TaskWorkflowPanel';
import { useSessionStore } from '../../../../src/renderer/stores/session-store';
import { TaskDetailWindow } from '../../../../src/renderer/window-manager/components/TaskDetailWindow';
import { begin, floating, id, mixed, open, overlayRect, pair, place, small, stack, type Note, type Rect } from './gestures';

const hold = (context: unknown, value: unknown) => { (context as { _currentValue: unknown })._currentValue = value; };

interface Shown { role?: string | null; initialEdit?: boolean; isFocused?: boolean }
/** Opens the window. Its frame and the overlay are on the page when `rect` and `overlay` say where. */
const openTaskWindow = (note: Note, actions: Step[], windowId: string, rect: Rect | null, overlay: Rect | null, { role = null, initialEdit, isFocused = true }: Shown = {}) => {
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
  hold(TaskDetailHostContext, { projectId: 'p', projectPath: '/mock/p', swimlanes: [{ id: 'l', role }], shortcuts: [], config, shortcutsSuppressed: false });
  const task = { id: 't', display_id: 1, title: 'Task', description: '', swimlane_id: 'l', archived_at: null, run_mode: 'default', labels: [], priority: 0, attachment_count: 0, workflow_id: 'w' };
  const window = mount(TaskDetailWindow as never as (props: object) => ReactNode, { task, windowId, isFocused, isMaximized: false, initialEdit, titleBarPointerDown: () => {}, requestClose: () => {} });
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
