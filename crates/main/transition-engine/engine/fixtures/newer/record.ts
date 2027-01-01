// What the desktop app answers since it changed after 0.74.0. Recorded from a clone of its repo.
import '../recordings/no-builtin-modules';
import type { Task } from '../../../../../../src/shared/types';
import { setRemoteGitResolver, type RemoteGitRunner } from '../../../../../../src/main/git/remote-git';
import { createOrphanWorktreeFacts } from '../../../../../../src/main/transition-engine/orphan-worktree-facts';
import { task } from '../recordings/rows';
import { HEAD, PROJECT, WORKTREES, fakeGit, markFiles } from '../recordings/worktree-folders';

interface FactsScenario {
  tasks?: Task[];
  /** The mark of each folder with a `.git`. Null is none, and false is one that cannot be read. */
  marks?: Record<string, string | null | false>;
  /** Files below the worktrees folder, for folders that have no `.git` of a worktree. */
  files?: string[];
  /** Files outside the project, by their whole path. */
  elsewhere?: string[];
  /** The folders the sweep asks about, in its order. */
  asks: string[];
  /** The ones a refused sweep counts. */
  orphans: string[];
  /** What git lists, and null when it cannot. */
  listing: string | null;
  onHost?: boolean;
}

async function askFacts({ tasks = [], asks, orphans, listing, onHost }: FactsScenario) {
  const git: string[] = [];
  const answer = (args: readonly string[]) => { git.push(args.join(' ')); return listing; };
  fakeGit(answer);
  setRemoteGitResolver(onHost ? () => ({
    run: async (args: readonly string[]) => {
      const stdout = answer(args);
      return { code: stdout === null ? 128 : 0, stdout: Buffer.from(stdout ?? ''), stderr: 'fatal' };
    },
  }) as unknown as RemoteGitRunner : null);
  const told: string[] = [];
  const { log, warn } = console;
  console.log = (line: string) => { told.push(`INFO ${line}`); };
  console.warn = (line: string) => { told.push(`WARN ${line}`); };
  try {
    const facts = createOrphanWorktreeFacts(PROJECT, tasks);
    const keeps: Array<string | null> = [];
    for (const name of asks) {
      const folder = `${WORKTREES}/${name}`;
      if (await facts.keepsForMark(folder, name)) keeps.push('mark');
      else keeps.push(await facts.keepsForeignWorktree(folder, name) ? 'foreign' : null);
    }
    const gitForTheSweep = [...git];
    return { keeps, kept: facts.keptCount(), told, gitForTheSweep, counts: await facts.refusalCounts(orphans), git };
  } finally {
    Object.assign(console, { log, warn });
    setRemoteGitResolver(null);
  }
}

const listed = (...paths: string[]) => paths.map((path) => `worktree ${path}\nHEAD ${'a'.repeat(40)}\ndetached\n\n`).join('');

