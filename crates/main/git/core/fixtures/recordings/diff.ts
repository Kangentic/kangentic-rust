import { DiffService } from '../../../../../../src/main/git/diff-service';
import { RemoteGitUnavailableError, setRemoteGitResolver, type RemoteGitRunner, type RemoteWorkingFile } from '../../../../../../src/main/git/remote-git';
import type { GitDiffFilesInput, GitDiffStatus, GitFileContentInput, GitFileImageInput } from '../../../../../../src/shared/types';

const NOW = '2026-01-01T00:00:00.000Z';
const NOW_MS = Date.parse(NOW);
const FOLDER = '/work/app';

type HostFile = { text?: string; bytes?: number[]; size?: number; mtimeMs: number };
type HostObject = { objectId: string; text?: string; bytes?: number[]; size?: number };
interface Host {
  /** What git prints for a command line. One that is not here fails with code 128. */
  git: Record<string, string>;
  /** Command lines the host cannot be asked. */
  down?: string[];
  files?: Record<string, HostFile>;
  objects?: Record<string, HostObject>;
  /** The lines of each untracked file, or -1 for one that is not text. */
  lines?: Record<string, number>;
  /** How many of the files it counts, when that is not all of them. */
  counted?: number;
}
type Step = ['files', Partial<GitDiffFilesInput>] | ['churn', string] | ['content', Partial<GitFileContentInput>] | ['image', Partial<GitFileImageInput>] | ['host', Host];

const bytesOf = (held: { text?: string; bytes?: number[] }): Buffer => (held.bytes ? Buffer.from(held.bytes) : Buffer.from(held.text ?? ''));

/** Bytes as base64, which is how the port writes them. */
const bytesAsText = (_key: string, value: { type?: string; data?: number[] } | null): unknown =>
  value?.type === 'Buffer' ? Buffer.from(value.data ?? []).toString('base64') : value;

async function playDiff(first: Host, steps: Step[]): Promise<Array<{ answer: unknown; asked: string[] }>> {
  let host = first;
  let asked: string[] = [];
  const answers: Array<{ answer: unknown; asked: string[] }> = [];
  const reach = (line: string): void => {
    asked.push(line);
    if (host.down?.includes(line)) throw new RemoteGitUnavailableError(`The host did not answer: ${line}`);
  };
  const runner = {
    run: async (args: readonly string[]) => {
      const line = args.join(' ');
      reach(line);
      const stdout = host.git[line];
      return stdout === undefined ? { code: 128, stdout: Buffer.from(''), stderr: 'fatal: no' } : { code: 0, stdout: Buffer.from(stdout), stderr: '' };
    },
    readObject: async (name: string, options: { knownObjectId?: string; maxBytes: number }) => {
      reach(`object ${name} ${options.knownObjectId ?? '-'} ${options.maxBytes}`);
      const held = host.objects?.[name];
      if (!held) return { kind: 'missing' as const };
      if (held.objectId === options.knownObjectId) return { kind: 'unchanged' as const, objectId: held.objectId };
      if (held.size !== undefined) return { kind: 'too-large' as const, objectId: held.objectId, size: held.size };
      return { kind: 'blob' as const, objectId: held.objectId, bytes: bytesOf(held) };
    },
    readWorkingFile: async (relativePath: string, maxBytes: number): Promise<RemoteWorkingFile> => {
      reach(`file ${relativePath} ${maxBytes}`);
      const held = host.files?.[relativePath];
      if (!held) return { kind: 'missing' };
      if (held.size !== undefined) return { kind: 'too-large', size: held.size, mtimeMs: held.mtimeMs };
      return { kind: 'bytes', bytes: bytesOf(held), mtimeMs: held.mtimeMs };
    },
    countUntracked: async (relativePaths: readonly string[]) => {
      reach(`count ${relativePaths.join(' ')}`);
      return relativePaths.slice(0, host.counted).map((path) => {
        const lines = host.lines?.[path] ?? 0;
        return { insertions: Math.max(0, lines), binary: lines < 0 };
      });
    },
    fingerprint: async () => '',
  } satisfies RemoteGitRunner;
  setRemoteGitResolver((directory) => (directory === FOLDER ? runner : null));
  try {
    const service = new DiffService(FOLDER);
    const file = { projectPath: FOLDER, baseBranch: 'main', filePath: 'a.ts', status: 'M' as GitDiffStatus };
    for (const step of steps) {
      if (step[0] === 'host') {
        host = step[1];
        continue;
      }
      asked = [];
      let answer: unknown;
      try {
        if (step[0] === 'files') answer = await service.getDiffFiles({ projectPath: FOLDER, baseBranch: 'main', ...step[1] });
        else if (step[0] === 'churn') answer = await service.getChurnSummary(step[1]);
        else if (step[0] === 'content') answer = await service.getFileContent({ ...file, ...step[1] });
        else answer = await service.getImageContent({ ...file, ...step[1] });
      } catch (error) {
        answer = { threw: error instanceof Error ? error.message : String(error) };
      }
      // The files are read at the same time, so the order of the questions is no part of the answer.
      answers.push({ answer: JSON.parse(JSON.stringify(answer, bytesAsText)), asked: asked.sort() });
    }
  } finally {
    setRemoteGitResolver(null);
  }
  return answers;
}

