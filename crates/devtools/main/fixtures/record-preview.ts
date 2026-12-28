// `writeLockfile` asks Electron for the version of the app, which a recording cannot answer. Its cases are in
// tests/recordings/preview.rs.
import fs from 'node:fs';
import { readLockfile, removeLockfile } from '../../../../src/devtools/main/lockfile';

const whole = {
  pid: 4242,
  port: 51234,
  worktreePath: '/repo/é',
  projectRoot: '/repo',
  projectId: 'project-1',
  startedAt: '2026-11-05T00:00:00.000Z',
  kangenticVersion: '0.74.0',
};

const without = (key: string): Record<string, unknown> =>
  Object.fromEntries(Object.entries(whole).filter(([name]) => name !== key));

/** One project for each way a lockfile can be. */
const lockfiles: Record<string, string> = {
  whole: JSON.stringify(whole),
  halfPid: JSON.stringify({ ...whole, pid: 1.5 }),
  broken: '{ "pid": 4242, ',
  empty: '',
  list: JSON.stringify(Object.values(whole)),
  null: 'null',
  twice: `{"pid":"x",${JSON.stringify(whole).slice(1)}`,
  textPid: JSON.stringify({ ...whole, pid: '4242' }),
  noPort: JSON.stringify(without('port')),
  // What another version may add, and values nobody checks.
  more: JSON.stringify({ ...whole, port: 70000, channel: 'beta', extra: { a: [1, null] } }),
  halfEmoji: JSON.stringify({ ...whole, projectId: '\ud83d' }),
  noVersion: JSON.stringify(without('kangenticVersion')),
};

/** The team's board, and what goes over it in a preview. The original loads here, because it looks at files as it loads. */
async function cheapOverrides(team: string): Promise<string | null> {
  const { forcePreviewCheapModels } = await import('../../../../src/devtools/main/ephemeral-projects');
  fs.writeFileSync('/clone/kangentic.json', team);
  await forcePreviewCheapModels('/clone');
  return fs.promises.readFile('/clone/kangentic.local.json', 'utf-8').catch(() => null);
}

const board = (columns: unknown): [string] => [JSON.stringify({ version: 1, columns })];

export default {
  'cheap-overrides': {
    call: cheapOverrides,
    platform: 'linux',
    files: { '/clone/readme.md': '' },
    inputs: [
      board([
        { id: 'one', name: 'To Do', permissionMode: 'plan' },
        { id: 'two', name: 'Planning', permissionMode: 'plan', modelOverride: 'opus' },
        { id: 'three', name: 'Executing', permissionMode: 'auto', effortOverride: 'xhigh' },
        { name: 'Executing', permissionMode: 'auto' },
        { id: 'four', name: 'Code Review', permissionMode: 'auto' },
        { id: 'five', name: 'executing' },
        { id: '', permissionMode: null },
        { id: 6, name: 'Planning' },
        'text', 7,
      ]),
      board([]), board([{ name: 'To Do' }]), board({ id: 'one' }), board([{ id: 'one' }, null]),
      ['null'], ['[]'], ['7'], ['{ broken'], [''],
    ],
  },
  'read-lockfile': {
    call: readLockfile,
    platform: 'linux',
    files: Object.fromEntries(Object.entries(lockfiles).map(([name, text]) => [`/${name}/.kangentic/preview.lock`, text])),
    inputs: [...Object.keys(lockfiles).map((name) => [`/${name}`]), ['/absent']],
  },
  'remove-lockfile': {
    call: removeLockfile,
    platform: 'linux',
    files: {
      '/repo/.kangentic/devtools-shots/old.png': 'png',
      '/repo/.kangentic/config.json': '{}',
      '/repo/.kangentic/preview.lock': 'an earlier one',
    },
    inputs: [['/repo'], ['/absent']],
  },
};
