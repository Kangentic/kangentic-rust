/**
 * The bar on top of a task's window, with its menu. The cases of `tests/ui/task-menu-session-toggle.spec.ts`,
 * `browser-pill-gate.spec.ts`, `pr-link-resolve-toast.spec.ts` and `tests/unit/task-resolve-pr-no-project.test.ts` are among
 * them.
 */
import { playDrawn } from './draw';
import type { Step } from '../../../../../../hooks/fixtures/record/page';
import { part, write } from '../stand-ins/parts';
import { putSessions, session } from './hooks';
import { HOST, toasts } from './scene';
import { lane, task } from './small';
import { takeIssueLinksFocus } from '../../../../../../../../src/renderer/components/issue-links/issue-links-focus';
import { TaskDetailHeader } from '../../../../../../../../src/renderer/components/dialogs/task-detail/TaskDetailHeader';
import { TaskDetailHostProvider, type TaskDetailHostValue } from '../../../../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { useSessionStore } from '../../../../../../../../src/renderer/stores/session-store';
import { registerTerminalFind, setTerminalFindOpen } from '../../../../../../../../src/renderer/utils/terminal-find-registry';
import type { ShortcutConfig, Task } from '../../../../../../../../src/shared/types';

type Given = Parameters<typeof TaskDetailHeader>[0];
interface Shows { task: Task; host?: object; describes?: boolean; hasWorkflow?: boolean; isTiled?: boolean; canPopOut?: boolean; [name: string]: unknown }
const DEFAULTS = {
  canToggle: true, isSessionActive: false, isQueued: false, isThinking: false, isIdle: false, isArchived: false, isIsolated: false, toggling: false, moveTargets: [], headerShortcuts: [], projectPath: '/mock/project',
  canShowChanges: false, windowShowing: true, changesOpen: false, canShowShell: false, shellOpen: false, canShowBrowser: false, browserOpen: false, artifactsOpen: false, artifactsProjectId: '', browserAlive: false, browserDriving: false,
  isMaximized: false,
};
const says = (...line: unknown[]) => () => write(...line);
export const header = playDrawn({
  view: ({ task: of, host = {}, describes, hasWorkflow, isTiled, canPopOut, ...given }: Shows) => (
    <TaskDetailHostProvider value={{ ...HOST, ...host } as unknown as TaskDetailHostValue}>
      <TaskDetailHeader
        {...(DEFAULTS as unknown as Given)}
        {...given}
        task={of}
        onClose={says('closed')}
        setIsEditing={(editing) => write('edits', editing)}
        onToggle={says('toggled')}
        onCommandSelect={({ name }) => write('command', name)}
        onArchive={says('archives')}
        onSendToBacklog={says('to the backlog')}
        onDelete={says('deletes')}
        onMoveTo={(id) => write('moves to', id)}
        executeShortcut={({ label }) => write('shortcut', label)}
        onToggleChanges={says('toggles changes')}
        onToggleShell={says('toggles shell')}
        onToggleBrowser={says('toggles browser')}
        onToggleArtifacts={says('toggles artifacts')}
        onCloseBrowser={says('closes browser')}
        onToggleDescription={describes ? says('toggles description') : undefined}
        onToggleWorkflow={hasWorkflow ? says('toggles workflow') : undefined}
        onToggleMaximized={says('maximizes')}
        onUndock={isTiled ? says('undocks') : undefined}
        popOutButton={canPopOut ? part('PopOutButton', {}) : undefined}
      />
    </TaskDetailHostProvider>
  ),
  steps: ({ note }) => ({
    sessions: putSessions,
    // The find bar of a session's terminal, which the scene has from here on.
    finds: (sessionId: string) => { leaveFind(); leaveFind = registerTerminalFind(sessionId, () => write('toggles find', sessionId)); },
    findOpen: (sessionId: string, isOpen: boolean) => setTerminalFindOpen(sessionId, isOpen),
    noFind: () => leaveFind(),
    focus: () => note('asks for the issues', takeIssueLinksFocus('task-1')),
    conversation: () => note('conversation', useSessionStore.getState().conversationSessionId),
    toasts: () => note('toasts', toasts()),
  }),
});
let leaveFind = (): void => undefined;