const DIFF = '-c core.quotepath=false diff';
const STATUS = 'status --porcelain -b -u --null';
const MERGE_BASE = 'merge-base origin/main HEAD';
const LOCAL_BASE = 'merge-base main HEAD';
const BRANCH = 'symbolic-ref -q --short HEAD';
const REFLOG = 'reflog show --format=%H %gs refs/heads/topic';
const HEAD_NAMES = 'rev-parse --verify --quiet HEAD';
const BASE = 'abc123';
const EMPTY_TREE = '4b825dc642cb6eb9a060e54bf8d69288fbee4904';
const A = 'a'.repeat(40);
const B = 'b'.repeat(40);

/** A branch diff whose `--stat` and `--name-status` say this, with these untracked files. */
const branchDiff = (stat: string, names: string, untracked: string[] = [], more: Partial<Host> = {}): Host => ({
  ...more,
  git: {
    [MERGE_BASE]: `${BASE}\n`,
    [`${DIFF} --stat=4096 ${BASE}`]: stat,
    [`${DIFF} --name-status ${BASE}`]: names,
    [STATUS]: ['## topic', ...untracked.map((path) => `?? ${path}`), ''].join('\0'),
    ...more.git,
  },
});
const total = (files: number, insertions: number, deletions: number): string =>
  ` ${files} files changed, ${insertions} insertions(+), ${deletions} deletions(-)\n`;
const FILES: Step[] = [['files', {}]];

const LISTS: Array<[string, string, string[]?, Record<string, number>?]> = [
  ['', ''],
  [` src/a.ts | 13 ++++++++++---\n src/b.ts | 2 ++\n${total(2, 12, 3)}`, 'M\tsrc/a.ts\nM\tsrc/b.ts\n'],
  [` {old => new}/a.ts | 2 +-\n${total(1, 1, 1)}`, 'R095\told/a.ts\tnew/a.ts\n'],
  [` src/{ => deep}/a.ts | 2 +-\n${total(1, 1, 1)}`, 'R095\tsrc/a.ts\tsrc/deep/a.ts\n'],
  [` src/{deep => }/a.ts | 2 +-\n${total(1, 1, 1)}`, 'R095\tsrc/deep/a.ts\tsrc/a.ts\n'],
  [` {deep => }/a.ts | 2 +-\n${total(1, 1, 1)}`, 'R095\tdeep/a.ts\ta.ts\n'],
  [` old.ts => new.ts | 2 +-\n${total(1, 1, 1)}`, 'R100\told.ts\tnew.ts\n'],
  [` a => b => c.ts | 2 +-\n${total(1, 1, 1)}`, 'M\ta => b => c.ts\n'],
  [` a => b.ts | 2 +-\n${total(1, 1, 1)}`, ''],
  [` gone.ts | 4 ----\n${total(1, 0, 4)}`, 'D\tgone.ts\n'],
  [` copy.ts | 2 ++\n${total(1, 2, 0)}`, 'C075\ta.ts\tcopy.ts\n'],
  [` logo.png | Bin 0 -> 512 bytes\n${total(1, 0, 0)}`, 'A\tlogo.png\n'],
  [` logo.png | Bin 10 -> 512 bytes\n${total(1, 0, 0)}`, ''],
  [` add.ts | 2 ++\n del.ts | 2 --\n both.ts | 2 +-\n${total(3, 3, 3)}`, ''],
  [` "docs/\\344\\270\\255/{a.md => b.md}" | 1 +\n${total(1, 1, 0)}`, 'R100\t"docs/\\344\\270\\255/a.md"\t"docs/\\344\\270\\255/b.md"\n'],
  [` "dir/a\\tb.txt" | 3 +++\n${total(1, 3, 0)}`, 'M\t"dir/a\\tb.txt"\r\n'],
  [` a.ts | 1 +\n${total(1, 1, 0)}`, 'garbage\n\n \t\nR100\tonly-old\nC100\tonly-old\nT\ta.ts\nU\ta.ts\nX\ta.ts\n'],
  [` a.ts | 1 +\n${total(1, 1, 0)}`, 'A\ta.ts\n', ['a.ts', 'new.ts', 'dir/blob.bin', 'gone.ts'], { 'new.ts': 7, 'dir/blob.bin': -1 }],
  ['', '', ['only.ts'], { 'only.ts': 3 }],
];

