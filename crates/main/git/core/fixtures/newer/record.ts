// What the desktop app answers since it changed after 0.74.0. Recorded from a clone of its repo.
import { GitCommandError, gitFailureCause, gitFailureText, gitStderrKind, isXcodeLicenseRefusal } from '../../../../../../src/main/git/git-command-error';
import { isKangenticWorktreeFolder } from '../../../../../../src/main/git/task-worktree-folder';
import { worktreeFailureCause } from '../../../../../../src/main/git/worktree-errors';
import { buildChain, CHAINS, REFUSALS, type Link } from '../recordings/errors';

const OURS = ['7', '1552', '007', '7-1a2b3c4d', '7-12345678', 'fix-login-1a2b3c4d', 'task-aaaa1111', 'Feature-Login-aaaa1111', '-aaaa1111', '20261230-aaaa1111'];
const SOMEBODYS = [
  '', 'spike', 'fix-login', '1552-review', 'spike-20261230', 'fix_login-aaaa1111', 'fix.login-aaaa1111', 'aaaa1111', '-aaaa1111x', '7-', '7-1A2B3C4D', '7-1a2b3c4',
  '7-1a2b3c4d5', '7-1a2b3c4g', '-12345678', ' 7', '7\n', '\u0663', '\uff17', 'caf\u00e9-aaaa1111', 'fix login-aaaa1111', 'spare_0a1b2c3d', 'fix-login-AAAA1111', 'fix-aaaa1111\n',
];

const LICENSE = "You have not agreed to the Xcode license agreements. Please run 'sudo xcodebuild -license' from within a Terminal window to review and agree to the Xcode and Apple SDKs license.\n";
const LICENSE_OF_OTHERS = 'Agreeing to the Xcode/iOS license requires admin privileges, please run "sudo xcodebuild -license" and then retry this command.\n';
const ID = '0123456789abcdef0123456789abcdef01234567';
const TEXTS = [
  ...REFUSALS,
  LICENSE, LICENSE_OF_OTHERS, `note\r\n${LICENSE}`, `hint: ${LICENSE}`, 'You have not agreed to the Xcode licenses', 'xcode-select: something else\n',
  `error: inflate: data stream error\nfatal: loose object ${ID} (stored in .git/objects/01/23) is corrupt\n`, 'fatal: loose object XYZ (stored in a) is corrupt\n',
  `fatal: unable to read ${ID}\n`, `fatal: unable to read tree (${ID})\n`, `fatal: unable to read tree ${ID}\n`, `fatal: unable to read ${ID.slice(1)}\n`, `fatal: unable to read ${ID}${'a'.repeat(24)}\n`, `fatal: unable to read ${ID}${'a'.repeat(25)}\n`,
  `error: object file .git/objects/01/23 is empty\nfatal: bad object HEAD\n`, 'error: bad tree object HEAD\n', 'error: bad tree objects\n',
  'fatal: main...HEAD: no merge base\n', 'fatal: main...HEAD: no merge base at all\n', "fatal: unexpected line in .git/packed-refs: garbage line\n", 'fatal: unexpected line in a: packed-refs\n',
  'fatal: bad config line 10 in file .git/config\n', 'fatal: bad config line x in file .git/config\n', 'error: bad config line 10 in file .git/config\n',
  "fatal: '/repo/wt' is a missing but locked worktree;\nuse 'add -f -f' to override, or 'unlock' and 'prune' or 'remove' to clear\n",
  '\r\n \n', '\u00a0\ufeff', "Preparing worktree (new branch 'a')\r\nfatal: refusing to merge unrelated histories\r\n", 'error: a\nfatal: a\n', 'error: a\n', 'hint: fatal: a\n', 'fatal:a\n', 'hint: error: a',
];
const command = (message: string): Link => ({ kind: 'command', stdout: 'FILE TEXT\n', message });
const plain = (message: string): Link => ({ kind: 'plain', message });
const SHOWN: Link[][] = [
  ...CHAINS,
  ...[LICENSE, LICENSE_OF_OTHERS, `hint: ${LICENSE}`, 'xcode-select: something else\n', ' \n', ''].flatMap((text) => [[command(text)], [plain('Worktree setup failed'), command(text)], [plain('a'), plain('b'), command(text)]]),
  [command('fatal: x\n'), command(LICENSE)],
  // A run with a time limit has the words in its message, and nothing else.
  ...[
    `git branch -D a exited with code 69: ${LICENSE}`, `git branch -D a exited with code 69: ${LICENSE_OF_OTHERS}`, 'git branch -D a exited with code 69: xcode-select: something else', `git branch -D a exited with code 69: note\n${LICENSE}`,
    `git branch -D a exited with code x: ${LICENSE}`, `git branch\n-D a exited with code 69: ${LICENSE}`, `npm a exited with code 69: ${LICENSE}`, `note\ngit a exited with code 69: ${LICENSE}`, `git a exited with code 1: git b exited with code 69: ${LICENSE}`, LICENSE,
  ].map((message) => [plain(message)]),
  [plain('a'), plain(`git branch -D a exited with code 69: ${LICENSE}`)],
];

export default {
  'git-texts': {
    call: (text: string) => {
      const error = new GitCommandError({ stdout: 'fatal: of the output\n', stderr: text, exitCode: 128 });
      return { cause: gitFailureCause(text), kind: gitStderrKind(text), kindOfError: error.stderrKind, worktreeCause: worktreeFailureCause(error) };
    },
    inputs: TEXTS.map((text) => [text]),
  },
  'shown-failures': {
    call: (links: Link[]) => {
      const error = buildChain(links);
      return { text: gitFailureText(error), isLicense: isXcodeLicenseRefusal(error) };
    },
    inputs: SHOWN.map((links) => [links]),
  },
  'is-kangentic-worktree-folder': { call: isKangenticWorktreeFolder, inputs: [...OURS, ...SOMEBODYS].map((name) => [name]) },
};
