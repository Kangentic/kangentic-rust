// Which page a call means, over registries built step by step. The page's own address is the only thing the
// registry asks Electron for here, so that one read is replaced.
import { BrowserPaneRegistry } from '../../../../../../src/main/browser/browser-pane-registry';

type Step = [string, ...unknown[]];

const walk = (steps: Step[]): unknown[] => {
  const registry = new BrowserPaneRegistry();
  const live: Record<number, string> = {};
  let now = Date.UTC(2026, 0, 1);
  const realNow = Date.now;
  Date.now = () => now;
  (registry as unknown as { readLiveUrl: (entry: { webContentsId: number; url: string | null }) => string | null }).readLiveUrl =
    (entry) => live[entry.webContentsId] || entry.url;
  const heard: unknown[] = [];
  registry.setPaneRegisteredHandler((entry) => heard.push(['registered', entry.sessionId, registry.size]));
  registry.setPaneClosedHandler((entry, reason, deliberate) => heard.push(['closed', entry.sessionId, reason, deliberate, registry.size]));
  registry.onMembershipChange(() => heard.push(['changed', registry.size]));
  try {
    return steps.map(([name, ...values]) => {
      switch (name) {
        case 'wait': now += values[0] as number; return null;
        case 'live': live[values[0] as number] = values[1] as string; return null;
        case 'heard': return heard.splice(0);
        default: {
          const answer = (registry as unknown as Record<string, (...values: unknown[]) => unknown>)[name](...values);
          return answer instanceof Set ? [...answer] : structuredClone(answer) ?? null;
        }
      }
    });
  } finally {
    Date.now = realNow;
  }
};

const TERMINAL = 'command-terminal::p1::slot-1';
const OTHER_TERMINAL = 'command-terminal::p1::slot-2';
const DESIGNER = 'design-agent::task-a';

let guests = 0;
const open = (handle: string, taskId: string, changes: object = {}): Step => {
  guests += 1;
  return ['register', { handle, taskId, ownerSessionId: `sess-${taskId}`, projectId: 'p1', webContentsId: guests, url: `http://localhost/${handle}`, ...changes }];
};
const lane = { kind: 'lane' };
const resolve = (selector: object): Step => ['resolveTarget', { projectId: 'p1', ...selector }];

/** Every way a caller can ask, over one set of pages. */
const asked: Step[] = [
  {}, { projectId: null },
  ...['task-a', 'task-b', 'task-none', TERMINAL, OTHER_TERMINAL, DESIGNER, 'design-agent::task-none', ''].flatMap((callerTaskId) => [
    { callerTaskId }, { callerTaskId, projectId: null }, { callerTaskId, projectId: 'p2' },
    { callerTaskId, taskId: 'task-a' }, { callerTaskId, taskId: DESIGNER }, { callerTaskId, taskId: TERMINAL },
    { callerTaskId, sessionId: 'pane_a' }, { callerTaskId, sessionId: 'lane_d' }, { callerTaskId, sessionId: 'never' },
  ]),
  ...['sess-task-a', 'sess-none', ''].map((callerSessionId) => ({ callerSessionId })),
  { taskId: 'task-a', projectId: null }, { taskId: 'task-c' }, { taskId: 'task-c', projectId: null }, { taskId: 'task-none' }, { taskId: '' }, { sessionId: '' },
  { sessionId: 'pane_c' }, { sessionId: 'pane_c', projectId: null },
].map(resolve);

const worlds: Record<string, Step[]> = {
  empty: [],
  onePane: [open('pane_b', 'task-b')],
  manyPanes: [
    open('pane_a', 'task-a'), open('pane_b', 'task-b'), open('lane_a', 'task-a', lane), open('lane_d', DESIGNER, lane),
    open('pane_c', 'task-c', { projectId: 'p2' }), open('pane_t', TERMINAL),
  ],
  twoOfATask: [open('pane_a', 'task-a'), open('pane_a2', 'task-a'), open('lane_a', 'task-a', lane)],
  noProject: [open('pane_a', 'task-a', { projectId: null }), open('pane_n', 'task-n', { projectId: null })],
  oneNoProject: [open('pane_n', 'task-n', { projectId: null })],
  otherProject: [open('pane_a', 'task-a', { projectId: 'p2' })],
};

const REASONS = ['renderer-unmount', 'guest-destroyed', 'page-closed', 'self-heal-dead-guest', 'user-closed', 'lane-destroyed', 'idle-closed'];