const CREATED = `${B} branch: Created from origin/main`;
const forks = (git: Record<string, string>, forkPoint: string): Host => ({
  git: { ...git, [`${DIFF} --stat=4096 ${forkPoint}`]: total(1, 1, 0), [`${DIFF} --name-status ${forkPoint}`]: '', [STATUS]: '## topic\0' },
});
const FORKS: Host[] = [
  forks({ [MERGE_BASE]: `${A}\n`, [BRANCH]: 'topic\n', [REFLOG]: `${A} commit: x\n${CREATED}\n`, [`merge-base ${B} HEAD`]: B, [`merge-base ${A} ${B}`]: A }, B),
  forks({ [MERGE_BASE]: `${A}\n`, [BRANCH]: 'topic\n', [REFLOG]: `${CREATED}\n`, [`merge-base ${B} HEAD`]: B, [`merge-base ${A} ${B}`]: B }, A),
  forks({ [MERGE_BASE]: `${A}\n`, [BRANCH]: 'topic\n', [REFLOG]: `${CREATED}\n`, [`merge-base ${B} HEAD`]: A }, A),
  forks({ [MERGE_BASE]: `${A}\n`, [BRANCH]: 'topic\n', [REFLOG]: `${B} commit: second\n${B} commit: first\n` }, A),
  forks({ [MERGE_BASE]: `${B}\n`, [BRANCH]: 'topic\n', [REFLOG]: `${CREATED}\n` }, B),
  forks({ [MERGE_BASE]: `${A}\n`, [BRANCH]: ' \n' }, A),
  forks({ [MERGE_BASE]: `${A}\n`, [BRANCH]: 'topic\n', [REFLOG]: `abc branch: Created from x\n` }, A),
  forks({ [MERGE_BASE]: ' \n', [LOCAL_BASE]: `${A}\n` }, A),
  forks({ [LOCAL_BASE]: `${A}\n` }, A),
  forks({ [BRANCH]: 'topic\n', [REFLOG]: `${CREATED}\r\n`, [`merge-base ${B} HEAD`]: B }, B),
  forks({ [HEAD_NAMES]: `${A}\n` }, 'HEAD'),
  forks({}, 'HEAD'),
  forks({ [HEAD_NAMES]: '' }, EMPTY_TREE),
];

const both = (left: Host, right: Host): Host => ({ git: { ...left.git, ...right.git } });
const UNBORN = forks({ [HEAD_NAMES]: '' }, EMPTY_TREE);
const HISTORY: Array<[Host, Step[]]> = [
  // The fork point is remembered, one that names nothing is not.
  [FORKS[0], [['files', {}], ['files', {}], ['files', { baseBranch: 'other' }]]],
  [UNBORN, [['files', {}], ['files', {}], ['host', forks({ [HEAD_NAMES]: `${A}\n`, [MERGE_BASE]: `${A}\n` }, A)], ['files', {}], ['files', {}]]],
  [branchDiff(` a.ts | 1 +\n${total(1, 5, 2)}`, 'M\ta.ts\n', ['new.ts'], { lines: { 'new.ts': 7 } }), [['churn', 'main']]],
];

