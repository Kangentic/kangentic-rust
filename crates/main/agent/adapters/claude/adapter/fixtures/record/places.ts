import { accountAutoMemoryDirectory, claudeMemoryProjectFolder } from '../../../../../../../../src/main/agent/adapters/claude/auto-memory-folder';
import { claudeBackgroundSessionOf, claudeConfirmsBackgroundMove, recordsHoldAMessage, resolveClaudeResumableSessionId } from '../../../../../../../../src/main/agent/adapters/claude/background-sessions';
import { reportTerminatedBackgroundShells, resetBackgroundShellTranscriptCursorsForTests } from '../../../../../../../../src/main/agent/adapters/claude/background-shell-transcript';
import { claudeTasksCwdSlug, resolveBackgroundTaskOutputFile } from '../../../../../../../../src/main/agent/adapters/claude/background-task-output';
import { claudeHomeDir, claudeJsonLockPath, claudeJsonPath, claudeStatePathForHome, isDefaultClaudeHome } from '../../../../../../../../src/main/agent/adapters/claude/claude-json-lock';
import { findTranscriptInHome } from '../../../../../../../../src/main/agent/adapters/claude/home-transcript';
import { physicalPath } from '../../../../../../../../src/main/agent/adapters/claude/physical-path';
import { readTranscriptSlug } from '../../../../../../../../src/main/agent/adapters/claude/plan-carry';
import { claudeRepositoryRoot } from '../../../../../../../../src/main/agent/adapters/claude/repository-root';
import { carryClaudeConversation } from '../../../../../../../../src/main/agent/adapters/claude/transcript-carry';
import { claudeResumeFolderNames, clearClaudeTranscriptLocatorCacheForTests, findClaudeResumeTranscriptFile, findClaudeTranscriptFile, peekClaudeTranscriptFile, resolveClaudeTranscriptFile } from '../../../../../../../../src/main/agent/adapters/claude/transcript-locator';
import type { CliPlace } from '../../../../../../../../src/main/agent/shared/cli-target';
import type { StoredCliTarget } from '../../../../../../../../src/shared/types';
import forkHead from '../../../../../../../../tests/fixtures/claude-background-move/fork-transcript-head.jsonl';
import movedTail from '../../../../../../../../tests/fixtures/claude-background-move/moved-transcript-tail.jsonl';
import movedTailAfter from '../../../../../../../../tests/fixtures/claude-background-move/moved-transcript-tail-after-bg.jsonl';
import slugTranscript from '../../../../../../../../tests/fixtures/claude-transcript-slug.jsonl';
import { apply, each, onDisk, timesOfChange, type Step } from './disk';

