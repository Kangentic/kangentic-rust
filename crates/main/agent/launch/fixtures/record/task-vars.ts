import { resolveTaskTemplateVars, type TaskTemplateContext } from '../../../../../../src/main/agent/shared/task-template-resolvers';
import { setRemoteProjectLookup } from '../../../../../../src/main/remote/host-paths';
import type { Task, TaskArtifact, TaskIssueLink } from '../../../../../../src/shared/types';
import { task } from '../../../../../shared/domain/fixtures/record/task';

const link = (url: string, issueId: string): TaskIssueLink => ({ url, tracker: 'github', issue_id: issueId, display_id: `#${issueId}`, repository: 'octo/app', title: null });
const issues = [link('https://github.com/octo/app/pull/7', '7'), link('https://github.com/octo/app/issues/12', '12'), link('https://github.com/octo/app/issues/13', '13')];
const artifact = (url: string, name: string | null): TaskArtifact => ({ url, name, source: 'manual', added_at: '2026-08-01T00:00:00.000Z' });
const dirty = 'a\tb \x1b[31mred\x1b[0m\r\nc "d" `e` $f 🚀';
const full: Partial<Task> = {
  id: 'task-1', display_id: 42, title: dirty, description: `First ${dirty}`, worktree_path: 'C:\\shell\\.kangentic\\worktrees\\42', branch_name: 'fix-login', base_branch: 'develop',
  pr_url: 'https://github.com/octo/app/pull/7', pr_number: 7, pr_state: 'open', labels: ['bug', 'a, b'], issue_links: issues, artifacts: [artifact('https://www.figma.com/design/abc/Login-Page', null), artifact('https://example.org/x', dirty)],
};
const base: TaskTemplateContext = { task: task({}), defaultBaseBranch: 'main', attachmentPaths: [], devPort: null, projectPath: null, projectName: null, move: null, workflow: null, designGuide: null };
const filled: TaskTemplateContext = {
  ...base, task: task(full), attachmentPaths: ['C:\\shell\\.kangentic\\tasks\\a b.png', 'D:\\other\\c.txt'], devPort: 5173, projectPath: 'C:\\shell', projectName: 'shop',
  move: { column: 'Testing', fromColumn: 'Executing', toColumn: null, trigger: 'enter' }, agentReply: 'Done.\n', designGuide: ' Use <design_guide> less. ',
  workflow: { title: 'Budgets', route: ['Planning', 'Done'], column: 'Planning', planExitTo: null, ownConversation: [], waitsFor: [], blocks: [] },
};
const manyLines = Array.from({ length: 120 }, (_, index) => `Line ${index + 1} of a long description, which says one thing the agent has to know.`).join('\n');
const contexts: [TaskTemplateContext, string | null][] = [
  [base, null],
  [filled, null],
  [filled, '/home/dev/shop'],
  [{ ...base, projectPath: '', task: task({ worktree_path: 'C:\\shell\\x' }) }, '/home/dev/shop'],
  [{ ...base, projectPath: 'C:\\shell' }, '/home/dev/shop'],
  [{ ...filled, task: task({ ...full, external_id: 'ENG-1' }) }, null],
  [{ ...filled, task: task({ ...full, external_url: 'https://example.org/ENG-1' }) }, null],
  [{ ...base, task: task({ issue_links: issues.slice(0, 1), external_id: '', external_url: '', base_branch: '', branch_name: '', worktree_path: '', pr_url: '', pr_number: 0 }), defaultBaseBranch: '', devPort: 0, agentReply: null, designGuide: '', projectName: '' }, null],
  [{ ...base, defaultBaseBranch: 'trunk', move: { column: '', fromColumn: null, toColumn: 'Done', trigger: 'exit' } }, null],
  [{ ...base, task: task({ title: 'Say {{description}}', description: manyLines }) }, null],
  [{ ...base, attachmentPaths: Array.from({ length: 300 }, (_, index) => `C:\\shell\\.kangentic\\tasks\\${index + 1}.png`) }, null],
  [{ ...base, projectPath: 'C:\\my shell', attachmentPaths: ['C:\\my shell\\.kangentic\\tasks\\Zoë 日本.png'] }, null],
  [{ ...base, projectPath: 'C:\\my shell', attachmentPaths: ['C:\\my shell\\.kangentic\\tasks\\Zoë 日本.png'] }, '/home/dev/my shop'],
];

export default {
  'resolve-task-template-vars': {
    call: (context: TaskTemplateContext, hostFolder: string | null) => {
      setRemoteProjectLookup(hostFolder === null ? null : () => ({ hostId: 'host-1', path: hostFolder }));
      try {
        return resolveTaskTemplateVars(context);
      } finally {
        setRemoteProjectLookup(null);
      }
    },
    inputs: contexts,
    platform: 'win32',
  },
};
