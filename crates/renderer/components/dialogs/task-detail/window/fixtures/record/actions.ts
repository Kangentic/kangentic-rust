/**
 * What the buttons of a task's window do. The form lives in the window, so the hook of a scene holds it as
 * `TaskDetailWindow` does. The host's functions are calls to `host.<name>`, answered by a step.
 */
import { compileMessage } from '@lingui/message-utils/compileMessage';
import { useEffect, useRef, useState } from 'react';
import { endings, type Step } from '../../../../../../hooks/fixtures/record/page';
import { HOST, playHook } from './scene';
import { putSessions, session } from './hooks';
import { lane, task } from './small';
import { listen } from '../stand-ins/parts';
import { trackIssueLookup } from '../../../../../../../../src/renderer/components/issue-links/pending-issue-lookups';
import { useTaskDetailHost } from '../../../../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { useBranchConfig } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useBranchConfig';
import { useTaskActions } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useTaskActions';
import { useTaskSessionState } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useTaskSessionState';
import { useConfigStore } from '../../../../../../../../src/renderer/stores/config-store';
import { useSessionStore } from '../../../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../../../src/renderer/stores/toast-store';
import { englishI18n } from '../../../../../../../../src/shared/i18n/english';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../../../src/renderer/utils/renderer-failure';
import type { AgentCommand, SwimlaneRole, Task, TaskArtifactChanges, TaskIssueLink, TaskIssueLinkChanges, TaskRunMode } from '../../../../../../../../src/shared/types';

interface Shows { task: Task; role?: SwimlaneRole; isArchived?: boolean; ownsOsWindow?: boolean; openedOnForm?: boolean }
interface Form {
  title: string; description: string; prUrl: string; labels: string[]; artifactChanges: TaskArtifactChanges; issueLinkChanges: TaskIssueLinkChanges; priority: number;
  agentOverride: string; modelOverride: string; effortOverride: string; permissionOverride: string; profileId: string | null; runMode: TaskRunMode;
}

function useWindow({ task: shown, role, isArchived = false, ownsOsWindow = false, openedOnForm = false }: Shows, note: (...line: unknown[]) => void) {
  const { swimlanes } = useTaskDetailHost();
  const [title, setTitle] = useState(shown.title);
  const [description, setDescription] = useState(shown.description);
  const [prUrl, setPrUrl] = useState(shown.pr_url ?? '');
  const [labels, setLabels] = useState(shown.labels);
  const [artifactChanges, setArtifactChanges] = useState<TaskArtifactChanges>({});
  const [issueLinkChanges, setIssueLinkChanges] = useState<TaskIssueLinkChanges>({});
  const [priority, setPriority] = useState(shown.priority);
  const [agentOverride, setAgentOverride] = useState(shown.agent_override ?? '');
  const [modelOverride, setModelOverride] = useState(shown.model_override ?? '');
  const [effortOverride, setEffortOverride] = useState(shown.effort_override ?? '');
  const [permissionOverride, setPermissionOverride] = useState<string>(shown.permission_mode ?? '');
  const [profileId, setProfileId] = useState(shown.profile_id);
  const [runMode, setRunMode] = useState(shown.run_mode);
  const [isEditing, setIsEditing] = useState(false);
  const skipDeleteConfirm = useConfigStore((state) => state.config.skipDeleteConfirm);
  const isInTodo = role === 'todo';
  // Asks nothing of git: what the row asks is recorded in `ui-hooks`.
  const branchConfig = useBranchConfig(shown, title, false, false);
  const state = useTaskSessionState({ task: shown, isEditing, isArchived, isInTodo, currentSwimlaneRole: role });
  // Nothing is left to close once the window is gone.
  const isGone = useRef(false);
  useEffect(() => () => { isGone.current = true; }, []);
  const form: Form = { title, description, prUrl, labels, artifactChanges, issueLinkChanges, priority, agentOverride, modelOverride, effortOverride, permissionOverride, profileId, runMode };
  const setters = { setTitle, setDescription, setPrUrl, setLabels, setArtifactChanges, setIssueLinkChanges, setPriority, setAgentOverride, setModelOverride, setEffortOverride, setPermissionOverride, setProfileId, setRunMode };
  const actions = useTaskActions({
    ...form, ...setters, ...state, task: shown, onClose: () => { if (!isGone.current) note('closed'); }, ownsOsWindow, initialEdit: openedOnForm, setIsEditing, branchConfig, isArchived, isInTodo, swimlanes,
    killSession: useSessionStore.getState().killSession, suspendSession: useSessionStore.getState().suspendSession, resumeSession: useSessionStore.getState().resumeSession,
    skipDeleteConfirm, updateConfig: (partial) => { void useConfigStore.getState().updateConfig(partial); },
  });
  return { actions, form, setters: setters as unknown as Record<string, (value: unknown) => void>, isEditing, setIsEditing, branchConfig, task: shown };
}