type Files = Record<string, string>;
const NOW = '2026-01-01T00:00:00.000Z';
const line = (record: unknown) => `${JSON.stringify(record)}\n`;
const wsl: CliPlace = { kind: 'wsl', distro: 'Ubuntu', facts: { distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', interactivePath: '/usr/bin', env: {}, networkingMode: 'nat' } };
export const storedWsl: StoredCliTarget = { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', networkingMode: 'nat' } as StoredCliTarget;

// Where a conversation is.
interface Query { id: string; cwd: string; remote?: boolean; reported?: string }
type Ask = { find: Query } | { resolve: Query } | { peek: Query } | { resume: Query } | { wait: number };
type Walk = (Step | Ask)[];
const ROOT = '/home/dev/.claude/projects';
const TREE = '/home/dev/app/.kangentic/worktrees/9';
export const at = (folder: string, id = 'c-1') => `${ROOT}/${folder}/${id}.jsonl`;
const here: Query = { id: 'c-1', cwd: TREE };
const other: Query = { id: 'c-2', cwd: TREE };
const inTree = at('-home-dev-app--kangentic-worktrees-9');
const inApp = at('-home-dev-app');
const put = (file: string, seconds = 0, text = '{}\n'): Step => ['put', file, text, seconds];
const linuxWalks: Walk[] = [
  [put(inTree), { find: here }, { resume: here }, { peek: here }],
  [put(inApp), put(at('-home-dev-app--kangentic-worktrees-8', 'c-2')), { find: here }, { resume: here }, { peek: here }, { find: { id: 'c-1', cwd: '/home/dev/app/' } }],
  [put(at('-home-dev')), put(inApp), { find: here }, ['remove', inApp], { find: here }],
  // Found in another folder, which a resume does not count.
  [put(at('-elsewhere')), put(at('-other', 'c-2')), { find: here }, { resume: here }, { find: other }],
  [put(at('-a'), 5), put(at('-b'), 9), put(at('-c'), 9), { find: here }],
  [{ find: here }, { resolve: here }, { resume: here }, { find: { id: 'c-1', cwd: '/' } }],
  [put(at('-other', 'c-2')), { find: here }, { resolve: here }],
  // What Claude reported.
  ...[inApp, at('-home-dev-app', 'c-2'), 'c-1.jsonl', '/gone/projects/-x/c-1.jsonl', '/s/-x/c-1.jsonl', '/s/projects/c-1.jsonl', '/s/projects/-x/c-1.jsonl', ''].map((reported): Walk => [
    put(inTree), put(inApp), put(at('-home-dev-app', 'c-2')), put('/s/-x/c-1.jsonl'), put('/s/projects/c-1.jsonl'), put('/s/projects/-x/c-1.jsonl'), { find: { ...here, reported } }, { peek: { ...here, reported } }, { resume: { ...here, reported } },
  ]),
  // One that was found and is gone is looked for again, in a new listing.
  [put(at('-first')), { find: here }, ['remove', at('-first')], put(at('-second')), { find: here }, ['remove', at('-second')], { peek: here }, { find: here }],
  // A miss and a listing both answer for 30 seconds. The path for the folder is asked all the same.
  [put(at('-x', 'c-3')), { find: here }, put(at('-somewhere')), put(at('-somewhere', 'c-2')), { wait: 29_000 }, { find: here }, { find: other }, { wait: 999 }, { find: here }, { wait: 1 }, { find: here }, { find: other }, { wait: 29_000 }, { find: other }],
  [{ find: here }, put(inTree), { find: here }, ['remove', inTree], { find: here }],
  // A name in the listing whose file is gone by now.
  [put(at('-a')), put(at('-b', 'c-2')), { find: here }, ['remove', at('-b', 'c-2')], { find: other }],
  [put(at('-somewhere')), { peek: here }, { find: here }, { peek: here }],
  [put(`${ROOT}/c-1.jsonl`), put(`${ROOT}/-a/c-1.txt`), put(`${ROOT}/-a/c-1.jsonl/inside`), { find: here }],
];
const WINDOWS_TREE = 'C:\\Users\\dev\\app\\.kangentic\\worktrees\\9';
const WINDOWS_ROOT = 'C:/Users/dev/.claude/projects';
const DISTRO_ROOT = '//wsl.localhost/Ubuntu/home/dev/.claude/projects';
const windowsHere: Query = { id: 'c-1', cwd: WINDOWS_TREE };
const inDistro: Query = { id: 'c-1', cwd: '\\\\wsl.localhost\\Ubuntu\\home\\dev\\app\\src', remote: true };
const windowsWalks: Walk[] = [
  [put(`${WINDOWS_ROOT}/C--Users-dev-app/c-1.jsonl`), { find: windowsHere }, { resume: windowsHere }, { peek: windowsHere }],
  [put(`${WINDOWS_ROOT}/C--elsewhere/c-1.jsonl`), { find: windowsHere }, { resume: windowsHere }, { peek: windowsHere }],
  [{ resolve: windowsHere }, { resolve: inDistro }, { resume: inDistro }],
  [put(`${DISTRO_ROOT}/-home-dev-app/c-1.jsonl`), { find: inDistro }, { resume: inDistro }, { find: { ...inDistro, remote: false } }, { find: windowsHere }],
  [put(`${DISTRO_ROOT}/-x/c-1.jsonl`), { find: { ...inDistro, reported: '/home/dev/.claude/projects/-x/c-1.jsonl' } }, { find: inDistro }, { find: { id: 'c-1', cwd: 'C:\\work\\a', remote: true } }],
  [put('C:/s/projects/-x/c-1.jsonl'), { find: { ...windowsHere, reported: 'C:\\s\\projects\\-x\\c-1.jsonl' } }, { find: { ...windowsHere, reported: 'C:/s/projects/-x/c-1.jsonl' } }, { find: { ...windowsHere, reported: 's\\projects\\-x\\c-1.jsonl' } }],
  // The path that was told is one of the distro, and the folder has a file of its own by that name.
  [put(`${DISTRO_ROOT}/-home-dev-app-src/c-1.jsonl`), put(`${DISTRO_ROOT}/-x/c-1.jsonl`), { find: { ...inDistro, reported: '/home/dev/.claude/projects/-x/c-1.jsonl' } }, { find: inDistro }],
];
const walkAll = async (steps: Walk, place: CliPlace | null) => {
  clearClaudeTranscriptLocatorCacheForTests();
  const realNow = Date.now;
  const start = realNow();
  let waited = 0;
  Date.now = () => start + waited;
  const query = ({ id, cwd, remote, reported }: Query) => ({ agentSessionId: id, cwd, place: remote ? place : null, reportedPath: reported ?? null });
  const answers: (string | null)[] = [];
  try {
    for (const step of steps) {
      if (Array.isArray(step)) apply(step);
      else if ('wait' in step) waited += step.wait;
      else if ('find' in step) answers.push(await findClaudeTranscriptFile(query(step.find)));
      else if ('resolve' in step) answers.push(await resolveClaudeTranscriptFile(query(step.resolve)));
      else if ('peek' in step) answers.push(peekClaudeTranscriptFile(query(step.peek)));
      else answers.push(await findClaudeResumeTranscriptFile(query(step.resume)));
    }
  } finally {
    Date.now = realNow;
  }
  return answers;
};

// Repositories.
const GIT: Files = { '/repo/.git/HEAD': 'x', '/repo/src/deep/a': 'a', '/plain/a': 'a' };
const roots: [Files, string, string[]][] = [
  [GIT, '/repo/src/deep', []], [GIT, '/repo', []], [GIT, '/repo/src/../src/gone/x', []], [GIT, '/plain', []],
  [{ '/odd/.git': '' }, '/odd', []], [{ '/odd/.git': 'something else\n' }, '/odd', []],
  [{ '/super/.git/modules/lib/HEAD': 'x', '/super/vendor/lib/.git': 'gitdir: ../../.git/modules/lib\n' }, '/super/vendor/lib/src', []],
  [{ '/repo/.git/worktrees/wt/commondir': '../..\r\n', '/wt/.git': 'gitdir: ../repo/.git/worktrees/wt\r\n' }, '/wt', []],
  [{ '/repo/.git/worktrees/wt/commondir': '/main/.git', '/wt/.git': 'gitdir: /repo/.git/worktrees/wt' }, '/wt', []],
  [{ '/bare/.bare/worktrees/wt/commondir': '../..\n', '/bare/wt/.git': 'gitdir: ../.bare/worktrees/wt\n' }, '/bare/wt', []],
  [{ '/orphan/.git': 'gitdir: /gone/.git/worktrees/x\n' }, '/orphan', []], [{ '/orphan/.git': 'gitdir: /file\n', '/file': 'x' }, '/orphan', []],
  [{ '/dot/.git/HEAD': 'x', '/dot/user/project/a': 'a' }, '/dot/user/project', ['/dot/user']], [{ '/dot/.git/HEAD': 'x' }, '/dot', ['/home', '/dotted']],
  [GIT, '/repo', ['/repo']], [GIT, '/repo', ['/other', '/repo/..home']], [GIT, '/repo', ['/']], [GIT, '/repo', ['/repo/gone/home']],
];
const WINDOWS_GIT: Files = { 'C:/repo/.git/HEAD': 'x', 'C:/repo/src/a': 'a' };
const windowsRoots: [Files, string, string[]][] = [
  [WINDOWS_GIT, 'C:\\repo\\src', []], [WINDOWS_GIT, 'C:/repo/src', []], [WINDOWS_GIT, 'C:\\repo', ['C:\\REPO']], [WINDOWS_GIT, 'C:\\repo', ['D:\\repo']],
  [{ 'C:/repo/.git/worktrees/wt/commondir': '../..\n', 'C:/wt/.git': 'gitdir: C:/repo/.git/worktrees/wt\n' }, 'C:\\wt', []],
];
const memoryCases: [Files, string][] = [
  ...roots.map(([files, cwd]): [Files, string] => [files, cwd]),
  [{ '/separate.git/HEAD': 'x', '/repo/.git': 'gitdir: /separate.git\n', '/repo/src/a': 'a' }, '/repo/src'],
  [{ '/separate.git/worktrees/wt/commondir': '../..\n', '/wt/.git': 'gitdir: /separate.git/worktrees/wt\n' }, '/wt'],
];
const settingsTexts = [null, '{}', '{"autoMemoryDirectory":"~/x"}', '{"autoMemoryDirectory":null}', '{"autoMemoryDirectory": ', '[]', 'null', '7'];

// Which commands ended.
const SESSION = '790dfef5-8325-48fd-bd0f-bd6789a48871';
export const SHELL_FILE = at('-work', SESSION);
const notice = (inside: string) => line({ type: 'user', message: { role: 'user', content: `<task-notification>\n${inside}\n</task-notification>` }, sessionId: SESSION });
export const ended = (id: string, status = 'completed') => notice(`<task-id>${id}</task-id>\n<command>npx vitest</command>\n<status>${status}</status>`);
const monitor = (id: string, event: string) => notice(`<task-id>${id}</task-id>\n<summary>Monitor event</summary>\n<event>${event}</event>`);
export interface AskShells { ids: string[]; session?: string }
export const shells = (...ids: string[]): AskShells => ({ ids });
const long = ended('half');
/** What 0.74.0 answers to them is no longer compared: `newer/record.ts` has them. */
export const shellWalks: (Step | AskShells)[][] = [
  [shells('a'), put(SHELL_FILE, 0, ended('a')), shells('a'), shells('a')],
  [put(SHELL_FILE, 0, ''), shells('a'), ['append', SHELL_FILE, ended('a') + ended('b') + ended('a'), 1], shells('b', 'a'), ['append', SHELL_FILE, ended('b'), 2], shells('a'), shells('b')],
  [put(SHELL_FILE, 0, long.slice(0, 80)), shells('half'), ['append', SHELL_FILE, long.slice(80, 120), 1], shells('half'), ['append', SHELL_FILE, long.slice(120) + ended('next').slice(0, 60), 2], shells('half', 'next'), ['append', SHELL_FILE, ended('next').slice(60), 3], shells('half', 'next')],
  [put(SHELL_FILE, 0, ended('a') + ended('b')), shells('a'), put(SHELL_FILE, 1, ended('c')), shells('c'), ['append', SHELL_FILE, ended('c'), 2], shells('c')],
  [put(SHELL_FILE, 0, ended('a')), shells('b'), ['remove', SHELL_FILE], shells('a'), put(SHELL_FILE, 1, ended('a')), shells('a')],
  ...['failed', 'killed', 'cancelled', 'aborted', 'stopped', 'running', 'Completed', '', 'completed '].map((status) => [put(SHELL_FILE, 0, ended('a', status)), shells('a')]),
  [put(SHELL_FILE, 0, monitor('live', '[metro] Waiting') + ended('shell')), shells('live', 'shell')],
  ...['[Monitor timed out. Again?]', '[Monitor expired after 15m]', ' \n[Monitor expired after 15m]', 'x [Monitor expired', '[Monitor went on]', '[monitor expired]'].map((event) => [put(SHELL_FILE, 0, monitor('m', event)), shells('m')]),
  [put(SHELL_FILE, 0, notice('<task-id>q</task-id><summary>"[Monitor expired after 3m]"</summary><event>[rig] boots</event>')), shells('q')],
  // One block without an end, and one that names several commands.
  [put(SHELL_FILE, 0, '<task-notification><task-id>open</task-id><task-notification><task-id>a</task-id><status>completed</status>\n<task-id>b</task-id></task-notification><task-id>c</task-id><status>failed</status>\n'), shells('open', 'a', 'b', 'c')],
  [put(SHELL_FILE, 0, '<task-notification><status>failed</status><task-id>last</task-id>\n<task-id>other</task-id>\n<task-id>no word</task-id><task-id></task-id>'), shells('last', 'other', 'no word', '')],
  [put(SHELL_FILE, 0, ended('a')), shells(), { ids: ['a'], session: `x/../${SESSION}` }, { ids: ['a'], session: '' }, { ids: ['a'], session: 'x'.repeat(65) }, shells('a')],
];
export const drain = (steps: (Step | AskShells)[]) => {
  clearClaudeTranscriptLocatorCacheForTests();
  resetBackgroundShellTranscriptCursorsForTests();
  const answers: string[][] = [];
  for (const step of steps) {
    if (Array.isArray(step)) apply(step);
    else answers.push(reportTerminatedBackgroundShells({ cwd: '/work', agentSessionId: step.session ?? SESSION, shellIds: step.ids }));
  }
  return answers;
};

const outputs: [Step[], string, string][] = [
  [[put('/tmp/claude/-home-dev-my-app/s-1/tasks/b1.output'), put('/tmp/claude/-home-dev-my-app/s-2/tasks/b2.output')], '/home/dev/my.app', 'b2'],
  [[put('/tmp/claude/-w/s-1/tasks/b1.output', 3), put('/tmp/claude/-w/s-2/tasks/b1.output', 9), put('/tmp/claude/-w/s-3/tasks/b1.output', 9), put('/tmp/claude/-w/s-4/tasks/b1.output', 1)], '/w', 'b1'],
  [[put('/tmp/claude/-w/s-1/tasks/b1.output/inside', 3)], '/w', 'b1'], [[], '/w', 'b1'],
  ...['', '../b1', 'b 1', 'b'.repeat(65)].map((id): [Step[], string, string] => [[put('/tmp/claude/-w/s-1/tasks/b1.output')], '/w', id]),
];

// Sessions in the background.
const WORK = `${ROOT}/-work`;
const [MOVED, ORIGINAL, OTHER, SECOND] = ['8c4cb30b-352c-4d33-ba24-3c53324bfd49', '6e21471d-887a-42d3-97d3-fcfedac9dd51', '0005843e-b5d5-4bc9-8a45-38ae97f6cdc2', 'a46702f2-f4fa-4fb4-9a74-2f6226497882'];
const [CAPTURED_MOVED, CAPTURED_FORK, CAPTURED_LEFT] = ['206fcc54-ddb8-497b-9d57-a0f6defcced9', '58bd8a86-0d47-4861-8449-63202d8e6a43', '657761ac-b3a8-45aa-a679-2a2e427de508'];
const title = line({ type: 'ai-title', aiTitle: 'Background' }) + line({ type: 'agent-name', agentName: 'Background' });
const turn = line({ type: 'user', message: { role: 'user', content: 'Say ok.' } }) + line({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text: 'ok' }] } });
const into = (id: unknown) => line({ type: 'continued-in', continuedInSessionId: id });
const cost = line({ type: 'cost-state', totalCostUSD: 0.03 });
const conversations = (texts: Record<string, string>): Step[] => Object.entries(texts).map(([id, text], index) => ['put', `${WORK}/${id}.jsonl`, text, index]);
const forks = Array.from({ length: 6 }, (_, index) => `fork-${index}-0000-4000-8000-000000000000`);
const fillers = (count: number) => Object.fromEntries(Array.from({ length: count }, (_, index) => [`filler-${index}`, turn]));
const backgroundCases: [Step[], string[]][] = [
  [conversations({ [MOVED]: title, [ORIGINAL]: turn + cost + into(MOVED), [OTHER]: turn }), [MOVED, ORIGINAL, OTHER, 'no-such']],
  [conversations({ [ORIGINAL]: turn + into(MOVED) }), [MOVED, ORIGINAL]],
  [conversations({ [MOVED]: title + turn, [ORIGINAL]: turn + into(MOVED) + cost }), [MOVED, ORIGINAL]],
  // A head that is full counts as a turn, and one byte less does not.
  [conversations({ [MOVED]: `{"a":"${'x'.repeat(65_536 - 6)}`, [ORIGINAL]: into(MOVED) }), [MOVED]],
  [conversations({ [MOVED]: `{"a":"${'x'.repeat(65_536 - 7)}`, [ORIGINAL]: into(MOVED) }), [MOVED]],
  [conversations({ [MOVED]: title + turn + into(SECOND), [ORIGINAL]: turn + into(MOVED), [SECOND]: title }), [ORIGINAL, MOVED, SECOND]],
  [conversations({ [MOVED]: title + into(SECOND), [ORIGINAL]: turn + into(MOVED), [SECOND]: title + into(MOVED) }), [ORIGINAL, MOVED, SECOND]],
  [conversations(Object.fromEntries(forks.map((id, index) => [id, title + (index < 5 ? into(forks[index + 1]) : '')]))), [...forks]],
  [conversations({ [ORIGINAL]: turn + line({ type: 'user', message: { content: 'x'.repeat(20_000) } }) + into(MOVED) + cost }), [ORIGINAL]],
  [conversations({ [ORIGINAL]: turn + into(MOVED) + line({ a: 'x'.repeat(17_000) }) }), [ORIGINAL, MOVED]],
  [conversations({ [ORIGINAL]: turn + into(MOVED) + turn, [MOVED]: title }), [ORIGINAL, MOVED]],
  [conversations({ [ORIGINAL]: turn + into('--dangerously-skip-permissions') }), [ORIGINAL]], [conversations({ [ORIGINAL]: turn + into(MOVED) + into(7) }), [ORIGINAL, MOVED]],
  [conversations({ [SECOND]: turn + into(MOVED), [ORIGINAL]: turn + into(MOVED), [MOVED]: title }), [MOVED]],
  // The fiftieth of the others is asked. The next one is not.
  [conversations({ [ORIGINAL]: turn + into(MOVED), ...fillers(49), [MOVED]: title }), [MOVED]], [conversations({ [ORIGINAL]: turn + into(MOVED), ...fillers(50), [MOVED]: title }), [MOVED]],
  [conversations({ [ORIGINAL]: turn + into(MOVED), ...fillers(50) }), [MOVED]],
  [conversations({ [CAPTURED_MOVED]: turn + movedTail, [CAPTURED_FORK]: forkHead }), [CAPTURED_MOVED, CAPTURED_FORK]], [conversations({ [CAPTURED_MOVED]: turn + movedTail }), [CAPTURED_FORK]],
  [conversations({ [CAPTURED_LEFT]: turn + movedTailAfter }), [CAPTURED_LEFT]],
];
const background = async (steps: Step[], ids: string[]) => {
  steps.forEach(apply);
  const answers = [];
  for (const agentSessionId of ids) {
    clearClaudeTranscriptLocatorCacheForTests();
    const moves = await Promise.all([MOVED, SECOND, CAPTURED_FORK].map((toAgentSessionId) => claudeConfirmsBackgroundMove({ cwd: '/work', fromAgentSessionId: agentSessionId, toAgentSessionId })));
    answers.push([await claudeBackgroundSessionOf({ agentSessionId, cwd: '/work' }), await resolveClaudeResumableSessionId({ agentSessionId, cwd: '/work' }), moves]);
  }
  return answers;
};

