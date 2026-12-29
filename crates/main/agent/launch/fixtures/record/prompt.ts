import { buildExpiredConversationRecap } from '../../../../../../src/main/agent/shared/expired-conversation-recap';
import type { ExpiredConversationRecapInput, RecapGitState } from '../../../../../../src/main/agent/shared/expired-conversation-recap';
import { commandLineLength, fitCommandLine, INLINE_PROMPT_BUDGET } from '../../../../../../src/main/agent/shared/prompt-budget';
import * as xml from '../../../../../../src/main/agent/shared/prompt-xml';
import { interpolateTaskTemplate, interpolateTemplate } from '../../../../../../src/main/agent/shared/template-utils';
import { WORKFLOW_NEEDS_OWNER_LINE } from '../../../../../../src/main/workflows/workflow-needs-owner';
import { WORKFLOW_NO_CHANGES_LINE } from '../../../../../../src/main/workflows/workflow-no-changes';

const lines = ['', 'plain', '%', '%PATH%', '\\%', '\\\\%\\', '\\a%', 'a\\\\\\%b%', 'é🚀%', '%%%%', 'x'.repeat(30), '%'.repeat(12), 'ab%cd%ef\\%gh', '🚀🚀🚀🚀', 'a🚀b🚀c🚀'];
const fits = lines.flatMap((text) => [0, 2, 3, 4, 5, 6, 7, 8, 10, 11, 16].flatMap((room) => (['start', 'end'] as const).map((keep): [string, number, 'start' | 'end'] => [text, room, keep])));

const descriptions = ['', '   \n\t', 'Use OAuth', 'First.\n\nSecond with `code`.', '```ts\nconst x = 1;\n```', 'First line.\nSecond line.\n\n', 'Use <code>&amp;</code>', ' a\r', 'a\r\nb\uFEFF', 'x\u0085', '</workflow_request>'];
const artifacts = [{ url: 'https://example.test/File?a=1&b=2', name: 'Login <v2> & "more"', platform: 'Figma' }, { url: 'https://example.org/x', name: "it's", platform: null }, { url: 'u', name: 'n', platform: '' }];

const route = ['Planning', 'Executing', 'Code Review', 'Testing', 'Done'];
const workflow = { title: 'Usage & budgets', route, column: 'Executing', planExitTo: null, ownConversation: [], waitsFor: [], blocks: [] };
const blocker = { number: 12, title: 'Shared <rules>', column: 'Done', branch: 'shared-12', prUrl: 'https://example.test/pr/1?a&b' };
const dependent = { number: 32, title: 'Agents: "OpenCode"', column: 'To Do' };
const workflows = [
  workflow,
  { ...workflow, title: '', route: [], column: null },
  { ...workflow, column: '', planExitTo: 'Executing' },
  { ...workflow, column: 'Plan & go', planExitTo: '<Executing>' },
  { ...workflow, planExitTo: '' },
  { ...workflow, column: null, planExitTo: 'Executing' },
  { ...workflow, waitsFor: [blocker, { ...blocker, prUrl: null }, { ...blocker, branch: null }, { ...blocker, branch: '', prUrl: null }] },
  { ...workflow, blocks: [dependent, { ...dependent, number: 33 }] },
  { ...workflow, ownConversation: ['Code Review'] },
  { ...workflow, ownConversation: ['Code Review', 'Testing'] },
  { ...workflow, ownConversation: ['A & B', 'Code Review', 'Testing'] },
  { ...workflow, column: 'Code Review', ownConversation: ['Testing', 'Code Review'] },
  { ...workflow, column: null, ownConversation: ['Testing'] },
  { ...workflow, waitsFor: [blocker], blocks: [dependent], ownConversation: ['Testing'], planExitTo: 'Testing' },
  { ...workflow, route: ['Plan & go', 'Done <soon>'], waitsFor: [{ ...blocker, column: 'Q&A <now>' }], blocks: [{ ...dependent, column: 'To <Do> & more' }] },
];

