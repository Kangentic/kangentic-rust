// The rules a workflow goes by: final lines, step conditions, the memory gate and what recovery keeps.
import { mock } from 'node:test';
import { resolveMoveTarget } from '../../../../src/main/automations/move-target';
import { hasFinalLine } from '../../../../src/main/automations/row-guards';
import { createLowMemoryLatch, memoryHeadroom, updateLowMemoryLatch } from '../../../../src/main/diagnostics/host-memory';
import * as efforts from '../../../../src/main/workflows/workflow-agent-effort';
import { workflowAgentSessionRecord } from '../../../../src/main/workflows/workflow-agent-record';
import { MAX_WORKFLOW_TASKS } from '../../../../src/main/workflows/workflow-limits';
import { PACE_MS, TURN_WAIT_MS, WorkflowMemoryGate } from '../../../../src/main/workflows/workflow-memory-gate';
import { WORKFLOW_NEEDS_OWNER_LINE, needsOwnerQuestion } from '../../../../src/main/workflows/workflow-needs-owner';
import { WORKFLOW_NO_CHANGES_LINE, noChangesReason } from '../../../../src/main/workflows/workflow-no-changes';
import * as recovery from '../../../../src/main/workflows/workflow-recovery-state';
import { columnExitRows, describeStepRoute, forwardMoveRowNames, isSendBackOnly, stepExitVerdict, workflowBlockerConditions, workflowStepCondition } from '../../../../src/main/workflows/workflow-step-condition';
import { automationMoveTargetName, automationMovesTask } from '../../../../src/shared/automations/automation-manifest';
import type { ColumnAutomation, HostMemorySample } from '../../../../src/shared/types';
import { board, columnOf, route } from './board';

const replies = [
  null, '', '   \n', 'Done.', 'é🚀',
  'I compared both.\n\nNeeds owner: keep the old export, or drop it?', '- **Needs owner:** which of the two layouts?', 'needs OWNER - ship behind a flag?', 'Done with the analysis.\nNeeds owner:', 'Needs owner',
  'If I needed you I would write "Needs owner: x".\n\nCarrying on with the tests.', 'Needs ownership review before merge.', 'Reviewed the diff.\nNeeds owner sign-off is not required here.', 'Needs-owner: pick A?', 'Needs  owner: pick A?', '**Needs owner**: `a` or `b`?',
  '1. Needs owner: numbered?', '> Needs owner: quoted?', '## Needs owner: heading?', 'needsowner: one word', 'Needs owner: ... ', 'Needs owner. ', 'Needs owner!?', 'Needs owner: **', 'Needs owner -- two', 'Needs owner - ', 'Needs owner\u00a0: a space that does not break', 'Needs owner: é🚀 _why_ ~~now~~',
  'He needs owner: x', '"Needs owner: x"', 'Needs owner: a\r\n\r\n', 'Needs owner: a\r', 'Needs owner: a\u2028b', '```\nNeeds owner: fenced\n```', 'NEEDS OWNER: \u212a',
  'I read the handler.\n\nNo changes needed: the route already returns 404.', '- **No changes needed:** already fixed by the last release', 'no CHANGES needed - the setting exists', 'No change needed: the setting exists', 'Checked.\r\n\r\nNo changes needed: already fixed\r\n', 'Checked.\nNo changes needed: already fixed\r',
  'I will not write "No changes needed: x" here.\n\nCarrying on with the tests.', 'No changes needed.', '**No changes needed**', 'No changes needed:', 'No changes needed: **', 'No changes needed to the schema, so I went on to the handler.', 'There are no changes needed: the route is fine.', 'no-changes-needed: hyphens', 'nochanges needed: x', 'No changes needed: . ', 'No changes needed: é🚀 _why_',
  WORKFLOW_NEEDS_OWNER_LINE, WORKFLOW_NO_CHANGES_LINE,
];

