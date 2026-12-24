// Node's own answers, which the original relies on.
import path from 'node:path';
import { StringDecoder } from 'node:string_decoder';

export const windowsPaths = [
  '', '.', '..', '/', '\\', 'C:', 'C:\\', 'c:/', 'C:.', 'C:a', 'C:..\\b', 'a', 'a/', 'a\\b', 'a/b/../c', '..\\a', '../../a/..',
  'C:\\work\\app', 'C:\\work\\app\\', 'c:/Work//app/./x', 'C:\\work\\..\\..\\x', 'D:\\other', '\\work\\app', '/work/app',
  '\\\\server\\share', '\\\\server\\share\\', '\\\\server\\share\\folder\\file.txt', '//server/share/a/../..', '\\\\server', '\\\\server\\\\share\\x',
  '\\\\wsl.localhost\\Ubuntu\\home\\dev', '\\\\wsl$\\Ubuntu', '\\\\.\\pipe\\name', '\\\\?\\C:\\long\\path', '\\\\.\\COM1:\\x', '\\\\.\\', '///a//b', '\\\\\\a',
  'CON', 'CONx', 'CON😀', 'nul:', 'nul:x', 'a\\NUL', 'LPT1:foo', 'com\u00b9:a', 'a:b:c', 'ab:c', './a:', 'a/../c:/x', 'é', 'é:x', '😀', '😀\\a',
  'C:\\Users\\dev\\Projets été\\😀.tar.gz', 'C:\\work\\.git', 'C:\\work\\..name', 'C:\\work\\a.', 'C:\\work\\...', 'C:\\work\\.a.b', 'file.', '.x', '..x', 'C:\\İstanbul\\app',
];
export const posixPaths = [
  '', '.', '..', '/', '//', '///a', 'a', 'a/', 'a//b/', 'a/b/../c', '../a', '../../a/..', './', './a', '/a', '/a/', '/work/app', '/work/app/', '//work//app/../x/.',
  '/..', '/../a', '/work/../../x', 'C:\\work\\app', 'a\\b', '/home/dev/été/😀.tar.gz', '/home/dev/.git', '/home/dev/..name', '/home/dev/a.', '/a/...', '/a/.a.b', '.x', '..x',
];

// A suffix longer than the name, which Node answers in a way of its own.
const suffixPairs = [['x/pp/', 'app'], ['x/pp', 'app'], ['//', 'a'], ['/', 'a'], ['x/app/', 'app'], ['x/an.app/', '.app'], ['app', 'app'], ['x/bb', 'app'], ['pp', 'app'], ['a/', 'éa'], ['ééé/a/', 'xxxxxxa']];