const vars = { title: 'Fix login', description: '', branchName: 'fix  login', twoLines: 'a \n b', dollars: '$& $1 $$', '7': 'seven', spaces: '  x  ', keyword: 'use {{title}} and {{task_xml}}' };
const templates = [
  '', 'plain', '{{title}}', '{{title}}: {{description}}', '{{unknown}} x', '{{ title }}', '{{title}', '{{{title}}}', '{{title}}{{title}}', 'a  \t b {{description}}  \t c', 'a {{description}} \n b', 'a {{description}} \r\n b', 'a \r b', '  lead {{title}} trail  ', '\n{{description}}\n\n{{title}}\n',
  '{{branchName}}  {{twoLines}}', '{{dollars}}', '{{7}}', '{{spaces}} ', ' {{spaces}}', '{{description}}', ' {{description}} ', 'a {{keyword}} b', '{{title}} {{keyword}}', '\uFEFF{{title}}\u0085', 'é {{title}} 🚀', '{{unknown}}{{title}} {{unknown}}', '{{tïtle}}', '{{}}', 'x {{description}}\t\n{{description}} y',
  '{{constructor}}', '{{toString}} {{__proto__}} {{hasOwnProperty}}', '{{valueOf}}{{isPrototypeOf}}{{propertyIsEnumerable}}{{toLocaleString}}{{__defineGetter__}}{{__defineSetter__}}{{__lookupGetter__}}{{__lookupSetter__}}',
];

interface PlainSources { summary?: string | null; tail?: string | null; git?: RecapGitState | null; fails?: string }
const recap = async (input: ExpiredConversationRecapInput, sources: PlainSources) => {
  const asked: unknown[] = [];
  const answer = <Answer>(name: string, given: Answer | null | undefined) => async (...args: unknown[]): Promise<Answer | null> => {
    asked.push([name, ...args]);
    if (sources.fails === name) throw new Error('worker down');
    return given ?? null;
  };
  const warn = console.warn;
  console.warn = () => undefined;
  try {
    const text = await buildExpiredConversationRecap(input, {
      readTaskSummary: answer('summary', sources.summary),
      readGitState: answer('git', sources.git),
      readConversationTail: async (agentSessionId, maxChars) => answer('tail', sources.tail === 'fill' ? 'x'.repeat(maxChars) : sources.tail)(agentSessionId, maxChars),
    });
    return { asked, text };
  } finally {
    console.warn = warn;
  }
};
const base: ExpiredConversationRecapInput = {
  task: { id: 'task-1', title: 'Fix login redirect', description: 'Users land on /home after login.', pr_url: null },
  agentDisplayName: 'Claude Code',
  previousAgentSessionId: 'aaaaaaaa-1111-4222-8333-444444444444',
  lastActiveAt: '2026-08-16T14:00:00.000Z',
  cwd: '/mock/worktree',
  baseBranch: 'main',
  mode: 'whole-prompt',
  reservedChars: 0,
};
const git: RecapGitState = { branch: 'fix-login', commits: ['abc1234 Move redirect', 'def5678 Add <test>'], changes: [' M src/auth.ts'] };
const all: PlainSources = { summary: 'Moved the redirect into <AuthGate>.', tail: "User: does it work?\n\nAgent: Yes, it doesn't fail.", git };
const dirty = 'a\tb \x1b[31mred\x1b[0m c\x03d e\rf g\x7fh i\u009bj k\r\nl café 🙂';
const task = (more: Partial<ExpiredConversationRecapInput['task']>) => ({ ...base, task: { ...base.task, ...more } });
const recaps: [ExpiredConversationRecapInput, PlainSources][] = [
  [base, {}],
  [base, all],
  [{ ...base, mode: 'context' }, all],
  [task({ description: '', pr_url: 'https://example.test/pr/12' }), all],
  [task({ pr_url: 'https://example.test/pr/12' }), {}],
  [task({ pr_url: '' }), {}],
  [{ ...base, lastActiveAt: null }, {}],
  [{ ...base, lastActiveAt: '' }, {}],
  [{ ...base, previousAgentSessionId: 'a&b' }, {}],
  ...['summary', 'tail', 'git'].map((fails): [ExpiredConversationRecapInput, PlainSources] => [base, { ...all, fails }]),
  [base, { ...all, tail: 'fill' }],
  [task({ title: 'Escapes', description: '&'.repeat(5_000) }), { summary: '&'.repeat(360), tail: '<'.repeat(6_000) }],
  [task({ description: '%'.repeat(5_000) }), all],
  [task({ title: 'x'.repeat(301) }), {}],
  [task({ title: 'x'.repeat(300) }), {}],
  [task({ title: `${'x'.repeat(296)}🚀🚀` }), {}],
  [task({ description: `${'x'.repeat(1_796)}🚀🚀🚀` }), {}],
  [task({ title: dirty, description: dirty, pr_url: `https://example.test/${dirty}` }), { summary: dirty, tail: dirty, git: { branch: dirty, commits: [dirty], changes: [dirty] } }],
  [base, { summary: ' \n\x03', tail: '\t \n' }],
  [base, { summary: 's'.repeat(6_900), tail: 'fill', git }],
  [base, { summary: 's'.repeat(6_000), git: { ...git, commits: Array.from({ length: 40 }, (_, index) => `abc${index} ${'c'.repeat(40)}`) } }],
  [base, { git: { branch: 'q'.repeat(1_500), commits: [], changes: [] } }],
  [base, { git: { branch: 'q'.repeat(1_372), commits: [], changes: [] } }],
  [base, { git: { branch: 'q'.repeat(1_373), commits: [], changes: [] } }],
  [base, { git: { branch: '', commits: [], changes: [] } }],
  [base, { git: { branch: null, commits: [], changes: ['?? a'] } }],
  ...[-500, 3_000, 5_900, 6_000, 6_100, 6_200, 6_500, 6_700, 6_900, 7_000, 9_000].flatMap((reservedChars): [ExpiredConversationRecapInput, PlainSources][] => [[{ ...base, reservedChars }, all], [{ ...base, reservedChars, mode: 'context' }, all], [{ ...task({ description: 'word '.repeat(900) }), reservedChars }, { ...all, tail: 'fill' }]]),
  [{ ...base, agentDisplayName: 'A'.repeat(7_100) }, all],
];

