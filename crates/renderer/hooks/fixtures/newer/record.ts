// What the desktop app does in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import { mount } from '../record/hooks';
import { play, type Step } from '../record/page';
import { A1, A2, frame, playCycle, task, world } from '../record/panels';
import { cycleEntries } from '../../../utils/board/fixtures/record/progress';
import { useAddProject } from '../../../../../src/renderer/hooks/useAddProject';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSshStore } from '../../../../../src/renderer/stores/ssh-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';

const probe = (change: object = {}) => ({ exists: true, isDirectory: true, isGitRepo: true, isInsideWorktree: false, hasCommits: true, currentBranch: 'main', suggestedName: 'Code', alreadyRegisteredProjectId: null, ...change });
const [SELECT, PROBE, GIT, OPEN, ADD, GROUP, FOLD] = ['dialog.selectFolder', 'projects.probePath', 'projects.ensureGit', 'projects.open', 'projects.openByPath', 'projects.setGroup', 'projectGroups.setCollapsed'];

const playAddProject = (steps: Step[]) => play(steps, ({ note }) => {
  const { electronAPI: { projects, projectGroups } } = globalThis as unknown as { electronAPI: Record<'projects' | 'projectGroups', Record<string, (...values: unknown[]) => unknown>> };
  useProjectStore.setState({
    groups: [], probePath: projects.probePath, ensureGit: projects.ensureGit, openProject: projects.open, openProjectByPath: projects.openByPath,
    setProjectGroup: projects.setGroup, toggleGroupCollapsed: projectGroups.setCollapsed,
  } as never);
  useSshStore.setState({ hosts: [], openAddProjectChooser: (groupId?: string) => note('chooser', ...(groupId === undefined ? [] : [groupId])) } as never);
  useToastStore.setState({ addToast: ((toast: { variant: string; reported?: boolean }) => { note('toast', toast.variant === 'error' ? { ...toast, reported: toast.reported ?? false } : toast); return 'toast'; }) as never });
  const adding = mount(useAddProject, undefined);
  return {
    start: (groupId?: string) => { void adding.result().startAddProject(groupId); },
    'start here': (groupId?: string) => { void adding.result().startLocalAddProject(groupId); },
    hosts: (count: number) => useSshStore.setState({ hosts: Array.from({ length: count }, () => ({})) } as never),
    groups: (folded: Record<string, boolean>) => useProjectStore.setState({ groups: Object.entries(folded).map(([id, is_collapsed]) => ({ id, is_collapsed })) } as never),
  };
});
const groups: Step = ['groups', { open: false, folded: true }];
const picked = (groupId?: string): Step[] => [groups, groupId === undefined ? ['start'] : ['start', groupId], ['answer', SELECT, '/work/code'], ['answer', PROBE, probe()]];
const known = (groupId?: string): Step[] => [groups, groupId === undefined ? ['start'] : ['start', groupId], ['answer', SELECT, '/work/code'], ['answer', PROBE, probe({ alreadyRegisteredProjectId: 'known' })]];
const ready = { ok: true, created: false, error: null };
const adds: Step[][] = [
  // With a host the choice comes first, and it keeps the group.
  [['hosts', 1], ['start', 'open'], ['start'], ['start here', 'open'], ['answer', SELECT, null]],
  [...picked('open'), ['answer', GIT, ready], ['answer', ADD, { id: 'new' }], ['answer', GROUP, null]],
  [...picked('folded'), ['answer', GIT, ready], ['answer', ADD, { id: 'new' }], ['answer', GROUP, null], ['answer', FOLD, null]],
  // What the user cannot see is told after the project has its place.
  [...picked('folded'), ['answer', GIT, { ...ready, created: true }], ['answer', ADD, { id: 'new' }], ['answer', GROUP, null], ['answer', FOLD, null]],
  [...picked('open'), ['answer', GIT, { ok: false, created: false, error: 'git is not installed' }], ['answer', ADD, { id: 'new' }], ['answer', GROUP, null]],
  // The group is gone by then, or the project did not come.
  [...picked('open'), ['answer', GIT, ready], ['groups', {}], ['answer', ADD, { id: 'new' }]],
  [...picked('open'), ['answer', GIT, ready], ['answer', ADD, null]],
  [...picked('open'), ['answer', GIT, ready], ['fail', ADD, 'busy']],
  [...picked(), ['answer', GIT, ready], ['answer', ADD, { id: 'new' }]],
  // A folder that is a project already joins the group when it opened.
  [...known('open'), ['answer', OPEN, 'opened'], ['answer', GROUP, null]],
  [...known('folded'), ['answer', OPEN, 'opened'], ['answer', GROUP, null], ['answer', FOLD, null]],
  [...known('open'), ['answer', OPEN, 'failed']],
  [...known(), ['answer', OPEN, 'opened']],
];

// Two boards, and a tab on each.
const twoBoards: Step = ['boards', ['home', 'other'], { [A1.taskId]: 'home', [A2.taskId]: 'other' }];
const cycles: [ReturnType<typeof world>, Step[]][] = [
  // The panel is read once the other board is drawn, and on the way back once more.
  [world({ sessions: [A1, A2] }), [twoBoards, ['state', { activeSessionId: A1.id }], ['next'], frame, frame, ['next'], frame, frame]],
  [world({ sessions: [A1, A2] }), [twoBoards, ['state', { activeSessionId: A1.id }], ['panel', { collapsed: true }], ['next'], ['panel', { rendered: false }], frame, frame]],
  // A window over the board moves no board.
  [world({ sessions: [A1, A2] }), [twoBoards, ['board windows', [task('w1', A1), task('w2', A2)]], ['focus', 'w1', true], ['next'], frame, frame]],
  // From the backlog, both wait for a picture of their own.
  [world({ sessions: [A1, A2] }), [twoBoards, ['state', { activeSessionId: A1.id }], ['view', 'backlog'], ['next'], frame, frame, frame]],
];

export default {
  'cycle-shortcuts': { call: playCycle, inputs: cycles },
  'project-cycle-order': cycleEntries['project-cycle-order'],
  'add-project': { call: playAddProject, inputs: adds.map((steps) => [steps]) },
};
