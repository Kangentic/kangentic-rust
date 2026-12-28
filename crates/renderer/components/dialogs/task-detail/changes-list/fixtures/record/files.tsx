// The file list: its tree, its rows and its first drawing. `tests/recorded/files.rs` has the other side.
//
// Before a browser measures it, the list draws its first five rows. So no case here has more, and the walks compare longer ones.
import { drawn } from '../../../../../../../../scripts/port-record-page';
import { pieces } from '../../../../forms/fixtures/record/pieces';
import type { ComponentProps, ReactElement } from 'react';
import {
  FileTreePanel,
  // @ts-expect-error The recorder exports these too.
  DirectoryRowView, FileContextMenu, FileHistoryPopover, FileRowView, GroupRowView, SectionRowView, buildDirectoryTree, compareFiles, flattenTree, revealLabel, sortDirectoryTree,
} from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/FileTreePanel';
import { useConfigStore } from '../../../../../../../../src/renderer/stores/config-store';
import type { AppConfig, ChangesFileGroup, GitBranchSummaryResult, GitDiffFileEntry, GitDiffStatus } from '../../../../../../../../src/shared/types';

const nothing = () => {};
const markup = (element: ReactElement) => pieces(drawn(element));

const file = (path: string, status: GitDiffStatus = 'M', insertions = 1, deletions = 0, change: Partial<GitDiffFileEntry> = {}): GitDiffFileEntry => ({ path, status, insertions, deletions, ...(change.oldPath ? { oldPath: change.oldPath } : {}), binary: change.binary ?? false });
type Sort = AppConfig['diffFileSort'];
const sorts: Sort[] = ['name', 'status', 'size', 'ext'];

const mixed = [
  file('src/b.ts', 'M', 3, 1), file('README.md', 'D', 0, 40), file('src/lib/deep/z.rs', 'A', 10), file('src/lib/deep/A.rs', 'U', 10), file('src/file10.ts', 'R', 0, 0, { oldPath: 'src/old.ts' }), file('src/file2.ts', 'C', 2, 2),
  file('.gitignore', 'M', 1), file('src/.env.LOCAL', 'M', 1), file('src/no-dot', 'M', 1), file('src/é.ts', 'M', 1), file('src/f.TS', 'A', 1), file('docs/only/one.md', 'U', 5),
];
const trees: Record<string, GitDiffFileEntry[]> = {
  none: [], top: [file('b.ts'), file('a.ts')], oneFolder: [file('src/a/b/c.ts'), file('src/a/b/d.ts')], fork: [file('src/a/b/c.ts'), file('src/a/d/e/f.ts')], beside: [file('src/a/b/c.ts'), file('src/x.ts')], mixed, odd: [file('/rooted/a.ts'), file('a//b.ts'), file('')],
};

const folders = ['src', 'src/lib/deep', 'docs/only'];
const open = (group: ChangesFileGroup | null, paths: string[]) => paths.map((path) => `${group ?? ''}:${path}`);

const staging = { busy: false, disabledReason: null as string | null, stage: nothing, requestDiscard: nothing };
type Staging = Pick<typeof staging, 'busy' | 'disabledReason'>;
const stagingWith = (given: Staging | null) => given && { ...staging, ...given };
const free: Staging = { busy: false, disabledReason: null };
const busy: Staging = { busy: true, disabledReason: null };
const off: Staging = { busy: false, disabledReason: 'An agent is working' };

type Panel = ComponentProps<typeof FileTreePanel>;
type Given = Partial<Omit<Panel, 'viewedFiles' | 'staging' | 'selection'>> & { viewedFiles?: string[]; staging?: Staging; selection?: boolean; asksForScope?: boolean };
const summary = (change: Partial<GitBranchSummaryResult> = {}): GitBranchSummaryResult => ({ currentBranch: 'feature/a', ahead: 2, behind: 1, addsNothing: false, lastCommit: null, ...change });
const few = [file('src/a.ts', 'M', 3, 1), file('src/b.ts', 'A', 12), file('c.png', 'M', 0, 0, { binary: true })];
const same = [file('src/a.ts', 'M', 1)];

