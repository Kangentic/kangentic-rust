// Tasks, changed files, commits and code as passages of the index.
import {
  changedFilesFromChunkTexts, changeRecordChunks, pathWords, repoRelativePath,
} from '../../../../../../src/main/retrieval/change/change-record';
import { codeChunks, isIndexableCodePath, namesCodeIdentifier, splitMarkdownFrontmatter } from '../../../../../../src/main/retrieval/code/code-record';
import {
  commitChunks, commitLinkPhrase, commitSubjectOf, parseCommitLog, subjectForAgents, withoutTrailers,
} from '../../../../../../src/main/retrieval/commit/commit-record';
import { parseLabels, recordChangedMs, taskRecordChunks } from '../../../../../../src/main/retrieval/task/task-record';

const TOOLS = [
  { tool: 'Edit', pathField: 'file_path' }, { tool: 'Write', pathField: 'file_path' },
  { tool: 'NotebookEdit', pathField: 'notebook_path' }, { tool: 'odd.tool', pathField: 'a.b(c)' },
];
const PATHS = [
  'src/renderer/components/terminal/TerminalPane.tsx', 'docs/index.md', 'README', '.gitignore', 'src/a.ts', 'src/src/src.ts', 'a/b/c', '',
  'src/main/HTTPServer2Go.test.ts', 'x_y-z.w v.TXT', 'Größe/ÉcoleÜber.rs', 'IPCHandler', 'aB', 'A', 'ABc', 'ABC', 'parseHTML5Doc', 'foo.bar.baz9', 'trailing.', '日本語/ファイル名.ts', '\u0130X/emoji😀Name.ts', 'one\u00A0two\uFEFFthree',
];
const letters = (count: number) => 'abcdefghij'.repeat(Math.ceil(count / 10)).slice(0, count);

const SHA = '0123456789abcdef0123456789abcdef01234567';
const log = (...records: string[][]) => records.map((parts) => parts.join('\x1f') + '\x1e').join('\n');
const BODIES = [
  '', ' \n ', 'Body only', 'Why it broke.\n\nCo-Authored-By: A <a@example.com>\nSigned-off-by: B <b@example.com>\n', 'Co-Authored-By: A <a@example.com>',
  'Text\nKey: value', 'Text\r\n\r\nKey: value\r\n\r\n', 'A\n\nNote: this is prose\nand it goes on', 'A\n\n Indented-Key: x\n  \nLast: one', 'A\n\nKey:value', 'A\n\nKey: \nOther: x', 'Größe\n\nÜber: x', 'A\n\n1st: x', '\n\nLead: x\n\nTail: y',
];
const SUBJECTS = [
  'fix(search): keep the order of the original on many threads', 'one two', 'one two three', '', '  ', 'a-b_c d', 'feat: "quoted" NEAR(x) AND *', 'Größe über naïve ½ ² Ⅷ', '日本語 の テキスト です', 'x\u0301y e\u0301 combining marks', '1 2 3 4 5 6 7 8 9 10',
  'emoji 😀 between words', 'fix: pair (#812)', '(#1)(#22) and #3 (#) (#4a) (#٣)', 'line one\nline two (#5)', ' padded \n second',
];

const TASK = {
  docId: 't1', taskId: 't1', title: 'Fix the relay', description: 'It drops.\n\nAfter a while.', labels: ['bug', ' phone ', ''],
  createdAt: '2026-12-01T10:00:00.000Z', updatedAt: '2026-12-02T10:00:00.000Z', summary: null, summaryAt: null,
};