// What a resume on another account needs.
const [DEFAULT, SECOND_HOME, THIRD_HOME, BUILTIN] = ['/config', '/accounts/2', '/accounts/3', '/home/dev/.claude'];
const withSlug = (slug: unknown) => line({ type: 'user', slug }) + line({ type: 'assistant', slug });
const conversation = (home: string, text = withSlug('calm-river'), folder = '-project', id = SESSION): Step => ['put', `${home}/projects/${folder}/${id}.jsonl`, text, 0];
const plan = (home: string, seconds: number, text: string, name = 'calm-river.md'): Step => ['put', `${home}/plans/${name}`, text, seconds];
const homes = [DEFAULT, SECOND_HOME, THIRD_HOME];
const carries: [Step[], { to: string; homes?: string[]; id?: string; defaultHome?: string }][] = [
  [[conversation(DEFAULT), plan(DEFAULT, 1, 'older'), plan(THIRD_HOME, 2, 'newer'), plan(THIRD_HOME, 2, 'agent', 'calm-river-agent-a1.md'), plan(THIRD_HOME, 2, 'not this', 'other.md')], { to: SECOND_HOME }],
  [[conversation(DEFAULT), plan(DEFAULT, 2, 'from home'), plan(SECOND_HOME, 1, 'stale')], { to: SECOND_HOME }], [[conversation(DEFAULT), plan(DEFAULT, 2, 'from home'), plan(SECOND_HOME, 2, 'same time')], { to: SECOND_HOME }],
  [[conversation(DEFAULT), plan(DEFAULT, 2, 'older'), plan(SECOND_HOME, 3, 'newest')], { to: SECOND_HOME }], [[conversation(DEFAULT), plan(DEFAULT, 4, 'first'), plan(THIRD_HOME, 4, 'as new')], { to: SECOND_HOME }],
  [[conversation(DEFAULT), plan(THIRD_HOME, 2, 'from account')], { to: DEFAULT }], [[conversation(DEFAULT), plan(THIRD_HOME, 5, 'newer'), plan(DEFAULT, 2, 'kept')], { to: DEFAULT }],
  [[conversation(DEFAULT), plan(DEFAULT, 1, 'one login')], { to: DEFAULT, homes: [DEFAULT, `${DEFAULT}/`] }], [[plan(THIRD_HOME, 1, 'x')], { to: SECOND_HOME }], [[conversation(DEFAULT, '{"type":"user"}\n'), plan(THIRD_HOME, 1, 'x')], { to: SECOND_HOME }],
  [[conversation(DEFAULT), plan(DEFAULT, 1, 'plan'), ...['calm-river-2.md', 'calm-rivers.md', 'calm-river-agent-a1.txt', 'calm-river-agent-.md', 'calm-river-agent.md', 'calm-river-agent-md'].map((name) => plan(THIRD_HOME, 2, name, name)), ['put', `${THIRD_HOME}/plans/calm-river.md/inside`, 'x', 3]], { to: SECOND_HOME }],
  [[conversation(DEFAULT, undefined, '-another'), plan(THIRD_HOME, 2, 'plan')], { to: SECOND_HOME }], [[['put', `${DEFAULT}/projects/escape.jsonl`, withSlug('calm-river'), 0], plan(THIRD_HOME, 2, 'plan')], { to: SECOND_HOME, id: '../escape' }],
  // From the home Claude does not read any more.
  [[conversation(BUILTIN, undefined, '-before'), ['put', `${BUILTIN}/projects/-before/${SESSION}/subagents/agent-1.jsonl`, 'agent', 0], ['put', `${BUILTIN}/projects/-before/${SESSION}/tool-results/a.txt`, 'new', 0], ['put', `${DEFAULT}/projects/-before/${SESSION}/tool-results/a.txt`, 'kept', 0], plan(DEFAULT, 3, 'plan')], { to: SECOND_HOME }],
  [[conversation(BUILTIN, 'older'), conversation(DEFAULT, 'kept', '-another')], { to: SECOND_HOME }], [[conversation(BUILTIN), conversation(BUILTIN, 'x', '-project', 'c-2')], { to: DEFAULT }], [[conversation(BUILTIN)], { to: SECOND_HOME, defaultHome: BUILTIN }],
  [[['put', `${BUILTIN}/escape.jsonl`, 'x', 0]], { to: SECOND_HOME, id: '../../escape' }],
];
const slugTexts = [
  slugTranscript, null, '', line({ slug: 'first-name' }) + line({ slug: 'second-name' }), line({ slug: 'cut-off' }).trimEnd(), line({ slug: 'good' }) + '{"slug":"half', line({ slug: 'good' }) + line({ slug: '../../escape' }), line({ slug: 'good' }) + line({ slug: 7 }) + line({ input: { slug: 'nested' } }) + '["slug"]\n"slug"\n',
  ...['', '-a', 'a_b', 'A-1', 'é', 'a\n'].map((slug) => line({ slug })),
];

