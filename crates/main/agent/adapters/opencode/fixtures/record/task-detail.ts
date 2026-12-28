import { DetailOwnerRegistry } from '../../../../../../../src/main/task-detail/detail-owner-registry';
import type { DetailHost, OwnedDetail } from '../../../../../../../src/main/task-detail/detail-owner-registry';
import { isTaskLeftOpenInBackground } from '../../../../../../../src/main/task-detail/left-open-task-windows';

type Step =
  | { do: 'open'; window: number; host: DetailHost; project: string; task: string }
  | { do: 'sync'; window: number; host: DetailHost; details: string[] }
  | { do: 'release'; window: number };

const detailOf = (key: string): OwnedDetail => ({ projectId: key.split('/')[0], taskId: key.split('/')[1] });

function ownership(steps: Step[]) {
  const registry = new DetailOwnerRegistry();
  return steps.map((step) => {
    const answer = step.do === 'open'
      ? registry.resolveOpen({ projectId: step.project, taskId: step.task, requesterWebContentsId: step.window, requesterHost: step.host })
      : step.do === 'sync'
        ? registry.syncOwned(step.window, step.host, step.details.map(detailOf))
        : registry.releaseAllFor(step.window);
    return {
      answer: answer ?? null,
      snapshot: registry.snapshot(),
      elsewhere: registry.ownedElsewhere(1),
      owner: registry.ownerOf('p', 'a'),
      size: registry.size,
    };
  });
}

const open = (window: number, host: DetailHost, task = 'a', project = 'p'): Step => ({ do: 'open', window, host, project, task });
const sync = (window: number, host: DetailHost, ...details: string[]): Step => ({ do: 'sync', window, host, details });
const release = (window: number): Step => ({ do: 'release', window });

const TASK = 'task-1';
const savedWindow = (fields: object) => ({ taskId: TASK, title: 'Left open', state: 'floating', ...fields });
const layout = (windows: unknown, version: unknown = 1) => ({ p: { version, windows, tileTree: null, focusedTaskId: null } });
const left = (layouts: unknown, front: string | null = 'front', project = 'p', task = TASK) => [layouts, front, project, task];

export default {
  'detail-owners': {
    call: ownership,
    inputs: [
      [[open(1, 'monitor'), sync(1, 'monitor', 'p/a'), open(1, 'board'), sync(1, 'board', 'p/a'), sync(1, 'monitor')]],
      [[sync(1, 'board', 'p/a'), open(2, 'monitor'), open(1, 'board'), sync(1, 'board')]],
      [[sync(3, 'task-pop-out', 'p/a'), open(1, 'board'), open(2, 'workflows'), sync(1, 'board', 'p/a')]],
      [[sync(1, 'board', 'p/a', 'p/b', 'q/a'), sync(2, 'monitor', 'q/a', 'p/c'), release(1), release(1), release(9)]],
      [[sync(1, 'board', 'p/a', 'p/b', 'p/c'), sync(1, 'board', 'p/c', 'p/a'), sync(2, 'monitor', 'p/a'), sync(1, 'board', 'p/a', 'p/c', 'p/d')]],
      [[sync(1, 'board', 'p/a', 'p/a'), sync(1, 'board', 'p/a'), sync(1, 'board')]],
      [[sync(1, 'board'), open(1, 'board', 'x', 'q'), sync(1, 'workflows', 'p/é🚀')]],
    ],
  },
  'task-left-open': {
    call: isTaskLeftOpenInBackground,
    inputs: [
      left(layout([savedWindow({ kind: 'task-detail' })])),
      left(layout([savedWindow({ kind: 'task-detail' })]), null),
      left(layout([savedWindow({ kind: 'task-detail' })]), 'p'),
      left(layout([savedWindow({})])),
      left(layout([savedWindow({ kind: 'conversation' })])),
      left(layout([savedWindow({ kind: 'command-terminal' })])),
      left(layout([savedWindow({ kind: 'conversation' }), savedWindow({ kind: 'retired' })])),
      left(layout([savedWindow({ kind: null })])),
      left(layout([null, 5, 'text', [], savedWindow({})])),
      left(layout([null, 5, 'text', []])),
      left(layout(null)), left(layout({})), left(layout('text')), left(layout([])),
      left(layout([savedWindow({})], 2)), left(layout([savedWindow({})], '1')), left(layout([savedWindow({})], null)),
      left(layout([savedWindow({ taskId: 'other' })])),
      left(layout([savedWindow({})]), 'front', 'other'),
      left({ p: null }), left({}), left(undefined),
    ] as Parameters<typeof isTaskLeftOpenInBackground>[],
  },
};
