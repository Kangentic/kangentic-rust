// `writeLockfile` asks Electron for the version of the app, which a recording cannot answer. Its cases are in
// src/preview/lockfile.rs.
import { readLockfile, removeLockfile } from '../../../src/devtools/main/lockfile';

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
  noVersion: JSON.stringify(without('kangenticVersion')),
};

export default {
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
