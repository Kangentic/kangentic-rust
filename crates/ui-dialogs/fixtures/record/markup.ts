// What each component draws first, by the names `tests/markup.rs` uses.
import { drawn } from '../../../../scripts/port-record-page';
import { createElement as h } from 'react';
import type { ReactElement } from 'react';
import { DescriptionLimitNote } from '../../../../src/renderer/components/dialogs/DescriptionLimitNote';
import { IconPickerDialog } from '../../../../src/renderer/components/dialogs/IconPickerDialog';
import { LeftoverProcessesDialog } from '../../../../src/renderer/components/dialogs/LeftoverProcessesDialog';
import { ProjectPathMissingDialog } from '../../../../src/renderer/components/dialogs/ProjectPathMissingDialog';
import { TaskChangesDialog } from '../../../../src/renderer/components/dialogs/TaskChangesDialog';
import { WorktreePlacementControl } from '../../../../src/renderer/components/dialogs/WorktreePlacementControl';
import { useConfigStore } from '../../../../src/renderer/stores/config-store';
import { useLeftoverProcessesStore } from '../../../../src/renderer/stores/leftover-processes-store';
import { useProjectStore } from '../../../../src/renderer/stores/project-store';
import type { LeftoverProcess, LeftoverProcessReport, Project, Task } from '../../../../src/shared/types';

const ENTITIES: Record<string, string> = { '&quot;': '"', '&#x27;': "'", '&lt;': '<', '&gt;': '>', '&amp;': '&' };
const plain = (text: string) => text.replace(/&(quot|#x27|lt|gt|amp);/g, (entity) => ENTITIES[entity]);

/**
 * The markup as a list of tags and texts. The order and the case of attributes and extra spaces in a class say nothing.
 * In a browser React writes no `autofocus`. It gives the element the focus itself.
 */
const pieces = (html: string): string[] => (html.replace(/<!--.*?-->/g, '').match(/<[^>]*>|[^<]+/g) ?? []).flatMap((piece) => {
  if (!piece.startsWith('<')) return [plain(piece)];
  if (/^<\/(path|rect|circle|line|polyline|polygon|ellipse|input|img|br|col)>$/.test(piece)) return [];
  const name = /^<\/?[\w-]+/.exec(piece)?.[0] ?? '';
  const attributes = [...piece.matchAll(/([\w:-]+)="([^"]*)"/g)]
    .filter(([, key]) => key.toLowerCase() !== 'autofocus')
    .map(([, key, value]) => `${key.toLowerCase()}=${key === 'class' ? plain(value).split(/\s+/).filter(Boolean).join(' ') : plain(value)}`)
    .sort();
  return [[name, ...attributes].join(' | ')];
});
const draw = (element: ReactElement): string[] => pieces(drawn(element));

const nothing = () => {};
const project = (path: string) => ({ id: 'p', name: 'Sample "one"', path } as Project);
const task = (more: Partial<Task> = {}) => ({ id: 't', display_id: 7, title: 'Fix <login>', worktree_path: null, base_branch: null, ...more } as Task);
const changes = (given: Task, path: string | null, defaultBaseBranch = 'main') => () => {
  useProjectStore.setState({ currentProject: path === null ? null : project(path) });
  useConfigStore.setState((state) => ({ config: { ...state.config, git: { ...state.config.git, defaultBaseBranch } } }));
  return h(TaskChangesDialog, { task: given, onClose: nothing });
};
const missing = (missingPathProject: Project | null) => () => {
  useProjectStore.setState({ missingPathProject });
  return h(ProjectPathMissingDialog);
};
const left = (id: string, more: Partial<LeftoverProcess> = {}): LeftoverProcess => ({
  id, taskId: 'a', taskTitle: 'Fix login', pid: 48211, label: 'node (vite)', outcome: 'stopped', reason: null, place: 'worktree', ...more,
});
const kept = { outcome: 'kept', reason: 'shared' } as Partial<LeftoverProcess>;
const leftovers = (processes: LeftoverProcess[] | null, stoppingEnabled = true, stopStates: object = {}) => () => {
  const report: LeftoverProcessReport = { id: 'r', stoppingEnabled, processes: processes ?? [], reportedAt: '2026-11-02T09:00:00.000Z' };
  useLeftoverProcessesStore.setState({ reports: processes ? { r: report } : {}, openReportId: processes ? 'r' : null, stopStates });
  return h(LeftoverProcessesDialog);
};
const placement = (props: object) => () => h(WorktreePlacementControl, { value: 'worktree', onChange: nothing, blockedReason: null, ...props });
const picker = (props: object) => () => h(IconPickerDialog, { onClose: nothing, onSelect: nothing, selectedIcon: null, ...props });

const components: Record<string, () => ReactElement> = {
  ...Object.fromEntries([-1, 0, 1, 1234].map((overage) => [`limit ${overage}`, () => h(DescriptionLimitNote, { overage })])),
  'placement worktree': placement({}),
  'placement project': placement({ value: 'project' }),
  'placement blocked': placement({ blockedReason: 'Not a git repository' }),
  'missing none': missing(null),
  'missing': missing(project('/work/gone')),
  'changes no project': changes(task(), null),
  'changes empty path': changes(task(), ''),
  'changes': changes(task({ worktree_path: '/work/tree', base_branch: 'dev' }), '/work'),
  'changes default base': changes(task({ base_branch: '' }), '/work', 'trunk'),
  'changes no base': changes(task(), '/work', ''),
  'leftovers none': leftovers(null),
  'leftovers one task': leftovers([left('1'), left('2', { label: 'redis', ...kept }), left('3', { outcome: 'failed', place: 'project' })]),
  'leftovers stopped': leftovers([left('1')]),
  'leftovers off': leftovers([left('1', { outcome: 'kept' }), left('2', { outcome: 'kept', place: 'project' })], false),
  'leftovers tasks': leftovers([left('1', kept), left('2', { taskId: 'b', taskTitle: 'Add "menu"', ...kept }), left('3', kept), left('4', { taskId: 'b', taskTitle: 'Add "menu"' })]),
  'leftovers states': leftovers(['1', '2', '3', '4'].map((id) => left(id, kept)), true, { 1: 'stopping', 2: 'stopped', 3: 'ended', 4: 'failed' }),
  'icons loading': picker({}),
  'icons loading selected': picker({ selectedIcon: 'rocket', accentColor: '#22c55e' }),
  'icons loading required': picker({ hideNone: true }),
};

export const names = Object.keys(components);

/** A component that is loaded with its first drawing shows from the second one on. */
export async function markup(name: string) {
  draw(components.changes());
  await new Promise((resolve) => setImmediate(resolve));
  return draw(components[name]());
}
