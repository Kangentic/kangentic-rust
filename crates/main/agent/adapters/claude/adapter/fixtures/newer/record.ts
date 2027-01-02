// What the desktop app at b836a2e2e does, which is newer than 0.74.0. Record it with `--original <clone>`.
import '../record/without-original-fs-starts';
import '../../../../../../../../src/main/git/original-fs';
import '../record/without-original-fs-ends';
import { each, onDisk, type Step } from '../record/disk';
import { newer as hooks } from '../record/hooks';
import { at, drain, ended, SHELL_FILE, shells, shellWalks, type AskShells } from '../record/places';

type Walk = (Step | AskShells)[];
const put = (file: string, text: string, seconds = 0): Step => ['put', file, text, seconds];

/** More conversations than are remembered are asked about, and now and then the first one. */
const among = (count: number, asksFirst: boolean): Walk => [
  put(SHELL_FILE, ended('a') + ended('b')), shells('a'),
  ...Array.from({ length: count }, (_, index): Walk => [put(at('-work', `other-${index}`), ended('c')), { ids: ['c'], session: `other-${index}` }, ...(asksFirst ? [shells('a')] : [])]).flat(),
  // Shorter than it was, so nothing in it is read again.
  put(SHELL_FILE, '', 1), shells('a', 'b'),
];
const many = (count: number, from = 0): string => Array.from({ length: count }, (_, index) => ended(`id-${index + from}`)).join('');
const around = ['id-0', 'id-1', 'id-2', 'id-3', 'id-43', 'id-44', 'id-45', 'id-299'];

const walks: Walk[] = [
  // Read while another one was asked about, asked twice at once, and asked in another order than they ended.
  [put(SHELL_FILE, ended('a') + ended('b')), shells('x'), shells('b', 'a', 'b'), shells('a'), ['append', SHELL_FILE, ended('c'), 1], shells('a'), shells('c', 'b')],
  // A shorter file keeps what ended, and one that is gone does not.
  [put(SHELL_FILE, ended('a')), shells('a'), put(SHELL_FILE, '{}\n', 1), shells('a'), ['append', SHELL_FILE, ended('b'), 2], shells('b', 'a'), ['remove', SHELL_FILE], shells('a', 'b'), put(SHELL_FILE, ended('b'), 3), shells('a', 'b')],
  among(40, true), among(40, false), among(31, false), among(32, false),
  // Only the newest are remembered, and one that is told again is new again.
  [put(SHELL_FILE, many(300)), shells(...around)],
  [put(SHELL_FILE, many(256)), shells(...around), ['append', SHELL_FILE, ended('id-1') + ended('more-1') + ended('more-2'), 1], shells(...around)],
];

export default {
  ...hooks,
  'terminated-shells': { platform: 'linux', now: '2026-01-01T00:00:00.000Z', files: () => ({}), call: onDisk(drain), inputs: each([...shellWalks, ...walks]) },
};