const handoffs = [
  { sourceDisplayName: 'Claude Code', sessionFilePath: 'C:\\Users\\dev\\R&D\\$&\\abc.jsonl', targetHasMcpAccess: false },
  { sourceDisplayName: 'Codex CLI', sessionFilePath: '/sessions/foo.jsonl', targetHasMcpAccess: true },
  { sourceDisplayName: 'Agent <X> & "Y"', sessionFilePath: '/tmp/<weird>/path"with\'.jsonl', targetHasMcpAccess: false },
  { sourceDisplayName: 'Aider', sessionFilePath: null, targetHasMcpAccess: true },
  { sourceDisplayName: 'Aider', sessionFilePath: '', targetHasMcpAccess: false },
];

export default {
  'command-line-length': { call: commandLineLength, inputs: lines.map((text) => [text]) },
  'fit-command-line': { call: fitCommandLine, inputs: [...fits, [`${'word %x% '.repeat(200)}`, 1_000, 'start'], [`${'word %x% '.repeat(200)}`, 1_000, 'end']] },
  'inline-prompt-budget': { call: () => INLINE_PROMPT_BUDGET, inputs: [[]] },
  'escape-xml': { call: xml.escapeXml, inputs: [[''], ['plain'], [`a & b < c > d "e" 'f' &amp;`], ['é🚀']] },
  'build-task-xml': { call: xml.buildTaskXml, inputs: [...descriptions.map((description) => [{ title: 'Fix <a href="x"> & escape', description, artifacts: [] }]), [{ title: '', description: 'D', artifacts }]] },
  'build-brief-xml': { call: xml.buildBriefXml, inputs: [...descriptions.map((description) => [{ sourceTaskNumber: 409, title: 'Fix </brief> parsing', description }]), [{ sourceTaskNumber: null, title: 'T', description: '' }], [{ sourceTaskNumber: 0, title: 'T', description: '' }]] },
  'build-workflow-xml': { call: xml.buildWorkflowXml, inputs: workflows.map((input) => [input]) },
  'workflow-lines': { call: () => [WORKFLOW_NEEDS_OWNER_LINE, WORKFLOW_NO_CHANGES_LINE], inputs: [[]] },
  'build-handoff-xml': { call: xml.buildHandoffXml, inputs: handoffs.map((input) => [input]) },
  'map-handoff-session-path': {
    call: (text: string) => xml.mapHandoffSessionPath(text, (hostPath) => `<$1 ${hostPath}>`),
    inputs: [...handoffs.map((input) => [xml.buildHandoffXml(input)]), ['<session_history_path>&amp;lt;</session_history_path><session_history_path>b</session_history_path>'], ['<session_history_path>a<b</session_history_path>'], ['']],
  },
  'interpolate-template': { call: (template: string) => [interpolateTemplate(template, vars), interpolateTaskTemplate(template, vars)], inputs: templates.map((template) => [template]) },
  'expired-conversation-recap': { call: recap, inputs: recaps },
};