// As `page.ts` does for the texts on screen.
englishI18n.setMessagesCompiler(compileMessage);

const capital = (name: string) => `set${name[0].toUpperCase()}${name.slice(1)}`;
const HOST_CALLS = ['updateTask', 'deleteTask', 'moveTask', 'unarchiveTask', 'sendToBacklog', 'refresh'];
/** A call the way `window.electronAPI` makes one, so that a scene answers it the same way. */
const asked = (name: string, ...args: unknown[]) => (window.electronAPI as unknown as Record<string, Record<string, (...args: unknown[]) => Promise<never>>>).host[name](...args);

const shownToasts = () => useToastStore.getState().toasts.map(({ title, message, variant, reported, onOpen }) => ({ title, message, variant, reported: reported === true, opens: onOpen !== undefined }));

const playActions = playHook({
  // The notes of the scene come in with `steps`, before anything is drawn.
  hook: (shows: Shows) => useWindow(shows, (...line) => noteLine(...line)),
  view: ({ actions, isEditing, branchConfig: branch }) => ({
    pending: actions.pendingAction, toggling: actions.toggling, saving: actions.saving, resumeError: actions.resumeFailed ? actions.resumeError : null,
    asks: [actions.confirmDelete, actions.confirmSendToBacklog, actions.showEnableWorktreeConfirm], isEditing, branch: [branch.baseBranch, branch.customBranchName, branch.useWorktree],
    toasts: shownToasts(),
  }),
  acts: (result, { note }) => {
    const { getState } = useToastStore;
    return {
      type: (change: Partial<Form>) => { for (const [name, value] of Object.entries(change)) result().setters[capital(name)](value); },
      branch: (change: { baseBranch?: string; customBranchName?: string; useWorktree?: boolean | null }) => {
        const row = result().branchConfig;
        if (change.baseBranch !== undefined) row.setBaseBranch(change.baseBranch);
        if (change.customBranchName !== undefined) row.setCustomBranchName(change.customBranchName);
        if (change.useWorktree !== undefined) row.setUseWorktree(change.useWorktree);
      },
      edit: () => result().setIsEditing(true),
      form: () => note('form', result().form),
      // The field of the issue links looks a link up.
      lookUp: () => trackIssueLookup(result().task.id, asked('lookUp') as Promise<TaskIssueLink | null>),
      openToast: (index: number) => getState().toasts[index].onOpen?.(),
      toggle: () => result().actions.handleToggle(),
      reset: () => result().actions.handleResetSession(),
      command: (displayName: string) => result().actions.handleCommandSelect({ name: 'its-file-name', displayName, description: '' } as AgentCommand),
      moveTo: (id: string, keepOpen?: boolean) => result().actions.handleMoveTo(id, { keepOpen }),
      cancel: () => result().actions.handleCancel(),
      save: (then?: 'close' | 'run') => result().actions.handleSave(then === 'close' ? { closeAfterSave: true } : then === 'run' ? { afterSave: () => note('ran') } : {}),
      // As the window's own question does it.
      enableWorktree: async () => {
        const { setShowEnableWorktreeConfirm, pendingSaveRef } = result().actions;
        setShowEnableWorktreeConfirm(false);
        if (pendingSaveRef.current) {
          await pendingSaveRef.current();
          pendingSaveRef.current = null;
        }
      },
      keepWithoutWorktree: () => {
        const { setShowEnableWorktreeConfirm, pendingSaveRef } = result().actions;
        setShowEnableWorktreeConfirm(false);
        pendingSaveRef.current = null;
      },
      askToDelete: (asks: boolean) => result().actions.setConfirmDelete(asks),
      askToSend: (asks: boolean) => result().actions.setConfirmSendToBacklog(asks),
      sendToBacklog: () => result().actions.handleSendToBacklog(),
      sendNow: () => result().actions.executeSendToBacklog(),
      archive: () => result().actions.handleArchive(),
      delete: (dontAskAgain: boolean) => result().actions.handleDelete(dontAskAgain).catch((error: Error) => note('rejected', error.message)),
    };
  },
  steps: (scene) => {
    noteLine = scene.note;
    listen(scene.note);
    const { config } = useConfigStore.getState();
    endings.push(() => {
      useConfigStore.setState({ config });
      setRendererFailureSink(null);
      resetRendererFailureReports();
    });
    setRendererFailureSink((_error, { area, op }) => scene.note('reported', area, op));
    return {
      sessions: putSessions,
      toasts: () => scene.note(shownToasts()),
      skipDeleteConfirm: (skipDeleteConfirm: boolean) => useConfigStore.setState({ config: { ...config, skipDeleteConfirm } }),
    };
  },
  host: ({ note }) => ({
    ...HOST, swimlanes: LANES, isMoveConfirmPending: () => false, archiveTask: (id: string) => note('archived', id),
    ...Object.fromEntries(HOST_CALLS.map((name) => [name, (...args: unknown[]) => asked(name, ...args)])),
  }),
  change: ({ asksBeforeMove, ...change }: { asksBeforeMove?: boolean }) => ({ ...change, ...(asksBeforeMove === undefined ? {} : { isMoveConfirmPending: () => asksBeforeMove }) }),
});
let noteLine: (...line: unknown[]) => void = () => undefined;

