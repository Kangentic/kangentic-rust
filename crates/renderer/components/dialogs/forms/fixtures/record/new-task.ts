// The form of a new task: what it draws, and what its own handlers do when they are called.
import { drawn } from '../../../../../../../scripts/port-record-page';
import React from 'react';
import type { ComponentProps, ReactElement, ReactNode } from 'react';
import { NewTaskDialog } from '../../../../../../../src/renderer/components/dialogs/NewTaskDialog';
import * as taskForm from '../../../../../../../src/renderer/components/dialogs/workflow-task-form';
import type { WorkflowTaskInitial } from '../../../../../../../src/renderer/components/dialogs/workflow-task-form';
import { useBoardStore } from '../../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../../src/renderer/stores/toast-store';
import { useWorkflowStore } from '../../../../../../../src/renderer/stores/workflow-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../../src/renderer/utils/renderer-failure';
import type { AgentDetectionInfo, AgentProjectExecution, Project, ProjectGroup, Session, Swimlane, Task } from '../../../../../../../src/shared/types';
import { claude, codex, lane, profiles, project } from './branch';
import { pieces } from './pieces';

const nothing = () => {};

interface Attachment { id: string; filename: string; data: string; media_type: string; previewUrl: string }
/** What somebody typed. What is left out is as the form opened. */
export interface Typed {
  title?: string; submitting?: boolean; description?: string; priority?: number; labels?: string[]; attachments?: Attachment[]; preview?: Attachment | null;
  dragOver?: boolean; agent?: string; model?: string; effort?: string; permission?: string; profile?: string | null; runMode?: string; project?: string | null; board?: string | null;
  baseBranch?: string; customBranchName?: string; useWorktree?: boolean | null; confirmDiscard?: boolean;
}
/** `null` for a plain new task. */
export type Planned = { title?: string; submitLabel?: string; initial?: WorkflowTaskInitial; homeProjectId?: string | null } | null;
export interface AppState {
  project?: Project; projects?: Project[]; groups?: ProjectGroup[]; swimlanes?: Swimlane[]; agentList?: AgentDetectionInfo[]; worktreesEnabled?: boolean;
  /** The boards of each project. 0.74.0 knows none. */
  boards?: Record<string, object[]>;
  defaultBaseBranch?: string; execution?: Record<string, AgentProjectExecution>; maximized?: boolean; working?: boolean;
}

/** The desktop app has one state more since a project can have several boards. */
const BOARD = 'openingBoardId' in taskForm ? ['board'] as const : [];
/** In the order the component asks for its states, its hooks included. */
const ORDER = [
  null, 'title', 'submitting', 'description', 'priority', 'labels', 'attachments', 'preview', 'dragOver', 'agent', 'model', 'effort', 'permission', 'profile',
  'runMode', 'project', ...BOARD, null, null, 'baseBranch', 'customBranchName', 'useWorktree', null, null, null, 'confirmDiscard',
] as const;

function fill(state: AppState) {
  useProjectStore.setState({ currentProject: state.project ?? null, projects: state.projects ?? [], groups: state.groups ?? [], boardsByProject: Object.fromEntries(Object.entries(state.boards ?? {}).map(([id, boards]) => [id, { boards, boardIdByTaskId: {} }])) } as never);
  useBoardStore.setState({ swimlanes: state.swimlanes ?? [], boardProfiles: profiles as never });
  useConfigStore.setState((config) => {
    const git = { ...config.config.git, worktreesEnabled: state.worktreesEnabled ?? true, defaultBaseBranch: state.defaultBaseBranch ?? 'main' };
    const next = { ...config.config, git, agent: { ...config.config.agent, execution: state.execution ?? {}, permissionMode: 'acceptEdits' as const } };
    return { agentList: state.agentList ?? [], config: next, globalConfig: next };
  });
  useSessionStore.setState({
    maximizedTasks: new Set(state.maximized ? ['new-task-dialog'] : []),
    sessions: state.working ? [{ id: 's', workflowId: 'w', status: 'running' } as unknown as Session] : [],
    sessionActivity: state.working ? { s: 'thinking' } : {},
  });
  useWorkflowStore.setState({ selectedWorkflowId: 'w' });
  useToastStore.setState({ toasts: [] });
}