const plain = task();
const show = (change: object = {}, of: Task = plain): Step => ['show', { task: of, ...change }];
const click = (name: string, keys?: object): Step => (keys ? ['click', name, keys] : ['click', name]);
const [LIST, WORK, REF, UPDATE, RESOLVE, COMMANDS] = ['transcripts.listSessions', 'git.workState', 'git.resolveRef', 'tasks.updateFromBase', 'tasks.resolvePr', 'agent.listCommands'];
const [OPEN, CLOSED]: Step[] = [click('Actions'), ['ended', 'data-dismissable-layer']];
/** Picks an item of the menu, which closes it. */
const pick = (name: string, keys?: object): Step[] => [OPEN, click(name, keys), CLOSED];
const shortcuts: (ShortcutConfig & { source: string })[] = [{ id: 's1', label: 'Run  All Tests', icon: 'play', command: 'npm test', source: 'team' }, { label: 'Editor', command: 'code .', source: 'local' }];
const twins = ['code .', 'vim'].map((of) => ({ label: 'Editor', command: of, source: 'local' }));
const issue = (id: string, title: string | null = `Title of ${id}`) => ({ url: `https://example.com/issues/${id}`, tracker: 'github', issue_id: id, display_id: `#${id}`, repository: 'owner/repo', title });
const past = (sessionId: string) => ({ sessionId, agentName: 'claude', startedAt: '2026-10-20T17:00:00.000Z', exitedAt: null, isolatedSwimlaneId: null, status: 'exited' });
const everything = {
  canShowChanges: true, canShowShell: true, canShowBrowser: true, browserAlive: true, canShowDescription: true, describes: true, canShowWorkflow: true, hasWorkflow: true, headerShortcuts: shortcuts, artifactsProjectId: 'p1',
};
const everythingOpen = { ...everything, changesOpen: true, shellOpen: true, browserOpen: true, artifactsOpen: true, descriptionPeekOpen: true, workflowPanelOpen: true };
/** With a base of its own in every scene: what a name stands for is asked once in the life of a page. */
const inWorktree = (base_branch: string | null, change: Partial<Task> = {}) => task({ worktree_path: '/mock/wt', branch_name: 'fix-strip', base_branch, ...change });
const withPr = (change: Partial<Task> = {}) => task({ pr_url: 'https://example.com/pull/45', pr_number: 45, pr_state: 'open', ...change });
const state = (change: object = {}) => ({
  branch: 'fix-strip', onBaseBranch: false, uncommittedFileCount: 0, stagedFileCount: 0, conflictedFileCount: 0, unpushedCommitCount: 0, aheadOfBaseCount: 0, addsNothingToBase: false,
  hasRemote: true, pushTarget: null, pushRepository: null, pushBlockedBy: null, pullRequestAhead: false, canCreatePullRequest: true, createPullRequestBlocked: null, ...change,
});
const known = (read: object): Step[] => [['wait', 0], ['answer', WORK, read]];
const [running, paused] = [session('live', 'running'), session('paused', 'suspended')];

