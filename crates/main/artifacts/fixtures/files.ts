/** Files made into pages, and what a host's listing becomes. `record.ts` names these recordings. */
import type { HostCommandRequest, HostCommandResult } from '../../../../src/main/remote/protocol/messages';
import {
  LIST_SOURCE_SCRIPT, readHostSource,
} from '../../../../src/main/artifacts/local/artifact-source-files';
import {
  convertFile, convertFileAt, convertFileWithPictures, decodeText, formatFileSize, parseDelimited, safeFileName, wrapperPage, type ConvertedFile,
} from '../../../../src/main/artifacts/local/file-originals';
import type { ArtifactFileInput } from '../../../../src/main/artifacts/local/local-artifact-store';
import { PictureFileError } from '../../../../src/main/artifacts/local/picture/picture-formats';
import samples from './samples.json';

/** Long texts are recorded by their length and ends. */
function shortened(text: string): string {
  return text.length > 60_000 ? `${text.length}: ${text.slice(0, 5_000)} ... ${text.slice(-500)}` : text;
}

function shownFiles(files: ArtifactFileInput[]) {
  return files.map((file) => ('bytes' in file ? [file.path, shortened(file.bytes.toString('utf8'))] : [file.path, `copy of ${file.copyFrom.path}`, file.copyFrom.size]));
}

function shown(converted: ConvertedFile) {
  return { kind: converted.kind, files: shownFiles(converted.files), readable: converted.readable ?? null, defect: Boolean(converted.defect) };
}

/** `latin1` text, so that any byte can be written in a string. A `xN` after a text repeats it. */
const bytesOf = (text: string, times = 1) => Buffer.from(text.repeat(times), 'latin1');
const utf8 = (text: string) => Buffer.from(text, 'utf8').toString('latin1');

const cell = (type: string, source: unknown, more: object = {}) => ({ cell_type: type, source, ...more });
const notebook = (cells: unknown, metadata: unknown = { language_info: { name: 'py"thon' } }) => utf8(JSON.stringify({ cells, metadata }));
const output = (data: object) => ({ output_type: 'display_data', data });

const NAMES = [
  'a.png', 'A B.JPEG', 'x.svg', 'x.jxl', 'clip.mp4', 'a#b?.mov', 'Voice memo.m4a', 'x.ogg', 'paper.pdf', 'é ü.pdf', 'photo.heic', 'photo.HEIF', 'old.doc', 'plan.docx', 'plan.xlsx',
  'index.html', 'index.htm', 'INDEX.HTML', 'canvas.json', '../../evil.txt', 'C:\\tmp\\evil.txt', 'a/b\\c.txt', '<img onerror=x>.bin', 'Makefile', '.gitignore', 'report.', 'CON.txt', 'nul', 'x.longextension', 'x.\u{1F3A8}\u{1F3A8}\u{1F3A8}', '\u{1F3A8}.png', '', `${'a'.repeat(118)}.md`, 'main.ts', 'a.tar.gz',
];

const TEXTS: [name: string, text: string, times?: number][] = [
  ['PLAN.md', '# Plan\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n<script>alert(1)</script>\n\n[x](javascript:alert(1))\n'],
  ['a.markdown', '\u00ef\u00bb\u00bf\u00ef\u00bb\u00bf# two marks'], ['a.txt', '\u00ff\u00feh'], ['a.txt', 'h\u0000i'], ['a.txt', 'a < b && "c" \'d\''], ['a.txt', ''],
  ['a.txt', 'x', 8_000], ['late.txt', `${'x'.repeat(8_000)}\u0000`], ['early.txt', `${'x'.repeat(7_999)}\u0000`],
  ['a.json', '{"b":[1,2.50,{"c":null}],"2":"\\u00e9","1":[],"d":{}}'], ['a.json', '{"a":1e400}{'], ['a.JSON', ' [ -0, 1E3, "x" ] '],
  ['people.csv', 'name,note\r\nAda,"says ""hi"", twice"\r\nBo,"two\nlines"\r\n'], ['one.csv', 'name\nAda\n""'], ['none.csv', ''], ['x.tsv', 'a\tb,c\n1'], ['x.tab', 'a\tb'], ['wide.csv', 'c,', 205],
  ['long.csv', '1\n', 2_000], ['long.csv', '1\n', 2_001], ['cut.txt', 'xy', 1_000_001], ['fits.txt', 'xy', 1_000_000], ['big.md', '# T\n', 500_001], ['big.json', `"${'x'.repeat(1_999_999)}"`],
  ['broken.ipynb', '{"cells": 3}'], ['broken.ipynb', '[]'], ['broken.ipynb', '{'],
  ['a.ipynb', notebook([
    cell('markdown', ['# T\n', 5, 'x']), cell('code', 'print(1 < 2)', { execution_count: 3 }), cell('code', 'x', { execution_count: 1.5, outputs: 'x' }), cell('raw', '<b>'), cell('other', { a: 1 }), 'no cell', [], null,
    cell('code', 'x', {
      execution_count: null,
      outputs: [
        { output_type: 'stream', text: ['a\n', 'b<'] }, { output_type: 'error', ename: 'E', evalue: null, traceback: [] }, { output_type: 'error', ename: 5, evalue: [1, null, ['a', {}]] }, { output_type: 'error', ename: true, traceback: 'x' },
        { output_type: 'error', traceback: ['\u001b[0;31mred\u001b[0m', 7, 'two'] }, output({ 'image/png': 'iVBO\nRw0= ' }), output({ 'image/png': 'no!', 'image/jpeg': ['AA', '=='] }), output({ 'image/svg+xml': '<svg>é</svg>' }),
        output({ 'text/html': ['<b>', 'x</b>'], 'text/plain': 'x' }), output({ 'text/markdown': '*a*' }), { output_type: 'execute_result', data: { 'text/plain': ['1 <', ' 2'] } }, output({}), output([]), { output_type: 'display_data' }, { output_type: 'unknown' }, 'x', null,
      ],
    }),
  ])],
  ['b.ipynb', notebook([cell('code', 'x')], [])], ['b.ipynb', notebook([cell('code', 'x')], { language_info: { name: 5 } })], ['b.ipynb', notebook([], null)],
];