/** Draws the form, and keeps the elements it gave and the states its handlers set. */
function open(typed: Typed, planned: Planned, state: AppState, heard: Partial<{ onClose: () => void; onSubmit: (input: unknown) => Promise<boolean> }> = {}) {
  fill(state);
  const states: Record<string, unknown> = {};
  let tree: ReactElement | undefined;
  const props = {
    swimlaneId: 'lane', onClose: heard.onClose ?? nothing, ...(planned ? { workflow: { ...planned, onSubmit: heard.onSubmit ?? (async () => true) } } : {}),
  } as ComponentProps<typeof NewTaskDialog>;
  const Opened = () => {
    const { useState } = React;
    let index = 0;
    React.useState = ((first: unknown) => {
      const name = ORDER[index++];
      const isGiven = name !== null && name !== undefined && name in typed;
      const [value] = useState(isGiven ? () => typed[name] : first);
      if (!name) return [value, nothing];
      states[name] = value;
      return [value, (next: unknown) => { states[name] = typeof next === 'function' ? next(states[name]) : next; }];
    }) as typeof useState;
    try {
      tree = NewTaskDialog(props);
      if (index !== ORDER.length) throw new Error(`the form has ${index} states, not ${ORDER.length}`);
      return tree;
    } finally {
      React.useState = useState;
    }
  };
  const html = drawn(React.createElement(Opened));
  return { html, states, find: (test: (props: Record<string, unknown>) => boolean) => find(tree, test) };
}

/** The properties of the first element that passes, in what the component itself wrote. */
function find(node: ReactNode, test: (props: Record<string, unknown>) => boolean): Record<string, any> {
  const search = (at: ReactNode): Record<string, unknown> | undefined => {
    if (Array.isArray(at)) return at.map(search).find(Boolean);
    if (!React.isValidElement<Record<string, unknown>>(at)) return undefined;
    return test(at.props) ? at.props : search(at.props.children as ReactNode);
  };
  const found = search(node);
  if (!found) throw new Error('no such element');
  return found;
}

export const newTask = (typed: Typed, planned: Planned, state: AppState) => pieces(open(typed, planned, state).html);

/** With its keys in the order of the alphabet. */
const sorted = (value: unknown): unknown => (Array.isArray(value) ? value.map(sorted) : value && typeof value === 'object'
  ? Object.fromEntries(Object.entries(value).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, sorted(member)])) : value);
const toasts = () => useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message, toast.reported ?? false, toast.onOpen !== undefined]);
const settled = async () => { for (let turn = 0; turn < 20; turn++) await new Promise((resolve) => setImmediate(resolve)); };

/** Whether the form may close at once, and whether it asks first. */
export const closing = (typed: Typed, planned: Planned, state: AppState) => {
  const form = open(typed, planned, state);
  return [form.find((props) => 'onCloseRequest' in props).onCloseRequest(), form.states.confirmDiscard];
};

/** Sends the form. `failure` is what creating the task fails with. */
export const submitted = async (typed: Typed, planned: Planned, state: AppState, failure: string | null) => {
  let sent: unknown = null;
  let closed = 0;
  let focused = 0;
  const reports: string[][] = [];
  resetRendererFailureReports();
  setRendererFailureSink((_error, tags) => { reports.push([tags.area, tags.op]); });
  useBoardStore.setState({
    createTask: async (input) => {
      sent = input;
      if (failure !== null) throw new Error(failure);
      return { id: 'new' } as Task;
    },
  });
  const form = open(typed, planned, state, { onClose: () => { closed++; }, onSubmit: async (input) => { sent = input; return failure === null; } });
  form.find((props) => props.type === 'text' && 'ref' in props).ref.current = { focus: () => { focused++; } };
  await form.find((props) => 'onSubmit' in props).onSubmit({ preventDefault: nothing });
  return { sent: sorted(sent), closed, focused, submitting: form.states.submitting, toasts: toasts(), reports };
};

