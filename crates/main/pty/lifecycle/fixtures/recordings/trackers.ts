import { withTime } from '../../../../activity-engine/tracking/fixtures/record/virtual-time';
import { AgentOutputTracker } from '../../../../../../src/main/pty/lifecycle/agent-output-tracker';
import { DeferredKillRegistry, isYoungSession } from '../../../../../../src/main/pty/lifecycle/deferred-kill';
import { FirstOutputTracker } from '../../../../../../src/main/pty/lifecycle/first-output-tracker';
import { safeKillPty } from '../../../../../../src/main/pty/lifecycle/pty-kill';
import { ResizeManager } from '../../../../../../src/main/pty/lifecycle/resize-manager';
import { isTurnSettled } from '../../../../../../src/main/pty/turn-settled';
import type { PtyHandle } from '../../../../../../src/main/pty/host/pty-host-client';
import type { ActivityState } from '../../../../../../src/shared/types';
import { expand } from './long-text';
import { longerWait as longerWaitForIds, recordings as sessionIdRecordings } from './session-ids';
import { withWarnings } from './warnings';

const ESC = '\x1b';

const START = Date.parse('2026-09-11T12:00:00.000Z');
const before = (milliseconds: number) => new Date(START - milliseconds).toISOString();
const youngInputs: Array<[string, number | null, number]> = [
  [before(5_000), START - 1_000, START], [before(5_000), START - 11_999, START], [before(5_000), START - 12_000, START],
  [before(1_000), null, START], [before(59_999), null, START], [before(60_000), null, START], [before(30_000), START - 20_000, START],
  ['not-a-date', null, START], ['', null, START], ['not-a-date', START - 20_000, START], [before(-5_000), null, START], [before(1_000), 0, START],
  // Its first screen took longer than a minute to appear.
  [before(90_000), START - 1_000, START], [before(90_000), START - 12_000, START],
];

const safeKill = async (code: string | null) => {
  const warnings: string[] = [];
  const landed = await withWarnings(warnings, async () => safeKillPty({
    kill() { if (code !== null) throw Object.assign(new Error('kill failed'), code === '' ? {} : { code }); },
  } as unknown as PtyHandle));
  return { landed, warnings };
};

type KillStep = ['park', string, string | null, number, number | null, number] | ['advance', number] | ['cancel', string] | ['awaiting', string[]] | ['flush'] | ['detach'];

const killStory = (steps: KillStep[]) => withTime((time) => {
  let calls: string[] = [];
  const ptys = new Map<number, PtyHandle>();
  const pty = (ptyId: number) => {
    if (!ptys.has(ptyId)) ptys.set(ptyId, { ptyId, kill() { calls.push(`${time.now} kill ${ptyId}`); } } as unknown as PtyHandle);
    return ptys.get(ptyId)!;
  };
  const registry = new DeferredKillRegistry({ killPty: safeKillPty });
  return steps.map((step) => {
    calls = [];
    let answer: unknown = null;
    if (step[0] === 'park') {
      const [, sessionId, taskId, ptyId, pid, listeners] = step;
      registry.schedule({
        sessionId, taskId, ptyRef: pty(ptyId), pid: pid ?? undefined,
        ptyDisposables: Array.from({ length: listeners }, (_, index) => ({ dispose() { calls.push(`dispose ${ptyId}.${index}`); } })),
      });
    } else if (step[0] === 'advance') time.advance(step[1]);
    else if (step[0] === 'cancel') answer = registry.cancel(step[1]);
    else if (step[0] === 'awaiting') answer = registry.sessionsAwaitingExit(new Set(step[1]));
    else if (step[0] === 'flush') answer = registry.flushAll();
    else registry.detachAllListeners();
    return { answer, calls, size: registry.size, pids: registry.pendingPids() };
  });
});

