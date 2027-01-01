/**
 * The hooks behind a task's window. The cases of `tests/unit/header-pill-overflow.test.ts` are among the inputs, and
 * those of `session-display-state` and `attachment-open-with-toast` that a window reaches.
 */
import { replaceGlobals, type Step } from '../../../../../../hooks/fixtures/record/page';
import { playHook, toasts } from './scene';
import { task } from './small';
import { useAttachments, type AttachmentWithPreview } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useAttachments';
import { useCopyDisplayId } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useCopyDisplayId';
import { computeHiddenPills, type HeaderPillSpec } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useHeaderPillOverflow';
import { useTaskSessionState } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useTaskSessionState';
import { useTaskChanges, useTaskLastMessage, useTaskReport } from '../../../../../../../../src/renderer/components/dialogs/task-detail/completed/useTaskReport';
import { useTaskDetailHost } from '../../../../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { useSessionStore } from '../../../../../../../../src/renderer/stores/session-store';
import { buildSessionByTaskId } from '../../../../../../../../src/renderer/stores/session-store/session-index';
import type { GitTaskChangesResult, Session, SwimlaneRole, TaskAttachment, TaskReport } from '../../../../../../../../src/shared/types';

// Which buttons of the header fit.

interface Measured { headerWidth: number; leadingWidth: number; trailingWidth: number; titleNaturalWidth: number; titleCharCount: number; titleSuffixWidth?: number; pillWidths: Record<string, number> }
const hiddenPills = (pills: HeaderPillSpec[], { pillWidths, ...measured }: Measured) => [...computeHiddenPills(pills, { ...measured, pillWidths: new Map(Object.entries(pillWidths)) })];
const pill = (id: string, priority: number): HeaderPillSpec => ({ id, priority });
const three = [pill('folder', 30), pill('changes', 20), pill('browser', 10)];
const wide = { folder: 100, changes: 100, browser: 100 };
const measured = (headerWidth: number, titleNaturalWidth: number, titleCharCount: number, pillWidths: Record<string, number> = wide, change: Partial<Measured> = {}): Measured => ({
  headerWidth, leadingWidth: 100, trailingWidth: 100, titleNaturalWidth, titleCharCount, pillWidths, ...change,
});
const headers: [HeaderPillSpec[], Measured][] = [
  [[pill('folder', 50), pill('changes', 40)], measured(1000, 5000, 500, { folder: 80, changes: 80 })],
  ...[1200, 700, 646, 645, 534, 533, 422, 421, 300, 0].map((width): [HeaderPillSpec[], Measured] => [three, measured(width, 120, 12)]),
  [three, measured(500, 5000, 250, { folder: 100 })], [three, measured(400, 80, 8, { changes: 100 })], [three, measured(646, 0, 0)], [three, measured(300, 0, 0, {})],
  [three, measured(646, 120, 12, wide, { titleSuffixWidth: 1 })], [three, measured(746, 120, 12, wide, { titleSuffixWidth: 100 })],
  // One that is too wide goes and a narrower one after it stays.
  [three, measured(560, 120, 12, { folder: 400, changes: 60, browser: 60 })],
  // Of the same priority, the first in the row stays.
  [[pill('b', 10), pill('a', 10), pill('c', 20)], measured(534, 120, 12, { a: 100, b: 100, c: 100 })],
  [[], measured(100, 120, 12)],
];

// The number of a task.

const copyId = playHook({
  hook: ({ displayId }: { displayId: number }) => useCopyDisplayId(displayId),
  view: ({ copied }) => ({ copied, toasts: toasts() }),
  acts: (result) => ({ copy: () => { result().copy(); } }),
});
const copies: Step[][] = [
  [['draw', { displayId: 12 }], ['read'], ['do', 'copy'], ['read'], ['wait', 1499], ['read'], ['wait', 1], ['read']],
  // Again before the first is over: the time starts anew.
  [['draw', { displayId: 12 }], ['do', 'copy'], ['wait', 1000], ['do', 'copy'], ['wait', 1000], ['read'], ['wait', 500], ['read']],
  [['draw', { displayId: 12 }], ['do', 'copy'], ['draw', { displayId: 13 }], ['read'], ['do', 'copy'], ['read']],
  [['draw', { displayId: 12 }], ['do', 'copy'], ['gone'], ['wait', 2000]],
];