const barScenes: Step[][] = [
  // The button that pauses, and what the task is.
  [
    show(), click('header-toggle-session-btn'), show({ isSessionActive: true }), show({ isSessionActive: true, isThinking: true }), show({ isSessionActive: true, isIdle: true }), show({ isQueued: true }), show({ isQueued: true, isSessionActive: true }),
    show({ toggling: true, isSessionActive: true }), show({ toggling: true }), show({ canToggle: false }), show({ isIsolated: true }), show({ isMaximized: true }), show({}, task({ title: 'Another one', display_id: 1234 })), ['gone'],
  ],
  [show({ isArchived: true }), show({ isArchived: true, artifactsOpen: true, artifactsProjectId: 'p1' }), click('artifacts-view-toggle'), show({ ...everything, isArchived: true, isIsolated: true }), ['gone']],
  [show(), click('task-display-id'), ['wait', 1499], ['wait', 1], ['gone']],
  // The window's own buttons.
  [show({ isTiled: true, canPopOut: true }), click('task-detail-undock'), click('task-detail-maximize'), click('task-detail-close'), show({ canPopOut: true, isMaximized: true }), ['gone']],
  // Those of a window of the system have recordings in `ui-stores-board`.
  [show({ ownsOsWindow: true, isTiled: true, canPopOut: true }), click('popout-close'), ['gone']],
  // Every button of the row.
  [
    ['sessions', [running]], ['finds', 'live'], show(everything), ['findOpen', 'live', true], ['findOpen', 'live', false],
    ...['artifacts-view-toggle', 'terminal-find-toggle', 'branch-pill', 'changes-toggle', 'shell-toggle', 'browser-toggle', 'workflow-toggle', 'shortcut-pill-run-all-tests', 'shortcut-pill-editor'].map((name) => click(name)),
    show(everythingOpen), ['noFind'], show({ ...everything, hasWorkflow: false }), show({ ...everything, canShowWorkflow: false }), ['gone'],
  ],
  // What its page does.
  [
    show({ canShowBrowser: true }), show({ canShowBrowser: true, browserAlive: true }), show({ canShowBrowser: true, browserAlive: true, browserDriving: true }), show({ canShowBrowser: true, browserAlive: true, browserDriving: true, browserCrash: 'crashed' }),
    show({ canShowBrowser: true, browserAlive: true, browserCrash: 'out-of-memory', browserOpen: true }), show({ canShowBrowser: true, browserDriving: true }), show({ browserAlive: true }), ['gone'],
  ],
  // Its folder.
  [show({}, inWorktree(null)), click('branch-pill'), show({ projectPath: null }, inWorktree(null)), show({ projectPath: null, canShowShell: true }), show({ projectPath: '', canShowShell: true }), show({}, task({ worktree_path: '' })), click('branch-pill'), ['gone']],
  // One with blanks and letters of other alphabets in its name.
  [show({}, inWorktree(null, { worktree_path: 'C:\\work\\my app\\.kangentic\\worktrees\\ünï 日本' })), click('branch-pill'), ...pick('"Open worktree'), ['gone']],
  // Its conversation.
  [show(), ['answer', LIST, [past('s0')]], click('conversation-pill'), ['answer', LIST, [past('s0')]], ['conversation'], ['gone']],
  [show(), ['answer', LIST, []], show({}, task({ id: 'task-2' })), ['fail', LIST, 'gone'], show(), ['answer', LIST, [past('s0')]], show({ host: { projectId: 'p2' } }), ['answer', LIST, []], show({ host: { projectId: '' } }), ['answer', LIST, [past('s0')]], ['gone']],
  // One that runs has a conversation at once, and keeps it until the list says something else.
  [['sessions', [running]], show(), click('conversation-pill'), ['answer', LIST, []], ['conversation'], ['sessions', [paused]], ['answer', LIST, []], ['sessions', [running]], ['sessions', []], ['answer', LIST, [past('live')]], ['gone']],
  // The answer for the task before never shows.
  [show(), show({}, task({ id: 'task-2' })), ['answer', LIST, [past('s0')]], ['answer', LIST, []], ['sessions', [paused]], show(), ['answer', LIST, []], ['gone']],
  [show({ host: { canOpenConversation: false } }), OPEN, ['gone'], ['answer', LIST, [past('s0')]]],
  // A saved prompt.
  [
    show({ canShowShell: true }), click('task-prompts-button'), click('PromptsPopover'), click('task-prompts-button'), click('PromptsPopoverClose'), click('task-prompts-button'), click('task-prompts-button'), show({ canShowShell: true, projectPath: null }),
    show({ canShowShell: true, host: { projectId: '' } }), click('task-prompts-button'), click('PromptsPopover'), ['gone'],
  ],
  // The button of the prompts goes while its list is open, and comes back with it.
  [show({ canShowShell: true }), click('task-prompts-button'), show(), show({ canShowShell: true }), ['gone']],
  // Its issues.
  [show({}, task({ issue_links: [issue('7')] as Task['issue_links'] })), click('issues-button'), click('issues-button', { ctrlKey: true }), ['gone']],
  [show({}, task({ issue_links: [issue('7'), issue('8', null)] as Task['issue_links'] })), click('issues-button'), click('"Edit issues'), ['focus'], ['gone']],
  // What git says about it.
  ...[state(), state({ uncommittedFileCount: 3 }), state({ unpushedCommitCount: 2, aheadOfBaseCount: 2 }), state({ uncommittedFileCount: 1, conflictedFileCount: 1 })].map((read): Step[] => [show({ canShowChanges: true }), ...known(read), show({ canShowChanges: true, changesOpen: true }), ['gone']]),
  [show({ canShowChanges: true }, withPr()), ...known(state({ uncommittedFileCount: 3 })), show({ canShowChanges: true, host: { projectId: 'p2' } }, withPr()), show({ canShowChanges: true }, withPr({ pr_number: 46, pr_merge_readiness: 'ready' })), show({ canShowChanges: true }, withPr({ pr_number: 46, pr_state: 'closed', pr_merge_readiness: 'ready' })), ['gone']],
  [show({ canShowChanges: true, windowShowing: false }), ['wait', 0], show({ canShowChanges: true }), ...known(state({ uncommittedFileCount: 1 })), show(), ['gone']],
  [show({ canShowChanges: true, projectPath: null }), ['wait', 0], show({ canShowChanges: true, projectPath: '' }), ['wait', 0], ['gone']],
  // Two shortcuts of one name.
  [show({ headerShortcuts: twins }), show({ headerShortcuts: twins, isSessionActive: true }), OPEN, show({ headerShortcuts: twins }), ['gone']],
  // A name with quotes, and an icon that nobody has.
  [show({ headerShortcuts: [{ label: `Say "it's <b>"`, icon: 'no-such-icon', command: `echo "it's"`, source: 'team' }] }), click(`shortcut-pill-say-"it's-<b>"`), OPEN, ['gone']],
];

