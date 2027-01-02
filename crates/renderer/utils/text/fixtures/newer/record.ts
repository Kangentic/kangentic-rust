// What the desktop app does in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import { derivePanelSessions } from '../../../../../../src/renderer/utils/panel-sessions';

const session = (id: string, taskId: string, change: object = {}) => ({ id, taskId, projectId: 'p', status: 'running', ...change });
const sessions = [session('s1', 't1'), session('s2', 't2'), session('s3', 't3', { transient: true }), session('s4', 't4', { status: 'exited' }), session('s5', 't5', { projectId: 'q' })];
const given = (otherBoardTaskIds: string[], change: object = {}) => [{
  sessions, currentProjectId: 'p', dialogSessionIds: [], remoteDetailTaskIds: [], mobileTerminalStreamedSessionIds: [], ...change, otherBoardTaskIds: new Set(otherBoardTaskIds),
}];

export default {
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