const LANES = [lane('todo', 0, { role: 'todo', name: 'To Do' }), lane('executing', 1, { name: 'Executing' }), lane('review', 2, { name: 'Code Review' }), lane('done', 3, { role: 'done', name: 'Done' })];
const [UPDATE, DELETE, MOVE, UNARCHIVE, SEND, REFRESH, LOOK_UP] = [...HOST_CALLS, 'lookUp'].map((name) => `host.${name}`);
const [SUSPEND, RESUME, RESET, KILL] = ['suspend', 'resume', 'reset', 'kill'].map((name) => `sessions.${name}`);
const SWITCH = 'tasks.switchBranch';
const ARCHIVE = 'tasks.move';
const remote = (channel: string, message: string) => `Error invoking remote method '${channel}': Error: ${message}`;

const fixing = task({ title: 'Fix the login', description: 'It hangs.', labels: ['bug'], display_id: 12 });
const shows = (change: Partial<Shows> = {}): Shows => ({ task: fixing, ...change });
const [running, paused] = [session('live', 'running'), session('paused', 'suspended')];
const active: Step[] = [['sessions', [running], { activity: { live: 'thinking' } }]];
const inWindow = shows({ ownsOsWindow: true });

const toggles: Step[][] = [
  // Paused. The window goes before the agent did.
  [...active, ['draw', shows()], ['read'], ['do', 'toggle'], ['read'], ['do', 'toggle'], ['answer', SUSPEND], ['read'], ['answer', REFRESH], ['read'], ['wait', 5000], ['read']],
  [...active, ['draw', shows()], ['do', 'toggle'], ['gone'], ['answer', SUSPEND], ['answer', REFRESH], ['wait', 5000]],
  [...active, ['draw', shows()], ['do', 'toggle'], ['fail', SUSPEND, 'The agent did not stop'], ['answer', 'sessions.reconcile', running], ['answer', 'sessions.reconcile', running], ['read']],
  [...active, ['draw', shows()], ['do', 'toggle'], ['gone'], ['fail', SUSPEND, remote('session:suspend', 'no such task')], ['answer', 'sessions.reconcile', null], ['answer', 'sessions.reconcile', null], ['toasts']],
  // Resumed.
  [['sessions', [paused]], ['draw', shows()], ['read'], ['do', 'toggle'], ['read'], ['do', 'toggle'], ['answer', RESUME, running], ['read'], ['answer', REFRESH], ['read']],
  [['sessions', [paused]], ['draw', shows()], ['do', 'toggle'], ['answer', RESUME, { ...running, id: 'paused' }], ['read'], ['answer', REFRESH], ['read']],
  [['sessions', [paused]], ['draw', shows()], ['do', 'toggle'], ['answer', RESUME, null], ['answer', REFRESH], ['read'], ['wait', 4999], ['read'], ['wait', 1], ['read']],
  [['sessions', [paused]], ['draw', shows()], ['do', 'toggle'], ['fail', RESUME, 'spawn failed'], ['read'], ['do', 'toggle'], ['read'], ['answer', RESUME, running], ['read']],
  [['sessions', [paused]], ['draw', shows()], ['do', 'toggle'], ['fail', RESUME, ''], ['read']],
  [['sessions', [paused]], ['draw', shows()], ['do', 'toggle'], ['fail', RESUME, null], ['read']],
  [['sessions', [paused]], ['draw', shows()], ['do', 'toggle'], ['fail', RESUME, remote('session:resume', 'This task is complete. Move it out of Done to continue working on it.')], ['read']],
  // Nothing to pause or to resume.
  [['draw', shows()], ['do', 'toggle'], ['read']], [['sessions', [paused]], ['draw', shows({ role: 'done' })], ['do', 'toggle'], ['read']],
  // The session gets there by another way, and is lost before it does.
  [['sessions', [paused]], ['draw', shows()], ['do', 'toggle'], ['sessions', [running]], ['read'], ['sessions', [paused]], ['read']],
  [...active, ['draw', shows()], ['do', 'toggle'], ['sessions', []], ['read']],
  [['host', { projectId: '' }], ...active, ['draw', shows()], ['do', 'toggle']],
  // Ended and started anew.
  [['sessions', [paused]], ['draw', shows()], ['do', 'toggle'], ['fail', RESUME, 'spawn failed'], ['do', 'reset'], ['answer', RESET], ['read'], ['answer', REFRESH], ['read']],
  [['sessions', [paused]], ['draw', shows()], ['do', 'reset'], ['fail', RESET, remote('session:reset', 'folder is in use')], ['read']], [['draw', shows()], ['do', 'reset'], ['gone'], ['fail', RESET, ''], ['toasts']],
  // With a command.
  [...active, ['draw', shows()], ['do', 'command', '/compact'], ['read'], ['do', 'command', '/clear'], ['answer', SUSPEND], ['read'], ['answer', RESUME, running], ['read'], ['answer', REFRESH], ['read']],
  [...active, ['draw', shows()], ['do', 'command', '/compact'], ['answer', SUSPEND], ['fail', RESUME, 'spawn failed'], ['read'], ['answer', REFRESH], ['read']],
  [...active, ['draw', shows()], ['do', 'command', '/compact'], ['fail', SUSPEND, remote('session:suspend', 'This task is archived. Restore it to the board to continue working on it.')], ['answer', 'sessions.reconcile', null], ['answer', 'sessions.reconcile', null], ['answer', REFRESH], ['read']],
  [['draw', shows({ task: { ...fixing, id: '' } })], ['do', 'command', '/compact'], ['read']],
  // One that was sent to Sentry.
  [...active, ['draw', shows()], ['do', 'command', '/compact'], ['answer', SUSPEND], ['fail', RESUME, remote('session:resume', 'spawn failed (kangentic:reported)')], ['read'], ['answer', REFRESH], ['read']],
  [['sessions', [paused]], ['draw', shows()], ['do', 'toggle'], ['fail', RESUME, remote('session:resume', 'spawn failed (kangentic:reported)')], ['read']],
];

