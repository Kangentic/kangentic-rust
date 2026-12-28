import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import type { OwnerReply } from '../../../../../../src/main/agent/shared/agent-reply';
import { recordKangenticTyped, resetTypedMessageLedgerForTest } from '../../../../../../src/main/automations/turn-end/typed-message-ledger';
import { retrievalClient } from '../../../../../../src/main/retrieval/retrieval-client';
import {
  APPROVAL_READ_INTERVAL_MS, APPROVAL_READ_WAIT_MS, conversationFactsOf, resetOwnerApprovalForTest, resolveOwnerApproval, type ApprovalSessions, type ApprovalTask,
} from '../../../../../../src/main/running-work-approval/owner-approval';

/** What one read of the conversation gives: replies, no marker in it, or a failure. */
type Read = OwnerReply[] | null | 'fails';
interface Step {
  /** Calls made side by side, each with its tasks. */
  calls: ApprovalTask[][];
  /** One answer for each read, the last one for every later read. */
  reads?: Read[];
  /** The conversation the session has from now on. */
  conversation?: string | null;
  /** What Kangentic types into the terminal before the calls. */
  typed?: string;
  /** Time that goes by before the calls. */
  later?: number;
}

const task = (taskId: string, displayId: number, projectId = 'home'): ApprovalTask => ({ taskId, displayId, projectId });
const first = task('t1', 212);
const second = task('t2', 214);
const mobile = task('m1', 212, 'mobile');
const unnamed = task('u1', 9, 'gone');

const one = 'This resets 1 running task. Any progress will be lost.\n- Task #212\nDo you want to proceed?';
const two = 'This resets 2 running tasks. Any progress will be lost.\n- Task #212\n- Task #214\nDo you want to proceed?';
const says = (text: string, shown = one): OwnerReply => ({ kind: 'message', text, shown });
const picks = (text: string, question = one): OwnerReply => ({ kind: 'answer', text, question, shown: '' });
const stops: OwnerReply = { kind: 'interrupt', shown: one };
const ask: Step = { calls: [[first]] };
const askBoth: Step = { calls: [[first, second]] };
const answered = (...replies: OwnerReply[]): Step => ({ calls: [[first]], reads: [replies] });

const runs: Step[][] = [
  [ask],
  [askBoth],
  [{ calls: [[mobile]] }, { calls: [[unnamed]] }],
  [ask, answered(says('yes')), ask],
  [ask, answered(picks('Yes')), ask],
  [ask, answered(says('no')), ask],
  [ask, answered(says('go ahead')), answered(says('yes'))],
  [ask, answered(says('yes'), stops)],
  [ask, answered(says('yes'), says('wait'))],
  [ask, answered(says('yes', 'Shall I rename the column?'))],
  [ask, answered()],
  [ask, { calls: [[first]], reads: [[], [], [says('yes')]] }],
  [ask, { calls: [[first]], reads: [null] }],
  [ask, { calls: [[first]], reads: [null, 'fails', [says('Yes')]] }],
  [ask, { calls: [[first]], reads: ['fails'] }],
  [ask, { calls: [[first]], reads: [[says('yes')]], typed: 'yes' }],
  [ask, { calls: [[first]], reads: [[says('yes'), stops]], typed: 'yes' }],
  [ask, { calls: [[first]], reads: [[says('yes')]], typed: 'Review the branch.' }],
  [ask, { calls: [[second]] }, { calls: [[first], [second]], reads: [[says('yes', two)]] }],
  [ask, { calls: [[first], [first]], reads: [[says('yes')]] }],
  [askBoth, { calls: [[second]], reads: [[says('yes, but only #212', two)]] }, { calls: [[first]], reads: [[says('yes, but only #212', two)]] }],
  [askBoth, { calls: [[first]], reads: [[says('yes, but leave #215 running', two)]] }, { calls: [[second]], reads: [[says('yes', two)]] }],
  [askBoth, { calls: [[first, second]], reads: [[picks('Yes')]] }],
  [ask, answered(says('yes')), { calls: [[second]] }],
  [ask, { calls: [[second]], later: 120_000 }, { calls: [[second]], later: 120_001 }, { calls: [[task('t3', 215)]], later: 120_001 }],
  [ask, { calls: [[mobile]] }],
  // One more task runs by the time the owner has said yes to the first.
  [ask, { calls: [[first, second]], reads: [[says('yes')]] }, { calls: [[first, second]], reads: [[says('yes', two)]] }],
  [ask, { calls: [[first]], conversation: 'c2', reads: [[says('yes')]] }],
  [{ calls: [[first]], conversation: null }, { calls: [[first]], conversation: '' }],
  [ask, { calls: [[first]], reads: [[]] }, answered(says('yes'))],
];