const routes = [
  route(), route('executing', 'executing'), route('code-review', 'code-review'), route(null, null, ['testing']), route(null, null, ['planning', 'testing']), route('executing', 'testing', ['code-review']), route('testing', 'executing'), route('gone', 'gone', ['gone']), route(null, null, ['planning', 'executing', 'code-review', 'testing', 'merge']),
];

const exit = (finalLine: string, target: string | null, source = 'agent', conditionHold: object | null = null) => ({ finalLine, source, target, conditionHold });
const BACK = exit('Verdict: Blocked', 'executing');
const ON = exit('Verdict: Ready', 'testing');
const SIGNED = exit('*signed off*', 'testing', 'user');
const held = (reason: string | null) => exit('Findings: applied', 'testing', 'agent', { kind: 'not-met', rowName: 'On to Testing', reason });
const unasked = exit('Findings: applied', 'testing', 'agent', { kind: 'unasked', rowName: 'On to Testing' });
const rowSets = [
  [], [ON], [BACK], [BACK, ON], [SIGNED], [BACK, SIGNED], [exit('*start over*', 'executing', 'user')], [BACK, exit('Verdict: Blocked', 'testing')], [exit('Verdict: Blocked', null), ON], [exit('Verdict: Ready', null)], [BACK, exit('Verdict: Ready', null)],
  [exit('---', 'executing')], [exit('---', 'testing')], [exit('Ready for *', 'done')], [exit('Verdict: Ready', 'merge')], [exit('Verdict: Ready', 'code-review')], [BACK, exit('!Design: waiting on you\n!Design: shelved', 'testing')],
  [held('milestones 2 to 7 are not built')], [held(null)], [held('  \u00a0 ')], [held(' trimmed ')], [unasked], [held('no'), exit('Findings: *', 'testing')], [held('no'), exit('Findings: *', 'executing')], [unasked, held('later')],
];
const exitReplies = [null, '   \n', 'Verdict: Ready', '### Summary\n\n**verdict: ready**', 'Verdict: Blocked', 'No changes to review.', 'signed off', 'Ready for testing', 'Design: shelved', 'Still to build.\n\nFindings: applied', `Verdict: ${'é🚀'.repeat(80)}`];

const automation = (id: string, values: object = {}): ColumnAutomation => ({
  id, swimlane_id: 'code-review', name: `Row ${id}`, type: 'move_to_column', trigger: 'turn_end', position: 0, enabled: true, config: { targetColumn: 'Testing' }, condition: null, final_line: 'Verdict: Ready', text_match_source: 'agent', filter: null, max_runs: null, created_at: 't', updated_at: 't', ...values,
} as ColumnAutomation);
const automations = [
  automation('forward'), automation('back', { config: { targetColumn: 'Executing' }, final_line: 'Verdict: Blocked' }), automation('user', { text_match_source: 'user' }), automation('gone', { config: { targetColumn: 'Nowhere' } }), automation('next', { config: {} }), automation('no-line', { final_line: null }), automation('blank-line', { final_line: ' ' }),
  automation('message', { type: 'send_message', config: { message: 'x' } }), automation('done', { config: { targetColumn: 'Done' } }), automation('itself', { config: { targetColumn: 'Code Review' } }), automation('script', { type: 'run_script', config: { script: 'x' } }), automation('held', { condition: 'Is it?' }),
];

const GIB = 1024 ** 3;
const sample = (remainingGib: number, values: object = {}): HostMemorySample => ({ ts: 't', platform: 'win32', commitLimitBytes: 64 * GIB, commitRemainingBytes: remainingGib * GIB, physicalTotalBytes: 32 * GIB, physicalFreeBytes: 4 * GIB, physicalAvailableBytes: null, ...values });
const mac = (level: number, percent: number | null) => sample(0, { platform: 'darwin', commitLimitBytes: null, commitRemainingBytes: null, physicalTotalBytes: 36 * GIB, memoryPressureLevel: level, memoryFreePercent: percent });

// What the rest of the app answers goes into the inputs, since other crates of the port have it.

