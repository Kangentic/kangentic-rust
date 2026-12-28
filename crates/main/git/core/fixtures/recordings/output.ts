import { parseDiffStatSummary, parseStatusSummary } from '../../../../../../src/main/git/git-client';
import { gitBinaryKindOf } from '../../../../../../src/main/git/git-detector';
import { parseObjectHeader } from '../../../../../../src/main/git/git-object-reader';
import { isVersionAtLeast, parseGitVersion } from '../../../../../../src/main/git/git-version';

const STATS = [
  '',
  ' src/a.ts        | 3 ++-\n docs/{old => new}.md | 0\n assets/logo.png | Bin 10 -> 12 bytes\n 3 files changed, 2 insertions(+), 1 deletion(-)\n',
  ' a.txt | 1 +\r\n 1 file changed, 1 insertion(+)\r\n',
  ' a.txt | 2 --\n 1 file changed, 2 deletions(-)\n',
  ' 1 file changed, 0 insertions(+), 0 deletions(-)\n',
  ' 12 files changed\n',
  ' "docs/\\344\\270\\255.md" | 4 +-\n',
  ' "assets/\\344\\270\\255.png" | Bin 10 -> 12 bytes\n',
  ' "docs/a\\"b.txt" => "docs/c\\td.txt" | 0\n',
  ' a | b.txt | 7 +++++--\n',
  ' é😀.txt | 1204 ++++----\n',
  ' a.bin | Bin 0 -> 1.5 bytes\n',
  ' a.bin | Bin .5 -> 7 bytes\n',
  ' a.bin | Bin\n',
  ' a.txt | Unmerged\n',
  'a.txt|3 ++\n',
  ' a.txt |\u00a03 +\n',
  ' a.txt | 3 +-+ \n',
  'warning: 3 files changed, 5 insertions(+), 6 deletions(-), more\n',
  ' 2 files changed, 9 insertions(+), 8 deletions(-)\n 1 file changed, 7 deletions(-)\n',
  ' a.txt | 1 +\n\n b.txt | 1 -',
];

const STATUSES = [
  [],
  ['## main...origin/main', 'R  new.txt', 'old.txt', ' M edited.txt', '?? fresh.txt', ''],
  ['## main', 'M  staged.txt', 'MM both.txt', 'AM a.txt', 'UU conflict.txt', 'D  gone.txt', ' D removed.txt', '!! ignored.txt', ''],
  ['R  folder new/a b.txt', 'folder old/a b.txt', '?? é😀.txt', ''],
  [' R moved.txt', 'from.txt', ''],
  ['RM new.txt', 'old.txt', '?? x', ''],
  ['R  new.txt'],
  ['R  new\nline.txt', 'old.txt', ''],
  ['?? ends in space ', '??  starts with space', ''],
  ['C  copy.txt', 'original.txt', ''],
  ['x', 'xy', 'xyz', 'x y', 'xy z', 'é a', ''],
  ['?? a\nb', '\ufeff?? c', ''],
  ['😀 b.txt', '??😀 b.txt', ''],
].map((entries) => entries.join('\0'));

const ID = 'a1b2c3d4e5'.repeat(4);
const HEADERS = [
  `${ID} blob 5`, `${ID} tree 40`, `${ID} blob 0`, `${ID} blob 007`, `${'0'.repeat(64)} commit 12`, `${ID.toUpperCase()} blob 5`,
  `${ID} blob`, `${ID} blob 5 `, `${ID} blob -5`, `${ID}a blob 5`, `${ID} blob 9007199254740991`, `${ID} blob 9007199254740992`,
  `${ID} blob 99999999999999999999999`, 'HEAD:a.png missing', 'HEAD:a b.png missing', 'abc ambiguous', 'missing', ' missing', '',
  `${ID} blob 5\r`,
];

const GITS = [
  null, '', '/usr/bin/git', 'C:\\Program Files\\Git\\cmd\\git.exe', 'C:\\Program Files\\Git\\cmd\\GIT.EXE', 'C:\\tools\\git.com',
  'C:\\Users\\dev\\scoop\\shims\\git.cmd', 'C:\\tools\\git.bat', 'C:\\tools\\git.ps1', '/opt/git.d/git', 'C:\\tools.x\\git', '/opt/git.sh',
];

export const recordings = {
  'diff-stat-summary': { call: parseDiffStatSummary, inputs: STATS.map((output) => [output]) },
  'status-summary': { call: parseStatusSummary, inputs: STATUSES.map((output) => [output]) },
  'object-header': { call: parseObjectHeader, inputs: HEADERS.map((line) => [line]) },
  'git-version': {
    call: parseGitVersion,
    inputs: [
      'git version 2.51.0.windows.2\n', 'git version 2.39.5 (Apple Git-154)\n', 'git version 2.43.0\n', '', 'git: command not found',
      'git version 2.43', 'v10.200.3000-rc1', '1.2.3.4.5.6',
    ].map((output) => [output]),
  },
  'version-at-least': {
    call: isVersionAtLeast,
    inputs: [
      ['2.25.0', '2.25.0'], ['2.25.1', '2.25.0'], ['2.26.0', '2.25.0'], ['3.0.0', '2.25.0'], ['2.25.0', '2.25.1'], ['2.24.0', '2.25.0'],
      ['1.99.99', '2.25.0'], ['3.0', '2.25.0'], ['2.25', '2.25.0'], ['2.25', '2.25.1'], ['2.100.0', '2.35.0'], ['', '0.0.1'], ['', '0'],
      ['2.x.9', '2.1.8'], ['2.x.7', '2.1.8'], ['2.1.8', ''],
    ] as Array<[string, string]>,
  },
  'git-binary-kind-win32': { call: (gitPath: string | null) => gitBinaryKindOf(gitPath), platform: 'win32' as const, inputs: GITS.map((git) => [git]) },
  'git-binary-kind-linux': { call: (gitPath: string | null) => gitBinaryKindOf(gitPath), platform: 'linux' as const, inputs: GITS.map((git) => [git]) },
};