const panels: [Given, Partial<AppConfig>?][] = [
  [{}], [{ loaded: false }], [{ files: few, loaded: false }], [{ files: few }], [{ files: few }, { diffFlatList: true }], ...sorts.map((diffFileSort) => [{ files: few }, { diffFileSort, diffFlatList: true }] as [Given, Partial<AppConfig>]),
  [{ files: few }, { diffFileSort: 'new-order' as Sort }], [{ files: few, selectedFile: 'src/b.ts', totalInsertions: 15, totalDeletions: 1, viewedFiles: ['src/a.ts', 'gone.ts'] }], [{ files: same, totalInsertions: 1, viewedFiles: ['src/a.ts'] }], [{ files: few, totalDeletions: 3 }],
  [{ files: same, stagedFiles: [] }], [{ files: same, stagedFiles: [] }, { diffFlatList: true, diffFileSort: 'status' }], [{ files: [], stagedFiles: same, staging: free }], [{ files: same, stagedFiles: same, selectedFile: 'src/a.ts', selectedGroup: 'staged', staging: free }], [{ files: same, stagedFiles: same, selectedFile: 'src/a.ts' }, { diffFlatList: true, diffFileSort: 'status' }],
  [{ files: few, stagedFiles: [], pickedFiles: { group: 'changes', paths: ['src/a.ts', 'c.png'] }, selectedFile: 'src/a.ts', staging: off }], [{ files: same, stagedFiles: same, pickedFiles: { group: 'staged', paths: ['src/a.ts'] }, staging: busy }], [{ files: same, staging: free }],
  [{ branchSummary: summary() }], [{ branchSummary: summary({ currentBranch: null, ahead: 0, behind: 0 }), baseLabel: 'main', showsProjectFolder: true }], [{ branchSummary: summary(), baseLabel: 'v1', baseLabelCustom: true, baseLabelKind: 'tag' }], [{ branchSummary: summary(), baseLabel: 'abc', baseLabelKind: 'commit' }],
  [{ branchSummary: summary(), baseLabel: '' }], [{ branchSummary: summary(), showBranchHeader: false }], [{ branchSummary: null, baseLabel: 'main' }],
  [{ scope: 'working', asksForScope: true }], [{ scope: 'branch', asksForScope: true }], [{ scope: 'branch' }], [{ asksForScope: true }], [{ scope: 'branch', asksForScope: true, selection: true }],
];

/** The recorder's window has no size here, as a Rust test's has none. Where a menu stands is compared by the walks. */
const inNoWindow = (draw: () => string[]) => {
  const { innerWidth, innerHeight } = window;
  Object.assign(window, { innerWidth: 0, innerHeight: 0 });
  try { return draw(); } finally { Object.assign(window, { innerWidth, innerHeight }); }
};
type Menu = { group: ChangesFileGroup | null; status: GitDiffStatus; staging: Staging | null; targets: number; worktreePath?: string; projectPath?: string; opensWindow?: boolean; hasHistory?: boolean };
const menu = (change: Partial<Menu> = {}): Menu => ({ group: 'changes', status: 'M', staging: free, targets: 1, worktreePath: '/mock/worktree', projectPath: '/mock/project', opensWindow: true, hasHistory: true, ...change });

const directoryRow = (depth: number) => ({ kind: 'directory', key: 'dir:src/a', name: 'src/a', fullPath: 'src/a', expansionKey: ':src/a', depth, hasChildren: true });
const fileRow = (entry: GitDiffFileEntry, depth = 0, group: ChangesFileGroup | null = null) => ({ kind: 'file', key: 'file', file: entry, depth, group });

