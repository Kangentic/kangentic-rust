/**
 * What opens a finished task, a conversation and a window of its own. The cases of
 * `tests/unit/open-task-conversation.test.ts` are among the inputs.
 */
import { play, type Step } from '../../../../../../hooks/fixtures/record/page';
import { task } from './small';
import { openCompletedTask } from '../../../../../../../../src/renderer/components/dialogs/task-detail/open-completed-task';
import { openTaskConversation } from '../../../../../../../../src/renderer/components/dialogs/task-detail/open-task-conversation';
import { openTaskPopOut } from '../../../../../../../../src/renderer/components/dialogs/task-detail/open-task-pop-out';
import { useProjectStore } from '../../../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../../../src/renderer/stores/session-store';
import { buildSessionByTaskId } from '../../../../../../../../src/renderer/stores/session-store/session-index';
import type { CompletedTab } from '../../../../../../../../src/renderer/stores/session-store/task-changes-panel-slice';
import { useToastStore } from '../../../../../../../../src/renderer/stores/toast-store';
import { registerTerminalCapture, unregisterTerminalCapture } from '../../../../../../../../src/renderer/utils/terminal-capture-registry';
import { useWindowStore } from '../../../../../../../../src/renderer/window-manager/store/window-store';
import type { ArtifactsPlace, ConversationSessionMeta, Session, SessionStatus } from '../../../../../../../../src/shared/types';

const session = (id: string, status: SessionStatus): Session => ({
  id, taskId: 'task-1', projectId: 'p1', pid: 4242, status, shell: 'bash', cwd: '/mock/project', startedAt: '2026-10-20T17:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null,
} as Session);
const meta = (sessionId: string, day: string): ConversationSessionMeta => ({ sessionId, agentName: 'claude', startedAt: `2026-10-${day}T10:00:00.000Z`, exitedAt: null, isolatedSwimlaneId: null, status: 'exited' } as ConversationSessionMeta);
/** Not by time, so neither the first nor the last is the newest. */
const LISTED = [meta('older', '05'), meta('newest', '15'), meta('oldest', '01')];

interface OpenWindow { kind: string; anchor: string; zIndex: number }
const shows = (anchor: string, zIndex: number, kind = 'conversation'): OpenWindow => ({ kind, anchor, zIndex });
interface Talk {
  session?: Session;
  /** What the core lists. Left out, it fails. */
  listed?: ConversationSessionMeta[];
  windows?: OpenWindow[];
  /** What the terminal of the session shows. It is gone when the list comes. */
  shown?: { visibleLines: string[]; atBottom: boolean };
}

/** The original's state, put back to its start. */
function start(change: object = {}): void {
  useProjectStore.setState({ currentProject: { id: 'p1', path: '/mock/project' } } as never);
  useToastStore.setState({ toasts: [] });
  useSessionStore.setState({
    sessions: [], _sessionByTaskId: new Map(), conversationSessionId: 'before', conversationTab: { swimlaneId: 'before' }, conversationRequestId: 7, pendingTuiAnchor: null,
    completedViewRequest: null, detailTaskId: null, artifactsPicked: {}, artifactsPlace: {}, changesOpenTasks: new Set(), changesViewMode: {}, ...change,
  } as never);
}
const toasts = () => useToastStore.getState().toasts.map(({ title, message, variant }) => ({ title, message, variant }));

async function talk({ session: live, listed, windows = [], shown }: Talk): Promise<unknown> {
  const answer: Step = listed ? ['answer', 'transcripts.listSessions', listed] : ['fail', 'transcripts.listSessions', 'ipc closed'];
  const lines = await play([['open'], ['gone'], answer, ['read']], ({ note }) => ({
    open: () => {
      start(live ? { sessions: [live], _sessionByTaskId: buildSessionByTaskId([live]) } : {});
      useWindowStore.setState({ windows: Object.fromEntries(windows.map((one, index) => [`window-${index}`, one])) } as never);
      if (live && shown) registerTerminalCapture(live.id, () => shown);
      void openTaskConversation('task-1', 'p1');
    },
    gone: () => { if (live) unregisterTerminalCapture(live.id); },
    read: () => {
      const { conversationSessionId, conversationTab, conversationRequestId, pendingTuiAnchor } = useSessionStore.getState();
      note({ conversationSessionId, conversationTab, conversationRequestId, pendingTuiAnchor, toasts: toasts() });
    },
  }));
  return lines.flat();
}

