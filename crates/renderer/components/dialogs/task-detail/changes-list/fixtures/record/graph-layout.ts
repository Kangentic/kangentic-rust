/** Which lane each commit of a history is drawn in. */
import { layoutCommitGraph } from '../../../../../../../../src/renderer/lib/commit-graph-layout';

const commit = (hash: string, ...parents: string[]) => ({ hash, parents });

export default {
  'layout-commit-graph': {
    call: layoutCommitGraph,
    inputs: [
      [],
      [commit('c3', 'c2'), commit('c2', 'c1'), commit('c1')],
      [commit('m', 'a', 'b'), commit('a', 'c'), commit('b', 'c'), commit('c')],
      [commit('o', 'x', 'y', 'z'), commit('x'), commit('y'), commit('z')],
      [commit('c2', 'c1'), commit('c1', 'c0-below-floor')],
      [commit('m1', 'a1', 'shared'), commit('m2', 'a2', 'shared'), commit('x', 'y'), commit('y'), commit('a1'), commit('a2'), commit('shared')],
      [commit('a', 'b'), commit('b'), commit('c', 'd'), commit('d')],
      [commit('a', 'b'), commit('c', 'b'), commit('d', 'b'), commit('b'), commit('e', 'f', 'g')],
      [commit('a', 'b', 'b'), commit('b', 'a'), commit('a')],
      [commit('a', 'b', 'a')],
    ].map((commits) => [commits]),
  },
};