const homeTexts = [undefined, '', '  ', '/config', ' /config/../other \n', '/home/dev/.claude', '/home/dev/.claude/', 'relative'];
const claudeHomes = (value: string | null, place: CliPlace | null) => {
  if (value === null) delete process.env.CLAUDE_CONFIG_DIR;
  else process.env.CLAUDE_CONFIG_DIR = value;
  try {
    const home = claudeHomeDir();
    return [home, isDefaultClaudeHome(home), claudeStatePathForHome(home), claudeJsonPath(), claudeJsonPath(place), claudeJsonLockPath(place)];
  } finally {
    delete process.env.CLAUDE_CONFIG_DIR;
  }
};
const inFiles = (files: Files) => files;

export default {
  'locate-linux': { platform: 'linux', now: NOW, files: () => ({}), call: onDisk(walkAll), inputs: linuxWalks.map((walk): [Walk, null] => [walk, null]) },
  'locate-win32': { platform: 'win32', now: NOW, files: () => ({}), call: onDisk(walkAll), inputs: windowsWalks.map((walk): [Walk, CliPlace] => [walk, wsl]) },
  'resume-folder-names-linux': { platform: 'linux', files: () => ({}), call: onDisk((cwd: string) => claudeResumeFolderNames(cwd, null)), inputs: each(['/home/dev/my.app', '/', '/a/b/']) },
  'resume-folder-names-win32': { platform: 'win32', files: () => ({}), call: onDisk((cwd: string, place: CliPlace | null) => claudeResumeFolderNames(cwd, place)), inputs: [['C:\\work\\a', null], ['C:\\work\\a', wsl], ['\\\\wsl.localhost\\Ubuntu\\home\\dev\\a', wsl]] as [string, CliPlace | null][] },
  'physical-path': { platform: 'linux', files: () => ({ '/a/b/c': 'x' }), call: onDisk((path: string) => physicalPath(path)), inputs: each(['/a/b', '/a/b/gone/more', '/gone', '/', 'a/b']) },
  'repository-root-linux': { platform: 'linux', files: inFiles, call: onDisk((_files: Files, directory: string, never: string[]) => claudeRepositoryRoot(directory, never)), inputs: roots },
  'repository-root-win32': { platform: 'win32', files: inFiles, call: onDisk((_files: Files, directory: string, never: string[]) => claudeRepositoryRoot(directory, never)), inputs: windowsRoots },
  'memory-project-folder': { platform: 'linux', files: inFiles, call: onDisk((_files: Files, cwd: string) => claudeMemoryProjectFolder(cwd)), inputs: memoryCases },
  'account-memory-folder': {
    platform: 'linux',
    files: (settings: string | null): Files => (settings === null ? {} : { '/accounts/2/settings.json': settings }),
    call: onDisk((_settings: string | null, accountFolder: string | null, cwd: string, baseSettings: Record<string, unknown>) => accountAutoMemoryDirectory({ accountFolder, defaultHome: '/config', cwd, baseSettings })),
    inputs: [
      ...settingsTexts.map((text) => [text, '/accounts/2', '/home/dev/my.app', {}]), [null, null, '/a', {}], [null, '', '/a', {}], [null, '/accounts/2', '/a', { autoMemoryDirectory: '~/x' }], [null, '/accounts/2', '/a', { autoMemoryDirectory: null }],
    ] as [string | null, string | null, string, Record<string, unknown>][],
  },
  'transcript-in-home': {
    platform: 'linux', files: inFiles, call: onDisk((_files: Files, cwd: string) => findTranscriptInHome('/config', cwd, 'c-1')),
    inputs: [
      [{ '/config/projects/-a/c-1.jsonl': 'x', '/config/projects/-b/c-1.jsonl': 'x' }, '/b'], [{ '/config/projects/-a/c-1.jsonl': 'x', '/config/projects/-b/c-1.jsonl': 'x' }, '/c'],
      [{ '/config/projects/-a/c-1.jsonl/x': 'x', '/config/projects/-b/c-2.jsonl': 'x' }, '/a'], [{}, '/a'],
    ] as [Files, string][],
  },
  'tasks-cwd-slug': { call: claudeTasksCwdSlug, inputs: each(['C:\\Users\\dev\\my.app', '/home/dev/my_app x', '', 'a:b/c\\d.e']) },
  'task-output-linux': { platform: 'linux', files: () => ({}), call: onDisk((steps: Step[], cwd: string, id: string) => { steps.forEach(apply); return resolveBackgroundTaskOutputFile({ cwd, shellId: id }); }), inputs: outputs },
  'task-output-win32': {
    platform: 'win32', files: () => ({}),
    call: onDisk((steps: Step[], cwd: string, id: string, target: StoredCliTarget | null) => { steps.forEach(apply); return resolveBackgroundTaskOutputFile({ cwd, shellId: id, cliTarget: target }); }),
    inputs: [
      [[put('C:/Temp/claude/C--work-my-app/s-1/tasks/b1.output')], 'C:\\work\\my.app', 'b1', null], [[put('//wsl.localhost/Ubuntu/tmp/claude/-home-dev-app/s-1/tasks/b1.output')], '\\\\wsl.localhost\\Ubuntu\\home\\dev\\app', 'b1', storedWsl],
    ] as [Step[], string, string, StoredCliTarget | null][],
  },
  'records-hold-a-message': { call: recordsHoldAMessage, inputs: each(['', title, turn, title + turn.slice(0, 20), '{"type":"assistant"}', '[]\n{"type":"user"}\n']) },
  'background-moves': { platform: 'linux', now: NOW, files: () => ({}), call: onDisk(background), inputs: backgroundCases },
  'transcript-slug': { platform: 'linux', files: (text: string | null): Files => (text === null ? {} : { '/t.jsonl': text }), call: onDisk((_text: string | null) => readTranscriptSlug('/t.jsonl')), inputs: each(slugTexts) },
  'carry-conversation': {
    platform: 'linux', files: () => ({}),
    call: onDisk(async (steps: Step[], input: { to: string; homes?: string[]; id?: string; defaultHome?: string }) => {
      steps.forEach(apply);
      await carryClaudeConversation({ agentSessionId: input.id ?? SESSION, cwd: '/project', defaultHome: input.defaultHome ?? DEFAULT, toHome: input.to, homes: input.homes ?? homes });
      return timesOfChange();
    }),
    inputs: carries,
  },
  'claude-homes-linux': { platform: 'linux', files: () => ({}), call: onDisk(claudeHomes), inputs: homeTexts.filter((text) => text !== 'relative').map((text): [string | null, null] => [text ?? null, null]) },
  'claude-homes-win32': { platform: 'win32', files: () => ({}), call: onDisk(claudeHomes), inputs: [null, 'c:\\users\\DEV\\.claude', 'D:\\config', 'D:/config'].map((text): [string | null, CliPlace] => [text, wsl]) },
};