/** Whether the row has a final line, and the column it moves to or why there is none. */
function automationAnswers(row: ColumnAutomation, columnId: string, fields: ReturnType<typeof route> | null): unknown[] {
  const target = resolveMoveTarget(board, columnId, automationMovesTask(row.type) ? automationMoveTargetName(row.type, row.config) : null, fields);
  return [hasFinalLine(row), target.ok ? target.column.id : null, target.ok ? null : target.reason];
}

/** Each sample with its headroom, and whether memory counts as low after it. */
function withHeadroom(events: unknown[][]): unknown[][] {
  const latch = createLowMemoryLatch();
  return events.map((event) => {
    if (event[0] !== 'sample') return event;
    const headroom = memoryHeadroom(event[1] as HostMemorySample);
    return [...event, headroom, updateLowMemoryLatch(headroom, latch)];
  });
}

const recoveryEntry = (taskId: string, values: object = {}) => ({
  projectId: 'home', taskId, workflowId: 'one', columnId: 'executing', sessionId: `session-${taskId}`, attemptIndex: 0, countedNudges: 0, countedSinceNotice: 0, noticeSent: false, startedAt: 0, workingWait: false, holdUntil: null, verdict: null, pendingNudge: null,
  lastTurnFromNudge: false, restartedAt: null, memoryHoldNoted: false, siblingsToldThrough: null, timer: null, inFlight: false, ...values,
});
const heldMove = { columnId: 'executing', sessionId: 's', kind: 'row' as const, rowId: 'r', targetName: 'Testing' };

