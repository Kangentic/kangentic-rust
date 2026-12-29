/**
 * The form that changes a task. The window holds what is typed, so the scenes hold it here, and the part `Form` below the
 * form shows it. The cases of `tests/ui/task-level-overrides.spec.ts`, `auto-name-from-prompt.spec.ts` and
 * `attachment-open-failure.spec.ts` are among them.
 */
import { useState } from 'react';
import { playDrawn } from './draw';
import type { Step } from '../../../../../../hooks/fixtures/record/page';
import { part, write } from '../stand-ins/parts';
import { HOST, toasts } from './scene';
import { task } from './small';
import { TaskDetailEditForm } from '../../../../../../../../src/renderer/components/dialogs/task-detail/TaskDetailEditForm';
import { TaskDetailHostProvider, type TaskDetailHostValue } from '../../../../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { useAttachments } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useAttachments';
import { useBranchConfig } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useBranchConfig';
import { requestIssueLinksFocus } from '../../../../../../../../src/renderer/components/issue-links/issue-links-focus';
import { useConfigStore } from '../../../../../../../../src/renderer/stores/config-store';
import type { Task, TaskArtifactChanges, TaskAttachment, TaskIssueLinkChanges } from '../../../../../../../../src/shared/types';

interface Shows { task: Task; isSessionActive?: boolean; isArchived?: boolean; isInTodo?: boolean; isClosed?: boolean }

function Form({ task: of, isSessionActive = false, isArchived = false, isInTodo = false, isClosed = false }: Shows) {
  const [title, setTitle] = useState(of.title);
  const [description, setDescription] = useState(of.description);
  const [prUrl, setPrUrl] = useState(of.pr_url ?? '');
  const [labels, setLabels] = useState(of.labels);
  const [artifactChanges, setArtifactChanges] = useState<TaskArtifactChanges>({});
  const [issueLinkChanges, setIssueLinkChanges] = useState<TaskIssueLinkChanges>({});
  const [priority, setPriority] = useState(of.priority);
  const [agentOverride, setAgentOverride] = useState(of.agent_override ?? '');
  const [modelOverride, setModelOverride] = useState(of.model_override ?? '');
  const [effortOverride, setEffortOverride] = useState(of.effort_override ?? '');
  const [permissionOverride, setPermissionOverride] = useState<string>(of.permission_mode ?? '');
  const [profileId, setProfileId] = useState(of.profile_id);
  const [runMode, setRunMode] = useState(of.run_mode);
  const attachments = useAttachments(of.id, (taskId, delta) => write('count', taskId, delta));
  // Asks nothing of git: what the row asks is recorded in `ui-hooks`.
  const branchConfig = useBranchConfig(of, title, false, false);
  const held = { title, prUrl, labels, artifactChanges, issueLinkChanges, priority, agentOverride, modelOverride, effortOverride, permissionOverride, profileId, runMode };
  return (
    <>
      {!isClosed && <TaskDetailEditForm
        {...held}
        task={of}
        description={description}
        setTitle={setTitle}
        setDescription={setDescription}
        setPrUrl={setPrUrl}
        setLabels={setLabels}
        setArtifactChanges={setArtifactChanges}
        setIssueLinkChanges={setIssueLinkChanges}
        setPriority={setPriority}
        setAgentOverride={setAgentOverride}
        setModelOverride={setModelOverride}
        setEffortOverride={setEffortOverride}
        setPermissionOverride={setPermissionOverride}
        setProfileId={setProfileId}
        setRunMode={setRunMode}
        attachments={attachments}
        branchConfig={branchConfig}
        isSessionActive={isSessionActive}
        isArchived={isArchived}
        isInTodo={isInTodo}
      />}
      {part('Form', { ...held, preview: attachments.previewAttachment?.filename })}
    </>
  );
}