const DELIMITED: [text: string, separator: string, maxRows: number][] = [
  ['""', ',', 10], ['a\n""', ',', 10], ['a,""', ',', 10], ['a"b"c', ',', 10], ['"a"b,c', ',', 10], ['"open\n,', ',', 10], ['a,b\n1,2\n', ',', 2], ['a,b\n1,2\n\n', ',', 2], ['a\r\r\nb', ',', 5], ['a\r\n', ',', 1], ['a\r', ',', 1], ['\n\n', ',', 9], [',', ',', 9], ['""\n"",', ',', 9], ['"a""', ',', 9], ['é,\u{1F3A8}', ',', 9],
];

const DECODERS = {
  good: async () => ({ png: Buffer.from('png'), width: 1, height: 1 }),
  unreadable: async () => { throw new PictureFileError('damaged'); },
  broken: async () => { throw new Error('bug'); },
};

/** A file on a disk that notes what was asked of it. */
async function convertAt(fileName: string, size: number, text: string, decoder: keyof typeof DECODERS | null) {
  const reads: number[] = [];
  const converted = await convertFileAt({
    fileName,
    copyFrom: { place: 'local', path: `/files/${fileName}`, size },
    readBytes: async (maxBytes) => {
      reads.push(maxBytes);
      return Buffer.from(text);
    },
  }, decoder === null ? undefined : DECODERS[decoder]);
  return { ...shown(converted), reads };
}

type Files = Record<string, string | number>;

/** A host that lists `lines` and holds `files`. One given by its size is too large to read whole. */
async function hostSource(source: string, lines: string[], files: Files, code: number | null) {
  const requests: string[][] = [];
  const access = {
    async runCommand(request: HostCommandRequest): Promise<HostCommandResult> {
      const [, , name, ...rest] = request.args;
      requests.push([name, ...rest]);
      const answer = (stdout: string, exit: number | null = 0) => ({ code: exit, stdout, stderr: '', timedOut: false });
      if (name === 'kangentic-artifact-source') return answer(lines.map((line) => `KG:${line}\n`).join(''), code);
      const held = files[rest[0]];
      if (held === undefined) return answer('KG:missing\nKG:ok\n');
      if (typeof held === 'number') return answer(rest[2] === '0' ? `KG:size:${held}\nKG:data:\nKG:ok\n` : `KG:size:${held}\nKG:toobig\nKG:ok\n`);
      const bytes = Buffer.from(held);
      return answer(`KG:size:${bytes.length}\nKG:data:\n${bytes.toString('base64')}\nKG:ok\n`);
    },
  };
  let outcome: unknown;
  try {
    outcome = { ok: shownFiles(await readHostSource(access, source)) };
  } catch (error) {
    outcome = { error: (error as Error).message, refused: (error as Error).name === 'RefusalError' };
  }
  return { outcome, requests };
}

const DRAFT = '/home/dev/draft';

