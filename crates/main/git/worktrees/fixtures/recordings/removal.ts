import { assertRemovedWorktreeEntry, asideTimeOf } from '../../../../../../src/main/git/removed-worktrees';
import {
  decideOwnership,
  type OwnershipFacts,
  type ProjectOwnerMarker,
} from '../../../../../../src/main/project-ownership/project-ownership';

const messageOf = (check: () => void): string | null => {
  try {
    check();
    return null;
  } catch (error) {
    return (error as Error).message;
  }
};

const refusal = (projectPath: string, entryPath: string) =>
  messageOf(() => assertRemovedWorktreeEntry(projectPath, entryPath));

const ENTRIES = [
  '5-mabc-123456', '..5', '...', '..', '.', '', 'a/b', '../worktrees/5', '../../..', 'a/..', 'a/../b', '../removed-worktrees/a',
];

const markers = (mine: string, theirs: string, project: string, other: string): Array<ProjectOwnerMarker | null> => [
  null,
  { token: 'one', database: mine, projectPath: project },
  { token: 'one', database: mine, projectPath: other },
  { token: 'one', database: theirs, projectPath: project },
  { token: 'one', database: theirs, projectPath: other },
  { token: 'one', database: mine.toUpperCase(), projectPath: project },
  { token: 'one', database: theirs, projectPath: `${project.toUpperCase()}/.` },
];

/** Every set of facts for a marker, one case per token of the database. */
const facts = (projectPath: string, databasePath: string, marker: ProjectOwnerMarker | null): OwnershipFacts[][] =>
  [null, 'one', 'two'].map((databaseToken) =>
    Array.from({ length: 16 }, (_, bits) => ({
      marker,
      projectPath,
      databasePath,
      databaseToken,
      markerDatabaseExists: (bits & 1) !== 0,
      hasTasks: (bits & 2) !== 0,
      sharesFolderEntry: (bits & 4) !== 0,
      folderEmpty: (bits & 8) !== 0,
    })));

const decideAll = (all: OwnershipFacts[]) => all.map(decideOwnership);

export const recordings = {
  'removed-entry-win32': {
    call: refusal,
    inputs: [
      ...ENTRIES.map((entry) => ['C:\\repo', `C:\\repo\\.kangentic\\removed-worktrees\\${entry}`]),
      ['C:\\repo', 'c:/REPO/.kangentic/removed-worktrees/a'],
      ['C:\\repo', 'D:\\repo\\.kangentic\\removed-worktrees\\a'],
      ['C:\\repo', 'C:\\repo\\.kangentic\\removed-worktrees\\a\\b'],
    ],
    platform: 'win32',
  },
  'removed-entry-linux': {
    call: refusal,
    inputs: [
      ...ENTRIES.map((entry) => ['/repo', `/repo/.kangentic/removed-worktrees/${entry}`]),
      ['/repo', '/REPO/.kangentic/removed-worktrees/a'],
      ['/repo', '/repo/.kangentic/removed-worktrees/a\\b'],
    ],
    platform: 'linux',
  },
  'aside-time': {
    call: asideTimeOf,
    inputs: [
      '5-mjuhr400-0a1b2c', '5-mjuhr3zz-0a1b2c', 'fix-login-mabcdefg-ffffff', 'fix-the-login-abcdef', 'a-mjuhr400-0A1b2c',
      'a-MJUHR400-0a1b2c', 'a-mjuhr400-0a1b2', 'a-mjuhr400-0a1b2c3', '-mjuhr400-0a1b2c', 'mjuhr400-0a1b2c', 'a--0a1b2c', '',
      'a-mjuhr400-0a1b2c\n', 'a-mjuhr_400-0a1b2c', 'a-mjuhr400-0a1b2g',
    ].map((name) => [name]),
  },
  'base-36': {
    call: (value: number) => value.toString(36),
    inputs: [0, 35, 36, 1767225600000, 1790000000123].map((value) => [value]),
  },
  'ownership-win32': {
    call: decideAll,
    inputs: markers('C:\\data\\mine.db', 'C:\\data\\theirs.db', 'C:\\project', 'C:\\other')
      .flatMap((marker) => facts('C:\\project', 'C:\\data\\mine.db', marker)).map((all) => [all]),
    platform: 'win32',
  },
  'ownership-linux': {
    call: decideAll,
    inputs: markers('/data/mine.db', '/data/theirs.db', '/project', '/other')
      .flatMap((marker) => facts('/project', '/data/mine.db', marker)).map((all) => [all]),
    platform: 'linux',
  },
};