// What a finished task's window reads.

interface Asked { projectId: string; taskId: string; enabled?: boolean }
const report = {
  summary: null, startedAt: '2026-10-20T17:00:00.000Z', endedAt: null, route: [], activity: null, conversations: [], agents: [], agentTokenSource: 'ledger', backgroundCalls: [], knowledge: null, summaryState: { kind: 'pending' },
  totals: {
    runs: { runCount: 0, runtimeMs: null, activeMs: null, waitingMs: null, costUsd: null, toolCallCount: 0, compactionCount: 0 },
    agents: { inputTokens: null, outputTokens: null, cacheReadTokens: null, toolCallCount: 0, costUsd: null },
    backgroundCalls: { durationMs: null, costUsd: null, tokens: null },
  },
} as TaskReport;
const changes = (branchName: string): GitTaskChangesResult => ({ range: null, commits: [], truncated: false, files: [], totals: null, emptyReason: null, branchName, baseBranch: 'main', projectPath: '/mock/project', webProviderName: null } as GitTaskChangesResult);
const [first, second]: Asked[] = [{ projectId: 'p1', taskId: 'task-1' }, { projectId: 'p1', taskId: 'task-2' }];
const [REPORT, CHANGES, MESSAGE] = ['sessions.getTaskReport', 'git.taskChanges', 'sessions.getTaskLastMessage'];

const readReport = playHook({ hook: ({ projectId, taskId }: Asked) => useTaskReport(projectId, taskId), view: ({ report: read, loading }) => ({ report: read?.startedAt ?? null, loading }) });
const reports: Step[][] = [
  [['draw', first], ['read'], ['answer', REPORT, report], ['read'], ['draw', second], ['read'], ['answer', REPORT, report], ['read']],
  [['draw', first], ['read'], ['fail', REPORT, 'database is locked'], ['read']],
  // The answer for the task before never shows.
  [['draw', first], ['draw', second], ['read'], ['fail', REPORT, 'late'], ['read'], ['fail', REPORT, 'gone'], ['read'], ['draw', first], ['read']],
  [['draw', first], ['draw', second], ['answer', REPORT, { ...report, startedAt: '2026-10-19T09:00:00.000Z' }], ['read'], ['answer', REPORT, report], ['read']],
  [['draw', first], ['draw', first], ['gone'], ['fail', REPORT, 'late']],
  [['draw', first], ['draw', { ...first, projectId: 'p2' }], ['read']],
];

const readChanges = playHook({
  hook: ({ projectId, taskId }: Asked) => useTaskChanges(projectId, taskId),
  view: ({ changes: read, loading, error }) => ({ changes: read?.branchName ?? null, loading, error }),
  acts: (result) => ({ retry: () => { result().retry(); } }),
});
const changesRead: Step[][] = [
  [['draw', first], ['read'], ['answer', CHANGES, changes('one')], ['read'], ['draw', first], ['read']],
  [['draw', first], ['fail', CHANGES, "Error invoking remote method 'git:taskChanges': Error: no such branch"], ['read'], ['do', 'retry'], ['read'], ['answer', CHANGES, changes('again')], ['read']],
  [['draw', first], ['fail', CHANGES, ''], ['read'], ['draw', second], ['read'], ['answer', CHANGES, changes('two')], ['read']],
  // Asked again while the first is still under way.
  [['draw', first], ['do', 'retry'], ['answer', CHANGES, changes('late')], ['read'], ['answer', CHANGES, changes('new')], ['read']],
  [['draw', first], ['answer', CHANGES, changes('one')], ['draw', second], ['read'], ['draw', first], ['read'], ['answer', CHANGES, changes('two')], ['answer', CHANGES, changes('one again')], ['read']],
];