/** The project, the profile and the base branch after another project was chosen. */
export const moved = (typed: Typed, planned: Planned, state: AppState, next: string) => {
  const form = open(typed, planned, state);
  form.find((props) => props.testId === 'workflow-task-project').onChange(next);
  return [form.states.project, form.states.profile, form.states.baseBranch, ...BOARD.map(() => form.states.board ?? null)];
};

/** `smaller` is what is in the file a pasted picture becomes when it is a big one. */
export interface LocalFile { name: string; type: string; text: string; size?: number; unreadable?: boolean; smaller?: string }
class Reader {
  result = '';
  error = new Error('NotReadableError');
  onload = nothing;
  onerror = nothing;
  readAsDataURL(file: File & { unreadable?: boolean }) {
    void file.arrayBuffer().then((bytes) => {
      this.result = `data:${file.type || 'application/octet-stream'};base64,${Buffer.from(bytes).toString('base64')}`;
      (file.unreadable ? this.onerror : this.onload)();
    });
  }
}
/** The browser's own way to draw a picture smaller, which gives the text the file was made with. */
const drawsSmaller = {
  createImageBitmap: async (file: File & { smaller?: string }) => ({ width: 4000, height: 100, smaller: file.smaller, close: nothing }),
  OffscreenCanvas: class {
    smaller = '';
    getContext() { return { drawImage: (bitmap: { smaller: string }) => { this.smaller = bitmap.smaller; } }; }
    async convertToBlob({ type }: { type: string }) { return new Blob([this.smaller], { type }); }
  },
};
/** What is attached after files were pasted or dropped. Each entry of `batches` is one paste or one drop. */
export const attached = async (attachments: Attachment[], how: 'paste' | 'drop', batches: LocalFile[][]) => {
  Object.assign(globalThis, { FileReader: Reader, ...drawsSmaller });
  URL.createObjectURL = (file) => `blob:${(file as File).name}`;
  const form = open({ attachments }, null, {});
  const event = { preventDefault: nothing, stopPropagation: nothing };
  for (const batch of batches) {
    const files = batch.map(({ name, type, text, size, unreadable, smaller }) => {
      const file = Object.assign(new File([text], name, { type }), { unreadable, smaller });
      return size === undefined ? file : Object.defineProperty(file, 'size', { value: size });
    });
    if (how === 'drop') form.find((props) => 'onDrop' in props).onDrop({ ...event, dataTransfer: { files } });
    else form.find((props) => 'onPaste' in props).onPaste({ ...event, clipboardData: { items: files.map((file) => ({ kind: 'file', getAsFile: () => file })) } });
  }
  await settled();
  return { attachments: form.states.attachments, toasts: toasts() };
};

const row = (more: object = {}) => project(more) as unknown as Project;
const column = (more: object = {}) => lane(more) as unknown as Swimlane;
const agents = [claude, codex] as unknown as AgentDetectionInfo[];
const here: AppState = { project: row(), projects: [row(), row({ id: 'q', name: 'Other "two"', path: '/other' })], swimlanes: [column()], agentList: agents };
const remote: AgentProjectExecution = { mode: 'remote', workingDirectory: '/srv/app' };
const plain = { base_branch: null, use_worktree: null, run_mode: 'column_settings', profile_id: null, agent_override: null, model_override: null, effort_override: null, permission_mode: null };
const initial = (more: object = {}) => ({
  title: 'Planned <one>', description: 'Do it', labels: ['ui', 'api'], priority: 2, project_id: 'p', existing_task_id: null, ...plain, ...more,
}) as unknown as WorkflowTaskInitial;
const full = { base_branch: 'dev', use_worktree: 0, run_mode: 'agent_override', profile_id: 'deep', agent_override: 'claude', model_override: 'claude-opus-5-5', effort_override: 'high', permission_mode: 'plan' };
const edit = (more: object = {}): Planned => ({ title: 'Edit Task', submitLabel: 'Save', initial: initial(more), homeProjectId: 'p' });
const attachment = (id: string, filename: string, media_type: string): Attachment => ({ id, filename, data: 'AQID', media_type, previewUrl: `blob:${id}` });
const picture = attachment('pending-0', 'shot "1".png', 'image/png');
const notes = attachment('pending-1', 'notes.txt', 'text/plain');
const long = 'a '.repeat(13_750) + 'b';

