// What the desktop app does in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import { electronAPI, settle } from '../record/page';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { derivePanelSessions } from '../../../../../../src/renderer/utils/panel-sessions';
import { toastProjectFolderLeft, toastWorktreeFolderLeft } from '../../../../../../src/renderer/utils/project-folder-toast';
import type { ProjectFolderLeft } from '../../../../../../src/shared/types';

const session = (id: string, taskId: string, change: object = {}) => ({ id, taskId, projectId: 'p', status: 'running', ...change });
const sessions = [session('s1', 't1'), session('s2', 't2'), session('s3', 't3', { transient: true }), session('s4', 't4', { status: 'exited' }), session('s5', 't5', { projectId: 'q' })];
const given = (otherBoardTaskIds: string[], change: object = {}) => [{
  sessions, currentProjectId: 'p', dialogSessionIds: [], remoteDetailTaskIds: [], mobileTerminalStreamedSessionIds: [], ...change, otherBoardTaskIds: new Set(otherBoardTaskIds),
}];

/** The toast, and what a click on it shows. */
async function folderLeft(of: 'project' | 'worktree', left: ProjectFolderLeft) {
  const log: string[] = [];
  electronAPI.shell = { showItemInFolder: async (path: string) => { log.push(`show ${path}`); } };
  useToastStore.setState({ toasts: [] });
  (of === 'project' ? toastProjectFolderLeft : toastWorktreeFolderLeft)(left);
  const [{ title, message, variant, reported, persistent, onOpen }] = useToastStore.getState().toasts;
  onOpen?.();
  await settle();
  return [{ title, message, variant, ...(reported ? { reported } : {}), persistent: persistent === true, opens: log }];
}
const lefts: ProjectFolderLeft[] = [
  { path: '/home/dev/x', reported: false },
  { path: 'C:\\Users\\dev\\{x} <b/>', reported: true },
  { path: '/home/dev/x/.kangentic', reported: false, blockedPath: '/home/dev/x/.kangentic/out/locked {y}' },
  { path: 'C:\\Users\\dev\\x', reported: true, blockedPath: 'C:\\Users\\dev\\x\\cache\\<b/>.txt' },
  { path: '/home/dev/x', reported: false, blockedPath: '/home/dev/x/a\\b' },
  // No name at the end: it is the folder that the text names then.
  { path: '/home/dev/x', reported: false, blockedPath: '/home/dev/x/y/' },
];

export default {
  'folder-left': { call: folderLeft, inputs: (['project', 'worktree'] as const).flatMap((of) => lefts.map((left): [typeof of, ProjectFolderLeft] => [of, left])) },
  'panel-sessions': {
    call: (input: Parameters<typeof derivePanelSessions>[0]) => {
      const { active, owned, visible } = derivePanelSessions(input);
      return { active: active.map(({ id }) => id), owned: [...owned], visible: visible.map(({ id }) => id) };
    },
    inputs: [
      given([]), given(['t1']), given(['t1', 't2']), given(['t5', 'gone']),
      // A session of another board that has a window is still that window's.
      given(['t1'], { dialogSessionIds: ['s1'] }), given(['t2'], { remoteDetailTaskIds: ['t1', 't2'] }), given(['t2'], { mobileTerminalStreamedSessionIds: ['s2'] }),
    ],
  },
};