const both: KillStep = ['awaiting', ['t1', 't2']];
const killStories: KillStep[][] = [
  [['park', 's1', 't1', 1, 4242, 0], ['advance', 1_499], ['advance', 1], both, ['advance', 9_999], both, ['advance', 1], both],
  [['park', 's1', 't1', 1, 4242, 0], ['cancel', 's1'], both, ['advance', 3_000], ['cancel', 's1']],
  [['park', 's1', 't1', 1, 4242, 0], ['advance', 1_000], ['park', 's1', 't1', 1, 4242, 0], ['advance', 500]],
  [['park', 's1', 't1', 1, 1, 0], ['park', 's1', 't2', 2, 2, 0], both, ['awaiting', ['t2']], ['awaiting', ['t1']], ['advance', 1_500]],
  [['park', 's1', 't1', 1, 1, 0], ['park', 's1', 't1', 2, 2, 0], ['cancel', 's1'], ['advance', 1_500]],
  [['park', 's1', 't1', 1, 1, 0], ['advance', 1_500], ['advance', 5_000], ['park', 's1', 't2', 2, 2, 0], ['advance', 1_500], ['advance', 9_000], both, ['advance', 1_000], both],
  [['park', 's1', 't1', 1, 4242, 0], ['park', 's2', 't2', 2, null, 0], ['park', 's3', null, 3, 0, 0], both, ['awaiting', []], ['awaiting', ['t2', 'x']]],
  [['park', 's1', 't1', 1, 4242, 2], ['park', 's2', null, 2, null, 0], ['flush'], both, ['advance', 60_000], both, ['cancel', 's1'], both],
  [['park', 's1', 't1', 1, 4242, 1], ['detach'], ['detach'], ['advance', 1_500], ['detach'], ['flush']],
  [['park', 's1', 't1', 1, 4242, 1], ['detach'], ['flush']],
  [['park', 's1', 't1', 1, 4242, 1], ['advance', 1_500], ['cancel', 's1'], both, ['advance', 10_000]],
  [['park', 's1', 't1', 1, 4242, 1], ['advance', 700], ['park', 's2', 't1', 2, 4243, 1], ['advance', 800], ['cancel', 's2'], ['advance', 20_000], both],
  [['flush'], ['detach'], both, ['cancel', 's1']],
];

type OutputStep = ['data', string, string] | ['advance', number] | ['remove', string] | ['clear'];
const agentOutputStory = (steps: OutputStep[]) => withTime((time) => {
  const tracker = new AgentOutputTracker();
  return steps.map((step) => {
    if (step[0] === 'data') return tracker.consume(step[1], expand(step[2]));
    if (step[0] === 'advance') time.advance(step[1]);
    else if (step[0] === 'remove') tracker.removeSession(step[1]);
    else tracker.clear();
    return null;
  });
});

const lineErases = (count: number) => `${ESC}[K\r\n`.repeat(count);
const conptyStart = `${ESC}[?9001h${ESC}[?1004h${ESC}[?25l${ESC}[2J${ESC}[m${ESC}[H\r\n\r\n\r\n\r\n${ESC}[H${ESC}]0;C:\\WINDOWS\\powershell.EXE\x07${ESC}[?25h`;
const powershellPrompt = `${ESC}[?25l${lineErases(4)}${ESC}[K${ESC}[H${ESC}[?25hPS C:\\Users\\dev\\project> `;
const powershellEcho = `${ESC}[?25l${ESC}[93mC${ESC}[?25h${ESC}[m${ESC}[93m\x08Clear-Host${ESC}[37m; & ${ESC}[36m"C:\\Users\\dev\\.local\\bin\\agent.EXE" ${ESC}[90m--model ${ESC}[37mhaiku`;
const clearHost = `${ESC}[?25l${ESC}[m${ESC}[H${ESC}[?25h${ESC}[?25l${lineErases(4)}${ESC}[K${ESC}[H${ESC}[?25h${ESC}[?25l${ESC}[3J${lineErases(4)}${ESC}[K${ESC}[H${ESC}[?25h`;
const agentSetup = `${ESC}]0;agent\x07${ESC}[?25l${ESC}[?2004h${ESC}[?2031h${ESC}[<u${ESC}[>5u${ESC}[>0q${ESC}]7501;?\x07${ESC}]0;\u2733 Agent\x07`;
const agentFrame = `${ESC}[?1049h${ESC}[2J${ESC}[?2026h${ESC}[?2026l${ESC}[K${ESC}[38;2;215;119;87m\r\n \u2590${ESC}[m   ${ESC}[1mAgent${ESC}[22m`;
const feed = (...chunks: string[]): OutputStep[] => chunks.map((chunk) => ['data', 's1', chunk]);
const longTitle = `${ESC}]0;<C:/Users/dev/project/*250>`;
const agentOutputStories: OutputStep[][] = [
  feed(conptyStart, powershellPrompt, powershellEcho, clearHost, agentSetup, agentFrame, 'more'),
  feed(conptyStart + powershellPrompt + powershellEcho + clearHost + agentSetup + agentFrame),
  feed(conptyStart + powershellPrompt + powershellEcho + clearHost + agentSetup, agentFrame),
  feed('dev@host % clear; agent\r\n', `${ESC}[H${ESC}[2J`, 'Agent v1\r\n'),
  feed(`${ESC}[?2004h${ESC}[32m\r\ndev@host${ESC}[m\r\n$ clear; agent${ESC}[?2004l\r\n`, `${ESC}[H${ESC}[2J${ESC}[3J`, agentSetup, agentFrame),
  feed(conptyStart, powershellPrompt, powershellEcho, 'more shell text\r\n'),
  feed(`${ESC}[?25l${ESC}[3J${ESC}[H`, powershellPrompt),
  feed(`${powershellPrompt}${ESC}[?25l${ESC}[3`, `J${ESC}[H`, 'READY'),
  feed(`${powershellPrompt}${clearHost}${ESC}]0;C:\\cmd.EXE - "C:\\Users\\de`, `v\\agent.EXE"\x07${ESC}[?25h`, 'READY'),
  feed(`${powershellPrompt}${clearHost}${ESC}[38;2;`, '215;119;87m', 'READY'),
  feed(powershellPrompt + clearHost, `${ESC}(B${ESC}[m${lineErases(3)}   \r\n`, 'READY'),
  feed(powershellPrompt + clearHost, `${ESC}(`, 'B', '\u{1F600}'),
  feed(powershellPrompt + clearHost, '\u00A0\u3000\uFEFF', '\u0085'), feed(powershellPrompt + clearHost, '\u200B'),
  feed(powershellPrompt + clearHost, longTitle, 'tail text\x07', 'READY'), feed(powershellPrompt + clearHost, `${longTitle}${ESC}`, '\\', 'READY'),
  feed(powershellPrompt, `${ESC}[H${ESC}[J`, 'READY'), feed(powershellPrompt, `${ESC}[H${ESC}[3J`, 'READY'),
  feed('', ESC, '[', '2J', 'x'), feed('a', ESC, '[', '2J', 'x'),
  [...feed(powershellPrompt + clearHost + 'READY', 'more'), ['data', 's2', 'READY'], ['remove', 's1'], ...feed(powershellPrompt + clearHost + 'READY'), ['clear'], ...feed(powershellPrompt + clearHost + 'READY')],
  [...feed(powershellPrompt), ['advance', 119_999], ...feed(clearHost, 'READY')],
  [...feed(powershellPrompt), ['advance', 120_000], ...feed(clearHost, 'READY')],
];
/** How long the line that starts an agent is watched for. 0.74.0 gives up after two minutes. */
const longerWatched = [120_001, 239_999, 240_000, 240_001].map((after): OutputStep[] => [
  ...feed(powershellPrompt), ['advance', after], ...feed(clearHost, 'READY'), ['data', 's2', `${powershellPrompt}${clearHost}READY`], ['remove', 's1'], ...feed(`${powershellPrompt}${clearHost}READY`),
]);