const form = playDrawn({
  view: ({ host = {}, ...given }: Shows & { host?: object }) => <TaskDetailHostProvider value={{ ...HOST, ...host } as unknown as TaskDetailHostValue}><Form {...given} /></TaskDetailHostProvider>,
  steps: ({ note }) => ({
    agents: (agentList: object[], automation: object) => useConfigStore.setState((state) => ({ globalConfig: { ...state.globalConfig, automation }, agentList }) as never),
    askForIssues: () => requestIssueLinksFocus('task-1'),
    toasts: () => note('toasts', toasts()),
  }),
});

const [LIST, URL, OPEN, REMOVE] = ['list', 'getDataUrl', 'open', 'remove'].map((name) => `attachments.${name}`);
const SUMMARIZE = 'agent.summarize';
const saved = (id: string, filename: string, media_type: string): TaskAttachment => ({ id, task_id: 'task-1', filename, file_path: `/mock/${filename}`, media_type, size_bytes: 5, created_at: '2026-10-20T17:00:00.000Z' });
const files = [saved('a1', 'shot.png', 'image/png'), saved('a2', 'notes.pdf', 'application/pdf')];
const click = (name: string, at?: number): Step => (at === undefined ? ['click', name] : ['click', name, { at }]);
const TITLE = '<input';
const fixing = task({ title: 'Fix the login', description: 'It hangs.', labels: ['bug', 'login'], priority: 1 });
const show = (change: object = {}, of: Task = fixing): Step => ['show', { task: of, ...change }];
/** Drawn, with no files. */
const shown = (change?: object, of?: Task): Step[] => [show(change, of), ['answer', LIST, []]];
const overridden = task({
  title: 'Everything', description: 'All of it', agent_override: 'codex', model_override: 'large', effort_override: 'high', permission_mode: 'plan', profile_id: 'fast', run_mode: 'manual', pr_url: 'https://github.com/acme/app/pull/44',
  branch_name: 'everything', base_branch: 'develop', use_worktree: 0,
});
const inWorktree = task({ title: 'Fix the login', worktree_path: '/mock/wt', branch_name: 'fix-login' });
/** One more than a description may have. */
const long = 'x'.repeat(27_501);
const agent = { name: 'claude', displayName: 'Claude Code', found: true, path: null, version: null, permissions: [], defaultPermission: 'plan', supportsAnswerFromContext: true, supportsSummarize: true };
const chosen = { agent: 'claude', model: 'haiku' };
const issue = (id: string, title: string | null = `Title of ${id}`) => ({ url: `https://example.com/issues/${id}`, tracker: 'github', issue_id: id, display_id: `#${id}`, repository: 'owner/repo', title });
const linked = task({ title: 'Linked', description: 'x', issue_links: [issue('7'), issue('8', null)] as Task['issue_links'] });