type Changes = { transient?: boolean; workflowId?: string; shellFor?: { kind: 'task'; taskId: string }; designAgentFor?: string };

/** Runs the steps on one app. Its clock moves only while something waits, and its markers count up. */
const run = async (steps: Step[]) => {
  resetOwnerApprovalForTest();
  resetTypedMessageLedgerForTest();
  const session = { id: 's1', projectId: 'home', taskId: 'made-up', agentSessionId: 'c1' as string | null, cwd: '/mock/project', transient: true };
  const sessions = {
    getSession: (id: string) => (id === 's1' ? session : undefined), getSessionAgentName: () => 'reader', getSessionCliTarget: () => null, getAgentReportedTranscriptPath: () => null, currentTurnAnchor: () => null,
  } as unknown as ApprovalSessions;
  const reader = { sessionType: 'reader_agent', parseTranscriptWindow: () => undefined, locateSessionHistoryFile: () => undefined, readQueuedUserMessages: () => undefined };
  const real = { get: agentRegistry.get, list: agentRegistry.list, call: retrievalClient.call, now: Date.now, setTimeout: globalThis.setTimeout };
  let clock = 1_000_000;
  let reads: Read[] = [];
  let readCount = 0;
  agentRegistry.get = () => reader as never;
  agentRegistry.list = () => [];
  retrievalClient.call = (async () => {
    const read = reads[Math.min(readCount++, reads.length - 1)];
    if (read === 'fails') throw new DOMException('the test stopped it', 'AbortError');
    return read;
  }) as never;
  Date.now = () => clock;
  // Calls side by side wait together, so the clock moves once for all of them.
  const waiting: { at: number; resume: () => void }[] = [];
  globalThis.setTimeout = ((resume: () => void, wait: number) => {
    waiting.push({ at: clock + wait, resume });
    real.setTimeout(() => {
      const next = waiting.shift();
      if (!next) return;
      clock = next.at;
      next.resume();
    }, 0);
  }) as never;
  try {
    const results: { approvals: unknown[]; reads: number; waited: number }[] = [];
    for (const step of steps) {
      if (step.conversation !== undefined) session.agentSessionId = step.conversation;
      if (step.typed) recordKangenticTyped(sessions, 's1', step.typed);
      clock += step.later ?? 0;
      reads = step.reads ?? [];
      readCount = 0;
      const start = clock;
      const projectNameOf = (id: string) => ({ home: 'kangentic', mobile: 'kangentic-mobile' })[id] ?? null;
      const approvals = await Promise.all(step.calls.map((tasks) => resolveOwnerApproval({ sessions, projectNameOf }, 's1', tasks)));
      results.push({ approvals, reads: readCount, waited: clock - start });
    }
    const markers: string[] = [];
    return JSON.parse(JSON.stringify(results).replace(/approval-[0-9a-f]{12}/g, (marker) => {
      if (!markers.includes(marker)) markers.push(marker);
      return `approval-${(markers.indexOf(marker) + 1).toString(16).padStart(12, '0')}`;
    }));
  } finally {
    Object.assign(agentRegistry, { get: real.get, list: real.list });
    retrievalClient.call = real.call;
    Date.now = real.now;
    globalThis.setTimeout = real.setTimeout;
  }
};

const readers = ['parseTranscriptWindow', 'locateSessionHistoryFile', 'readQueuedUserMessages'];
const facts = (changes: Changes & { agentSessionId?: string | null } | null, declared: string[] | null) => {
  const { get } = agentRegistry;
  const adapter = declared && { sessionType: 'reader_agent', ...Object.fromEntries(declared.map((name) => [name, () => undefined])) };
  agentRegistry.get = () => (adapter ?? undefined) as never;
  try {
    return conversationFactsOf({
      getSession: () => (changes ? { id: 's1', projectId: 'home', taskId: 't', agentSessionId: 'c1', cwd: '/mock/project', ...changes } : undefined),
      getSessionAgentName: () => 'reader', getSessionCliTarget: () => null, getAgentReportedTranscriptPath: () => '/mock/transcript.jsonl',
    } as never, 's1');
  } finally {
    agentRegistry.get = get;
  }
};

export default {
  'approval-read-times': { call: () => [APPROVAL_READ_WAIT_MS, APPROVAL_READ_INTERVAL_MS], inputs: [[]] },
  'resolve-owner-approval': { call: run, inputs: runs.map((steps) => [steps]) },
  'conversation-facts': {
    call: facts,
    inputs: [[{}, readers], [{ transient: true }, readers], [{ agentSessionId: null }, readers], [{ agentSessionId: '' }, readers], [null, readers], [{}, null], ...readers.map((name) => [{}, readers.filter((other) => other !== name)] as [Changes, string[]])],
  },
};