type FirstStep = ['consume', string, string, boolean] | ['mark', string] | ['has', string] | ['snapshot'] | ['remove', string] | ['clear'] | ['arm', string, number] | ['disarm', string] | ['advance', number];
const firstOutputStory = (steps: FirstStep[]) => withTime((time) => {
  const tracker = new FirstOutputTracker();
  let fired: string[] = [];
  return steps.map((step) => {
    fired = [];
    let answer: unknown = null;
    if (step[0] === 'consume') answer = tracker.consume(step[1], step[2], step[3] ? (data) => data.includes('\x1b[?1049h') : undefined);
    else if (step[0] === 'mark') answer = tracker.markEmitted(step[1]);
    else if (step[0] === 'has') answer = tracker.hasEmitted(step[1]);
    else if (step[0] === 'snapshot') answer = tracker.snapshot();
    else if (step[0] === 'remove') tracker.removeSession(step[1]);
    else if (step[0] === 'clear') tracker.clear();
    else if (step[0] === 'disarm') tracker.disarmCeiling(step[1]);
    else if (step[0] === 'advance') time.advance(step[1]);
    else { const armedAt = time.now; const [, sessionId, delay] = step; tracker.armCeiling(sessionId, delay, () => { fired.push(`${time.now} ${sessionId} of ${armedAt}`); }); }
    return { answer, fired };
  });
});
const firstOutputStories: FirstStep[][] = [
  [['consume', 's1', '', false], ['has', 's1'], ['consume', 's1', 'hello', false], ['has', 's1'], ['consume', 's1', 'again', false], ['consume', 's2', 'x', false], ['snapshot'], ['mark', 's1']],
  [['consume', 's1', 'bash$ agent', true], ['consume', 's1', '\x1b[?1049hboot', true], ['consume', 's1', '\x1b[?1049hboot', true]],
  [['mark', 's2'], ['mark', 's1'], ['mark', 's3'], ['remove', 's2'], ['snapshot'], ['mark', 's2'], ['snapshot'], ['consume', 's1', 'x', false], ['clear'], ['snapshot'], ['consume', 's1', 'x', false]],
];
const ceilingStories: FirstStep[][] = [
  [['arm', 's1', 1_000], ['advance', 999], ['advance', 1], ['arm', 's1', 500], ['advance', 500], ['has', 's1']],
  [['arm', 'a', 1_000], ['arm', 'b', 1_000], ['arm', 'c', 1_000], ['mark', 'a'], ['remove', 'b'], ['disarm', 'c'], ['advance', 5_000], ['arm', 'd', 1_000], ['clear'], ['advance', 5_000], ['disarm', 'x']],
  [['mark', 'a'], ['arm', 'a', 1_000], ['arm', 'b', 1_000], ['advance', 200], ['arm', 'b', 100], ['advance', 1_000], ['snapshot'], ['mark', 'b'], ['mark', 'b'], ['snapshot']],
];

