/**
 * Plays a list of steps on the real stores and writes down, after each step, what the original did:
 *
 * - `log`: every call to the main process, toast, failure report and so on, in order;
 * - `board` and `sessions`: the parts of the state that are another object or value than before the step,
 *   which is what makes a screen draw again. A row that is still the same object shows as `=<its id>`;
 * - `settled`: the actions that finished, with what they gave back;
 * - `claim`: the terminal that may take the focus when it arrives, when the step chose another one.
 *
 * `tests/recorded/play.rs` plays the same steps on the port.
 */
import { main, settle, timers } from './window';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { usePopOutStore } from '../../../../../../src/renderer/stores/pop-out-store';
import { taskDetailPopOutKey } from '../../../../../../src/shared/pop-out/pop-out';
import * as arrivalFocus from '../../../../../../src/renderer/utils/terminal-arrival-focus';
import { buildSessionByTaskId } from '../../../../../../src/renderer/stores/session-store/session-index';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';
import { useWorkflowStore } from '../../../../../../src/renderer/stores/workflow-store';
import * as projectCache from '../../../../../../src/renderer/stores/project-cache';
import * as taskSliceModule from '../../../../../../src/renderer/stores/board-store/task-slice';
import * as archivedModule from '../../../../../../src/renderer/stores/board-store/archived-tasks-slice';
import * as transientModule from '../../../../../../src/renderer/stores/session-store/transient-session-slice';
import * as panelModule from '../../../../../../src/renderer/stores/session-store/task-changes-panel-slice';
import type { Session } from '../../../../../../src/shared/types';
import { BASES, isRow, shrink, grow } from './rows';

export type Data = Record<string, unknown>;

export interface Scenario {
  about: string;
  project?: { id: string; path: string } | null;
  firstRunDone?: boolean;
  /** The board each project was last left on. 0.74.0 knows none. */
  savedBoards?: Record<string, string>;
  board?: Data;
  sessions?: Data;
  /** The task that shows in a window of its own, as `[projectId, taskId]`. */
  poppedOut?: [string, string];
  /** Answers that come at once. A call that is not here waits for an `answer` or a `fail` step. */
  replies?: Data;
  /** The state of the workflow `w1`, which tasks with that `workflow_id` are in. */
  workflow?: 'running' | 'paused';
  /** The board has an icon the app does not hold yet. */
  pendingIcons?: true;
  /** The project that opens at the moment the icons of an answer are looked up. */
  opensAtIcons?: { id: string; path: string };
  steps: Step[];
}

export type Step =
  | { do: string; with?: unknown[] }
  /** `maybe` lets the step do nothing when no such call waits. */
  | { answer: string; value?: unknown; maybe?: true }
  | { fail: string; message: string; maybe?: true }
  | { project: { id: string; path: string } | null }
  | { wait: number };

export type Actions = Record<string, (...args: never[]) => unknown>;

const isData = (value: unknown): boolean => typeof value !== 'function';
export const dataOf = (state: object): Data => Object.fromEntries(Object.entries(state).filter(([, value]) => isData(value)));

export const emptyBoard = dataOf(useBoardStore.getInitialState());
export const emptySessions = dataOf(useSessionStore.getInitialState());
/** What both states hold before anything happened. */
export const startState = (): unknown => ({ board: emptyBoard, sessions: emptySessions });
export const realSessionActions = { ...useSessionStore.getInitialState() };

/** The state's own form of a value: lists of rows as they are, `$map` and `$set` as a Map and a Set. */
export function revive(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(revive);
  if (typeof value !== 'object' || value === null) return value;
  if ('$map' in value) return new Map(Object.entries((value as { $map: Data }).$map).map(([key, member]) => [key, revive(member)]));
  if ('$set' in value) return new Set((value as { $set: unknown[] }).$set);
  if ('$row' in value) return grow(value as Data);
  return Object.fromEntries(Object.entries(value).map(([key, member]) => [key, revive(member)]));
}

export function shown(value: unknown, before: unknown): unknown {
  if (Array.isArray(value)) {
    const known = Array.isArray(before) ? before : [];
    return value.map((item) => (isRow(item) && known.includes(item) ? `=${(item as { id: string }).id}` : shown(item, undefined)));
  }
  if (value instanceof Map) return new Map([...value].map(([key, member]) => [key, shown(member, undefined)]));
  if (value instanceof Set) return value;
  if (isRow(value)) return shrink(value as Data);
  if (typeof value === 'object' && value !== null) {
    return Object.fromEntries(Object.entries(value).map(([key, member]) => [key, shown(member, undefined)]));
  }
  return value;
}

/** A message to the main process is read by its keys, so their order says nothing. */
export function sorted(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(sorted);
  if (typeof value !== 'object' || value === null || Object.getPrototypeOf(value) !== Object.prototype) return value;
  return Object.fromEntries(Object.entries(value).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, sorted(member)]));
}