const moves: Step[][] = [
  [['draw', shows()], ['do', 'moveTo', 'review'], ['answer', MOVE, { ok: true }], ['read'], ['do', 'openToast', 0]],
  [['draw', shows()], ['do', 'moveTo', 'review', true], ['answer', MOVE, { ok: true }], ['read']], [['draw', shows()], ['do', 'moveTo', 'nowhere'], ['answer', MOVE, { ok: true }], ['read']],
  [['draw', shows()], ['do', 'moveTo', 'review'], ['answer', MOVE, { ok: false }], ['read']], [['draw', shows()], ['do', 'moveTo', 'review', true], ['answer', MOVE, { ok: false }], ['read']],
  // The board asks something first.
  [['host', { asksBeforeMove: true }], ['draw', shows()], ['do', 'moveTo', 'review'], ['answer', MOVE, { ok: true }], ['read']],
  [['draw', shows()], ['do', 'moveTo', 'review'], ['fail', MOVE, 'no such column'], ['read'], ['do', 'openToast', 0]], [['draw', shows()], ['do', 'moveTo', 'review'], ['gone'], ['answer', MOVE, { ok: true }], ['toasts'], ['do', 'openToast', 0]],
  [['draw', shows()], ['do', 'moveTo', 'review'], ['fail', MOVE, remote('task:move', '#12 is locked while Release runs.')], ['read']], [['draw', shows()], ['do', 'moveTo', 'review'], ['fail', MOVE, 'Pause the workflow to move tasks.'], ['read']],
  [['draw', shows()], ['do', 'moveTo', 'review'], ['fail', MOVE, remote('task:move', 'database is locked (kangentic:reported)')], ['read']],
  // Another project's, and no project at all.
  [['host', { projectId: 'p2' }], ['draw', shows()], ['do', 'moveTo', 'review'], ['answer', MOVE, { ok: true }], ['read'], ['do', 'openToast', 0]], [['host', { projectId: '' }], ['draw', shows()], ['do', 'moveTo', 'review'], ['answer', MOVE, { ok: true }], ['read']],
  // Out of Done.
  [['draw', shows({ isArchived: true })], ['do', 'moveTo', 'review'], ['answer', UNARCHIVE, { ok: true }], ['read']], [['draw', shows({ isArchived: true })], ['do', 'moveTo', 'review'], ['answer', UNARCHIVE, { ok: false }], ['read']],
  [['draw', shows({ isArchived: true })], ['do', 'moveTo', 'review'], ['fail', UNARCHIVE, 'no such task'], ['read']],
  [['draw', { ...inWindow, isArchived: true }], ['do', 'moveTo', 'review'], ['answer', UNARCHIVE, { ok: true }], ['read']], [['draw', { ...inWindow, isArchived: true }], ['do', 'moveTo', 'review'], ['answer', UNARCHIVE, { ok: false }], ['read']],
  // To the backlog.
  [['draw', shows()], ['do', 'sendToBacklog'], ['answer', SEND], ['read']], [['draw', inWindow], ['do', 'sendToBacklog'], ['answer', SEND], ['read']], [['draw', inWindow], ['do', 'sendToBacklog'], ['fail', SEND, 'database is locked'], ['read']],
  ...[{ session_id: 'live' }, { worktree_path: '/mock/worktree' }].map((has): Step[] => [['draw', shows({ task: { ...fixing, ...has } })], ['do', 'sendToBacklog'], ['read'], ['do', 'sendNow'], ['read'], ['answer', SEND], ['read']]),
  [['draw', shows({ task: { ...fixing, session_id: 'live' } })], ['do', 'sendToBacklog'], ['do', 'askToSend', false], ['read']], [['skipDeleteConfirm', true], ['draw', shows({ task: { ...fixing, session_id: 'live' } })], ['do', 'sendToBacklog'], ['read']],
  // To Done.
  [['draw', shows()], ['do', 'archive'], ['answer', ARCHIVE], ['read'], ['answer', REFRESH]], [['draw', inWindow], ['do', 'archive'], ['answer', ARCHIVE], ['read'], ['answer', REFRESH]],
  [['draw', shows()], ['do', 'archive'], ['gone'], ['fail', ARCHIVE, 'the worktree is in use'], ['toasts'], ['answer', REFRESH]], [['draw', inWindow], ['do', 'archive'], ['fail', ARCHIVE, 'the worktree is in use'], ['read'], ['answer', REFRESH]],
  [['host', { swimlanes: LANES.slice(0, 3) }], ['draw', shows()], ['do', 'archive'], ['read']],
  // Deleted.
  [['draw', shows()], ['do', 'askToDelete', true], ['read'], ['do', 'delete', false], ['read'], ['answer', DELETE], ['read']], [['draw', shows()], ['do', 'askToDelete', true], ['do', 'askToDelete', false], ['read']],
  [...active, ['draw', shows()], ['do', 'delete', true], ['answer', KILL], ['answer', DELETE], ['read']], [...active, ['draw', inWindow], ['do', 'delete', false], ['gone'], ['answer', KILL], ['answer', DELETE], ['toasts']],
  [['draw', inWindow], ['do', 'delete', false], ['answer', DELETE], ['read']], [['draw', inWindow], ['do', 'delete', false], ['fail', DELETE, 'database is locked'], ['read']],
  // Nobody hears of a session that did not end, and the task stays.
  [...active, ['draw', shows()], ['do', 'delete', false], ['fail', KILL, 'access denied'], ['read']],
];