const MARKDOWN = [
  '', '# Title\n\nText', '---\ndescription: One line\n---\n# Title', '\uFEFF---\ntitle: x\ndescription: "Say \\"hi\\" and \\\\ back"\n---\nBody', "---\ndescription: 'It''s here'\n---\n", '---\n---\nBody', '---\n\n---\nBody',
  '---\ndescription: |\n  First line\n  second line\n\n  Next paragraph\nname: x\n---\nBody', '---\ndescription: >-\n  Folded\n  text\n---\nBody', '---\ndescription: |2\n---\nBody', '---\ndescription: wraps\n  onto this\nkey: v\n---\nBody',
  '---\ndescription:\n  - a list\n---\nBody', '---\ndescription:\n---\nBody', '---\ndescription: ""\n---\nBody', '---\ndescription: "\n---\nBody', '---\nJust prose between two rules.\n---\nBody', '---\n- a\n- b\n---\nBody', '---\nkey: v\nprose here\n---\nBody',
  '---\r\ndescription: windows ends\r\n---\r\nBody\r\n', '--- \t\nkey: v\n---  \nBody', '---\nkey: v\n----\nBody\n---\n', '---\nkey: v\nno end', '---\nkey: v\n---', '---\n# comment\nkey:\n---\nBody', '---\nKey-1_x: v\ndescription : no\n---\nB', ' ---\nkey: v\n---\n', '---\ndescription:tight\nkey: v\n---\nB',
  '---\ndescription: a\ndescription: b\n---\nB', '---\ndescription: x\n\u00A0nbsp continues\n---\nB', '---\ndescription: \'mixed"\n---\nB', '---\nkey: v\n---\n---\nother: v\n---\nB', '---\ndescription: a\n\n  after a gap\n---\nB',
];
const SOURCE = [
  'import x from "y";\n\nexport function one() {\n  return 1;\n}\n\nconst two = 2;\n', letters(1_600), letters(1_599), letters(1_601),
  `${letters(1_000)}\nexport ${letters(500)}\nconst ${letters(700)}\nlet ${letters(4_000)}\nfn small() {}\n`,
  `${letters(1_599)}😀${letters(20)}`, '😀'.repeat(900), 'a\r\nb\r\nclass C {}\r\n', '\n\n\nit(x)\ntest(y)\ndescribe(z)\nexportx\n export a\n', 'nul \u0000 byte', '', '\n',
];

const CODE_PATHS = [
  ...PATHS, 'package-lock.json', 'a/Cargo.lock', 'aCargo.lock', 'go.sum', 'x/go.sum', 'dist/a.js', 'adist/a.js', 'src/out/a.ts', 'out.ts', 'a/.next/b.js', 'a.min.js', 'a.MIN.js', 'a.min.css', 'a.PNG', 'a.jpeg', 'a.tif', 'a.woff', 'a.mp4', 'a.mp5', 'x.node',
  'tests/a.ts', 'Test/a.ts', 'src/fixture/a.ts', 'a.test.ts', 'a.spec.TSX', 'a.test.ts2', 'spec', 'a/spec/b', 'a.json', 'a.yml', 'a.YAML', 'Cargo.toml', 'a.svg', '.env', 'a/.env.local', '.env/x', '.envrc', 'a/.npmrc', '.aws/credentials', 'x/.aws/credentials', 'credentials', 'id_rsa', 'a/id_ed25519', 'id_rsa.pub', 'cert.pem', 'A.KEY', 'x.tfvars', 'x.tfstate.backup', 'infra/prod/terraform.tfstate', 'certs/live/SERVER.PEM', 'main.rs', 'src/monkey.ts', 'a.\u212Aey', 'a\nb.lock',
];

const PLACES = [
  'src/a.ts', './src/a.ts', '../a.ts', '..', '..a/b', 'C:\\dev\\repo\\src\\a.ts', 'c:/DEV/repo/src/A.ts', '/home/dev/repo/src/a.ts', '/home/dev/Repo/src/a.ts', '/home/dev/repo', '/home/dev/repo/', '/tmp/x', 'D:/x', 'D:x', '',
  '/home/dev/repo/.kangentic/worktrees/fix-it/src/a.ts', '/elsewhere/.kangentic/worktrees/x/.kangentic/worktrees/y/b.ts', '/r/.kangentic/worktrees/x/.kangentic/commit.tmp', '/r/.kangentic/worktrees/x/', '/r/.kangentic/worktrees/x/node_modules/a.js', '.git/config', '.kangentic/x', 'node_modules/x', 'a/node_modules/x', '/home/dev/repo/.git/HEAD',
];
const relative = (platform: 'win32' | 'linux') => ({
  platform, call: repoRelativePath,
  inputs: [
    ...PLACES.flatMap((raw) => [null, 'C:\\dev\\repo', '/home/dev/repo//', ''].map((root) => [raw, root])),
    ['/\u0130/x/abcdef.ts', '/\u0130/x'], ['/😀/abc.ts', '/😀'],
  ],
});