export default {
  'resolve-target': {
    call: (_world: string, steps: Step[]) => walk(steps),
    inputs: Object.entries(worlds).map(([world, steps]) => [world, [...steps, ...asked]] as [string, Step[]]),
  },
  'retired-surfaces': {
    call: walk,
    inputs: [
      ...REASONS.map((reason): [Step[]] => [[
        open('pane_a', 'task-a'), ['unregister', 'pane_a', reason], ['wait', 29_499],
        resolve({ callerTaskId: 'task-a', sessionId: 'pane_a' }), resolve({ callerTaskId: 'task-a' }), resolve({ callerTaskId: 'task-b' }), resolve({ callerTaskId: 'task-a', projectId: 'p2' }),
      ]]),
      // The replacement is named with the address its page is on now.
      [[
        open('pane_a', 'task-a'), ['unregister', 'pane_a'], open('pane_new', 'task-a', { webContentsId: 1, url: null }),
        resolve({ callerTaskId: 'task-a', sessionId: 'pane_a' }), ['live', 1, 'http://localhost/moved'], resolve({ callerTaskId: 'task-a', sessionId: 'pane_a' }),
        open('lane_x', 'task-a', lane), resolve({ callerTaskId: 'task-a', sessionId: 'pane_a' }),
        resolve({ sessionId: 'pane_a' }), resolve({ callerTaskId: 'task-a', sessionId: 'pane_a', projectId: 'p2' }), resolve({ callerTaskId: DESIGNER, sessionId: 'pane_a' }),
      ]],
      ...[TERMINAL, DESIGNER].map((owner): [Step[]] => [[
        open('lane_g', owner, lane), ['unregister', 'lane_g', 'lane-destroyed'],
        ...[499, 59_000, 1, 60_000, 3_480_000, 60_000, 90 * 60_000].flatMap((wait): Step[] => [['wait', wait], resolve({ callerTaskId: owner, sessionId: 'lane_g' })]),
        resolve({ callerTaskId: 'task-a', sessionId: 'lane_g' }),
      ]]),
      [[
        open('pane_a', 'task-a'), open('pane_b', 'task-b'), ['unregister', 'pane_a', 'idle-closed'], ['unregister', 'pane_b', 'idle-closed'],
        ['forgetIdleClose', 'task-a'], resolve({ callerTaskId: 'task-a' }), resolve({ callerTaskId: 'task-b' }), resolve({ callerTaskId: 'task-a', sessionId: 'pane_a' }),
      ]],
      // Only the last 64 are remembered.
      [[
        ...Array.from({ length: 65 }, (_, index): Step[] => [open(`pane_${index}`, 'task-a'), ['unregister', `pane_${index}`]]).flat(),
        resolve({ callerTaskId: 'task-a', sessionId: 'pane_0' }), resolve({ callerTaskId: 'task-a', sessionId: 'pane_1' }),
      ]],
    ] as [Step[]][],
  },
  'registry-steps': {
    call: walk,
    inputs: [
      [[
        open('pane_a', 'task-a', { webContentsId: 1 }), ['heard'], ['get', 'pane_a'], ['wait', 5],
        ['register', { taskId: 'task-b', ownerSessionId: null, projectId: null, webContentsId: 1, url: null, visibility: 'parked' }], ['heard'],
        ['updateUrlByWebContentsId', 1, 'http://localhost/two'], ['updateUrlByWebContentsId', 9, 'x'], ['get', 'pane_a'],
        ['ownerKeyForWebContents', 1], ['ownerKeyForWebContents', 9], ['getByTaskId', 'task-a'], ['unregisterByWebContentsId', 9], ['heard'],
        ['unregisterByWebContentsId', 1], ['heard'], ['get', 'pane_a'],
      ]],
      [[
        open('pane_a', 'task-a', { webContentsId: 1 }), open('lane_a', 'task-a', { ...lane, webContentsId: 2, projectId: 'p2' }), open('lane_e', '', { ...lane, webContentsId: 3 }), ['heard'],
        ['taskIds'], ['getByTaskId', 'task-a'], ['getByTaskId', 'task-a', 'p2'], ['getByTaskId', 'task-a', null],
        ['markDeliberateClose', ['pane_a', 'lane_a']], ['unregister', 'pane_a', 'renderer-unmount'], ['unregister', 'pane_a', 'renderer-unmount'], ['heard'],
        open('pane_a', 'task-a', { webContentsId: 4 }), ['unregister', 'pane_a', 'user-closed'], ['heard'],
      ]],
      [[
        open('pane_a', 'task-a', { webContentsId: 1 }), ['wait', 10],
        ...['hidden', 'hidden', 'parked', 'showing'].flatMap((visibility): Step[] => [['wait', 10], ['setVisibility', 1, visibility], ['get', 'pane_a']]),
        ['setVisibility', 9, 'hidden'], ['wait', 10], ['touch', 'pane_a'], ['touch', 'gone'], ['get', 'pane_a'],
        ...[[800.4, 600.5], [800, 601], [0, 5], [0.4, 5], [-3, 5], [801, 601]].map(([width, height]): Step => ['setWidgetSize', 1, width, height]),
        ['setWidgetSize', 9, 1, 1], ['get', 'pane_a'],
      ]],
    ] as [Step[]][],
  },
};
