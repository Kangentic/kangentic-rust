import { parseBlamePorcelain } from '../../../../../../src/main/git/blame';
import { parseFileHistoryLog } from '../../../../../../src/main/git/file-history';
import { parseDiffStatSummary, parseStatusSummary } from '../../../../../../src/main/git/git-client';
import { parseObjectHeader } from '../../../../../../src/main/git/git-object-reader';
import { unquoteGitPath, unquoteGitStatPath } from '../../../../../../src/main/git/git-quoted-path';
import { parseGitVersion } from '../../../../../../src/main/git/git-version';

/** Whole numbers below a limit, the same ones each time. */
function drawing(state: number): (limit: number) => number {
  return (limit) => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(state ^ (state >>> 15), state | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return ((mixed ^ (mixed >>> 14)) >>> 0) % limit;
  };
}

/** Texts put together from what a reader looks at: up to `most` of the parts, in any order. */
function randomTexts(seed: number, parts: string[], most: number, samples = 300): [string][] {
  const below = drawing(seed);
  return Array.from({ length: samples }, () => [Array.from({ length: 1 + below(most) }, () => parts[below(parts.length)]).join('')]);
}

const NAMES = ['a.txt', 'b c', '\u4e2d.md', '\u{1f600}', '"q"', 'x => y', '{a => b}/c'];
const SHA = 'a1b2c3d4e5'.repeat(4);
const ZEROS = '0'.repeat(40);

const STATUS = [...NAMES, '\0', '\0', '\0', 'R  ', ' R ', 'RM ', '?? ', '?? ', ' M ', 'M  ', '!! ', '## ', 'UU ', ' ', '\n', '\u00a0', 'R', '?'];
const STAT = [
  ...NAMES, '\n', '\n', '\r\n', ' | ', ' | ', '|', ' ', '3', '12', ' ++-', ' +', '--', ' | Bin ', ' -> ', ' bytes', '1.5', '.',
  ' 2 files changed', ' 1 file changed', ', 4 insertions(+)', ', 5 deletions(-)', '"', '\\344\\270\\255', '\\"', ' => ',
];
const QUOTED = ['"', '"', '"', '\\', '\\', '\\n', '\\t', '\\"', '\\\\', '\\344\\270\\255', '\\377', '\\400', '\\12', '\\8', '\\q', 'a', ' ', ' => ', ' => ', '\u4e2d', '\u{1f600}'];
const BLAME = [
  `${SHA} 1 1 1`, `${SHA} 4 12`, `${ZEROS} 2 3 1`, `${SHA} x 1`, `${SHA.slice(1)} 1 1`, 'author Ada', 'author B\u00e9a B', 'author ', 'author-time 1751328000', 'author-time -1',
  'author-time 1.5', 'author-time ', 'author-time 12e1', 'author-time soon', 'author-mail <dev@example.com>', '\tauthor of a line', '\t', 'summary s', 'x',
].flatMap((line) => [`${line}\n`, `${line}\n`, `${line}\r\n`, line]);
const LOG = ['\x1f', '\x1f', '\x1f', '\x1f', '\x1f', SHA, 'a1b2c3d', 'p1 p2', 'p1  p2', ' ', 'Ada', '2026-07-03T12:00:00-04:00', 'feat: x', '\n', '\n', '\r\n', '\r', '\u00a0'];
const HEADER = [SHA, SHA, '0'.repeat(64), 'abc', ' ', ' ', ' ', 'blob', 'tree', 'missing', 'ambiguous', '5', '007', '9007199254740993', '-1', '1e3', '\r', '\n', 'HEAD:a b'];
const VERSION = ['git version ', '2', '.', '.', '.', '43', '0', 'x', ' ', '\n', '-rc1', 'windows', 'v', '10'];

export const recordings = {
  'random-status': { call: parseStatusSummary, inputs: randomTexts(1, STATUS, 14) },
  'random-stat': { call: parseDiffStatSummary, inputs: randomTexts(2, STAT, 16) },
  'random-quoted-path': { call: unquoteGitPath, inputs: randomTexts(3, QUOTED, 8).map(([text], index): [string] => [index % 4 ? `"${text}"` : text]) },
  'random-quoted-stat-path': { call: unquoteGitStatPath, inputs: randomTexts(4, QUOTED, 10) },
  'random-blame': { call: parseBlamePorcelain, inputs: randomTexts(5, BLAME, 14) },
  'random-file-history': { call: parseFileHistoryLog, inputs: randomTexts(7, LOG, 18) },
  'random-object-header': { call: parseObjectHeader, inputs: randomTexts(8, HEADER, 6) },
  'random-git-version': { call: parseGitVersion, inputs: randomTexts(9, VERSION, 9) },
};