export const newTaskInputs: Parameters<typeof newTask>[] = [
  [{}, null, {}],
  [{}, null, here],
  [{ title: 'Fix <login>', description: 'It "breaks"', priority: 3, labels: ['bug'], agent: 'codex', effort: 'minimal', runMode: 'agent_override' }, null, here],
  [{ title: 'Fix login', submitting: true, profile: 'fast' }, null, here],
  [{ customBranchName: 'bad name', baseBranch: 'dev' }, null, here],
  [{ customBranchName: 'feature/x', useWorktree: false }, null, here],
  [{ title: 'Fix login' }, null, { ...here, defaultBaseBranch: '', worktreesEnabled: false }],
  [{}, null, { ...here, execution: { claude: remote } }],
  [{}, null, { ...here, swimlanes: [column({ agent_override: 'codex' })], execution: { codex: remote } }],
  [{ agent: 'claude' }, null, { ...here, swimlanes: [column({ agent_override: 'codex' })], execution: { codex: remote } }],
  [{ description: ` ${long}\n` }, null, here],
  [{ attachments: [picture, notes] }, null, here],
  [{ dragOver: true }, null, here],
  [{ title: 'x', confirmDiscard: true }, null, here],
  // The picture at full size changed after 0.74.0. `fixtures/newer/` of `common` has it.
  [{ attachments: [picture] }, null, here],
  [{ attachments: [notes], preview: notes }, null, here],
  [{}, null, { ...here, maximized: true }],
  [{}, null, { ...here, working: true }],
  [{}, edit({ existing_task_id: 't' }), here],
];
/** With the list of projects, which shares its line with a list of boards since 0.74.0. `newer/record.ts` records it. */
export const plannedTaskInputs: Parameters<typeof newTask>[] = [
  [{}, {}, {}],
  [{}, { homeProjectId: 'p' }, here],
  [{}, { homeProjectId: 'q' }, here],
  [{ project: 'q' }, { homeProjectId: 'p' }, here],
  [{ project: 'gone' }, { homeProjectId: 'p' }, here],
  [{}, { homeProjectId: 'p' }, { ...here, working: true }],
  [{}, edit(), here],
  [{}, edit(full), here],
  [{ description: long }, edit(), { ...here, working: true }],
  [{}, edit({ description: long }), here],
  [{ description: `${long}cd` }, edit({ description: long }), here],
  [{ confirmDiscard: true }, edit(), here],
  [{ attachments: [picture], dragOver: true }, edit(), here],
];

