/** When the app says that an agent waits, and with which words. */
import { endsOwnCallTurn, resolveIdleToast } from '../../../../../src/renderer/utils/idle-toast';

/** Every way to pick one value from each list. */
const everyWay = (...lists: readonly unknown[][]): unknown[][] =>
  lists.reduce<unknown[][]>((ways, list) => ways.flatMap((way) => list.map((value) => [...way, value])), [[]]);

const activities = ['thinking', 'idle', 'permission'];
const reasons = [
  null,
  { kind: 'turn-active' },
  { kind: 'tool', pendingCount: 1, currentTool: null },
  { kind: 'idle', since: 1 },
  { kind: 'idle', since: 1, inOwnCall: true },
  { kind: 'idle', since: 1, inOwnCall: false },
  { kind: 'permission', since: 1 },
  { kind: 'permission', since: 1, waitKind: 'question' },
  { kind: 'permission', since: 1, waitKind: 'approval' },
];
const toastInput = (state: unknown, previousState: unknown, reason: unknown, taskTitle: unknown) => ({
  state, previousState, reason, taskTitle, enabled: true, isCurrentProject: true, transient: false,
  ownedByDetailSurface: false, sessionIdShort: 'abc12345', endsOwnCall: false, inRunningWorkflow: false,
});
const quiet = [{ enabled: false }, { isCurrentProject: false }, { transient: true }, { ownedByDetailSurface: true }, { endsOwnCall: true }, { inRunningWorkflow: true }];

export default {
  'idle-toast': {
    call: (input: unknown) => resolveIdleToast(input as Parameters<typeof resolveIdleToast>[0]),
    inputs: [
      ...everyWay(activities, [undefined, ...activities], reasons, [undefined, 'Fix <0/> {it}']).map(([state, previous, reason, title]) => toastInput(state, previous, reason, title)),
      ...everyWay(['idle', 'permission'], quiet).map(([state, change]) => ({ ...toastInput(state, 'thinking', null, 'Fix it'), ...(change as object) })),
    ].map((input) => [input]),
  },
  'ends-own-call-turn': { call: (reason: unknown) => endsOwnCallTurn(reason as never), inputs: reasons.map((reason) => [reason]) },
};