const typed: Partial<Form> = {
  title: 'Fix the sign-in', description: 'It hangs for good.', prUrl: ' https://github.com/acme/app/pull/45 ', labels: ['bug', 'login'], priority: 2, agentOverride: 'codex', modelOverride: 'large', effortOverride: 'high',
  permissionOverride: 'plan', profileId: 'fast', runMode: 'manual' as TaskRunMode, artifactChanges: { remove: ['https://example.com/old'] }, issueLinkChanges: { remove: ['https://github.com/acme/app/issues/1'] },
};
const overridden = { ...fixing, agent_override: 'codex', model_override: 'large', effort_override: 'high', permission_mode: 'plan', profile_id: 'fast', priority: 1, pr_url: 'https://github.com/acme/app/pull/44', pr_number: 44 } as Task;
const inWorktree = { ...fixing, worktree_path: '/mock/worktree', use_worktree: 1, base_branch: 'develop' } as Task;
const issue: TaskIssueLink = { url: 'https://github.com/acme/app/issues/7', tracker: 'github', issue_id: '7', display_id: '#7', repository: 'acme/app', title: 'It hangs' };
const all: Step = ['do', 'type', typed];
const saves: Step[][] = [
  // Nothing changed, and everything.
  [['draw', shows()], ['do', 'save'], ['read'], ['answer', UPDATE, fixing], ['read']], [['draw', shows()], ['do', 'edit'], all, ['do', 'save'], ['answer', UPDATE, fixing], ['read'], ['do', 'form']],
  [['draw', shows({ task: overridden })], ['do', 'save']], [['draw', shows({ task: overridden })], ['do', 'type', { prUrl: '  ', agentOverride: '', modelOverride: '', effortOverride: '', permissionOverride: '', profileId: null }], ['do', 'save']],
  [['draw', shows()], ['do', 'type', { prUrl: 'https://dev.azure.com/acme/app/_git/app/pullrequest/9' }], ['do', 'save']], [['draw', shows()], ['do', 'type', { prUrl: 'not a link' }], ['do', 'save']],
  // A second press, and one after the first is over.
  [['draw', shows()], ['do', 'save'], ['do', 'save'], ['fail', UPDATE, 'database is locked'], ['read'], ['do', 'save'], ['answer', UPDATE, fixing], ['read']],
  [['draw', shows()], ['do', 'edit'], all, ['do', 'save'], ['fail', UPDATE, remote('task:update', 'The task is gone')], ['read'], ['do', 'form']],
  // While a session runs the window stays, and its overrides are not the form's.
  [...active, ['draw', shows()], ['do', 'edit'], all, ['do', 'save'], ['read'], ['answer', UPDATE, fixing], ['read']], [...active, ['draw', shows()], ['do', 'edit'], ['do', 'save', 'close'], ['answer', UPDATE, fixing], ['read']],
  [...active, ['draw', shows()], ['do', 'edit'], ['do', 'save', 'run'], ['answer', UPDATE, fixing], ['read']], [['draw', shows()], ['do', 'save', 'run'], ['answer', UPDATE, fixing], ['read']],
  [...active, ['draw', shows()], ['do', 'branch', { baseBranch: 'develop' }], ['do', 'save']], [['sessions', [paused]], ['draw', shows()], ['do', 'edit'], all, ['do', 'save'], ['answer', UPDATE, fixing], ['read']],
  [['draw', shows({ isArchived: true, role: 'done' })], all, ['do', 'branch', { baseBranch: 'develop' }], ['do', 'save'], ['answer', UPDATE, fixing], ['read']],
  [['draw', shows()], ['do', 'save'], ['gone'], ['answer', UPDATE, fixing]], [['draw', shows()], ['do', 'save'], ['gone'], ['fail', UPDATE, 'database is locked'], ['toasts']],
  // What comes after a save does so also when the window is gone.
  [['draw', shows()], ['do', 'save', 'run'], ['gone'], ['answer', UPDATE, fixing]], [['draw', shows()], ['do', 'save', 'run'], ['gone'], ['fail', UPDATE, 'database is locked'], ['toasts']],
  [['draw', shows()], ['do', 'save'], ['fail', UPDATE, remote('task:update', 'database is locked (kangentic:reported)')], ['read']],
  // The branch of a task with no worktree.
  [['draw', shows()], ['do', 'branch', { baseBranch: ' develop ' }], ['do', 'save']], [['draw', shows({ task: { ...fixing, base_branch: 'develop' } })], ['do', 'branch', { baseBranch: ' ' }], ['do', 'save']],
  [['draw', shows({ role: 'todo' })], ['do', 'branch', { customBranchName: ' fix-login ' }], ['do', 'save']], [['draw', shows({ role: 'todo' })], ['do', 'branch', { customBranchName: ' ', useWorktree: false }], ['do', 'save']],
  [['draw', shows({ task: { ...fixing, use_worktree: 1 } as Task })], ['do', 'branch', { useWorktree: null }], ['do', 'save']], [['draw', shows({ task: { ...fixing, use_worktree: 0 } as Task })], ['do', 'save']],
  [['draw', shows({ task: { ...fixing, use_worktree: 1 } as Task })], ['do', 'save']],
  // The branch of one that has it, then what else changed.
  [['draw', shows({ task: inWorktree })], ['do', 'type', { title: 'Other' }], ['do', 'save'], ['answer', UPDATE, inWorktree], ['read']],
  [['draw', shows({ task: inWorktree })], ['do', 'branch', { baseBranch: 'main' }], ['do', 'save'], ['answer', SWITCH, inWorktree], ['read'], ['answer', REFRESH], ['read']],
  [['draw', shows({ task: inWorktree })], all, ['do', 'branch', { baseBranch: 'main' }], ['do', 'save'], ['answer', SWITCH, inWorktree], ['answer', UPDATE, inWorktree], ['answer', REFRESH], ['read'], ['do', 'form']],
  ...Object.entries(typed).map(([name, value]): Step[] => [['draw', shows({ task: inWorktree })], ['do', 'type', { [name]: value }], ['do', 'branch', { baseBranch: 'main' }], ['do', 'save'], ['answer', SWITCH, inWorktree]]),
  [['draw', shows({ task: inWorktree })], ['do', 'branch', { baseBranch: 'main' }], ['do', 'save'], ['fail', SWITCH, 'uncommitted changes'], ['read']],
  [['draw', shows({ task: inWorktree })], ['do', 'type', { title: 'Other' }], ['do', 'branch', { baseBranch: 'main' }], ['do', 'save'], ['answer', SWITCH, inWorktree], ['fail', UPDATE, 'database is locked'], ['read']],
  // A worktree for one that has none.
  [['draw', shows()], ['do', 'branch', { useWorktree: true }], ['do', 'save'], ['answer', SWITCH, inWorktree], ['answer', REFRESH], ['read']],
  ...['Worktrees are turned off for this project.', 'The project folder is not a git repository.', 'The repository has no commits to branch from yet.', 'The disk is full'].map((why): Step[] => [
    ['draw', shows()], ['do', 'branch', { useWorktree: true }], ['do', 'save'], ['fail', SWITCH, remote('task:switchBranch', why)], ['read'],
  ]),
  [...active, ['draw', shows()], ['do', 'edit'], ['do', 'branch', { useWorktree: true, baseBranch: 'develop' }], ['do', 'save'], ['read'], ['do', 'type', { title: 'Later' }], ['do', 'enableWorktree'], ['read'], ['answer', SWITCH, inWorktree], ['answer', REFRESH], ['read']],
  [...active, ['draw', shows()], ['do', 'edit'], ['do', 'branch', { useWorktree: true }], ['do', 'save'], ['do', 'keepWithoutWorktree'], ['read'], ['do', 'enableWorktree'], ['read']],
  // The link whose field was just left.
  [['draw', shows()], ['do', 'lookUp'], ['do', 'save'], ['read'], ['answer', LOOK_UP, issue], ['read'], ['answer', UPDATE, fixing], ['read']], [['draw', shows()], ['do', 'lookUp'], ['do', 'save'], ['answer', LOOK_UP, null], ['read']],
  [['draw', shows({ task: { ...fixing, issue_links: [{ ...issue, url: 'https://github.com/acme/app/issues/8', issue_id: '8', display_id: '#8' }] } as Task })], ['do', 'lookUp'], ['do', 'save'], ['answer', LOOK_UP, issue], ['answer', UPDATE, fixing], ['read'], ['do', 'form']],
  // Left without a save.
  [['draw', shows({ task: overridden })], ['do', 'edit'], all, ['do', 'branch', { baseBranch: 'main', customBranchName: 'x', useWorktree: true }], ['do', 'cancel'], ['read'], ['do', 'form']],
  [['draw', shows({ openedOnForm: true })], ['do', 'edit'], all, ['do', 'cancel'], ['read']], [...active, ['draw', shows({ openedOnForm: true })], ['do', 'edit'], all, ['do', 'cancel'], ['read'], ['do', 'form']],
  [['sessions', [paused]], ['draw', shows({ openedOnForm: true })], ['do', 'edit'], all, ['do', 'cancel'], ['read'], ['do', 'form']],
  [['draw', shows({ task: inWorktree })], ['do', 'edit'], ['do', 'branch', { baseBranch: 'main', customBranchName: 'x' }], ['do', 'cancel'], ['read']],
];

const scenes = (inputs: Step[][]) => ({ call: playActions, inputs: inputs.map((steps): [Step[]] => [steps]) });
export default { 'action-toggles': scenes(toggles), 'action-moves': scenes(moves), 'action-saves': scenes(saves) };
