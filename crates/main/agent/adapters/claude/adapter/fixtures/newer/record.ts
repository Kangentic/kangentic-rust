// What the desktop app at d1b1d8652 does, which is newer than 0.74.0. Record it with `--original <clone>`.
import '../record/without-original-fs-starts';
import '../../../../../../../../src/main/git/original-fs';
import '../record/without-original-fs-ends';
import { apply, each, onDisk, type Step } from '../record/disk';
import { newer as hooks } from '../record/hooks';
import { resolveBackgroundTaskOutputFile } from '../../../../../../../../src/main/agent/adapters/claude/background-task-output';
import type { StoredCliTarget } from '../../../../../../../../src/shared/types';
import { at, drain, ended, SHELL_FILE, shells, shellWalks, storedWsl, type AskShells } from '../record/places';

type Walk = (Step | AskShells)[];
const put = (file: string, text = 'output', seconds = 0): Step => ['put', file, text, seconds];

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

type OutputCase = [Step[], string, string, StoredCliTarget | null, string | null];
const outputFile = onDisk((steps: Step[], cwd: string, shellId: string, cliTarget: StoredCliTarget | null, reportedPath: string | null) => {
  steps.forEach(apply);
  return resolveBackgroundTaskOutputFile({ cwd, shellId, cliTarget, reportedPath });
});
const [HEX, OLD] = ['/tmp/claude/d2de7f4d8522912b/s-1/tasks', '/tmp/claude/-w/s-1/tasks'];
const both = [put(`${HEX}/b1.output`), put(`${OLD}/b1.output`)];
const linux: OutputCase[] = [
  // The path that was told wins, also when the file is not there. Nobody looks for it in a folder with such a name.
  ...[`${HEX}/b1.output`, null, '', '/gone/tasks/b1.output'].flatMap((told): OutputCase[] => [[both, '/w', 'b1', null, told], [[put(`${HEX}/b1.output`)], '/w', 'b1', null, told]]),
  // Not absolute, another command's, in another folder, or a path of Windows.
  ...['tasks/b1.output', `${HEX}/b2.output`, '/tmp/b1.output', '/b1.output', 'b1.output', `${HEX}/b1.output/`, '/tmp/Tasks/b1.output', 'C:\\Temp\\tasks\\b1.output', '/tmp/x\\tasks\\b1.output', '/tmp/tasks/B1.output', '/tasks/b1.output'].flatMap((told): OutputCase[] => [[both, '/w', 'b1', null, told], [[], '/w', 'b1', null, told]]),
  // The id of the command is checked first.
  [both, '/w', '../b1', null, '/tmp/tasks/../b1.output'], [both, '/w', '', null, '/tmp/tasks/.output'],
];
const ssh = { kind: 'ssh', hostId: 'host-1', home: '/home/dev', shellName: 'bash', localHome: 'C:\\mirror', roots: [] } as StoredCliTarget;
const lost = { ...storedWsl, homeUnc: undefined, uncRoot: undefined } as unknown as StoredCliTarget;
const WINDOWS_OLD = put('C:/Temp/claude/C--work-my-app/s-1/tasks/b1.output');
const WSL_OLD = put('//wsl.localhost/Ubuntu/tmp/claude/C--work-my-app/s-1/tasks/b1.output');
const windows: OutputCase[] = ['C:\\Temp\\claude\\d2de\\s\\tasks\\b1.output', 'C:/Temp/claude/d2de/s/tasks/b1.output', 'C:tasks\\b1.output', '\\\\server\\share\\tasks\\b1.output', '/tmp/claude-1000/d2de/s/tasks/b1.output', null]
  .flatMap((told) => [null, storedWsl, ssh, lost].map((target): OutputCase => [[WINDOWS_OLD, WSL_OLD], 'C:\\work\\my.app', 'b1', target, told]));
// The path of a real Claude Code 2.1.358, and the folder it worked in.
windows.push([[], 'C:\\Users\\dev\\probe\\project', 'be9prqggh', null, 'C:\\Users\\dev\\AppData\\Local\\Temp\\claude\\d2de7f4d8522912b\\00000000-0000-4000-8000-000000000001\\tasks\\be9prqggh.output']);

export default {
  ...hooks,
  'task-output-told-linux': { platform: 'linux', files: () => ({}), call: outputFile, inputs: linux },
  'task-output-told-win32': { platform: 'win32', files: () => ({}), call: outputFile, inputs: windows },
  'terminated-shells': { platform: 'linux', now: '2026-01-01T00:00:00.000Z', files: () => ({}), call: onDisk(drain), inputs: each([...shellWalks, ...walks]) },
};