export function changes(before: Data, now: Data): Data {
  const changed: Data = {};
  for (const [key, value] of Object.entries(now)) {
    if (Object.is(before[key], value)) continue;
    changed[key] = key === '_sessionByTaskId'
      ? new Map([...(value as Map<string, { id: string }>)].map(([taskId, session]) => [taskId, session.id]))
      : shown(value, before[key]);
  }
  return changed;
}

export async function play(actions: Actions, scenario: Scenario): Promise<unknown> {
  let log: unknown[] = [];
  const settled: unknown[] = [];
  const waiting: { name: string; resolve: (value: unknown) => void; reject: (error: Error) => void }[] = [];
  const replies = scenario.replies ?? {};

  timers.reset();
  // A later version keeps these counters, and the projects out of date, where no recorder reaches them.
  taskSliceModule.moveGenerations?.clear();
  archivedModule.archivedTasksModuleState.archivedFullLoad = null;
  transientModule.transientSessionModuleState.headRefreshRerun.clear();
  const panel = panelModule.taskChangesPanelModuleState;
  panel.lastBrowserNavigateRequestId = 0;
  panel.saveProjectId = null;
  panel.detailViewPendingSaves.clear();
  panel.detailViewSaveTimers.clear();
  panel.detailViewSavesInFlight.clear();

  const real = { setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout, now: Date.now };
  Object.assign(globalThis, {
    setTimeout: (run: () => void, delay: number) => {
      const id = timers.next++;
      timers.waiting.set(id, { due: timers.now + delay, run });
      return id;
    },
    clearTimeout: (id: number) => { timers.waiting.delete(id); },
  });
  const RealDate = Date;
  class HeldDate extends RealDate {
    constructor(...values: unknown[]) {
      super(...(values.length === 0 ? [timers.now] : values) as [number]);
    }
    static now(): number { return timers.now; }
  }
  globalThis.Date = HeldDate as DateConstructor;

  main.call = (name, args) => {
    log.push(['call', name, ...args.map((argument) => (typeof argument === 'function' ? 'a listener' : sorted(shown(argument, undefined))))]);
    if (name === 'tasks.onBulkDeleteProgress') {
      bulkProgress = args[0] as (progress: unknown) => void;
      return () => { log.push(['stops listening']); };
    }
    if (name.startsWith('analytics.')) return undefined;
    if (name in replies) return Promise.resolve(revive(replies[name]));
    return new Promise((resolve, reject) => { waiting.push({ name, resolve, reject }); });
  };
  let bulkProgress: ((progress: unknown) => void) | null = null;

  const setProject = (project: Scenario['project']): void => {
    useProjectStore.setState({ currentProject: (project ?? null) as never });
  };
  const project = scenario.project === undefined ? { id: 'project-1', path: '/repo' } : scenario.project;
  setProject(project);
  /** An answer whose icons open the other project when the original reads them. */
  const withIcons = (value: unknown): unknown => {
    if (!scenario.opensAtIcons || !Array.isArray(value)) return value;
    return value.map((row: Data) => {
      const { icon } = row;
      return typeof icon === 'string' ? Object.defineProperty({ ...row }, 'icon', { enumerable: true, get: () => { setProject(scenario.opensAtIcons); return icon; } }) : row;
    });
  };
  useProjectStore.setState({
    openProject: ((id: string) => {
      log.push(['openProject', id]);
      return main.call('projects.open', [id]);
    }) as never,
  });
  let savedBoards = scenario.savedBoards ?? {};
  const showSavedBoards = (): void => {
    useConfigStore.setState((state) => ({ globalConfig: { ...state.globalConfig, openBoardByProject: savedBoards } as never }));
  };
  showSavedBoards();
  useConfigStore.setState((state) => ({
    setOpenBoard: (projectId: string, boardId: string) => {
      if (savedBoards[projectId] === boardId) return;
      savedBoards = { ...savedBoards, [projectId]: boardId };
      showSavedBoards();
      log.push(['setOpenBoard', projectId, boardId]);
    },
    config: { ...state.config, hasCompletedFirstRun: scenario.firstRunDone ?? true },
    updateConfig: ((patch: unknown) => { log.push(['updateConfig', patch]); }) as never,
  }));
  useToastStore.setState({
    addToast: ((input: { onOpen?: () => void }) => {
      const { onOpen, ...fields } = input;
      if ((fields as { title?: string }).title === 'Workflow running') {
        log.push(['refused', (fields as { message?: string }).message]);
        return 'toast';
      }
      log.push(['toast', { ...fields, ...(onOpen ? { opens: opened(onOpen) } : {}) }]);
      return 'toast';
    }) as never,
  });
  // What a click on the toast opens: with no project open, the original asks for the task's project.
  const opened = (onOpen: () => void): unknown => {
    const held = { log, project: useProjectStore.getState().currentProject, sessions: useSessionStore.getState() };
    log = [];
    useProjectStore.setState({ currentProject: null });
    let taskId: unknown = null;
    useSessionStore.setState({ setPendingOpenTaskId: (id) => { taskId = id; }, requestHideCommandBar: () => undefined });
    const answer = main.call;
    let projectId: unknown = null;
    main.call = (_name, [id]) => { projectId = id; return new Promise(() => undefined); };
    onOpen();
    main.call = answer;
    log = held.log;
    useProjectStore.setState({ currentProject: held.project });
    useSessionStore.setState({ setPendingOpenTaskId: held.sessions.setPendingOpenTaskId, requestHideCommandBar: held.sessions.requestHideCommandBar });
    return [projectId, taskId];
  };
  useWorkflowStore.setState({
    summaries: (scenario.workflow ? [{ workflow: { id: 'w1', title: 'The plan', state: scenario.workflow, color_slot: 1 }, boardTasks: {} }] : []) as never,
    showLinks: () => Promise.resolve(),
  });
  setRendererFailureSink((_error, tags) => { log.push(['report', tags.area, tags.op]); });

  useBoardStore.setState({ ...emptyBoard, ...(revive(scenario.board ?? {}) as Data) } as never);
  usePopOutStore.setState({ openInstanceKeys: scenario.poppedOut ? { [taskDetailPopOutKey(...scenario.poppedOut)]: true } : {} });
  const sessions = revive(scenario.sessions ?? {}) as Data;
  if (sessions.sessions) sessions._sessionByTaskId = buildSessionByTaskId(sessions.sessions as Session[]);
  useSessionStore.setState({
    ...realSessionActions,
    ...emptySessions,
    ...sessions,
    syncSessions: (() => { log.push(['syncSessions']); return Promise.resolve(true); }) as never,
  } as never);

  const parts: unknown[] = [];
  try {
    for (const step of scenario.steps) {
      const before = { board: dataOf(useBoardStore.getState()), sessions: dataOf(useSessionStore.getState()) };
      resetRendererFailureReports();
      projectCache.dirtyProjects?.clear();
      settled.length = 0;
      const claim = arrivalFocus.arrivalClaim;
      if ('do' in step) {
        const action = actions[step.do];
        if (!action) throw new Error(`no action ${step.do}`);
        const finish = (kind: string) => (value: unknown) => {
          settled.push([step.do, kind, kind === 'threw' ? (value as Error).message : shown(value, undefined)]);
        };
        let given: unknown;
        try {
          given = action(...((step.with ?? []).map(revive) as never[]));
          if (given instanceof Promise) given.then(finish('gave'), finish('threw'));
          else finish('gave')(given);
        } catch (error) {
          finish('threw')(error);
        }
      } else if ('project' in step) {
        setProject(step.project);
      } else if ('wait' in step) {
        timers.advance(step.wait);
      } else if ('answer' in step && step.answer === 'bulk progress') {
        bulkProgress?.(revive(step.value));
      } else {
        const name = 'answer' in step ? step.answer : step.fail;
        const index = waiting.findIndex((call) => call.name === name);
        if (index < 0 && 'maybe' in step) {
          parts.push({});
          continue;
        }
        if (index < 0) throw new Error(`nothing waits for ${name} in "${scenario.about}"`);
        const [call] = waiting.splice(index, 1);
        if ('answer' in step) call.resolve(withIcons(revive(step.value)));
        else call.reject(new Error(step.fail === 'projects.open' ? step.message : `Error invoking remote method '${name}': ${step.message}`));
      }
      await settle();
      const board = changes(before.board, dataOf(useBoardStore.getState()));
      const sessions = changes(before.sessions, dataOf(useSessionStore.getState()));
      const stale = [...(projectCache.dirtyProjects ?? [])];
      parts.push({
        ...(log.length > 0 ? { log } : {}),
        ...(stale.length > 0 ? { stale } : {}),
        ...(Object.keys(board).length > 0 ? { board } : {}),
        ...(Object.keys(sessions).length > 0 ? { sessions } : {}),
        ...(settled.length > 0 ? { settled: [...settled] } : {}),
        ...(arrivalFocus.arrivalClaim !== claim ? { claim: arrivalFocus.arrivalClaim.sessionId } : {}),
      });
      log = [];
    }
  } finally {
    Object.assign(globalThis, { setTimeout: real.setTimeout, clearTimeout: real.clearTimeout, Date: RealDate });
    main.call = () => undefined;
    setRendererFailureSink(null);
  }
  return parts;
}

export { BASES };