const COMMIT = 'c0ffee1';
const PARENT = `rev-parse --verify ${COMMIT}^`;
const scoped = (args: string, more: Record<string, string> = {}): Host => ({
  git: { [`${DIFF} --stat=4096${args ? ` ${args}` : ''}`]: ` a.ts | 1 +\n${total(1, 1, 0)}`, [STATUS]: '## topic\0?? new.ts\0', ...more },
  lines: { 'new.ts': 2 },
});
const RANGE = { base: A, head: B };
const BAD_RANGES = [[A.slice(1), B], [A, 'HEAD'], ['', B], [A, `${B}${B}`]].map(([base, head]) => ({ base, head }));
const SCOPES: Array<[Host, Step[]]> = [
  [scoped('', { [`${DIFF} --name-status`]: 'M\ta.ts\n' }), [['files', { scope: 'working' }]]],
  [scoped('--cached', { [`${DIFF} --cached --name-status`]: 'M\ta.ts\n' }), [['files', { scope: 'staged' }]]],
  [scoped(BASE, { [MERGE_BASE]: BASE, [`${DIFF} --name-status ${BASE}`]: 'M\ta.ts\n' }), [['files', { scope: 'branch' }]]],
  [scoped(`${A} ${COMMIT}`, { [PARENT]: `${A}\n`, [`${DIFF} --name-status ${A} ${COMMIT}`]: 'M\ta.ts\n' }), [['files', { commitOid: COMMIT }], ['files', { commitOid: COMMIT, scope: 'staged', range: RANGE }]]],
  [scoped(`${EMPTY_TREE} ${COMMIT}`, { [`${DIFF} --name-status ${EMPTY_TREE} ${COMMIT}`]: 'A\ta.ts\n' }), [
    ['files', { commitOid: COMMIT }],
    ['host', scoped(`${A} ${COMMIT}`, { [PARENT]: `${A}\n`, [`${DIFF} --name-status ${A} ${COMMIT}`]: 'M\ta.ts\n' })],
    ['files', { commitOid: COMMIT }],
  ]],
  [scoped(`${A} ${B}`, { [`${DIFF} --name-status ${A} ${B}`]: 'M\ta.ts\n' }), [['files', { range: RANGE }], ['files', { range: RANGE, scope: 'working' }]]],
  // Git fails, or the host is gone.
  [{ git: {} }, [['files', { scope: 'working' }]]],
  [{ ...scoped('', { [`${DIFF} --name-status`]: '' }), down: [STATUS] }, [['files', { scope: 'working' }]]],
  [{ ...scoped('', { [`${DIFF} --name-status`]: '' }), down: ['count new.ts'] }, [['files', { scope: 'working' }]]],
  [{ ...both(FORKS[8], FORKS[8]), down: [MERGE_BASE] }, FILES],
  // Refused before git is asked.
  [{ git: {} }, ['', 'abc', '--output=x', `${A}${A}`, 'HEAD', `${A}\n`].map((commitOid): Step => ['files', { commitOid }])],
  [{ git: {} }, BAD_RANGES.map((range): Step => ['files', { range }])],
  [{ ...scoped('', { [`${DIFF} --name-status`]: '' }), counted: 0 }, [['files', { scope: 'working' }]]],
];

