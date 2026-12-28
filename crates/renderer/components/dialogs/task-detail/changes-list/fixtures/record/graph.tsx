// The first drawing of the commit graph. `tests/recorded/graph.rs` draws it with the same properties. What it shows
// after its first answer has the marks of the tip, the base and the pull request, and is compared by the walks.
import { drawn } from '../../../../../../../../scripts/port-record-page';
import { pieces } from '../../../../forms/fixtures/record/pieces';
import type { ReactElement } from 'react';
import { CommitGraphPanel, type StaticCommitHistory } from '../../../../../../../../src/renderer/components/dialogs/task-detail/graph/CommitGraphPanel';
import { CommitGraphSvg, laneColor } from '../../../../../../../../src/renderer/components/dialogs/task-detail/graph/CommitGraphSvg';
import { layoutCommitGraph } from '../../../../../../../../src/renderer/lib/commit-graph-layout';
import { DEFAULT_TASK } from './task';
import type { GitCommitGraphCommit } from '../../../../../../../../src/shared/types';

const nothing = () => {};
const markup = (element: ReactElement) => pieces(drawn(element));

const commit = (hash: string, parents: string[] = [], change: Partial<GitCommitGraphCommit> = {}): GitCommitGraphCommit => ({
  hash, shortHash: hash.slice(0, 7), parents, authorName: 'Ada', authorTimestamp: '2020-01-01T00:00:00.000Z', subject: `Subject of ${hash}`, ...change,
});
const line = [commit('aaaaaaaaaa', ['bbbbbbbbbb']), commit('bbbbbbbbbb', ['cccccccccc']), commit('cccccccccc')];
const cut = [commit('aaaaaaaaaa', ['bbbbbbbbbb']), commit('bbbbbbbbbb', ['not-here'])];
const merged = [commit('m', ['a', 'b']), commit('a', ['c']), commit('b', ['c', 'd']), commit('d', ['c']), commit('c', ['gone', 'gone-too'])];
const wide = [commit('w', ['1', '2', '3', '4', '5', '6', '7', '8', '9']), ...['1', '2', '3', '4', '5', '6', '7', '8', '9'].map((hash) => commit(hash, ['end'])), commit('end')];
const odd = [
  commit('aaaaaaaaaa', ['bbbbbbbbbb'], { subject: 'fix: "quotes" & <é>', webUrl: 'https://example.com/a' }), commit('bbbbbbbbbb', ['cccccccccc'], { subject: '', webUrl: null }),
  commit('cccccccccc', [], { authorName: '', authorTimestamp: '', webUrl: '' }), commit('dddddddddd', [], { authorTimestamp: 'not a time' }),
];
/** The dates are read against this moment, so a recording made next year is the same one. */
const NOW = Date.parse('2026-01-02T03:04:05.000Z');
const atNow = (draw: () => string[]) => {
  const now = Date.now;
  Date.now = () => NOW;
  try { return draw(); } finally { Date.now = now; }
};
const history = (commits: GitCommitGraphCommit[], truncated = false, webProviderName: string | null = null): StaticCommitHistory => ({ commits, truncated, webProviderName });

export default {
  'lane-color': { call: (lane: number) => laneColor(lane), inputs: [[0], [1], [7], [8], [17]] },
  'commit-graph-svg': {
    call: (commits: GitCommitGraphCommit[], tipHash: string | null, maxLanes: number | null) => markup(<CommitGraphSvg layout={layoutCommitGraph(commits)} tipHash={tipHash} maxLanes={maxLanes ?? undefined} />),
    inputs: [
      [[], null, null], [line, 'aaaaaaaaaa', null], [line, 'not-here', 3], [cut, null, null], [merged, 'b', null], [merged, 'm', 1], [wide, 'w', null], [wide, 'w', 3],
    ] as [GitCommitGraphCommit[], string | null, number | null][],
  },
  'commit-graph-panel': {
    call: (given: StaticCommitHistory | null, selectedCommit: string | null, compact: boolean) => atNow(() => markup(
      <CommitGraphPanel
        projectPath="/mock/project" baseBranch="main" onSelectCommit={nothing} selectedCommit={selectedCommit} compact={compact} staticHistory={given ?? undefined}
        task={{ ...DEFAULT_TASK, pr_number: 12, head_sha: 'aaaaaaaaaa' }}
      />,
    )),
    inputs: ([
      [null, null], [history([]), null], [history(line), null], [history(line), 'bbbbbbbbbb'], [history(line, true), 'not-here'], [history([line[0]], true), null], [history(wide), 'w'],
      [history(odd, false, 'GitHub'), null], [history(odd, false, ''), null], [history(odd), null],
    ] as [StaticCommitHistory | null, string | null][]).flatMap(([given, selected]) => [[given, selected, false], [given, selected, true]] as [StaticCommitHistory | null, string | null, boolean][]),
  },
};