const scenes: Step[][] = [
  // What is typed, in To Do and after it.
  [
    ...shown({ isInTodo: true }), ['type', TITLE, 'Fix the sign-in'], ['type', 'task-description', 'It hangs for good.'], ['type', 'task-description', ''], ['type', TITLE, ''], click('task-priority'), click('task-priority-option', 3),
    click('Remove bug'), ['type', 'task-labels', 'crash'], ['key', 'task-labels', 'Enter'], click('ArtifactsField'), click('TaskBranchRow'), click('AdvancedOverridesSection'), ['gone'],
  ],
  [...shown(), ['type', 'pr-url-input', 'https://github.com/acme/app/pull/45'], click('TaskBranchRow'), click('AdvancedOverridesSection'), ['type', 'pr-url-input', ''], ['gone']],
  [...shown({}, overridden), show({ isInTodo: true }, overridden), ['gone']], [...shown({}, inWorktree), ['gone']],
  // While an agent runs and once it is archived, what starts one is not there.
  [...shown({ isSessionActive: true }), show({ isSessionActive: true, isInTodo: true }), show({ isArchived: true }), show({ isArchived: true, isInTodo: true }), show({}), ['gone']],
  // Where nothing makes a worktree.
  [...shown({ host: { config: { ...HOST.config, worktreesEnabled: false } } }), show({ isInTodo: true, host: { config: { ...HOST.config, worktreesEnabled: false } } }), ['gone']],
  // How it will look.
  [...shown(), click('description-preview-toggle'), ['type', TITLE, 'Other'], click('description-preview-toggle'), ['wait', 16], ['type', 'task-description', ''], click('description-preview-toggle'), ['gone']],
  // One that was too long already may stay, and may not grow.
  [...shown({}, task({ description: long })), ['type', 'task-description', `${long}y`], ['type', 'task-description', 'short'], ['gone']],
  // Its files.
  [
    show(), ['answer', LIST, files], ['answer', URL, 'data:image/png;base64,AAAA'], click('attachment-open'), click('attachment-open', 1), ['fail', OPEN, 'file not found'], ['toasts'], click('attachment-remove'), ['answer', REMOVE, undefined], ['gone'],
  ],
  [...shown(), ['drag', 'task-description', 'over'], ['drag', 'task-description', 'over'], ['drag', 'task-description', 'leave'], ['drag', 'task-description', 'over'], ['drag', 'task-description', 'drop'], ['gone']],
  // An agent finds a title.
  [
    ['agents', [agent], chosen], ...shown(), click('name-from-prompt-button'), ['answer', SUMMARIZE, { ok: true, title: 'Login hangs' }], ['type', 'task-description', '  '], ['type', 'task-description', ' It hangs. '], click('name-from-prompt-button'),
    ['answer', SUMMARIZE, { ok: false, reason: 'the agent said nothing' }], ['toasts'], click('name-from-prompt-button'), ['fail', SUMMARIZE, "Error invoking remote method 'agent:summarize': Error: no such agent"], ['toasts'], ['gone'],
  ],
  [['agents', [{ ...agent, supportsSummarize: false }], chosen], ...shown(), ['gone']], [['agents', [agent], chosen], ...shown(), click('name-from-prompt-button'), ['gone'], ['answer', SUMMARIZE, { ok: true, title: 'Too late' }], ['toasts']],
];

const RESOLVE = 'tasks.resolveIssueLink';
/** What the field for them does is recorded in `ui-backlog`. Here is what the form makes of it. */
const issueScenes: Step[][] = [
  [...shown({}, linked), click('issue-link-remove'), click('issue-link-add'), ['type', 'issue-link-add-input', '#9'], ['key', 'issue-link-add-input', 'Enter'], ['answer', RESOLVE, { ok: true, link: issue('9') }], click('issue-link-remove', 1), ['gone']],
  // The title is looked up while another one is removed.
  [...shown({}, linked), click('issue-link-add'), ['type', 'issue-link-add-input', '#9'], ['key', 'issue-link-add-input', 'Enter'], click('issue-link-remove'), ['answer', RESOLVE, { ok: true, link: issue('9') }], ['gone']],
  [...shown({ host: { projectId: '' } }), click('issue-link-add'), ['type', 'issue-link-add-input', '#9'], ['key', 'issue-link-add-input', 'Enter'], ['answer', RESOLVE, { ok: false, refusal: 'not-found', message: 'no such issue' }], ['gone']],
  // The form is closed while the lookup is out, and its answer comes after that.
  [...shown({}, linked), click('issue-link-add'), ['type', 'issue-link-add-input', '#9'], ['key', 'issue-link-add-input', 'Enter'], show({ isClosed: true }, linked), ['answer', RESOLVE, { ok: true, link: issue('9') }], ['gone']],
];
/** The field opens with the next frame, so only a browser can play this one: `examples/pages` does, beside the original. */
const askedScenes: Step[][] = [[['askForIssues'], ...shown(), ['wait', 16], ['gone']]];

const inputs = (played: Step[][]) => played.map((steps): [Step[]] => [steps]);
export default { 'task-detail-edit-form': { call: form, inputs: inputs(scenes) }, 'edit-form-issues': { call: form, inputs: inputs(issueScenes) }, 'edit-form-asked': { call: form, inputs: inputs(askedScenes) } };