const live = session('live', 'running');
const paused = session('placeholder', 'suspended');
const shown = { visibleLines: ['> fix the failing test', 'Working on it'], atBottom: true };
const talks: Talk[] = [
  { listed: [] }, {}, { session: live }, { session: live, listed: LISTED }, { listed: LISTED },
  // A window that is open already.
  { session: live, listed: LISTED, windows: [shows('older', 1)] },
  { session: live, listed: LISTED, windows: [shows('of-another-task', 9)] },
  { session: live, listed: LISTED, windows: [shows('older', 9, 'task-detail')] },
  { session: live, listed: LISTED, windows: [shows('older', 9), shows('live', 2)] },
  { session: live, listed: LISTED, windows: [shows('oldest', 5), shows('older', 9), shows('newest', 2)] },
  { session: live, listed: LISTED, windows: [shows('oldest', 9), shows('older', 9), shows('newest', 9)] },
  { session: live, windows: [shows('live', 1)] },
  { session: live, windows: [shows('older', 1)] },
  { listed: LISTED, windows: [shows('oldest', 1)] },
  // A paused task after a restart has a row that no conversation carries.
  { session: paused, listed: LISTED },
  { session: paused, listed: LISTED, windows: [shows('placeholder', 9)] },
  { session: paused, listed: [] }, { session: paused },
  { session: paused, listed: [...LISTED, meta('placeholder', '02')] },
  { session: session('queued', 'queued'), listed: LISTED }, { session: session('exited', 'exited'), listed: LISTED },
  // What the terminal showed.
  { session: live, listed: [], shown }, { session: live, listed: LISTED, windows: [shows('older', 1)], shown }, { session: paused, listed: LISTED, shown }, { session: paused, listed: [], shown },
  // Two that started at once.
  { listed: [meta('first', '05'), meta('second', '05'), meta('older', '01')] },
];

interface Leaving {
  artifactsShown: boolean;
  picked?: { artifactId: string; version: number | 'original' | null };
  place?: ArtifactsPlace;
  /** A panel was changed just before, and its save waits. */
  unsaved?: 'saved' | 'fails';
  opens: 'opened' | 'fails';
}
async function leave({ artifactsShown, picked, place, unsaved, opens }: Leaving): Promise<unknown> {
  const steps: Step[] = [['open']];
  if (unsaved) steps.push(unsaved === 'saved' ? ['answer', 'tasks.setDetailViewState', undefined] : ['fail', 'tasks.setDetailViewState', 'disk full']);
  steps.push(opens === 'opened' ? ['answer', 'popOut.open', true] : ['fail', 'popOut.open', 'no window']);
  const lines = await play(steps, ({ note }) => ({
    open: () => {
      start({ artifactsPicked: picked ? { 'task-1': picked } : {}, artifactsPlace: place ? { 'task-1': place } : {} });
      if (unsaved) useSessionStore.getState().setChangesOpen('task-1', true);
      openTaskPopOut(task({ display_id: 42, title: 'Fix the login' }), 'p1', artifactsShown).then(() => note('done'), (error: Error) => note('failed', error.message));
    },
  }));
  return lines.flat();
}
const place = (artifactId: string): ArtifactsPlace => ({ artifactId, x: 12, y: -3.5, zoom: 1.25 });
const leavings: Leaving[] = [
  { artifactsShown: false, opens: 'opened' }, { artifactsShown: true, opens: 'opened' }, { artifactsShown: false, picked: { artifactId: 'a1', version: 2 }, opens: 'opened' },
  { artifactsShown: true, picked: { artifactId: 'a1', version: 2 }, opens: 'opened' }, { artifactsShown: true, picked: { artifactId: 'a1', version: null }, opens: 'opened' },
  { artifactsShown: true, picked: { artifactId: 'a1', version: 'original' }, place: place('a1'), opens: 'opened' }, { artifactsShown: true, picked: { artifactId: 'a1', version: 2 }, place: place('a2'), opens: 'opened' },
  { artifactsShown: true, place: place('a1'), opens: 'opened' }, { artifactsShown: false, picked: { artifactId: 'a1', version: 2 }, place: place('a1'), opens: 'opened' },
  { artifactsShown: false, unsaved: 'saved', opens: 'opened' }, { artifactsShown: false, unsaved: 'fails', opens: 'opened' }, { artifactsShown: false, opens: 'fails' },
];

const complete = (tab: CompletedTab) => {
  start();
  openCompletedTask('task-1', tab);
  const { completedViewRequest, detailTaskId } = useSessionStore.getState();
  return { completedViewRequest, detailTaskId };
};

export default {
  'open-conversation': { call: talk, inputs: talks.map((one): [Talk] => [one]) },
  'open-pop-out': { call: leave, inputs: leavings.map((one): [Leaving] => [one]) },
  'open-completed': { call: complete, inputs: (['summary', 'changes', 'conversation', 'usage', 'description'] as CompletedTab[]).map((tab): [CompletedTab] => [tab]) },
};