const board = (id: string, name: string | null, isHome = false) => ({ id, name, isHome, taskCount: 0 });
const several: AppState = {
  ...here, swimlanes: [column({ board_id: 'main' }), column({ id: 'bugs-todo', board_id: 'bugs', agent_override: 'codex' })],
  boards: { p: [board('bugs', 'Bug "fix"'), board('main', null, true)], q: [board('far', 'Far', true), board('farther', 'Farther')] },
};
const lone: AppState = { ...here, boards: { p: [board('main', null, true)] } };
export const taskBoardInputs: Parameters<typeof newTask>[] = [
  [{}, { homeProjectId: 'p' }, several],
  [{}, { homeProjectId: 'p' }, lone],
  [{ board: 'bugs' }, { homeProjectId: 'p' }, several],
  [{}, edit({ board_id: 'bugs' }), several],
  [{}, edit({ board_id: 'gone' }), several],
  [{ project: 'q' }, edit({ board_id: 'bugs' }), several],
  [{}, edit({ board_id: 'bugs', existing_task_id: 't' }), several],
  [{}, null, several],
];
export const taskBoardClosingInputs: Parameters<typeof closing>[] = [
  [{}, { homeProjectId: 'p' }, several], [{ board: 'main' }, { homeProjectId: 'p' }, several], [{ board: 'bugs' }, { homeProjectId: 'p' }, several],
  [{}, edit({ board_id: 'bugs' }), several], [{ board: 'main' }, edit({ board_id: 'bugs' }), several], [{ board: 'gone' }, edit({ board_id: 'bugs' }), several],
  [{ board: 'bugs' }, { homeProjectId: 'p' }, lone], [{ board: 'bugs' }, null, several],
];
export const taskBoardSubmittedInputs: Parameters<typeof submitted>[] = [
  [{ title: 'x' }, { homeProjectId: 'p' }, several, null], [{ title: 'x', board: 'bugs' }, { homeProjectId: 'p' }, several, null], [{ title: 'x' }, { homeProjectId: 'p' }, lone, null],
  [{ project: 'q', board: 'farther' }, edit({ board_id: 'bugs' }), several, null], [{}, edit({ board_id: 'bugs', existing_task_id: 't' }), several, null],
];
export const taskBoardMovedInputs: Parameters<typeof moved>[] = [
  [{ board: 'bugs', profile: 'fast', baseBranch: 'dev' }, { homeProjectId: 'p' }, several, 'q'], [{ board: 'bugs', profile: 'fast' }, { homeProjectId: 'p' }, several, 'p'],
];
export const openingInputs = [[], [board('main', null, true)], [board('bugs', 'Bugs'), board('main', null, true)], [board('bugs', 'Bugs'), board('main', null)]]
  .flatMap((boards) => [null, 'main', 'bugs', 'gone'].map((planned): [ReturnType<typeof board>[], string | null] => [boards, planned]));

const changes: Typed[] = [
  {}, { title: ' ' }, { title: 'x' }, { description: '\n' }, { description: 'x' }, { labels: ['a'] }, { priority: 1 }, { customBranchName: ' ' }, { customBranchName: 'x' },
  { attachments: [notes] }, { agent: 'codex' }, { model: 'm' }, { effort: 'low' }, { permission: 'plan' }, { profile: 'fast' }, { runMode: 'agent_override' }, { project: 'q' },
  { baseBranch: 'dev' }, { baseBranch: ' ' }, { useWorktree: true }, { useWorktree: false }, { confirmDiscard: true }, { title: 'x', confirmDiscard: true },
];
const same: Typed[] = [
  { title: ' Planned <one> ' }, { description: 'Do it\n' }, { labels: ['ui\napi'] }, { labels: ['api', 'ui'] }, { labels: [] }, { priority: 0 }, { baseBranch: ' dev ' }, { baseBranch: '' },
  { useWorktree: null }, { profile: null }, { agent: '' }, { permission: '' }, { project: null },
];
export const closingInputs: Parameters<typeof closing>[] = [
  ...changes.map((typed): [Typed, Planned, AppState] => [typed, null, here]),
  ...changes.map((typed): [Typed, Planned, AppState] => [typed, { homeProjectId: 'p' }, here]),
  ...[...changes, ...same].map((typed): [Typed, Planned, AppState] => [typed, edit(full), here]),
];

const everything: Typed = {
  title: ' Fix login ', description: '\tIt breaks\n', priority: 4, labels: ['bug', 'ui'], attachments: [picture, notes], agent: 'claude', model: 'claude-opus-5-5', effort: 'high',
  permission: 'plan', profile: 'fast', runMode: 'agent_override', baseBranch: ' dev ', customBranchName: ' fix/login ', useWorktree: true,
};
export const submittedInputs: Parameters<typeof submitted>[] = [
  [{ title: 'Fix "login"' }, null, here, null],
  [everything, null, here, null],
  [{ title: 'x', useWorktree: false, baseBranch: ' ', profile: '', permission: 'made-up' }, null, here, null],
  [{ title: 'x' }, null, { ...here, swimlanes: [] }, null],
  [{ title: 'x' }, null, {}, null],
  [{ title: 'x' }, null, here, 'disk I/O error'],
  [{ title: 'x', attachments: [notes] }, null, here, ''],
  [{ title: ' x ' }, { homeProjectId: 'p' }, here, null],
  [{ title: 'x' }, {}, {}, null],
  [everything, { homeProjectId: 'p' }, here, null],
  [{ useWorktree: false, permission: 'made-up', project: 'q' }, edit(full), here, null],
  [{}, edit(full), here, 'not saved'],
  [{ title: 'x', agent: 'codex' }, edit({ ...full, existing_task_id: 't' }), here, null],
  // Forms that do not go.
  [{ title: 'x', submitting: true }, null, here, null],
  [{ title: ' ', submitting: true }, null, here, null],
  [{ title: ' \n' }, null, here, null],
  [{ customBranchName: 'bad name' }, null, here, null],
  [{ title: 'x', customBranchName: 'bad name' }, null, here, null],
  [{ title: 'x', description: long }, null, here, null],
  [{ title: 'x' }, { homeProjectId: 'p' }, { ...here, working: true }, null],
  [{}, { homeProjectId: 'p' }, { ...here, working: true }, null],
  [{}, edit({ description: long }), here, null],
  [{ description: `${long}cd` }, edit({ description: long }), here, null],
  // An agent that works holds only a workflow.
  [{ title: 'x' }, null, { ...here, working: true }, null],
];