export default {
  'directory-tree': {
    call: (files: GitDiffFileEntry[], sort: Sort) => sortDirectoryTree(buildDirectoryTree(files), sort),
    inputs: Object.values(trees).flatMap((files) => sorts.map((sort) => [files, sort] as [GitDiffFileEntry[], Sort])),
  },
  'file-order': {
    call: (files: GitDiffFileEntry[], sort: Sort) => [...files].sort((left, right) => compareFiles(left, right, sort)).map((entry) => entry.path),
    inputs: sorts.map((sort) => [mixed, sort] as [GitDiffFileEntry[], Sort]),
  },
  'flat-tree': {
    call: (files: GitDiffFileEntry[], expanded: string[], group: ChangesFileGroup | null) => {
      const rows: unknown[] = [];
      flattenTree(sortDirectoryTree(buildDirectoryTree(files), 'name'), 0, new Set(expanded), rows, group);
      return rows;
    },
    inputs: [
      [[], [], null], [mixed, [], null], [mixed, open(null, folders), null], [mixed, open(null, ['src']), null], [mixed, open(null, ['src/lib/deep']), null], [mixed, open('staged', folders), 'staged'], [mixed, open('staged', folders), 'changes'],
      [trees.oneFolder, [], 'staged'], [trees.oneFolder, open('staged', ['src/a/b']), 'staged'], [trees.top, [], null],
    ] as [GitDiffFileEntry[], string[], ChangesFileGroup | null][],
  },
  'group-row': {
    call: (status: GitDiffStatus, count: number, first: boolean) => markup(<GroupRowView row={{ kind: 'group', key: 'group', status, count }} first={first} />),
    inputs: (['A', 'M', 'D', 'R', 'C', 'U'] as const).map((status, index) => [status, index * 60, index === 0] as [GitDiffStatus, number, boolean]),
  },
  'section-row': {
    call: (group: ChangesFileGroup, first: boolean, given: Staging | null) => markup(<SectionRowView row={{ kind: 'section', key: 'section', group, count: 3 }} first={first} staging={stagingWith(given)} />),
    inputs: (['staged', 'changes'] as const).flatMap((group) => [null, free, busy, off].map((given) => [group, given === null, given] as [ChangesFileGroup, boolean, Staging | null])),
  },
  'directory-row': {
    call: (row: ReturnType<typeof directoryRow>, expanded: boolean) => markup(<DirectoryRowView row={row} expanded={expanded} onToggle={nothing} />),
    inputs: [[directoryRow(0), true], [directoryRow(3), false]] as [ReturnType<typeof directoryRow>, boolean][],
  },
  'file-row': {
    call: (row: ReturnType<typeof fileRow>, isSelected: boolean, isPicked: boolean, viewed: boolean, flat: boolean) =>
      markup(<FileRowView row={row} isSelected={isSelected} isPicked={isPicked} viewed={viewed} flat={flat} onRowClick={nothing} onToggleViewed={nothing} onContextMenu={nothing} />),
    inputs: [
      ...mixed.map((entry, index) => [fileRow(entry, index % 3), false, false, false, false]), [fileRow(mixed[0], 0, 'staged'), true, false, false, false], [fileRow(mixed[0], 0, 'changes'), true, true, true, true], [fileRow(mixed[0]), false, true, false, true],
      [fileRow(file('a "b" & <c>.ts', 'M', 0, 7)), false, false, true, true], [fileRow(file('a.png', 'M', 9, 7, { binary: true })), false, false, false, false],
    ] as [ReturnType<typeof fileRow>, boolean, boolean, boolean, boolean][],
  },
  'file-tree-panel': {
    call: ({ viewedFiles, staging: given, selection, asksForScope, ...props }: Given, config: Partial<AppConfig> = {}) => {
      const before = useConfigStore.getState().config;
      useConfigStore.setState({ config: { ...before, ...config } });
      try {
        return markup(
          <FileTreePanel
            files={[]} selectedFile={null} totalInsertions={0} totalDeletions={0} {...props} onSelect={nothing} onToggleViewed={nothing} onPickFiles={nothing}
            viewedFiles={new Set(viewedFiles)} staging={stagingWith(given ?? null)} selection={selection ? <i>selection</i> : undefined} onScopeChange={asksForScope ? nothing : undefined}
          />,
        );
      } finally {
        useConfigStore.setState({ config: before });
      }
    },
    inputs: panels,
  },
  'file-context-menu': {
    call: ({ group, status, staging: given, targets, worktreePath, projectPath, opensWindow, hasHistory }: Menu) => inNoWindow(() => markup(
      <FileContextMenu
        state={{ file: file('src/a.ts', status), group, x: 300, y: 200 }} worktreePath={worktreePath} projectPath={projectPath} staging={stagingWith(given)} stageTargets={Array.from({ length: targets }, (_, index) => `${index}.ts`)}
        hasStagedEdits={false} onOpenInNewWindow={opensWindow ? nothing : undefined} onViewHistory={hasHistory ? nothing : undefined} onClose={nothing}
      />,
    )),
    inputs: [
      menu(), menu({ targets: 3 }), menu({ group: 'staged' }), menu({ group: 'staged', targets: 2 }), menu({ group: null }), menu({ staging: null }), menu({ staging: busy }), menu({ staging: off }), menu({ status: 'D' }),
      menu({ worktreePath: undefined }), menu({ worktreePath: undefined, projectPath: undefined }), menu({ opensWindow: false, hasHistory: false }), menu({ opensWindow: false, hasHistory: false, staging: null }), menu({ group: null, hasHistory: false }),
    ].map((given) => [given] as const),
  },
  'reveal-label': {
    call: (platform: string) => {
      const api = window.electronAPI as { platform: string };
      const before = api.platform;
      api.platform = platform;
      try { return revealLabel(); } finally { api.platform = before; }
    },
    inputs: [['win32'], ['darwin'], ['linux']],
  },
  'file-history-popover': {
    call: (path: string) => inNoWindow(() => markup(<FileHistoryPopover state={{ file: file(path), x: -5, y: -7 }} projectPath="/mock/project" onSelectCommit={nothing} onClose={nothing} />)),
    inputs: [['src/a "b".ts'], ['top.ts']],
  },
};