const TARGETS = [lane('planning', 1, { name: 'Planning', color: '#3b82f6' }), lane('review', 3, { name: 'Review', color: '#f59e0b', icon: 'wrench' })];
const command = (name: string) => ({ name, displayName: `/${name}`, description: '', argumentHint: '', source: 'command' });
/** One question to the core after the other, each with its toast. */
const asks = (item: string, method: string, answers: Step[], of: Task): Step[] => [show({}, of), ...answers.flatMap((answer) => [OPEN, click(item), answer, ['toasts'], CLOSED] as Step[]), ['gone']];
const resolved = (reason: string, change: object = {}): Step => ['answer', RESOLVE, { task: null, linked: false, reason, ...change }];
const linked = (change: Partial<Task>): Step => resolved('linked', { linked: true, task: withPr(change) });
const updated = (status: string, change: object = {}): Step => ['answer', UPDATE, { status, baseBranch: 'develop', ...change }];
const menuScenes: Step[][] = [
  [show(), OPEN, OPEN, CLOSED, ...pick('"Edit'), ...pick('toggle-session-btn'), ...pick('"Open project folder'), ...pick('kebab-toggle-artifacts'), ...pick('kebab-link-issue'), ['focus'], ...pick('send-to-backlog-btn'), ...pick('"Archive'), ...pick('"Delete'), ['gone']],
  [
    ['sessions', [running]], ['finds', 'live'], show(everything), ...pick('terminal-find-menu-item'), ...pick('"Show changes'), ...pick('kebab-toggle-workflow'), ...pick('"Show description'), ...pick('"Show browser'), ...pick('kebab-close-browser'), ...pick('kebab-toggle-shell'),
    ...pick('shortcut-kebab-run-all-tests'), ...pick('shortcut-kebab-editor'), show(everythingOpen), ['findOpen', 'live', true], OPEN, ['noFind'], show({ ...everything, hasWorkflow: false, describes: false }), show({ ...everythingOpen, isArchived: true }), ['gone'],
  ],
  // A session that runs, one that is told to, and none.
  [show({ isSessionActive: true, isQueued: true }), OPEN, show({ isSessionActive: true, toggling: true }), show({ canToggle: false }), show({ isArchived: true, canToggle: false }), show({ projectPath: null }), show({ projectPath: '' }), show({}, task({ worktree_path: '' })), ['gone']],
  // Its conversation.
  [show(), OPEN, ['answer', LIST, [past('s0')]], click('view-conversation-btn'), ['answer', LIST, [past('s0')]], ['conversation'], CLOSED, ['gone']],
  [show(), ['answer', LIST, [past('s0')]], ...pick('view-conversation-btn'), ['answer', LIST, []], ['toasts'], ['gone']],
  // The commands of its agent.
  [
    show({ isSessionActive: true }), OPEN, click('kebab-commands-button'), ['answer', COMMANDS, [command('commit'), command('test')]], click('data-command-item', { at: 1 }), CLOSED, OPEN, click('kebab-commands-button'), ['answer', COMMANDS, [command('commit')]],
    ['key', 'command-search-input', 'Escape'], click('kebab-commands-button'), click('kebab-commands-button'), ['gone'],
  ],
  [show({ isSessionActive: true, projectPath: null }), OPEN, click('kebab-commands-button'), ['gone']], [show({ isSessionActive: true }, inWorktree(null)), OPEN, click('kebab-commands-button'), ['gone']],
  // A prompt.
  [show({ canShowShell: true }), ...pick('PromptsFlyout'), ...pick('PromptsFlyoutClose'), show({ canShowShell: true, projectPath: null }), OPEN, ['gone']],
  // One issue. `ui-backlog` has recordings of the menu of several.
  [show({}, task({ issue_links: [issue('7')] as Task['issue_links'] })), ...pick('kebab-open-issue'), ...pick('kebab-open-issue', { ctrlKey: true }), ['gone']],
  // From its base.
  asks('update-from-base-btn', UPDATE, [
    updated('fixed-base', { baseKind: 'tag' }), updated('fixed-base', { baseBranch: '0123456789abcdef', baseKind: 'commit' }), updated('updated', { commitCount: 1 }), updated('updated', { commitCount: 12 }), updated('already-up-to-date'),
    updated('cannot-ff', { ahead: 1, behind: 2 }), updated('dirty-tree'),
  ], inWorktree('base-a')),
  asks('update-from-base-btn', UPDATE, [updated('fetch-failed', { reason: 'fatal: no access\nmore of it' }), updated('fetch-failed', { reason: '\nmore of it' }), updated('no-remote'), ['fail', UPDATE, "Error invoking remote method 'task:updateFromBase': Error: the folder is busy"], ['fail', UPDATE, "Error invoking remote method 'task:updateFromBase': Error: the disk is full (kangentic:reported)"], ['fail', UPDATE, '']], inWorktree('base-b')),
  // The menu is gone before the answer. A second click waits for the first.
  [show({ host: { projectId: '' } }, inWorktree('base-c')), OPEN, click('update-from-base-btn'), click('update-from-base-btn'), CLOSED, ['answer', UPDATE, { status: 'no-remote', baseBranch: 'base-c' }], ['toasts'], OPEN, ['gone']],
  // What the base is.
  ...([['base-d', { ok: true, kind: 'branch', sha: '0a' }], ['v1.0', { ok: true, kind: 'tag', sha: '0a' }], ['0123456789abcdef', { ok: true, kind: 'commit', sha: '0123456789abcdef' }], ['gone', { ok: false, reason: 'not-found', error: '' }]] as [string, object][]).map(([base, answer]): Step[] => [
    show({}, inWorktree(base)), OPEN, ['answer', REF, answer], show({ isSessionActive: true }, inWorktree(base)), ['gone'],
  ]),
  [show({}, inWorktree(null)), OPEN, show({ host: { config: { ...HOST.config, defaultBaseBranch: 'trunk' } } }, inWorktree('')), show({ host: { config: { ...HOST.config, defaultBaseBranch: '' } } }, inWorktree(null)), show({ isArchived: true }, inWorktree(null)), show({}, inWorktree('  ')), ['gone']],
  // Its pull request.
  [show({}, withPr()), OPEN, click('"Open pull request', { ctrlKey: true }), CLOSED, ...pick('"Open pull request'), show({}, withPr({ pr_url: null })), OPEN, show({ isArchived: true }, withPr({ pr_number: null })), show({}, withPr({ pr_url: '', pr_number: null })), ['gone']],
  asks('"Refresh pull request', RESOLVE, [
    resolved('resolver-unavailable'), resolved('resolver-unavailable', { message: 'gh is not signed in' }), resolved('transient-error'), resolved('transient-error', { message: 'the host said 502' }), linked({ pr_merge_readiness: 'blocked' }), linked({ pr_state: 'merged' }), linked({ pr_state: null }),
  ], withPr()),
  asks('"Refresh pull request', RESOLVE, [resolved('not-found'), resolved('no-anchor'), resolved('linked', { linked: true, task: task() }), resolved('not-found', { task: withPr() }), ['fail', RESOLVE, "Error invoking remote method 'task:resolvePr': Error: no project"], ['fail', RESOLVE, "Error invoking remote method 'task:resolvePr': Error: the disk is full (kangentic:reported)"], ['fail', RESOLVE, '']], withPr({ branch_name: null, pushed_branch: 'pushed-name' })),
  [show({}, withPr({ branch_name: 'fix-strip', pushed_branch: 'other' })), OPEN, click('"Refresh pull request'), CLOSED, OPEN, resolved('not-found'), ['toasts'], show({ host: { projectId: '' } }, withPr()), click('"Refresh pull request'), resolved('not-found'), ['toasts'], ['gone']],
  // What git can do.
  [
    show({ canShowChanges: true }, inWorktree(null)), ...known(state({ uncommittedFileCount: 3 })), OPEN, click('kebab-git-commit'), CLOSED, click('Close dialog'), ['ended', 'git-commit-dialog'], ['gone'],
  ],
  [show({ canShowChanges: true }, inWorktree(null)), ...known(state({ unpushedCommitCount: 2, aheadOfBaseCount: 2 })), OPEN, show({ canShowChanges: true, isArchived: true }, inWorktree(null)), ['gone']],
  [
    show({ canShowChanges: true }, withPr({ worktree_path: '/mock/wt' })), ...known(state({ pushRepository: 'friend/repo', pushTarget: 'their-fix', pullRequestAhead: true })), OPEN, click('kebab-git-pull-pull-request'), ['answer', 'git.pullPullRequest', { outcome: 'done' }], ['toasts'], CLOSED, ['gone'],
  ],
  // Its agent still runs, then it has stopped.
  [
    ['sessions', [running]], show({ canShowChanges: true }, withPr({ worktree_path: '/mock/wt' })), ...known(state({ pullRequestAhead: true })), OPEN, ['sessions', [paused]], ['gone'],
  ],
  [show({ canShowChanges: true, isArchived: true }), ...known(state()), OPEN, ['gone']],
];