const TREE: Record<string, string> = {
  [MERGE_BASE]: `${BASE}\n`, [PARENT]: `${A}\n`,
  [`show ${BASE}:a.ts`]: 'base\n', [`show ${BASE}:old.ts`]: 'base old\n', 'show :a.ts': 'index\n', 'show HEAD:a.ts': 'head\n', 'show HEAD:old.ts': 'head old\n',
  [`show ${A}:a.ts`]: 'left\n', [`show ${A}:old.ts`]: 'left old\n', [`show ${B}:a.ts`]: 'right\n', [`show ${COMMIT}:a.ts`]: 'commit\n',
};
const DISK: Record<string, HostFile> = { 'a.ts': { text: 'disk\n', mtimeMs: 1 }, 'bad.txt': { bytes: [0x61, 0xff, 0xe4, 0xb8, 0x0a], mtimeMs: 1 }, 'big.txt': { size: 1e9, mtimeMs: 1 } };
const STATUSES: GitDiffStatus[] = ['A', 'M', 'D', 'R', 'C', 'U'];
const REFUSED = ['', '/etc/passwd', '\\share\\x', 'C:x', 'c:\\x', 'a/../b', '..', 'a\\..\\b', '../x'];
const ALLOWED = ['..a', 'a..b/c', 'a/...', './a.ts', '1:x'];
const NAMES = [
  'a.ts', 'a.TSX', 'a.mts', 'a.cts', 'a.js', 'a.jsx', 'a.mjs', 'a.cjs', 'a.json', 'a.jsonc', 'a.css', 'a.scss', 'a.less', 'a.html', 'a.htm', 'a.xml', 'a.svg',
  'a.md', 'a.mdx', 'a.markdown', 'a.yml', 'a.yaml', 'a.py', 'a.rs', 'a.go', 'a.java', 'a.rb', 'a.sh', 'a.bash', 'a.zsh', 'a.ps1', 'a.sql', 'a.graphql', 'a.gql',
  'a.dockerfile', 'a.c', 'a.h', 'a.cpp', 'a.hpp', 'a.cc', 'a.cs', 'a.swift', 'a.kt', 'a.kts', 'a.php', 'a.lua', 'a.r', 'a.toml', 'a.ini', 'Dockerfile', 'x/MAKEFILE',
  '.ts', 'x/.json', 'a.', 'a', 'a.txt', 'dir.ts/file', 'a.constructor', 'Dockerfile.dev',
];
const TEXTS: Array<[Host, Step[]]> = [
  ...(['working', 'staged', 'branch', undefined] as const).map((scope): [Host, Step[]] => [
    { git: TREE, files: DISK },
    STATUSES.flatMap((status): Step[] => [['content', { scope, status }], ['content', { scope, status, oldPath: 'old.ts' }]]),
  ]),
  [{ git: TREE, files: DISK }, [['content', { commitOid: COMMIT }], ['content', { commitOid: COMMIT, status: 'A' }], ['content', { commitOid: COMMIT, status: 'D', oldPath: 'old.ts' }], ['content', { range: RANGE }], ['content', { range: RANGE, oldPath: 'old.ts', status: 'R' }]]],
  [{ git: {}, files: DISK }, [['content', {}], ['content', { filePath: 'bad.txt' }], ['content', { filePath: 'big.txt' }], ['content', { filePath: 'gone.txt' }], ['content', { commitOid: COMMIT }]]],
  [{ git: TREE, files: DISK, down: ['show :a.ts'] }, [['content', { scope: 'working' }], ['content', { scope: 'working', status: 'U' }]]],
  [{ git: TREE, files: DISK, down: [`file a.ts ${64 * 1024 * 1024}`] }, [['content', { scope: 'working' }], ['content', { scope: 'working', status: 'D' }]]],
  [{ git: {} }, [...REFUSED, ...ALLOWED].flatMap((path): Step[] => [['content', { filePath: path, scope: 'working' }], ['content', { oldPath: path, scope: 'working' }]])],
  [{ git: {} }, ['', '--output=x', 'abc', 'ABCD'].map((commitOid): Step => ['content', { commitOid }])],
  [{ git: {} }, BAD_RANGES.map((range): Step => ['content', { range }])],
  [{ git: {} }, NAMES.map((filePath): Step => ['content', { filePath, status: 'U' }])],
];