const readMessage = playHook({ hook: ({ projectId, taskId, enabled }: Asked) => useTaskLastMessage(projectId, taskId, enabled === true), view: ({ lastMessage, loading }) => ({ lastMessage, loading }) });
const wanted = { ...first, enabled: true };
const message = { text: 'All tests pass.', writtenAt: '2026-10-20T18:00:00.000Z' };
const messages: Step[][] = [
  [['draw', first], ['read'], ['draw', wanted], ['read'], ['answer', MESSAGE, message], ['read'], ['draw', first], ['read'], ['draw', wanted], ['read']],
  [['draw', wanted], ['answer', MESSAGE, null], ['read']],
  [['draw', wanted], ['fail', MESSAGE, 'gone'], ['read'], ['draw', { ...second, enabled: true }], ['read']],
  [['draw', wanted], ['draw', first], ['answer', MESSAGE, message], ['read'], ['draw', wanted], ['read']],
];

// The session of a task.

interface Shows { task: object; isEditing: boolean; isArchived: boolean; isInTodo: boolean; currentSwimlaneRole: SwimlaneRole | null; dormant?: boolean }
export const session = (id: string, status: Session['status'], change: Partial<Session> = {}): Session => ({
  id, taskId: 'task-1', projectId: 'p1', pid: null, status, shell: 'bash', cwd: '/mock/project', startedAt: '2026-10-20T17:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null, ...change,
} as Session);
const RECONCILE = 'sessions.reconcile';
export const putSessions = (sessions: Session[], known: { activity?: object; progress?: object; usage?: object } = {}) => useSessionStore.setState({
  sessions, _sessionByTaskId: buildSessionByTaskId(sessions), sessionActivity: known.activity ?? {}, spawnProgress: known.progress ?? {}, sessionUsage: known.usage ?? {},
} as never);
export const showSession = playHook({
  hook: (shows: Shows) => useTaskSessionState(shows as Parameters<typeof useTaskSessionState>[0]),
  view: ({ session: shown, ...state }) => ({ session: shown?.id ?? null, ...state, claimed: useSessionStore.getState().dialogSessionIds }),
  steps: () => ({ sessions: putSessions }),
});
export const shows = (change: Partial<Shows> = {}): Shows => ({ task: task(), isEditing: false, isArchived: false, isInTodo: false, currentSwimlaneRole: null, ...change });
const everywhere: Step[] = [
  ['draw', shows()], ['read'], ['draw', shows({ currentSwimlaneRole: 'todo', isInTodo: true })], ['read'], ['draw', shows({ currentSwimlaneRole: 'done' })], ['read'],
  ['draw', shows({ isArchived: true, currentSwimlaneRole: 'done' })], ['read'],
];
const running = session('live', 'running');
const paused = session('paused', 'suspended');
const working = { activity: { live: 'thinking' } };
const designer = session('designer', 'running', { taskId: 'design-1', transient: true, designAgentFor: 'task-1' } as Partial<Session>);
const usage = {
  live: {
    contextWindow: { usedPercentage: 42, usedTokens: 84_000, cacheTokens: 80_000, totalInputTokens: 90_000, totalOutputTokens: 1200, contextWindowSize: 200_000 }, cost: { totalCostUsd: 1.25, totalDurationMs: 60_000 }, model: { id: 'large', displayName: 'Large' },
  },
};
/** With its Design agent, which works while it waits. The desktop app tells the two apart since 0.74.0: `../newer` records these. */
export const designerScenes: Step[][] = [
  ...[['idle', 'thinking'], ['permission', 'thinking'], ['thinking', 'idle'], ['idle', 'permission'], ['idle', 'idle']].map(([live, its]): Step[] => [['sessions', [running, designer], { activity: { live, designer: its } }], ['draw', shows()], ['read']]),
  [['sessions', [running, designer], { activity: { designer: 'thinking' } }], ['draw', shows()], ['read']], [['sessions', [designer], { activity: { designer: 'thinking' } }], ['draw', shows()], ['read']],
];
const sessionScenes: Step[][] = [
  // What it used.
  [['sessions', [running], { ...working, usage }], ...everywhere], [['sessions', [session('live', 'queued')], { usage }], ['draw', shows()], ['read']],
  everywhere,
  [['sessions', [running]], ...everywhere],
  ...['thinking', 'idle', 'permission'].map((activity): Step[] => [['sessions', [running], { activity: { live: activity } }], ['draw', shows()], ['read']]),
  [['sessions', [session('waits', 'queued')]], ...everywhere], [['sessions', [paused]], ...everywhere],
  [['sessions', [session('over', 'exited', { exitCode: 3 })]], ...everywhere],
  [['sessions', [], { progress: { 'task-1': 'Creating worktree' } }], ...everywhere], [['sessions', [paused], { progress: { 'task-1': 'Resuming' } }], ...everywhere],
  [['sessions', [session('blocked', 'suspended', { startBlockedReason: 'folder-missing', suspendedBy: 'user' } as Partial<Session>)]], ['draw', shows()], ['read']],
  // Of two, the live one. One of another task never.
  [['sessions', [session('over', 'exited'), running, session('newer', 'exited')]], ['draw', shows()], ['read'], ['sessions', [session('elsewhere', 'running', { taskId: 'task-2' })]], ['read']],
  // Its terminal takes the size of the pane.
  [['sessions', [running], working], ['draw', shows()], ['wait', 99], ['wait', 1], ['wait', 199], ['wait', 1], ['wait', 1000], ['draw', shows({ isEditing: true })], ['wait', 50], ['draw', shows()], ['wait', 99], ['wait', 1], ['wait', 1000]],
  [['sessions', [session('live', 'queued')]], ['draw', shows()], ['wait', 1000], ['sessions', [running]], ['wait', 299], ['wait', 1], ['sessions', [session('next', 'running')]], ['wait', 100], ['wait', 1000]],
  [['sessions', [running]], ['draw', shows()], ['wait', 50], ['gone'], ['wait', 1000]],
  // Who has the terminal.
  [['sessions', [running]], ['draw', shows({ dormant: true })], ['read'], ['draw', shows({ dormant: false })], ['read'], ['sessions', [session('next', 'running')]], ['read'], ['draw', shows({ dormant: true })], ['read']],
  // A paused session that runs after all is asked for once.
  [['sessions', [paused]], ['draw', shows()], ['answer', RECONCILE, running], ['read'], ['sessions', [paused]], ['read'], ['sessions', [session('other', 'suspended')]], ['fail', RECONCILE, 'ipc closed'], ['read'], ['sessions', [paused]], ['answer', RECONCILE, null], ['read']],
  [['host', { projectId: '' }], ['sessions', [paused]], ['draw', shows()], ['draw', shows({ isEditing: true })], ['draw', shows({ dormant: true })]],
];