/** To another column, and with a second board to one of its columns. Since 0.74.0 the targets are parted by board and their rows drawn in another way: `../newer` records these. */
const moveScenes: Step[][] = [
  [show({ moveTargets: { own: TARGETS, others: [] } }), OPEN, click('"Move to'), click('"Move to'), click('"Move to'), click('"Review'), CLOSED, ...[OPEN, click('"Move to'), click('"Planning')], ['gone']],
  [show({ moveTargets: { own: TARGETS, others: [{ boardId: 'bugs', boardName: 'Bugfix', lanes: [lane('bugs-todo', 0, { name: 'To Do' })] }] } }), OPEN, click('"Move to'), ['gone']],
];
/** The bar is gone at the end, and so is its find bar. */
const inputs = (scenes: Step[][]) => scenes.map((played): [Step[]] => [[...played, ['noFind']]]);
/** Since 0.74.0 the button of an open view has no badge of the Designer: `../newer` records these. */
const hasOpenView = (played: Step[]) => played.some(([name, props]) => name === 'show' && (props as Shows).artifactsOpen === true && (props as Shows).artifactsProjectId === 'p1');
const hasNone = (played: Step[]) => !hasOpenView(played);
export const moves = inputs(moveScenes);
export const openViews = inputs([...barScenes, ...menuScenes].filter(hasOpenView));
export default {
  'task-detail-header': { call: header, inputs: inputs(barScenes.filter(hasNone)) },
  'task-detail-menu': { call: header, inputs: inputs(menuScenes.filter(hasNone)) },
};
