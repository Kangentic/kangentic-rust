// The parts that draw nothing.
import { scopeForGroup, stagingPaths, toLiveScope } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/changes-scope';
import { FILE_STATUS_CONFIG } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/file-status';
import type { GitDiffStatus } from '../../../../../../../../src/shared/types';

export default {
  'to-live-scope': { call: toLiveScope, inputs: [['staged'], ['working'], ['branch'], [undefined]] },
  'scope-for-group': { call: scopeForGroup, inputs: (['working', 'branch'] as const).flatMap((scope) => (['staged', 'changes'] as const).map((group) => [scope, group] as const)) },
  'staging-paths': {
    call: (paths: string[], files: [string, string?][]) => stagingPaths(paths, files.map(([path, oldPath]) => ({ path, ...(oldPath === undefined ? {} : { oldPath }) }))),
    inputs: [[['new', 'edit'], [['new', 'old'], ['edit']]], [['edit', 'gone'], [['new', 'old'], ['edit']]], [['new', 'old'], [['new', 'old']]], [['new'], [['new', '']]], [[], []]] as [string[], [string, string?][]][],
  },
  'file-status': {
    call: (status: GitDiffStatus) => {
      const { icon, colorClass, label } = FILE_STATUS_CONFIG[status];
      return { icon: (icon as unknown as { displayName: string }).displayName, colorClass, label: label.message, context: (label as { context?: string }).context };
    },
    inputs: Object.keys(FILE_STATUS_CONFIG).map((status) => [status as GitDiffStatus]),
  },
};