// The files of a task.

interface Picked {
  name: string;
  type: string;
  text: string;
  /** Larger than its text. */
  size?: number;
  unreadable?: boolean;
  /** What a big picture comes out as. */
  becomes?: string;
}
class PickedFile {
  readonly size: number;
  constructor(parts: { text: string }[], readonly name: string, options: { type: string }, given: Partial<Picked> = {}) {
    this.text = parts.map(({ text }) => text).join('');
    this.type = options.type;
    this.size = given.size ?? this.text.length;
    this.unreadable = given.unreadable === true;
  }
  readonly text: string;
  readonly type: string;
  readonly unreadable: boolean;
}
/** As the browser's own: `read_as_data_url` of `ui-hooks` is compared with that. */
class Reader {
  result: string | null = null;
  error = new Error('gone');
  onload: () => void = () => undefined;
  onerror: () => void = () => undefined;
  readAsDataURL(file: PickedFile): void {
    void Promise.resolve().then(() => {
      if (file.unreadable) { this.onerror(); return; }
      this.result = `data:${file.type || 'application/octet-stream'};base64,${Buffer.from(file.text).toString('base64')}`;
      this.onload();
    });
  }
}
let smaller = '';
const files = playHook({
  hook: ({ taskId }: { taskId: string }) => {
    const { updateAttachmentCount } = useTaskDetailHost();
    return useAttachments(taskId, updateAttachmentCount);
  },
  view: ({ savedAttachments, previewAttachment, previewOpenRef }) => ({
    saved: savedAttachments.map(({ id, filename, previewUrl }) => ({ id, filename, previewUrl: previewUrl ?? null })), preview: previewAttachment, isPreviewOpen: previewOpenRef.current, toasts: toasts(),
  }),
  acts: (result) => {
    const file = (picked: Picked): File => new PickedFile([picked], picked.name, picked, picked) as unknown as File;
    const at = (index: number): AttachmentWithPreview => result().savedAttachments[index];
    return {
      add: (picked: Picked, filename?: string) => result().addFile(file(picked), filename),
      remove: (id: string) => result().removeAttachment(id),
      // A text between the files, as a copied picture often has one.
      paste: (...picked: Picked[]) => {
        smaller = picked.find(({ becomes }) => becomes !== undefined)?.becomes ?? '';
        const items = [{ kind: 'string' }, ...picked.map((one) => ({ kind: 'file', getAsFile: () => file(one) }))];
        result().handleAttachmentPaste({ clipboardData: { items }, preventDefault: () => undefined } as unknown as React.ClipboardEvent);
      },
      preview: (index: number) => result().handlePreview(at(index)),
      closePreview: () => result().closePreview(),
      open: (index: number) => result().handleOpenExternal(at(index)),
    };
  },
  steps: () => {
    replaceGlobals({
      File: PickedFile, FileReader: Reader,
      createImageBitmap: () => Promise.resolve({ width: 100, height: 100, close: () => undefined }),
      OffscreenCanvas: class {
        getContext(): object { return { drawImage: () => undefined }; }
        convertToBlob(): Promise<object> { return Promise.resolve({ text: smaller, size: smaller.length }); }
      },
    });
    return {};
  },
});
const saved = (id: string, filename: string, mediaType: string): TaskAttachment => ({ id, task_id: 'task-1', filename, file_path: `/mock/${filename}`, media_type: mediaType, size_bytes: 5, created_at: '2026-10-20T17:00:00.000Z' });
const [LIST, ADD, REMOVE, URL, OPEN] = ['list', 'add', 'remove', 'getDataUrl', 'open'].map((name) => `attachments.${name}`);
const picture = saved('a1', 'shot.png', 'image/png');
const paper = saved('a2', 'notes.pdf', 'application/pdf');
const photo = saved('a3', 'photo.jpg', 'image/jpeg');
const shown: Step[] = [['draw', { taskId: 'task-1' }], ['answer', LIST, [picture, paper]], ['answer', URL, 'data:image/png;base64,AAAA']];
const empty: Step[] = [['draw', { taskId: 'task-1' }], ['answer', LIST, []]];
const png: Picked = { name: 'image.png', type: 'image/png', text: 'pixels' };
const attachmentScenes: Step[][] = [
  [['draw', { taskId: 'task-1' }], ['read'], ['answer', LIST, [picture, paper, photo]], ['read'], ['answer', URL, 'data:image/png;base64,AAAA'], ['read'], ['fail', URL, 'gone'], ['read']],
  [['draw', { taskId: 'task-1' }], ['fail', LIST, 'database is locked'], ['read']],
  // Another task before the list came, and before the pictures did. The old files stay until the new list is there.
  [['draw', { taskId: 'task-1' }], ['draw', { taskId: 'task-2' }], ['answer', LIST, [paper]], ['read'], ['answer', LIST, [photo]], ['draw', { taskId: 'task-1' }], ['answer', URL, 'data:late'], ['read']],
  [...shown, ['draw', { taskId: 'task-2' }], ['read'], ['answer', LIST, []], ['read']],
  // Added.
  [...shown, ['do', 'add', png], ['answer', ADD, saved('a4', 'image.png', 'image/png')], ['read'], ['answer', URL, 'data:new'], ['read']],
  [...empty, ['do', 'add', png], ['answer', ADD, picture], ['fail', URL, 'gone'], ['read']],
  [...empty, ['do', 'add', { name: 'notes.md', type: '', text: '# Notes' }], ['answer', ADD, saved('a5', 'notes.md', 'text/markdown')], ['read']],
  [...empty, ['do', 'add', { name: 'blob', type: '', text: 'x' }, 'named.bin'], ['do', 'add', { name: 'blob', type: '', text: '' }, '']],
  [...empty, ['do', 'add', { ...png, size: 10 * 1024 * 1024 }], ['do', 'add', { ...png, size: 10 * 1024 * 1024 + 1 }], ['read']],
  [...empty, ['do', 'add', { ...png, unreadable: true }], ['read']],
  [...empty, ['do', 'add', png], ['fail', ADD, "Error invoking remote method 'attachment:add': Error: disk full"], ['read']],
  [...empty, ['do', 'add', png], ['gone'], ['answer', ADD, paper], ['answer', URL, 'data:late']],
  // It goes to the task that was shown when it was picked.
  [...empty, ['do', 'add', { ...png, type: 'text/plain' }], ['draw', { taskId: 'task-2' }], ['answer', ADD, paper], ['read']],
  // Removed.
  [...shown, ['do', 'remove', 'a1'], ['read'], ['answer', REMOVE, undefined], ['read']], [...shown, ['do', 'remove', 'a2'], ['fail', REMOVE, 'file is in use'], ['read']],
  // Pasted.
  [...empty, ['do', 'paste', png, png], ['do', 'paste', { name: 'page.html', type: 'text/html', text: '<p>' }], ['do', 'paste', png]],
  [['draw', { taskId: 'task-1' }], ['answer', LIST, [saved('a6', 'pasted-image-7.png', 'image/png'), saved('a7', 'pasted-file-2.txt', 'text/plain')]], ['answer', URL, 'data:7'], ['do', 'paste', png, { name: 'log.txt', type: 'text/plain', text: 'line' }]],
  [...empty, ['do', 'paste', { name: 'data.unknown', type: '', text: 'x' }], ['do', 'paste', { name: '', type: '', text: 'x' }], ['do', 'paste', { name: 'none', type: 'application/x-thing', text: 'x' }]],
  [...empty, ['do', 'paste', { name: 'photo.jpg', type: 'image/jpeg', text: 'big', size: 600 * 1024, becomes: 'small' }]],
  [...empty, ['do', 'paste', png], ['fail', ADD, 'disk full'], ['do', 'paste', png]], [...empty, ['do', 'paste']],
  // Looked at.
  [...shown, ['do', 'preview', 0], ['read'], ['do', 'closePreview'], ['read'], ['do', 'preview', 1], ['read']],
  [['draw', { taskId: 'task-1' }], ['answer', LIST, [picture]], ['fail', URL, 'gone'], ['do', 'preview', 0], ['read']],
  [...shown, ['do', 'open', 1], ['answer', OPEN, ''], ['read'], ['do', 'open', 1], ['answer', OPEN, 'no program for it'], ['read']], [...shown, ['do', 'open', 0], ['fail', OPEN, 'file not found'], ['read']],
];

const scenes = (call: (steps: Step[]) => Promise<unknown[]>, inputs: Step[][]) => ({ call, inputs: inputs.map((steps): [Step[]] => [steps]) });
export default {
  'hidden-pills': { call: hiddenPills, inputs: headers },
  'copy-display-id': scenes(copyId, copies),
  'task-report': scenes(readReport, reports),
  'task-changes': scenes(readChanges, changesRead),
  'last-message': scenes(readMessage, messages),
  'session-state': scenes(showSession, sessionScenes),
  attachments: scenes(files, attachmentScenes),
};