export const movedInputs: Parameters<typeof moved>[] = ['q', 'p', ''].flatMap((next): Parameters<typeof moved>[] => [
  [{ profile: 'fast', baseBranch: 'dev' }, { homeProjectId: 'p' }, here, next],
  [{ project: 'q' }, edit(full), here, next],
  [{ project: null, baseBranch: 'dev' }, { homeProjectId: 'p' }, here, next],
]);

const file = (name: string, type: string, more: Partial<LocalFile> = {}): LocalFile => ({ name, type, text: `<${name}>`, ...more });
const tenMegabytes = 10 * 1024 * 1024;
export const attachedInputs: Parameters<typeof attached>[] = [
  [[], 'drop', [[file('a.txt', 'text/plain'), file('b.ipynb', 'application/json'), file('c', '')]]],
  [[], 'drop', [[file('big "1".zip', 'application/zip', { size: tenMegabytes + 1 }), file('fits.zip', 'application/zip', { size: tenMegabytes })]]],
  [[], 'drop', [[file('locked.txt', 'text/plain', { unreadable: true }), file('a.txt', 'text/plain')], []]],
  [[picture], 'drop', [[file('shot "1".png', 'image/png')]]],
  [[], 'paste', [[file('image.png', 'image/png'), file('image.png', 'image/png'), file('report.pdf', 'application/pdf')]]],
  [[], 'paste', [[file('image.png', 'image/png')], [file('photo.jpeg', 'image/jpeg')], [file('list.csv', 'text/csv')], [file('noname', '')], [file('image.TIFF', 'image/tiff')]]],
  [[attachment('pending-7', 'pasted-image-4.png', 'image/png'), attachment('pending-8', 'pasted-file-x.png', 'image/png')], 'paste', [[file('image.png', 'image/png'), file('', '')]]],
  [[], 'paste', [[file('image.png', 'image/png', { unreadable: true })], [file('image.png', 'image/png')]]],
  [[], 'paste', [[file('notes.txt', 'text/plain', { size: tenMegabytes + 1 })], []]],
  [[], 'paste', [[file('image.png', 'image/png', { size: 600 * 1024, smaller: 'webp' })], [file('photo.jpeg', 'image/jpeg', { size: tenMegabytes + 1, smaller: 'fits' })]]],
];

const group = (id: string, position: number) => ({ id, name: id, position, is_collapsed: false }) as unknown as ProjectGroup;
const listed = [
  row({ id: 'a', position: 4 }), row({ id: 'b', position: 1, group_id: 'one' }), row({ id: 'c', position: 0, group_id: 'two' }), row({ id: 'd', position: 0, group_id: 'one' }),
  row({ id: 'e', position: 2, group_id: 'gone' }), row({ id: 'f', position: 1, group_id: 'one' }),
];
/** The order of the projects in the form changed after 0.74.0, so `newer/record.ts` records it. */
export const offeredInputs: [Project[], ProjectGroup[]][] = [
  [listed, []], [listed, [group('one', 1), group('two', 0)]], [listed, [group('two', 3), group('one', 3)]], [[], [group('one', 1)]],
];
