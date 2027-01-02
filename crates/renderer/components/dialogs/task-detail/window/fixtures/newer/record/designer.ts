// A window while the Designer of its task works, asks or waits.
import type { Step } from '../../../../../../../hooks/fixtures/record/page';
import { header, moves, openViews } from '../../record/header';
import { designerScenes, showSession, shows } from '../../record/hooks';
import { task } from '../../record/small';

/** This header names the columns of a card by their board. No scene here has one. */
const play = (played: Step[]) => header(played.map((step): Step => (step[0] === 'show' ? ['show', { ...(step[1] as object), moveTargets: { own: [], others: [] } }] : step)));

/** The button that pauses, over what the task's agent does. Each task's Designer is in another state: `use_designer_state` of the tests. */
const pause = (id: string): [Step[]] => {
  const show = (change: object): Step => ['show', { task: task({ id }), artifactsProjectId: 'p1', isSessionActive: true, ...change }];
  const open = { artifactsOpen: true };
  return [[
    show({ isIdle: true, turnEnded: true }), show({ isIdle: true }), show({ isThinking: true }), show({ isIdle: true, turnEnded: true, toggling: true }), show({ isIdle: true, turnEnded: true, ...open }), show({ isIdle: true, ...open }), show({ isQueued: true }), ['gone'],
  ]];
};

const live = { id: 'live', taskId: 'task-1', projectId: 'p1', pid: null, status: 'running', shell: 'bash', cwd: '/mock/project', startedAt: '2026-10-20T17:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null };
/** Without a Designer: a turn that ended, a question, and one of which nothing is known yet. */
const alone = [{ live: 'thinking' }, { live: 'idle' }, { live: 'permission' }, {}].map((activity): Step[] => [['sessions', [live], { activity }], ['draw', shows()], ['read']]);
const notRunning = ['queued', 'suspended'].map((status): Step[] => [['sessions', [{ ...live, status }], { activity: { live: 'idle' } }], ['draw', shows()], ['read']]);

export default {
  'open-artifacts': { call: play, inputs: openViews },
  'moves-to-a-column': { call: header, inputs: moves },
  'pause-mark': { call: play, inputs: ['task-1', 'task-asks', 'task-waits', 'task-none'].map(pause) },
  'session-state': { call: showSession, inputs: [...designerScenes, ...alone, ...notRunning].map((played): [Step[]] => [played]) },
};