type ResizeStep = ['resize', string, number] | ['data', string, string, ActivityState | null, number] | ['remove', string];
const resizeStory = (steps: ResizeStep[]) => {
  const manager = new ResizeManager();
  return steps.map((step) => {
    if (step[0] === 'data') return manager.shouldNotifyOnData(step[1], step[2], step[3] ?? undefined, step[4]);
    if (step[0] === 'resize') manager.notifyResize(step[1], step[2]);
    else manager.removeSession(step[1]);
    return null;
  });
};
const said = (data: string, now = 100_000, activity: ActivityState | null = 'idle'): ResizeStep => ['data', 's1', data, activity, now];
const resizeStories: ResizeStep[][] = [
  [said('hello world'), said('hello   world'), said(`${ESC}[2Jhello ${ESC}[0mworld`), said('  hello\tworld\r\n'), said('hello\u00A0\u3000world\uFEFF'), said('hello\u0085world'), said('helloworld')],
  [said(''), said(' \n\t '), said(`${ESC}[2J${ESC}[H`), said('\x07'), said(`\x07${ESC}[m`), said('a\x08'), said(`a\x08${ESC}[m`), said('a')],
  [said('first', 1_000), ['resize', 's1', 2_000], said('redraw', 2_500), said('late', 3_499), said('after', 3_500), said('redraw', 9_000)],
  [said('first', 1_000), ['resize', 's1', 2_000], said('work', 2_500, 'thinking'), said('asks', 2_500, 'permission'), said('nothing known', 2_500, null), said('idle', 2_500)],
  [['resize', 's1', 1_000], said('first ever', 1_500), said('second', 1_600)],
  [said('early', 100), said('again', 200), said('later', 1_500)],
  [said('shared'), ['data', 's2', 'shared', 'idle', 100_000], ['remove', 's1'], said('shared'), ['data', 's2', 'shared', 'idle', 100_000]],
  [said('x', 1_000), ['resize', 's1', 1_000], ['remove', 's1'], said('x', 1_200)],
  [...Array.from({ length: 17 }, (_, index) => said(`frame-${index}`)), said('frame-0'), said('frame-16'), said('frame-1'), said('frame-3')],
];

const settled = (state: ActivityState | null, held: boolean, acceptHeld: boolean) => {
  let asked = 0;
  const answer = isTurnSettled({
    getActivityCache: () => (state === null ? {} : { s1: state }),
    isTurnHeldByBackgroundWork: () => { asked += 1; return held; },
  }, 's1', { acceptHeld });
  return { answer, asked };
};
const activities: Array<ActivityState | null> = ['idle', 'thinking', 'permission', null];

export const longerWait = { 'agent-output-longer-wait': { call: agentOutputStory, inputs: longerWatched.map((steps) => [steps] as [OutputStep[]]) }, ...longerWaitForIds };

export const recordings = {
  'young-session': { call: (startedAt: string, altScreenEnteredAt: number | null, now: number) => isYoungSession({ startedAt, altScreenEnteredAt: altScreenEnteredAt ?? undefined }, now), inputs: youngInputs },
  'safe-kill': { call: safeKill, inputs: [[null], ['EACCES'], ['ESRCH'], ['EPERM'], ['']] as Array<[string | null]> },
  'deferred-kill': { call: killStory, inputs: killStories.map((steps) => [steps] as [KillStep[]]) },
  'agent-output': { call: agentOutputStory, inputs: agentOutputStories.map((steps) => [steps] as [OutputStep[]]) },
  'first-output': { call: firstOutputStory, inputs: firstOutputStories.map((steps) => [steps] as [FirstStep[]]) },
  'first-output-ceiling': { call: firstOutputStory, inputs: ceilingStories.map((steps) => [steps] as [FirstStep[]]) },
  'resize-redraws': { call: resizeStory, inputs: resizeStories.map((steps) => [steps] as [ResizeStep[]]) },
  'turn-settled': { call: settled, inputs: activities.flatMap((state) => [true, false].flatMap((held) => [true, false].map((accept): [ActivityState | null, boolean, boolean] => [state, held, accept]))) },
  ...sessionIdRecordings,
};