export default {
  constants: { call: () => [MAX_WORKFLOW_TASKS, PACE_MS, TURN_WAIT_MS, recovery.WORKING_WAIT_MS, WORKFLOW_NEEDS_OWNER_LINE, WORKFLOW_NO_CHANGES_LINE], inputs: [[]] },
  board: { call: (columns: unknown[]) => columns.length, inputs: [[board]] },
  'final-lines': { call: (reply: string | null) => [needsOwnerQuestion(reply), noChangesReason(reply)], inputs: replies.map((reply) => [reply]) },
  'step-route': {
    call: (fields: ReturnType<typeof route>, columnId: string) => describeStepRoute(board, fields, columnId),
    inputs: routes.flatMap((fields) => ['to-do', 'planning', 'executing', 'code-review', 'testing', 'merge', 'done', 'archived', 'gone'].map((columnId) => [fields, columnId])),
  },
  'step-condition': {
    call: (name: string, description: string | null, columnId: string, fields: ReturnType<typeof route>, waits: boolean) => workflowStepCondition({ name, description }, describeStepRoute(board, fields, columnId), { waits }),
    inputs: [true, false].flatMap((waits) => [
      ...routes.map((fields) => ['Executing', null, 'executing', fields, waits]), ...[null, '', '   \n', '  Write the code é🚀 \n', '\ufeffx\ufeff', '\u0085'].map((description) => ['Executing', description, 'executing', route(), waits]),
      ['Merge', 'Merges it', 'merge', route(null, null, ['planning', 'testing']), waits],
    ]),
  },
  'blocker-conditions': { call: (name: string, base: string) => workflowBlockerConditions({ name }, base).map(({ blocker, condition }) => [blocker, condition]), inputs: [['Executing', 'main'], ['é🚀', 'develop']] },
  'step-exit-verdict': {
    call: (rows: Array<ReturnType<typeof exit>>, reply: string | null) => {
      const column = columnOf('code-review');
      const exitRows = rows.map(({ finalLine, source, target, conditionHold }) => ({ finalLine, source, target: target === null ? null : columnOf(target), ...(conditionHold ? { conditionHold } : {}) })) as Parameters<typeof stepExitVerdict>[1];
      return [isSendBackOnly(column, exitRows), stepExitVerdict(column, exitRows, reply), stepExitVerdict(column, exitRows, reply, { waits: true })];
    },
    inputs: rowSets.flatMap((rows) => exitReplies.map((reply) => [rows, reply])),
  },
  'column-exit-rows': {
    call: (rows: ColumnAutomation[], columnId: string, fields: ReturnType<typeof route> | null) => {
      const column = columnOf(columnId);
      const exits = columnExitRows(rows, board, column, fields, (row) => (row.condition ? { kind: 'unasked', rowName: row.name } : undefined));
      return [exits.map((row) => [row.finalLine, row.source, row.target && (row.target as { id: string }).id, row.conditionHold?.rowName ?? null]), forwardMoveRowNames(rows, board, column, fields)];
    },
    inputs: ['code-review', 'to-do', 'planning', 'testing', 'done'].flatMap((columnId) => [null, ...routes.slice(0, 6)].map((fields) => [automations, columnId, fields, automations.map((row) => automationAnswers(row, columnId, fields))])),
  },
  'memory-gate': {
    call: (events: Array<[string, ...unknown[]]>) => {
      let now = 1_000_000;
      const gate = new WorkflowMemoryGate(() => now);
      return events.map(([event, ...values]) => {
        const [first, second] = values as [string, string];
        if (event === 'wait') now += Number(first);
        else if (event === 'ask') return gate.tryAcquire(first, second);
        else if (event === 'thinking') gate.noteThinking(first);
        else if (event === 'release') gate.release(first);
        else if (event === 'drop') gate.drop(first);
        else if (event === 'sample') {
          gate.onSample(values[0] as HostMemorySample);
        }
        return gate.reading();
      });
    },
    inputs: [
      [['ask', 'a', 's-a'], ['ask', 'b', 's-b'], ['thinking', 's-a'], ['ask', 'b', 's-b'], ['wait', 59_999], ['ask', 'b', 's-b'], ['wait', 1], ['ask', 'b', 's-b']],
      [['ask', 'a', 's-a'], ['ask', 'b', 's-b'], ['thinking', 's-b'], ['wait', 60_000], ['ask', 'b', 's-b'], ['thinking', 's-a'], ['ask', 'b', 's-b']],
      [['ask', 'a', 's-a'], ['release', 'a'], ['ask', 'b', 's-b'], ['release', 'b'], ['ask', 'c', 's-c'], ['ask', 'd', 's-d'], ['ask', 'e', 's-e'], ['thinking', 's-c'], ['wait', 60_000], ['ask', 'e', 's-e'], ['ask', 'd', 's-d'], ['release', 'gone'], ['drop', 'gone']],
      [['ask', 'a', 's-a'], ['wait', 179_999], ['ask', 'b', 's-b'], ['wait', 1], ['ask', 'b', 's-b']],
      [['ask', 'a', 's-a'], ['ask', 'b', 's-b'], ['ask', 'a', 's-a'], ['wait', 60_000], ['ask', 'a', 's-a2'], ['wait', 60_000], ['thinking', 's-a'], ['ask', 'b', 's-b'], ['thinking', 's-a2'], ['ask', 'b', 's-b']],
      [['sample', sample(1)], ['ask', 'a', 's-a'], ['sample', sample(3)], ['ask', 'a', 's-a'], ['sample', sample(8)], ['ask', 'a', 's-a']],
      [['sample', sample(1)], ['wait', 180_000], ['ask', 'a', 's-a'], ['wait', 1], ['ask', 'a', 's-a']],
      [['sample', mac(1, null)], ['sample', mac(4, null)], ['sample', mac(2, 36)], ['sample', mac(2, 4)], ['sample', mac(2, null)], ['sample', mac(9, 4)], ['ask', 'a', 's-a']],
      [['ask', 'a', 's-a'], ['ask', 'gone', 's-g'], ['thinking', 's-a'], ['wait', 180_000], ['ask', 'b', 's-b'], ['wait', 1], ['ask', 'b', 's-b']],
      [['ask', 'a', 's-a'], ['drop', 'a'], ['ask', 'b', 's-b'], ['wait', 60_000], ['ask', 'b', 's-b']],
    ].map((events) => [withHeadroom(events)]),
  },
  'agent-efforts': {
    call: (events: Array<[string, string, (string | null)?]>) => {
      const answers = events.map(([event, sessionId, effort]) => {
        if (event === 'record') efforts.recordWorkflowAgentEffort(sessionId, effort ?? null);
        else if (event === 'forget') efforts.forgetWorkflowAgentEffort(sessionId);
        return efforts.workflowAgentEffort(sessionId);
      });
      for (const [, sessionId] of events) efforts.forgetWorkflowAgentEffort(sessionId);
      return answers;
    },
    inputs: [[[['get', 'a'], ['record', 'a', 'high'], ['record', 'b', null], ['record', 'a', 'low'], ['forget', 'a'], ['get', 'b']]]],
  },
  'agent-record': {
    call: workflowAgentSessionRecord,
    inputs: [[{ agentSessionId: 'a', sessionType: 'claude_agent', cwd: '/repo', startedAt: 't', cliTarget: '{"kind":"wsl"}' }], [{ agentSessionId: '', sessionType: 'x', cwd: '', startedAt: '', cliTarget: null }], [{ agentSessionId: 'a', sessionType: 'x', cwd: 'C:\\é', startedAt: 't' }]],
  },
  'recovery-state': {
    call: (events: Array<[string, ...unknown[]]>) => {
      mock.timers.enable({ apis: ['setTimeout'] });
      const seen: unknown[] = [];
      recovery.resetWorkflowRecoveryForTests();
      try {
        return events.map(([event, ...values]) => {
          const [id] = values as [string];
          seen.length = 0;
          if (event === 'listen') recovery.setRecoveryForgetListener(id ? (taskId) => seen.push(['forgot', taskId]) : null);
          else if (event === 'entry') {
            const entry = recoveryEntry(id, values[1] as object);
            const after = values[2] as number | undefined;
            recovery.setRecoveryEntry({ ...entry, timer: after === undefined ? null : setTimeout(() => seen.push(['fired', id]), after) });
          } else if (event === 'hold') recovery.setHeldMove(id, heldMove);
          else if (event === 'unhold') recovery.clearHeldMove(id);
          else if (event === 'forget') recovery.forgetWorkflowRecovery(id);
          else if (event === 'cancel') recovery.cancelWorkflowRecovery(id);
          else if (event === 'tick') mock.timers.tick(Number(id));
          return [
            [...seen], ['a', 'b', 'c'].map((taskId) => [recovery.getRecoveryEntry(taskId)?.columnId ?? null, recovery.isUnderWorkflowRecovery(taskId), recovery.getHeldMove(taskId)?.targetName ?? null]),
            recovery.recoveryEntryForSession('session-a')?.taskId ?? null, recovery.recoveryEntryForSession('shared')?.taskId ?? null,
          ];
        });
      } finally {
        recovery.setRecoveryForgetListener(null);
        recovery.resetWorkflowRecoveryForTests();
        mock.timers.reset();
      }
    },
    inputs: [
      [['entry', 'a', {}], ['entry', 'b', { inFlight: true }], ['entry', 'c', { workflowId: 'two' }, 50], ['hold', 'a'], ['forget', 'a'], ['listen', 'on'], ['forget', 'a'], ['forget', 'b'], ['forget', 'c'], ['tick', 100]],
      [['listen', 'on'], ['entry', 'b', { sessionId: 'shared' }, 10], ['entry', 'a', { sessionId: 'shared' }, 20], ['entry', 'c', { workflowId: 'two' }], ['hold', 'b'], ['hold', 'c'], ['unhold', 'c'], ['entry', 'b', { sessionId: 'shared', columnId: 'testing' }], ['tick', 10], ['cancel', 'one'], ['tick', 100], ['cancel', 'gone']],
      [['hold', 'a'], ['listen', 'on'], ['forget', 'a'], ['listen', ''], ['entry', 'a', {}], ['forget', 'a']],
    ].map((events) => [events]),
  },
};