const windowsPairs = [
  ['C:\\work\\app', 'C:\\work\\app'], ['C:\\work\\app', 'C:\\WORK\\APP\\src'], ['C:\\work\\app\\src', 'C:\\work'], ['C:\\work', 'C:\\workshop'], ['C:\\work\\a', 'C:\\work\\b\\c'],
  ['C:\\', 'C:\\work'], ['C:\\work\\x', 'C:\\'], ['C:\\', 'D:\\'], ['C:\\work', 'D:\\work'], ['\\\\server\\share', '\\\\server\\share\\a'], ['\\\\server\\share\\a', '\\\\server\\share'],
  ['\\\\server\\share\\a', '\\\\server\\other\\a'], ['\\\\server\\share\\a', 'C:\\a'], ['a', 'b'], ['', 'a'], ['a\\b', ''], ['C:\\İstanbul\\app', 'C:\\İstanbul\\APP\\x'], ['C:\\İstanbul\\app\\b', 'C:\\İstanbul'],
  ['C:\\İstanbul\\a', 'C:\\İstanbul\\b'], ['C:\\İa', 'D:\\x'], ['C:\\İstanbul', 'C:\\istanbul'], ['C:\\été', 'C:\\ÉTÉ\\😀'], ['C:\\a\\b\\c', 'C:\\a\\bc\\d'], ['C:/a/b', 'c:\\A\\b\\..\\d'], ['C:\\foo\\bar', 'C:\\foo\\barbaz'],
  ['\\\\server', 'C:\\x'], ['C:', 'C:\\work\\now\\x'], ['D:', 'D:\\a'], ['/a', 'C:\\a\\b'],
];
const posixPairs = [
  ['/work/app', '/work/app'], ['/work/app', '/work/app/src'], ['/work/app/src', '/work'], ['/work', '/workshop'], ['/work/a', '/work/b/c'], ['/', '/work'], ['/work/x', '/'],
  ['a', 'b'], ['', 'a'], ['a/b', ''], ['/été/a', '/été/😀'], ['/Work', '/work'], ['/a/b/c', '/a/bc/d'], ['/a/../b', '/b'],
];
const windowsParts = [
  [], [''], ['', ''], ['a', 'b'], ['a', '..', 'b'], ['C:\\work', '..\\x'], ['C:', 'a'], ['C:\\', 'a'], ['//server', 'share'], ['//server/share', 'a'], ['/', '/a'], ['\\', '\\server', 'share'], ['///server', 'a'],
  ['', '//a/b'], ['a', '/b'], ['a', 'C:\\b'], ['C:\\work', 'D:\\other'], ['C:\\work', 'D:x'], ['C:\\work', '\\x'], ['C:\\work', '/x', 'y'], ['C:\\work', '\\\\server\\share\\a'], ['C:\\work', 'nul:'], ['a/b', 'nul:x'], ['C:\\work', 'été', '😀'],
  ['.', 'a'], ['C:\\a', 'C:b'], ['c:\\a', 'C:b'], ['D:b'], ['E:b'], ['.'], ['//'], ['//', 'a'],
];
const posixParts = [
  [], [''], ['', ''], ['a', 'b'], ['a', '..', 'b'], ['/work', '../x'], ['/', '/a'], ['/work', '/x', 'y'], ['', '//a/b'], ['a', '/b'], ['/work', 'été', '😀'], ['.'], ['.', 'a'], ['..', '..'], ['/work', '', 'a'],
];

// A made-up working directory, so that a recording does not hold this computer's.
const workingIn = <T>(directory: string, work: () => T): T => {
  const real = process.cwd;
  process.cwd = () => directory;

  try {
    return work();
  } finally {
    process.cwd = real;
  }
};

const answersFor = (platform: 'win32' | 'linux', directory: string, paths: string[], pairs: string[][], parts: string[][]) => ({
  [`node-path-${platform}`]: {
    platform,
    call: (text: string) => [path.normalize(text), path.isAbsolute(text), path.dirname(text), path.basename(text), path.extname(text), path.basename(text, '.gz'), path.basename(text, 'app')],
    inputs: paths.map((text) => [text]),
  },
  [`node-path-suffix-${platform}`]: { platform, call: (text: string, suffix: string) => path.basename(text, suffix), inputs: suffixPairs },
  [`node-path-relative-${platform}`]: {
    platform,
    call: (_directory: string, from: string, to: string) => workingIn(directory, () => [path.relative(from, to), path.relative(to, from)]),
    inputs: pairs.map(([from, to]) => [directory, from, to]),
  },
  [`node-path-join-${platform}`]: {
    platform,
    call: (_directory: string, ...values: string[]) => workingIn(directory, () => [path.join(...values), path.resolve(...values)]),
    inputs: parts.map((values) => [directory, ...values]),
  },
});

const bytes = [...Buffer.from('aé€😀'), 0xe2, 0x82, 0x41, 0xf0, 0x9f, 0xff, 0x80, 0x80, 0xc3, 0x28, 0xed, 0xa0, 0x80, 0xf0, 0x9f, 0x98];

export const recordings = {
  ...answersFor('win32', 'C:\\work\\now', windowsPaths, windowsPairs, windowsParts),
  ...answersFor('linux', '/work/now', posixPaths, posixPairs, posixParts),
  'string-decoder': {
    call: (chunks: number[][]) => {
      const decoder = new StringDecoder('utf8');
      return [...chunks.map((chunk) => decoder.write(Buffer.from(chunk))), decoder.end(), decoder.write(Buffer.from('b')), decoder.end()];
    },
    inputs: [
      [[bytes]], [[[]]], [[[0xe2], [], [0x82], [0xac]]], [[[0xf0, 0x9f], [0x41]]], [[[0x80, 0x80, 0x80, 0x80, 0x80]]], [bytes.map((byte) => [byte])],
      ...bytes.map((_, index) => [[bytes.slice(0, index), bytes.slice(index)]]),
    ],
  },
};