export default {
  'changed-files': {
    call: changedFilesFromChunkTexts,
    inputs: [
      [['Tool: Edit {"file_path":"src/a.ts","old":"x"}\nTool: Write {"content":"y","file_path":"C:\\\\dev\\\\b.ts"}', 'Tool: Edit {"file_path":"src/a.ts"}'], TOOLS],
      [['Tool: Edit {"file_path":"src/cut', 'Tool: Edit {"file_path":""}', 'Tool: Read {"file_path":"src/a.ts"}', ' Tool: Edit {"file_path":"x"}', 'said\nTool: NotebookEdit {"notebook_path":"n.ipynb"}\r\nmore'], TOOLS],
      [['Tool: Edit {"file_path":"a \\"quoted\\" \\u00e9 \\ud83d\\ude00.ts"}', 'Tool: Edit {"file_path":"bad \\q escape"}', 'Tool: Edit {"file_path":"tab\tinside"}', 'Tool: odd.tool {"a.b(c)":"odd.ts"}', 'Tool: odd.tool {"aXb(c)":"no.ts"}'], TOOLS],
      [['Tool: Edit {"x":"\\"file_path\\":\\"no\\"","file_path":"yes.ts"}', 'Tool: Edit\u2028{"file_path":"x"}', 'x\u2028Tool: Edit {"file_path":"after.ts"}', 'Tool:  Edit {"file_path":"two spaces"}'], TOOLS],
      [['Tool: Edit {"file_path":"src/a.ts"}'], []],
      [['Tool: Edit {"file_path":"a","path":"b"}'], [{ tool: 'Edit', pathField: 'file_path' }, { tool: 'Edit', pathField: 'path' }]],
    ],
  },
  'repo-relative-windows': relative('win32'),
  'repo-relative-linux': relative('linux'),
  'path-words': { call: pathWords, inputs: PATHS.map((path) => [path]) },
  'change-chunks': {
    call: changeRecordChunks,
    inputs: [
      [[], null],
      [PATHS.filter(Boolean).map((path, index) => ({ path, changes: index % 3 })), 1_764_000_000_123],
      [['b.ts', 'a.ts', 'B.ts', 'é.ts', 'e.ts', 'f.ts', 'a-b.ts', 'a_b.ts', 'ab.ts', 'file10', 'file2', 'x/y', 'x.y'].map((path) => ({ path, changes: 1 })), null],
      [Array.from({ length: 80 }, (_, index) => ({ path: `src/main/folder${index}/SomeFile${index}.ts`, changes: index })), 5],
      [[{ path: letters(3_000), changes: 1 }, { path: 'src/a.ts', changes: 9 }], 5],
      ...[1_580, 1_581, 1_582, 1_583, 1_584].map((size) => [[{ path: 'a/b', changes: 9 }, { path: '/'.repeat(size), changes: 1 }], 5]),
    ],
  },
  'commit-log': {
    call: parseCommitLog,
    inputs: [
      [log([SHA, '1764000000', 'Subject', 'Body\nmore\n'], [SHA.replaceAll('0', 'f'), '1764000001', ' padded ', ''], ['short', '1', 'x', ''], [SHA + SHA.slice(0, 24), '', 'sha256', 'b'])],
      [log([SHA, 'soon', 'Subject'], [SHA], [SHA.toUpperCase(), '1', 'x', ''], [SHA, '1', 'a', 'b', 'c'])], [''], ['\n\x1e\n\x1e'],
    ],
  },
  trailers: { call: withoutTrailers, inputs: BODIES.map((body) => [body]) },
  'commit-chunks': {
    call: commitChunks,
    inputs: [
      ...BODIES.map((body) => [{ sha: SHA, committedMs: 1_764_000_000_000, subject: 'Subject', body }]),
      [{ sha: SHA, committedMs: 0, subject: '', body: '' }], [{ sha: SHA, committedMs: 0, subject: '', body: 'x' }],
      [{ sha: SHA, committedMs: 0, subject: 'Long', body: letters(5_000) }], [{ sha: SHA, committedMs: 0, subject: 'Emoji', body: 'x' + '😀'.repeat(900) }],
      // The empty line after the subject makes this one's cut fall inside an emoji.
      [{ sha: SHA, committedMs: 0, subject: 'Emojis', body: 'x' + '😀'.repeat(900) }],
    ],
  },
  'link-phrase': { call: commitLinkPhrase, inputs: SUBJECTS.map((subject) => [subject]) },
  'commit-subject': { call: (text: string) => [commitSubjectOf(text), subjectForAgents(text)], inputs: SUBJECTS.map((subject) => [subject]) },
  'code-paths': { call: isIndexableCodePath, inputs: CODE_PATHS.map((path) => [path]) },
  frontmatter: { call: splitMarkdownFrontmatter, inputs: MARKDOWN.map((text) => [text]) },
  'code-chunks': {
    call: codeChunks,
    inputs: [...SOURCE.map((text) => ['src/a.ts', text]), ...MARKDOWN.slice(0, 8).map((text) => ['docs/a.MD', text]), ['a.mdx', MARKDOWN[2]], ['a.md5', MARKDOWN[2]]],
  },
  'code-identifier': {
    call: namesCodeIdentifier,
    inputs: [
      ...SUBJECTS, 'what does spawnAgent do', 'What Does SpawnAgent do', 'snake_case here', '_lead', 'a_', 'task.id is', 'e.g. this', 'the end.Next one', '`code` word', '``', 'version 1.2', 'camelCaseÉ', 'éaB', 'v2.x', 'fileA', '1a_b',
    ].map((question) => [question]),
  },
  'task-chunks': {
    call: taskRecordChunks,
    inputs: [
      {}, { title: '  ', labels: [], description: '' }, { summary: ' It was the timer. ' }, { summary: '  ' }, { createdAt: 'never' }, { createdAt: '2026-12-01' }, { description: 'a\r\n\r\nb\n\n\n\n  c  \n\n \n\nd\ne' },
      { description: letters(4_000) }, { description: `${letters(1_000)}\n\n${letters(598)}\n\n${letters(10)}` }, { description: `${letters(1_000)}\n\n${letters(599)}` }, { description: `short\n\n${letters(1_700)}\n\ntail` },
      { description: 'x' + '😀'.repeat(1_700) }, { description: letters(1_600) }, { description: letters(1_601) }, { description: letters(3_040) }, { description: letters(3_041) }, { title: 'Größe 😀', labels: ['é'] },
    ].map((change) => [{ ...TASK, ...change }]),
  },
  'record-changed': {
    call: (updatedAt: string, summaryAt: string | null) => recordChangedMs({ updatedAt, summaryAt }),
    inputs: [
      ['2026-12-02T10:00:00.000Z', null], ['2026-12-02T10:00:00.000Z', '2026-12-03T10:00:00.000Z'], ['2026-12-04T10:00:00.000Z', '2026-12-03T10:00:00.000Z'], ['', ''], ['bad', '2026-12-03T10:00:00.000Z'], ['bad', 'worse'], ['2026-12-02', null],
    ],
  },
  labels: { call: parseLabels, inputs: [null, '', '[]', '["a","b"]', '["a",1,null,["c"],"d"]', '{"a":"b"}', '"a"', 'a,b', '[" a "]'].map((raw) => [raw]) },
};