const FACTS: FactsScenario[] = [
  { asks: [], orphans: [], listing: '' },
  {
    tasks: [
      task({ id: 'known', worktree_folder: '1' }),
      task({ id: 'live', worktree_path: `${WORKTREES}/900` }),
      task({ id: 'unnamed', worktree_path: '/' }),
      task({ id: 'empty', worktree_path: '', worktree_folder: '' }),
    ],
    marks: { 1: null, 2: 'known', 3: 'elsewhere', 4: false, 5: '  ', 6: ' known ', 7: 'KNOWN' },
    asks: ['1', '2', '3', '4', '5', '6', '7'],
    orphans: ['1', '2', '5', '6', 'fix-login', '12a', '\u0663', '007'],
    listing: listed(PROJECT, `${WORKTREES}/1`, `${WORKTREES}/6`, `${WORKTREES}/gone`),
  },
  // Git lists leftovers with a name of ours too, and is not asked about them.
  { marks: { 1: null, '7-1a2b3c4d': null, 'fix-login-1a2b3c4d': null }, asks: ['1', '7-1a2b3c4d', 'fix-login-1a2b3c4d'], orphans: ['1'], listing: listed(`${WORKTREES}/1`) },
  // A mark decides before the name does.
  { marks: { spike: 'elsewhere', login: false }, asks: ['spike', 'login'], orphans: [], listing: '' },
  // A `.git` of its own, of a worktree git lists, of one it does not list, and of another repository.
  {
    marks: { spike: null, 'spike-20261230': null, pruned: null }, files: ['other-repo/.git/HEAD', 'other-repo/README.md'],
    asks: ['spike', 'spike-20261230', 'pruned', 'other-repo'], orphans: ['1'], listing: listed(`${WORKTREES}/spike`),
  },
  // Worktrees further down, and folders whose names only begin the same.
  {
    marks: { 'fix/login': null, 'a/b/c': null }, files: ['fi/x', 'fix-ups/x', 'notes/x', 'listed-without-git/x'],
    asks: ['a', 'fi', 'fix', 'fix-ups', 'listed-without-git', 'notes', 'not-there'], orphans: ['notes', 'listed-without-git', 'fix', 'not-there'],
    listing: listed(PROJECT, `${WORKTREES}/fix/login`, `${WORKTREES}/a/b/c`, `${WORKTREES}/listed-without-git`, `${WORKTREES}/not-there/login`, '/elsewhere/notes/login'),
  },
  // Git cannot say. It is asked once all the same, and a worktree further down is not seen.
  { marks: { spike: null, 'fix/login': null }, files: ['notes/x', 'plans/x'], asks: ['fix', 'notes', 'plans', 'spike'], orphans: ['fix', 'notes', 'plans'], listing: null },
  // The project moved, or a container made the worktree, so git lists a path that is gone.
  {
    marks: { 'fix/login': null }, files: ['tools/x', 'gone/x', '1/x'], asks: ['fix', 'gone', 'tools'], orphans: ['1', 'gone', 'tools'],
    listing: listed('/old/repo', '/old/repo/.kangentic/worktrees/fix/login', '/old/.kangentic/worktrees/5/.kangentic/worktrees/1', '/old/repo/.kangentic/worktrees/gone/login', '/old/tools/x'),
  },
  // Another project's worktree that is still there says nothing about the folder of the same name here.
  {
    files: ['notes/x/y'], elsewhere: ['/other/.kangentic/worktrees/notes/x/y'], asks: ['notes'], orphans: ['notes'],
    listing: listed(PROJECT, '/other/.kangentic/worktrees/notes/x'),
  },
  // Other line ends, and entries with no blank line between them.
  {
    marks: { 1: null, 2: null, 3: null, 4: null, 5: null }, asks: ['1', '2', '3', '4', '5'], orphans: ['1', '2', '3', '4', '5', '6'],
    listing: `worktree ${WORKTREES}/1\r\nHEAD a\r\n\r\nworktree ${WORKTREES}/2\u2028worktree ${WORKTREES}/3\n\n worktree ${WORKTREES}/4\nworktree \n\nworktree\n\nworktree ${WORKTREES}/6\nworktree ${WORKTREES}/5\n`,
  },
  // A host prints its own paths, and a `.git` in the stand-in says nothing.
  {
    files: ['2/x', 'spike/x', 'fix/x', 'fi/x', 'notes/x', 'own/.git'], asks: ['2', 'fi', 'fix', 'notes', 'own', 'spike'], orphans: ['1', '2', '3', '4', 'notes'], onHost: true,
    listing: listed('/home/dev/project', '/home/dev/project/.kangentic/worktrees/2', '/home/dev/other/3', '/home/dev/.kangentic/worktrees/14',
      '/home/dev/project/.kangentic/worktrees/spike', '/home/dev/project/.kangentic/worktrees/fix/login', '/home/dev/other/notes'),
  },
  { files: ['1/x', 'spike/x'], asks: ['1', 'spike'], orphans: ['1'], onHost: true, listing: null },
];

export default {
  'orphan-worktree-facts': {
    call: askFacts,
    inputs: FACTS.map((scenario) => [scenario]),
    files: ({ marks = {}, files = [], elsewhere = [] }: FactsScenario) => ({
      ...HEAD,
      ...Object.fromEntries([...files.map((file) => `${WORKTREES}/${file}`), ...elsewhere].map((file) => [file, 'x'])),
      ...Object.assign({}, ...Object.entries(marks).map(([name, mark]) => markFiles(`${WORKTREES}/${name}`, mark))),
    }),
    platform: 'linux',
  },
};