const LIMIT = 10 * 1024 * 1024;
const POINTER = `version https://git-lfs.github.com/spec/v1\noid sha256:${'0'.repeat(64)}\nsize 12\n`;
const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0xff];
const OBJECTS: Record<string, HostObject> = {
  ':a.png': { objectId: A, bytes: PNG }, 'HEAD:a.png': { objectId: B, bytes: [1, 2] }, [`${BASE}:a.png`]: { objectId: 'd1', bytes: [3] },
  [`${BASE}:old.png`]: { objectId: 'd2', bytes: [4] }, [`${A}:a.png`]: { objectId: 'd3', bytes: [5] }, [`${B}:a.png`]: { objectId: 'd4', bytes: [6] },
  [`${COMMIT}:a.png`]: { objectId: 'd5', bytes: [7] }, ':lfs.png': { objectId: A, text: POINTER }, ':big.png': { objectId: A, size: LIMIT + 1 },
};
const image = (mtimeMs: number): HostFile => ({ bytes: PNG, mtimeMs });
const PICTURES: Record<string, HostFile> = {
  'a.png': image(NOW_MS - 60_000), 'recent.png': image(NOW_MS - 1999.5), 'settled.png': image(NOW_MS - 2000), 'part.png': image(1_700_000_000_123.4567),
  'future.png': image(NOW_MS + 5000), 'lfs.png': { text: POINTER, mtimeMs: 5 }, 'big.png': { size: LIMIT + 1, mtimeMs: 6.25 }, 'fresh-big.png': { size: LIMIT + 1, mtimeMs: NOW_MS },
};
const held = (filePath: string, original?: string, modified?: string): Step => ['image', { filePath, scope: 'working', knownFingerprints: { original, modified } }];
const IMAGES: Array<[Host, Step[]]> = [
  ...(['working', 'staged', 'branch', undefined] as const).map((scope): [Host, Step[]] => [
    { git: TREE, files: PICTURES, objects: OBJECTS },
    STATUSES.map((status): Step => ['image', { filePath: 'a.png', scope, status }]),
  ]),
  [{ git: TREE, files: PICTURES, objects: OBJECTS }, [
    ['image', { filePath: 'a.png', oldPath: 'old.png', status: 'R' }], ['image', { filePath: 'a.png', commitOid: COMMIT }], ['image', { filePath: 'a.png', range: RANGE }],
    ...['recent.png', 'settled.png', 'part.png', 'future.png', 'lfs.png', 'big.png', 'fresh-big.png', 'gone.png'].map((filePath): Step => ['image', { filePath, scope: 'working' }]),
  ]],
  [{ git: TREE, files: PICTURES, objects: OBJECTS }, [
    held('a.png', `blob:${A}`, `file:7:${NOW_MS - 60_000}`), held('a.png', `blob:${B}`, `file:7:${NOW_MS}`), held('a.png', `file:7:1`, `blob:${A}`), held('a.png', `blob:${A}:racy`, `file:7:${NOW_MS - 60_000}:racy`),
    held('recent.png', undefined, `file:7:${NOW_MS - 1999.5}`), held('recent.png', undefined, `file:7:${NOW_MS - 1999.5}:racy`), held('settled.png', undefined, `file:7:${NOW_MS - 2000}`),
    held('part.png', undefined, `file:7:${1_700_000_000_123.4567}`), held('big.png', `blob:${A}`, `file:${LIMIT + 1}:6.25`),
  ]],
  [{ git: {}, files: PICTURES, objects: OBJECTS, down: [`object :a.png - ${LIMIT}`] }, [['image', { filePath: 'a.png', scope: 'working' }], ['image', { filePath: 'a.png', scope: 'working', status: 'A' }]]],
  [{ git: {} }, STATUSES.map((status): Step => ['image', { filePath: '../a.png', status }])],
  [{ git: {} }, BAD_RANGES.map((range): Step => ['image', { range }])],
];

const play = (cases: Array<[Host, Step[]]>) => ({ call: playDiff, now: NOW, files: { [`${FOLDER}/.git/HEAD`]: 'ref' }, inputs: cases });

export const recordings = {
  'diff-lists': play(LISTS.map(([stat, names, untracked, lines]): [Host, Step[]] => [branchDiff(stat, names, untracked, { lines }), FILES])),
  'diff-fork-points': play([...FORKS.map((host): [Host, Step[]] => [host, FILES]), ...HISTORY]),
  'diff-scopes': play(SCOPES),
  'diff-contents': play(TEXTS),
  'diff-images': play(IMAGES),
};
