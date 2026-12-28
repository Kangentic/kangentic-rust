import { buildDraftPrompt, cleanDraft } from '../../../../src/main/git-actions/draft-prompt';
import { classifyGitRun, failureLine } from '../../../../src/main/git-actions/failure';
import { cutText } from '../../../../src/main/git-actions/prompt-text';
import { outputTail, type CapturedGitRun } from '../../../../src/main/git-actions/run-git-captured';
import type { GitActionStep, GitDraftKind } from '../../../../src/shared/git/git-work-state';

const EMOJI = '\u{1F600}';

/** A text and how often it repeats, so that a long one does not fill the recording. */
type Repeated = [string, number];
interface ShortInput {
  kind: GitDraftKind;
  diff: Repeated;
  recentSubjects: string[];
  commits: Repeated;
  taskTitle: string | null;
  taskDescription: Repeated | null;
}

const repeat = ([text, times]: Repeated) => text.repeat(times);

function draftPrompt(input: ShortInput) {
  return buildDraftPrompt({
    ...input,
    diff: repeat(input.diff),
    commits: repeat(input.commits),
    taskDescription: input.taskDescription && repeat(input.taskDescription),
  });
}

const BARE: ShortInput = { kind: 'commit-message', diff: ['+a\n', 1], recentSubjects: [], commits: ['', 1], taskTitle: null, taskDescription: null };

const failed = (stderr: string, stdout = ''): CapturedGitRun => ({ exitCode: 1, stdout, stderr, unfinished: null });
const HOST_ERROR = "fatal: unable to access 'https://example.com/r.git/': Could not resolve host: example.com";

const RUNS: CapturedGitRun[] = [
  { exitCode: null, stdout: '', stderr: '', unfinished: 'timeout' },
  { exitCode: null, stdout: '', stderr: '', unfinished: 'unavailable' },
  { exitCode: null, stdout: '', stderr: 'ssh: gone', unfinished: 'unavailable' },
  failed(''), failed('', 'nothing to commit, working tree clean'), failed('', 'no changes added to commit (use "git add")'),
  failed('nothing to commit'), failed('', 'Nothing Added To Commit but untracked files present'),
  failed('Author identity unknown\n*** Please tell me who you are.'), failed("fatal: Unable to create '/r/.git/index.lock': File exists."),
  failed('fatal: empty ident name (for <>) not allowed'), failed('Another git process seems to be running in this repository'),
  failed('Could not resolve host: registry.example.com'), failed("fatal: Authentication failed for 'https://example.com/r.git/'"),
  failed('remote: Permission to example/r.git denied to dev.\nfatal: unable to access'), failed(HOST_ERROR),
  failed('git@example.com: Permission denied (publickey).\r\nfatal: Could not read from remote repository.\r\n'),
  failed('error: The requested URL returned error: 403'), failed('error: RPC failed; HTTP 404'), failed('ssh: connect: Connection timed out'),
  failed("fatal: 'origin' does not appear to be a git repository"), failed('fatal: No configured push destination.'), failed('remote: Repository not found.'),
  failed('! [rejected] HEAD -> topic (non-fast-forward)\nerror: failed to push some refs'),
  failed('remote: error: GH006: Protected branch update failed\n! [remote rejected] (protected branch hook declined)'),
  failed("fatal: unable to access 'https://github.com/pre-commit/pre-commit.git/': Could not resolve host: github.com"),
  failed(`remote: pre-receive hook declined\n${HOST_ERROR}`), failed(`husky - pre-push script failed\n${HOST_ERROR}`),
  failed('git@example.com:lefthook/x.git\nNetwork is unreachable'), failed('\u001b[31merror: \u001b[1mlint failed\u001b[0m\n', 'more'),
  failed('one\n\u00a0two\n', ' three \n\n'), failed('ERROR:   Fatal: twice'), failed('error:'), failed(`fatal: ${'x'.repeat(299)}${EMOJI}y`), failed(`fatal: ${'x'.repeat(298)}${EMOJI}y`),
  failed('caf\u00e9 \u2028 fatal: inside'),
];

const TEXTS = ['', 'abc', 'caf\u00e9', `a${EMOJI}b`, `${EMOJI}${EMOJI}`];
const STEPS: GitActionStep[] = ['commit', 'push'];

export default {
  'cut-text': {
    call: (text: string, max: number, keep: 'head' | 'tail' | null) => (keep ? cutText(text, max, keep) : cutText(text, max)),
    inputs: TEXTS.flatMap((text) => [0, 1, 2, 3, 4].flatMap((max) => ([null, 'head', 'tail'] as const).map((keep) => [text, max, keep]))),
  },
  'build-draft-prompt': {
    call: draftPrompt,
    inputs: [
      [BARE],
      [{ ...BARE, kind: 'pull-request-description', commits: ['feat: one\n', 2], taskTitle: 'A title', taskDescription: ['Why', 1] }],
      [{ ...BARE, taskTitle: '', taskDescription: ['', 1], recentSubjects: ['fix: b', 'feat: a'], diff: ['', 1] }],
      [{ ...BARE, taskDescription: [EMOJI, 2_001] }],
      [{ ...BARE, taskDescription: [`${EMOJI}a`, 1_400], commits: [`${EMOJI}a`, 2_700] }],
      [{ ...BARE, diff: ['+line\n', 7_000] }],
      [{ ...BARE, diff: [EMOJI, 20_000] }],
      [{ ...BARE, diff: [`${EMOJI}a`, 14_000], recentSubjects: ['x'] }],
      [{ ...BARE, recentSubjects: ['s'.repeat(39_900)], diff: ['d', 1] }],
    ],
  },
  'clean-draft': {
    call: cleanDraft,
    inputs: [
      '', '  ', 'fix: a', '\n fix: a \n', '```\nfix: a\n```', '```text\nfix: a\n\nbody\n```\n', '```\r\nfix: a\r\n```', '```js\n```', '```\n```\n```', '```fix: a```', '``````',
      '"fix: a"', "'fix: a'", '`fix: a`', '" fix: a "', '"', '""', '"a" and "b"', '"it\'s"', '"fix: a\'', '```\n"fix: a"\n```', '`"fix: a"`', '```\nfix: a', 'see\n```\nx\n```', '\u201cfix: a\u201d', '\ufefffix: a\ufeff',
    ].map((reply) => [reply]),
  },
  'classify-git-run': {
    call: (step: GitActionStep, run: CapturedGitRun) => ({ failure: classifyGitRun(step, run, 'output'), line: failureLine(run) }),
    inputs: STEPS.flatMap((step) => RUNS.map((run) => [step, run])),
  },
  'output-tail': {
    call: outputTail,
    inputs: [failed(''), failed(' err \n', '\nout '), failed('', 'out'), failed('\u001b[31merror: \u001b[1mlint failed\u001b[0m\n'), failed(`a${EMOJI}b`, `c${EMOJI}`)]
      .flatMap((run) => [0, 1, 2, 3, 5, 1_000].map((max) => [run, max])),
  },
};