export const files = {
  'converted-names': {
    platform: 'win32',
    call: (name: string) => shown(convertFile(name, bytesOf('x\u0000y'))),
    inputs: NAMES.map((name) => [name]),
  },
  'converted-names-posix': {
    platform: 'linux',
    call: (name: string) => shown(convertFile(name, bytesOf('x\u0000y'))),
    inputs: ['C:\\tmp\\evil.txt', 'a/b\\c.txt', 'dir/x.png'].map((name) => [name]),
  },
  'converted-texts': {
    call: (name: string, text: string, times?: number) => shown(convertFile(name, bytesOf(text, times))),
    inputs: TEXTS,
  },
  'converted-samples': {
    call: (name: keyof typeof samples) => shown(convertFile(name, Buffer.from(samples[name], 'base64'))),
    inputs: Object.keys(samples).map((name) => [name]),
  },
  'converted-pictures': {
    call: async (name: string, decoder: keyof typeof DECODERS) => shown(await convertFileWithPictures(name, Buffer.from('heic'), DECODERS[decoder])),
    inputs: [['Family photo.heic', 'good'], ['Family photo.heic', 'unreadable'], ['Family photo.heic', 'broken'], ['a.b.HEIF', 'good'], ['.heic', 'good'], ['notes.txt', 'good']],
  },
  'converted-at': {
    call: convertAt,
    inputs: [
      ['demo.mp4', 3 * 1024 ** 3, '', null], ['report.html', 10, '', null], ['data.csv', 8, 'a,b\n1,2\n', null], ['build.log', 25 * 1024 ** 2 + 1, '', null], ['build.log', 25 * 1024 ** 2, 'read', null], ['big.docx', 25 * 1024 ** 2 + 1, '', null], ['bad.docx', 4, 'text', null],
      ['p.heic', 5, 'heic', null], ['p.heic', 5, 'heic', 'good'], ['p.heic', 5, 'heic', 'broken'], ['p.heic', 200 * 1024 ** 2 + 1, 'heic', 'good'], ['p.heic', 200 * 1024 ** 2, 'heic', 'unreadable'],
    ],
  },
  'safe-names': {
    platform: 'win32',
    call: safeFileName,
    inputs: ['report.', 'notes.txt. . ', '...', ' . ', '', 'CON.txt', 'nul', 'com1.md', 'a/', 'a\\b\\', '.env', '..a', ' a b ', 'é\u{1F3A8}.txt', `${'a'.repeat(117)}.md`, `${'a'.repeat(118)}.md`, `con${'a'.repeat(117)}`, 'a:b*c', 'aux.tar.gz'].map((name) => [name, 'fallback.bin']),
  },
  'file-sizes': { call: formatFileSize, inputs: [0, 900, 1023, 1024, 1536, 10_188, 10_189, 10_240, 1_048_268, 1_048_500, 1_048_576, 31_457_280, 1_073_217_536, 1_073_741_824, 5e12].map((size) => [size]) },
  'delimited': { call: parseDelimited, inputs: DELIMITED },
  'decoded-text': { call: (text: string) => decodeText(bytesOf(text)), inputs: ['\u00ef\u00bb\u00bfhi', '\u00ff\u00feh', 'h\u0000i', '', '\u00c3', '\u00ed\u00a0\u0080'].map((text) => [text]) },
  'wrapper-page': { call: (title: string, body: string) => wrapperPage(title, body).toString('utf8'), inputs: [['a<b>', '<p>']] },
  'list-source-script': { call: () => LIST_SOURCE_SCRIPT, inputs: [[]] },
  'host-source': {
    call: hostSource,
    inputs: [
      [DRAFT, ['file:boards/a.html', 'file:b.html', 'ok'], { [`${DRAFT}/boards/a.html`]: '<p>a</p>', [`${DRAFT}/b.html`]: '' }, 0],
      [DRAFT, ['file:boards/a.html', 'file:../escape.html', 'ok'], {}, 0],
      [DRAFT, ['file:a.html', 'error:find', 'ok'], {}, 0],
      [DRAFT, ['file:a.html'], {}, 0],
      [DRAFT, ['ok'], {}, 3],
      [DRAFT, ['ok'], {}, null],
      [DRAFT, ['ok'], {}, 0],
      ['/home/dev/$(touch pwned) dir', ['missing'], {}, 0],
      [DRAFT, ['refused'], {}, 0],
      [DRAFT, ['toomany', 'ok'], {}, 0],
      [DRAFT, ['file:a.html', 'ok'], {}, 0],
      [DRAFT, ['file:big.bin', 'file:Kit/Assets/x.woff2', 'ok'], { [`${DRAFT}/big.bin`]: 26_214_401, [`${DRAFT}/Kit/Assets/x.woff2`]: 'font' }, 0],
      [DRAFT, ['file:kit/assets/gone.woff2', 'ok'], {}, 0],
      ['/home/dev/a b.txt', ['single'], { '/home/dev/a b.txt': 'hello' }, 0],
      ['/home/dev/a.html', ['single'], { '/home/dev/a.html': 'hello' }, 0],
      ['/home/dev/a.txt', ['single'], {}, 0],
    ],
  },
};
