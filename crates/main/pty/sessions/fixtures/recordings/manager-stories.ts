// Stories of the session manager, a group for each part of it.
import { START } from './app';
import type { Answer, Step, Story } from './manager';

type Fields = Record<string, unknown>;

const ONE = 'session-1';
const TWO = 'session-2';
const THREE = 'session-3';
const TASKS = ['00000001-0000-0000-0000-000000000000', '00000002-0000-0000-0000-000000000000'];

const spawn = (id: string, extra: Fields = {}): Step => ['spawn', { id, agentName: 'claude', openingPrompt: 'command_line', agentSessionId: `agent-${id}`, mintedAgentSessionId: true, ...extra }];
const other = (id: string, extra: Fields = {}): Step => spawn(id, { taskId: '00000002-0000-0000-0000-000000000000', ...extra });
const look = (...ids: string[]): Step => ['look', ids.length > 0 ? ids : [ONE], TASKS];
const wait = (milliseconds: number): Step => ['wait', milliseconds];
const call = (name: string, ...values: unknown[]): Step => ['call', name, ...values];
const host = (...events: Fields[]): Step => ['host', ...events];
const exit = (sessionId: string, ptyId: number, exitCode = 0, signal: number | null = null): Step => host({ type: 'exit', sessionId, ptyId, exitCode, signal });
const seen = (sessionId: string) => ({ type: 'outputSeen', sessionId, chunks: 1 });
const line = (sessionId: string) => ({ type: 'agentOutput', sessionId });
const alt = (sessionId: string, inAltScreen = true) => ({ type: 'altScreen', sessionId, inAltScreen });
const drawn = (sessionId: string, inAltScreen = false) => ({ type: 'firstOutput', sessionId, inAltScreen });
export const stream = (sessionId: string, events: Fields[], usage?: Fields) => ({ type: 'streamTelemetry', sessionId, ...(usage ? { usage } : {}), events: events.map((event, index) => ({ ts: START + index, ...event })) });
const link = (hostId: string, state: string) => ({ type: 'remoteLink', hostId, state, detail: null });
/** The agent is up: its line ran and its hooks spoke. */
const upAndRunning = (sessionId: string): Step => host(seen(sessionId), line(sessionId), stream(sessionId, [{ type: 'session_start' }]));
const terminal = { transient: true, commandTerminalSlot: 'slot-1', taskId: 'terminal-1' };
export const HOST = 'host-0001';
const REMOTE = { hostId: HOST, cwd: '/home/box/project', shellName: 'bash' };

const hooks = { activity: 'hooks', reportsStart: true } as const;

/** What an account may use, and who may use it is the app's to add. */
const LIMITS = { rateLimits: [
  { id: 'five-hour', label: '5h session', iconKind: 'session', usedPercentage: 40, resetsAt: 1_700_010_000, windowDurationSeconds: 18_000 }, { id: 'seven-day', label: '7d weekly', iconKind: 'period', usedPercentage: 7, resetsAt: 1_700_500_000 },
] };
/** What the terminal host tells. */
const hostEvents: Story[] = [
  {
    agent: hooks,
    steps: [
      spawn(ONE), look(),
      host(seen(ONE)), look(),
      host(drawn(ONE), drawn(ONE)), look(),
      host(line(ONE), line(ONE)), look(),
      host(alt(ONE)), look(), host(alt(ONE, false)), look(),
      host({ type: 'pasteMode', sessionId: ONE, bracketed: true }), look(), host({ type: 'pasteMode', sessionId: ONE, bracketed: false }), look(),
      host({ type: 'promptDraft', sessionId: ONE, draft: 'fix the bug' }), look(), host({ type: 'promptDraft', sessionId: ONE, draft: null, sent: false }), look(),
      host({ type: 'promptDraft', sessionId: ONE, draft: 'more' }, { type: 'promptDraft', sessionId: ONE, draft: null }), look(),
      host({ type: 'userInput', sessionId: ONE, at: START + 5 }), look(), wait(10), host({ type: 'userInput', sessionId: ONE }), look(),
      host({ type: 'tap', sessionId: ONE, data: 'hi', endOffset: 2 }), host({ type: 'ptyIdle', sessionId: ONE }), look(), host({ type: 'ptyData', sessionId: ONE }), look(),
      host({ type: 'programStatus', sessionId: ONE, facts: { working: 'yes', lastScreen: 'unknown' } }), look(),
      host({ type: 'trace', sessionId: ONE, event: 'x', ts: START }), host({ type: 'handledError', code: 'transcript_flush', error: { message: 'no', name: 'TypeError' } }),
      host({ type: 'agentSessionId', sessionId: ONE, capturedId: 'agent-9' }), look(), host({ type: 'agentSessionId', sessionId: ONE, capturedId: 'agent-10' }), look(),
      exit(ONE, 1), look(), wait(1_000), look(),
    ],
  },
  {
    // The same of a session that nobody knows.
    agent: hooks,
    steps: [
      host(seen(ONE)), host(drawn(ONE)), host(line(ONE)), host(alt(ONE)), host({ type: 'pasteMode', sessionId: ONE, bracketed: true }),
      host({ type: 'promptDraft', sessionId: ONE, draft: 'x' }), host({ type: 'promptDraft', sessionId: ONE, draft: null }), host({ type: 'userInput', sessionId: ONE, at: 5 }), host({ type: 'ptyIdle', sessionId: ONE }, { type: 'ptyData', sessionId: ONE }),
      host({ type: 'programStatus', sessionId: ONE, facts: { working: 'no', lastScreen: 'unknown' } }), host({ type: 'agentSessionId', sessionId: ONE, capturedId: 'agent-9' }), host(stream(ONE, [{ type: 'prompt' }])), look(),
      host({ type: 'hookFile', sessionId: ONE, folder: 'inbox', name: 'a.json', content: '{}' }), host({ type: 'fileChunk', sessionId: ONE, key: 'k', offset: 0, reset: true, size: 2, data: 'aGk=' }),
      host({ type: 'remoteSessions', hostId: 'host-0001', lost: [], adoptable: [{ sessionId: 'x', taskId: null, projectId: 'project-1', pid: 9, alive: true, exitCode: null, wirePtyId: null, inAltScreen: false }] }), host({ type: 'remoteSessions', hostId: 'host-0001', lost: [], adoptable: [] }),
      host({ type: 'appNapState', state: 'held' }),
    ],
  },
  {
    // No agent.
    steps: [spawn(ONE, { bare: true, agentName: undefined, agentSessionId: undefined, mintedAgentSessionId: undefined, openingPrompt: undefined }), host(seen(ONE)), look(), host(drawn(ONE)), look(), host({ type: 'ptyIdle', sessionId: ONE }), host({ type: 'ptyData', sessionId: ONE }), look(), exit(ONE, 1, 3), look()],
  },
  {
    // An agent whose output is all there is to go by.
    agent: { activity: 'pty' },
    steps: [
      spawn(ONE, { mintedAgentSessionId: false, agentSessionId: null }), host(seen(ONE), drawn(ONE)), host({ type: 'ptyData', sessionId: ONE }), look(), wait(3_000), host({ type: 'ptyIdle', sessionId: ONE }), look(), wait(20_000), look(),
      host(stream(ONE, [{ type: 'tool_start', tool: 'Bash', toolId: 't-1' }], { model: { id: 'm-1', displayName: 'M' } })), look(), wait(15_000), look(), exit(ONE, 1), look(),
    ],
  },
  {
    agent: { activity: 'hooks_and_pty', reportsStart: true },
    steps: [spawn(ONE), upAndRunning(ONE), host({ type: 'ptyData', sessionId: ONE }), look(), host(stream(ONE, [{ type: 'prompt' }])), look(), host({ type: 'ptyIdle', sessionId: ONE }), look(), wait(30_000), look(), host(stream(ONE, [{ type: 'idle' }])), look()],
  },
  {
    // The host goes away with terminals that run, that were paused and that were ended.
    agent: hooks,
    hostPid: 77,
    steps: [
      ['connect', 1], ['connect', 2], spawn(ONE), other(TWO), spawn(THREE, { taskId: '00000003-0000-0000-0000-000000000000' }), call('setFocusedSessions', [ONE, TWO], 1), call('setFocusedSessions', [THREE], 2), ['hold', 'tap', 'subscribeDataTap', ONE], ['hold', 'again', 'subscribeDataTap', ONE], ['hold', 'third', 'subscribeDataTap', TWO],
      ['release', 'again'], call('suspend', TWO, {}), call('kill', THREE), look(ONE, TWO, THREE), ['down'], look(ONE, TWO, THREE), wait(500), ['up', true], look(ONE, TWO, THREE), ['release', 'tap'], ['release', 'third'], call('detachRendererPort', 1), call('detachRendererPort', 1), wait(5_000), look(ONE, TWO, THREE),
    ],
  },
  {
    // Turns of an agent, of a Command Terminal and of a held one.
    agent: hooks,
    steps: [
      spawn(ONE, { isolatedSwimlaneId: 'lane-1' }), spawn(TWO, terminal), upAndRunning(ONE), upAndRunning(TWO),
      host(stream(ONE, [{ type: 'prompt' }]), stream(TWO, [{ type: 'prompt' }])), wait(2_000), look(ONE, TWO),
      host(stream(ONE, [{ type: 'tool_start', tool: 'Bash', toolId: 't-1', detail: 'gh pr create' }, { type: 'tool_end', tool: 'Bash', toolId: 't-1', detail: 'gh pr create' }])), look(ONE, TWO),
      host(stream(ONE, [{ type: 'tool_start', tool: 'Bash', toolId: 't-2', detail: 'git push origin work' }, { type: 'tool_end', tool: 'Bash', toolId: 't-2', detail: 'git push origin work' }])), look(ONE, TWO),
      host(stream(ONE, [{ type: 'tool_start', tool: 'ExitPlanMode', toolId: 't-3' }, { type: 'tool_end', tool: 'ExitPlanMode', toolId: 't-3' }])), look(ONE, TWO),
      host(stream(ONE, [{ type: 'idle' }]), stream(TWO, [{ type: 'idle' }])), wait(10_000), look(ONE, TWO),
      host(stream(ONE, [{ type: 'prompt', detail: 'pty-activity' }])), look(ONE, TWO), host(stream(ONE, [{ type: 'interrupted' }])), wait(5_000), look(ONE, TWO),
      host(stream(ONE, [{ type: 'session_end' }])), look(ONE, TWO), host(stream(TWO, [{ type: 'session_end' }])), wait(5_000), look(ONE, TWO),
    ],
  },
  {
    // Terminals on an SSH host whose link drops.
    agent: hooks,
    steps: [
      spawn(ONE, { remote: REMOTE }), look(), host(link('host-0001', 'connected')), host(link('host-0001', 'reconnecting')), look(), wait(400_000), look(), host(link('host-0001', 'connected')), look(), upAndRunning(ONE), host(link('host-0001', 'stopped')), host(link('host-0002', 'connecting')), wait(60_000), host(link('host-0001', 'connected')), look(),
      host({ type: 'agentSessionId', sessionId: ONE, capturedId: '../up' }), look(), exit(ONE, 1), look(),
    ],
  },
  // The limits of an account and of an agent with none, which later reports change and repeat.
  { agent: hooks, steps: [
    ['resolver', { a: '/home/dev/a' }], spawn(ONE, { accountId: 'a', homeAccountId: 'a' }), other(TWO), upAndRunning(ONE), upAndRunning(TWO), host(stream(ONE, [], LIMITS)), look(ONE, TWO), host(stream(TWO, [], LIMITS)), look(ONE, TWO),
    host(stream(ONE, [], { rateLimits: [{ ...LIMITS.rateLimits[0], usedPercentage: 3 }] })), look(ONE, TWO), host(stream(TWO, [], { model: { id: 'm-1', displayName: 'M' } })), look(ONE, TWO),
  ] },
  // Pages it published: with a title, without one, and with no link to be found.
  { agent: hooks, steps: [
    spawn(ONE), spawn(TWO, terminal), upAndRunning(ONE), upAndRunning(TWO), ...[ONE, TWO].flatMap((id): Step[] => [
      host(stream(id, [{ type: 'tool_end', tool: 'Artifact', toolId: 't-1', urls: ['https://pages.test/1', 'https://pages.test/2'], urlsTitle: 'A plan' }])), host(stream(id, [{ type: 'tool_end', tool: 'Artifact', toolId: 't-2', urls: ['https://pages.test/3'] }])), host(stream(id, [{ type: 'tool_end', tool: 'Artifact', toolId: 't-3', urlsMissing: true }])), host(stream(id, [{ type: 'tool_end', tool: 'Artifact', toolId: 't-4', urls: [] }])),
    ]), look(ONE, TWO),
  ] },
  // A turn that ends while its background work goes on, of a task and of a Command Terminal.
  { agent: hooks, steps: [
    ['trail', { anchor: { agentSessionId: `agent-${ONE}`, byteOffset: 10 }, pending: false, reading: false }], spawn(ONE), spawn(TWO, terminal), upAndRunning(ONE), upAndRunning(TWO),
    ...[ONE, TWO].map((id): Step => host(stream(id, [{ type: 'prompt' }, { type: 'background_shell_start', detail: 'shell-1' }, { type: 'idle' }]))), wait(5_000), look(ONE, TWO), ...[ONE, TWO].map((id): Step => host(stream(id, [{ type: 'background_shell_end', detail: 'shell-1' }]))), wait(5_000), look(ONE, TWO),
  ] },
];

/** Agents that start ahead of their task, and waiting until one is up. */
const readiness: Story[] = [
  {
    agent: hooks,
    steps: [
      spawn(ONE), call('awaitAgentReady', ONE, 5_000), call('awaitAgentReady', ONE, 100), call('awaitAgentLaunched', ONE, 5_000), call('awaitAgentLaunched', ONE, 100), call('awaitAgentLaunched', TWO, 100), call('awaitAltScreen', ONE, 1_000), call('awaitAltScreen', ONE, 0), call('awaitAltScreen', TWO, 1_000),
      wait(200), host(seen(ONE)), upAndRunning(ONE), wait(200), call('awaitAgentReady', ONE, 5), host(alt(ONE)), wait(200), call('awaitAltScreen', ONE, 0), look(),
    ],
  },
  {
    agent: hooks,
    steps: [spawn(ONE), call('awaitAgentReady', ONE, 5_000), call('awaitAltScreen', ONE, 5_000), call('awaitAgentLaunched', ONE, 5_000), ['signalled', 'a', 'awaitAltScreen', ONE, 5_000], ['signalled', 'b', 'awaitAgentLaunched', ONE, 5_000], wait(100), ['abort', 'a'], ['abort', 'b'], wait(100), ['signalled', 'c', 'awaitStartupDrawn', ONE], ['abort', 'c'], exit(ONE, 1, 1), wait(100), look()],
  },
  {
    // The ceiling calls an agent ready that said nothing.
    agent: { activity: 'hooks' },
    steps: [spawn(ONE), call('awaitAgentReady', ONE, 100_000), wait(20_000), look(), wait(40_000), look()],
  },
  {
    // Keys only land in the alternate screen.
    agent: hooks,
    steps: [
      spawn(ONE, { inputInAlternateScreen: true }), call('awaitInputReady', TWO, 100), call('awaitInputReady', ONE, 100), wait(200), call('awaitInputReady', ONE, 5_000), wait(100), host(alt(ONE)), wait(100), host(alt(ONE, false)), ['signalled', 'a', 'awaitInputReady', ONE, 5_000], wait(100), ['abort', 'a'], wait(100),
      upAndRunning(ONE), call('awaitInputReady', ONE, 5_000), host(stream(ONE, [{ type: 'prompt' }])), wait(100), ['signalled', 'b', 'awaitStartupDrawn', ONE], call('kill', ONE), call('remove', ONE), call('awaitInputReady', ONE, 5_000), look(),
    ],
  },
  {
    agent: hooks,
    steps: [spawn(ONE), ['signalled', 'a', 'awaitStartupDrawn', ONE], host({ type: 'tap', sessionId: ONE, data: 'x', endOffset: 1 }), wait(300), host({ type: 'tap', sessionId: ONE, data: 'y', endOffset: 2 }), wait(10_000), look()],
  },
  {
    // Hidden until its task takes it.
    agent: hooks,
    steps: [
      spawn(ONE, { hiddenUntilAdopted: true }), look(), call('awaitAgentReady', ONE, 60_000), host(seen(ONE), line(ONE)), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }, { type: 'idle' }], { model: { id: 'm-1', displayName: 'M' } })), wait(5_000), look(), call('adoptSession', TWO), call('adoptSession', ONE), call('adoptSession', ONE), look(), exit(ONE, 1), look(),
    ],
  },
  { agent: hooks, steps: [spawn(ONE, { hiddenUntilAdopted: true }), call('awaitAgentReady', ONE, 60_000), exit(ONE, 1, 1), call('adoptSession', ONE), look(), call('remove', ONE), look()] },
  { agent: hooks, steps: [spawn(ONE, { hiddenUntilAdopted: true }), call('kill', ONE), call('awaitExit', ONE), call('remove', ONE), look(), wait(2_000), exit(ONE, 1), look()] },
  {
    // The task's own start ends the hidden one.
    agent: hooks,
    steps: [spawn(ONE, { hiddenUntilAdopted: true }), other(TWO), look(ONE, TWO), spawn(THREE), look(ONE, TWO, THREE), exit(ONE, 1), wait(1_000), look(ONE, TWO, THREE)],
  },
  { agent: hooks, answers: { spawn: [{ fails: 'no pty' }] }, steps: [spawn(ONE, { hiddenUntilAdopted: true, inputInAlternateScreen: true }), look(), spawn(TWO), look(ONE, TWO)] },
  { agent: hooks, steps: [call('setMaxConcurrent', 1), spawn(ONE), other(TWO, { hiddenUntilAdopted: true, inputInAlternateScreen: true }), look(ONE, TWO)] },
  // A hidden one that is up answers when the time is over.
  { agent: hooks, steps: [spawn(ONE, { hiddenUntilAdopted: true }), call('awaitAgentReady', ONE, 5_000), upAndRunning(ONE), wait(4_000), look(), wait(2_000), look()] },
  // The app ends before its task took the hidden one, just after its start and when it is no longer young.
  ...[0, 13_000].map((after): Story => ({ agent: hooks, steps: [spawn(ONE, { hiddenUntilAdopted: true }), upAndRunning(ONE), wait(after), ['quit'], call('killAll', { allowGrace: true }), look(), wait(2_000), exit(ONE, 1), look()] })),
];

/** Whether a launch worked, and what is told of one that did not. */
const launches: Story[] = [
  // The shell dies before the line runs.
  { agent: hooks, steps: [spawn(ONE), exit(ONE, 1, 1), call('mayRetryLaunch', ONE), call('launchOutputClass', ONE), look(), ['hold', 'retry', 'launchRetryReporter', ONE], ['release', 'retry', 'made'], call('parkFailedLaunch', ONE), call('parkFailedLaunch', ONE), look()] },
  // The line runs and the agent ends at once.
  { agent: hooks, answers: { getRawScrollback: [{ value: 'claude: command not found' }] }, steps: [spawn(ONE, { reportsAgentStart: true }), host(seen(ONE), line(ONE)), wait(100), exit(ONE, 1, 127), wait(10), call('mayRetryLaunch', ONE), call('launchOutputClass', ONE), look(), call('parkFailedLaunch', ONE), call('parkFailedLaunch', TWO)] },
  { agent: hooks, steps: [spawn(ONE, { startPath: 'retry' }), upAndRunning(ONE), call('mayRetryLaunch', ONE), call('mayRetryLaunch', TWO), look(), call('noteAgentExitedAtStart', ONE), call('noteAgentExitedAtStart', TWO), wait(5_000)] },
  // Nothing was seen of it for minutes.
  { agent: hooks, steps: [spawn(ONE), wait(130_000), look(), call('abandonedLaunchTags', undefined, 'user'), wait(300_000), look(), call('abandonedLaunchTags', undefined, 'update')] },
  { agent: { activity: 'hooks' }, steps: [spawn(ONE, { mintedAgentSessionId: false }), host(seen(ONE)), wait(100_000), call('abandonedLaunchTags', undefined, 'user'), call('kill', ONE), exit(ONE, 1, 0, 1), wait(2_000), look()] },
  { agent: hooks, answers: { listProcesses: [{ value: [{ pid: 4001, ppid: 1000, comm: 'bash' }, { pid: 5000, ppid: 4001, comm: 'claude' }] }] }, steps: [spawn(ONE), host(seen(ONE)), wait(100_000), call('kill', ONE), exit(ONE, 1, 0, 1), wait(2_000), look()] },
  { agent: hooks, answers: { listProcesses: [{ fails: 'timeout' }] }, steps: [spawn(ONE), host(seen(ONE), line(ONE)), wait(100_000), call('suspend', ONE, { suspendedBy: 'user' }), wait(200), exit(ONE, 1, 0, 1), wait(2_000), look()] },
  // The host is gone, or the app quits.
  { agent: hooks, steps: [spawn(ONE), ['quit'], exit(ONE, 1, 1), call('mayRetryLaunch', ONE), call('noteDesignAgentExitedAtStart', ONE, true), call('noteDesignAgentStalledAtStart', ONE, false), look()] },
  // A Design agent.
  { agent: hooks, steps: [spawn(ONE, { designAgentFor: '00000001-0000-0000-0000-000000000000', taskId: 'design-1' }), host(seen(ONE)), call('noteDesignAgentStalledAtStart', ONE, true), wait(100), call('noteDesignAgentExitedAtStart', ONE, true), wait(100), exit(ONE, 1, 1), call('noteDesignAgentExitedAtStart', ONE, false), call('noteDesignAgentExitedAtStart', TWO, false), wait(5_000), look()] },
  { agent: hooks, steps: [spawn(ONE, { designAgentFor: '00000001-0000-0000-0000-000000000000', taskId: 'design-1', openingPrompt: 'none' }), exit(ONE, 1, 1), call('noteDesignAgentExitedAtStart', ONE, false), wait(5_000), look()] },
  // One whose agent ended in its shell, and one whose shell ended.
  ...[[], [exit(ONE, 1, 1)]].map((end): Story => ({ agent: hooks, steps: [spawn(ONE, { designAgentFor: '00000001-0000-0000-0000-000000000000', taskId: 'design-1' }), host(seen(ONE), line(ONE)), wait(100), ...end, call('noteDesignAgentExitedAtStart', ONE, true), wait(5_000), look()] })),
  // One that was paused, and one that went with its host.
  { agent: hooks, steps: [spawn(ONE, { designAgentFor: '00000001-0000-0000-0000-000000000000', taskId: 'design-1' }), host(seen(ONE)), call('suspend', ONE, {}), wait(5_000), call('noteDesignAgentExitedAtStart', ONE, true), wait(5_000), look()] },
  { agent: hooks, steps: [spawn(ONE, { designAgentFor: '00000001-0000-0000-0000-000000000000', taskId: 'design-1' }), host(seen(ONE)), ['down'], wait(100), call('noteDesignAgentExitedAtStart', ONE, true), wait(5_000), look()] },
  // The line ran and the agent said nothing. No node is on this computer, which its hooks need or not, and it ends soon or late.
  ...[{}, { hooksRunNode: true }].flatMap((extra): Story[] => [1_000, 300_000].map((after) => ({ agent: { ...hooks, ...extra }, answers: { listProcesses: [{ value: [{ pid: 4001, ppid: 1000, comm: 'bash' }, { pid: 5000, ppid: 4001, comm: 'claude' }] }] }, steps: [spawn(ONE), host(seen(ONE), line(ONE)), wait(after), exit(ONE, 1, 1), wait(5_000), look()] }))),
  // Soon ended too, but its id was not made here, its agent never tells of its start, or somebody typed.
  { agent: hooks, steps: [spawn(ONE, { mintedAgentSessionId: false }), host(seen(ONE), line(ONE)), wait(1_000), exit(ONE, 1, 1), wait(5_000), look()] },
  { agent: { activity: 'hooks' }, steps: [spawn(ONE), host(seen(ONE), line(ONE)), wait(1_000), exit(ONE, 1, 1), wait(5_000), look()] },
  { agent: hooks, steps: [spawn(ONE), host(seen(ONE), line(ONE)), call('markUserInput', ONE), wait(1_000), exit(ONE, 1, 1), wait(5_000), look()] },
  // A shell with no agent, for minutes.
  { steps: [spawn(ONE, { bare: true, agentName: undefined, agentSessionId: undefined, mintedAgentSessionId: undefined, openingPrompt: undefined }), host(seen(ONE), line(ONE)), wait(300_000), look()] },
  // A Command Terminal that just started is no candidate, whoever asks.
  { agent: hooks, answers: { listProcesses: [{ value: [{ pid: 4001, ppid: 1000, comm: 'bash' }] }] }, steps: [spawn(ONE, terminal), host(seen(ONE)), wait(1_000), call('retireAgentlessSession', ONE), call('hasAgentLeft', ONE), wait(10_000), look()] },
  // The agent spoke, and is gone a second later.
  { agent: hooks, answers: { listProcesses: [{ value: [{ pid: 4001, ppid: 1000, comm: 'bash' }] }] }, steps: [spawn(ONE), upAndRunning(ONE), wait(1_000), call('hasAgentLeft', ONE), wait(10_000), look()] },
  // The agent's program is gone while its shell stays.
  { agent: hooks, answers: { listProcesses: [{ value: [{ pid: 4001, ppid: 1000, comm: 'bash' }] }] }, steps: [spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }])), wait(120_000), look(), call('hasAgentLeft', ONE), call('retireAgentlessSession', ONE), wait(5_000), look()] },
  { agent: hooks, answers: { listProcesses: [{ value: [{ pid: 4001, ppid: 1000, comm: 'bash' }, { pid: 5000, ppid: 4001, comm: 'claude' }] }] }, steps: [spawn(ONE, terminal), upAndRunning(ONE), wait(60_000), call('hasAgentLeft', ONE), look(), host(stream(ONE, [{ type: 'session_end' }])), ['answers', 'listProcesses', [{ value: [{ pid: 4001, ppid: 1000, comm: 'bash' }] }]], wait(20_000), look(), call('retireAgentlessSession', ONE), look()] },
  // What it printed was read, and says nothing known.
  ...[31_000, 200_000].map((after): Story => ({ agent: hooks, answers: { getRawScrollback: [{ value: 'loading' }] }, steps: [spawn(ONE), host(seen(ONE), line(ONE)), wait(after), call('abandonedLaunchTags', undefined, 'user')] })),
  // An agent that is stopped before another one's line ran, sooner than that line needed.
  ...['kill', 'suspend'].map((end): Story => ({ agent: hooks, steps: [spawn(ONE), host(seen(ONE)), wait(40_000), host(line(ONE)), upAndRunning(ONE), other(TWO), host(seen(TWO)), wait(20_000), call(end, TWO, {}), wait(200), exit(TWO, 2, 0, 1), wait(5_000), look(ONE, TWO)] })),
  // Its hooks need node, which this computer has.
  ...[1_000, 300_000].map((after): Story => ({ agent: { ...hooks, hooksRunNode: true }, files: { '/usr/bin/node': '' }, steps: [spawn(ONE), host(seen(ONE), line(ONE)), wait(after), exit(ONE, 1, 1), wait(5_000), look()] })),
  // Nobody is signed in, which another try does not change.
  { agent: { ...hooks, setup: { failure: 'login_required', line: 'Log in' } }, answers: { getRawScrollback: [{ value: 'Log in' }] }, steps: [spawn(ONE, { reportsAgentStart: true }), host(seen(ONE), line(ONE)), wait(100), exit(ONE, 1, 1), wait(10), call('launchOutputClass', ONE), call('mayRetryLaunch', ONE), look()] },
];

/** Focus, mounted panes, the grid a terminal rests at, and repaints. */
const grids: Story[] = [
  {
    agent: hooks,
    steps: [
      spawn(ONE), other(TWO), call('setFocusedSessions', [ONE], 1), look(ONE, TWO), call('setFocusedSessions', [ONE, TWO], 2), look(ONE, TWO), call('setFocusedSessions', [], 1), call('setMountedSessions', [TWO], 1), look(ONE, TWO),
      call('clearFocusedSessionsFor', 2), look(ONE, TWO), call('clearFocusedSessionsFor', 1), call('clearFocusedSessionsFor', 3), look(ONE, TWO), call('setMountedSessions', [ONE], 2), call('setMountedSessions', [], 2), wait(2_000), look(ONE, TWO),
    ],
  },
  {
    // A phone streams the terminal.
    agent: hooks,
    steps: [
      spawn(ONE), upAndRunning(ONE), call('resize', ONE, 100, 40), look(), ['phone', [], [ONE]], look(), call('reconsiderRestingGridAfterMobileRelease', ONE), wait(1_000), wait(5_000), look(), call('resize', ONE, 100, 10), look(), call('setFocusedSessions', [ONE], 1), call('resize', ONE, 90, 30), look(), call('parkRestingGridForMobileSubscriber', ONE), look(),
      call('setMountedSessions', [ONE], 1), call('resize', ONE, 90, 30), call('parkRestingGridForMobileSubscriber', ONE), look(), call('resize', ONE, 50, 12, 'mobile'), look(), call('parkRestingGridForMobileSubscriber', ONE), look(), ['phone', [ONE], [ONE]], call('setFocusedSessions', [], 1), call('setMountedSessions', [], 1), wait(10_000), look(), call('parkRestingGridForMobileSubscriber', TWO),
    ],
  },
  {
    // Sizes that no terminal has, and those of one that is not there.
    agent: hooks,
    steps: [
      call('resize', ONE, 80, 24), spawn(ONE), call('resize', ONE, null, 30), call('resize', ONE, 90, null), look(), call('resize', ONE, 1.5, 0.2), call('resize', ONE, 80.9, 24.9), call('resize', ONE, 80.9, 24.9), call('resize', ONE, 120, 30, 'mobile'), call('resize', ONE, 121, 31, 'park'), look(), host(drawn(ONE)), host(alt(ONE)), look(), call('resize', ONE, 70, 20), host(alt(ONE)), look(),
      call('resize', ONE, 2, 20), host(alt(ONE, false)), call('resize', ONE, 2, 21), host(alt(ONE)), exit(ONE, 1), call('resize', ONE, 80, 24), look(),
    ],
  },
  {
    // A size asked for while the start waits, and while the session is paused.
    agent: hooks,
    steps: [
      call('setMaxConcurrent', 1), spawn(ONE), other(TWO), call('resize', TWO, 90, 33), look(ONE, TWO), call('resize', TWO, 91, 34, 'mobile'), look(ONE, TWO), ['phone', [], [TWO]], call('resize', TWO, 91, 5), look(ONE, TWO), call('reconsiderRestingGridAfterMobileRelease', TWO), wait(10_000), look(ONE, TWO), call('kill', ONE), exit(ONE, 1), wait(3_000), look(ONE, TWO),
      call('suspend', TWO, {}), wait(3_000), call('resize', TWO, 95, 35, 'park'), look(ONE, TWO), other(THREE, { resuming: true }), look(TWO, THREE),
    ],
  },
  {
    agent: hooks,
    steps: [spawn(ONE), call('resetTerminal', ONE), host(alt(ONE)), call('resetTerminal', ONE), look(), call('resetTerminal', ONE), wait(500), look(), call('resetTerminal', ONE), call('resize', ONE, 80, 20), wait(500), call('resetTerminal', ONE), call('kill', ONE), wait(500), call('resetTerminal', TWO), exit(ONE, 1), call('resetTerminal', ONE), look()],
  },
  { agent: hooks, steps: [spawn(ONE), host(alt(ONE)), call('resize', ONE, 80, 2), call('resetTerminal', ONE), call('resize', ONE, 80, 1), call('resetTerminal', ONE), wait(500), look()] },
  // A phone shows a session that runs and one that waits, and a window asks for fewer rows than it can use.
  { agent: hooks, steps: [
    call('setMaxConcurrent', 1), spawn(ONE), other(TWO), upAndRunning(ONE), ['phone', [], [ONE, TWO]], ...[ONE, TWO].flatMap((id) => [19, 20].flatMap((rows) => [call('resize', id, 100, rows, 'mobile'), look(ONE, TWO), call('resize', id, 101, rows), look(ONE, TWO)])),
  ] },
  // A shell with no agent keeps no modes of an agent, and a paused session has no terminal.
  { steps: [spawn(ONE, { bare: true, agentName: undefined, agentSessionId: undefined, mintedAgentSessionId: undefined, openingPrompt: undefined }), host(alt(ONE)), call('resetTerminal', ONE), wait(500), look()] },
  { agent: hooks, steps: [spawn(ONE), upAndRunning(ONE), host(alt(ONE)), call('suspend', ONE, {}), wait(3_000), call('resetTerminal', ONE), exit(ONE, 1), wait(100), call('resetTerminal', ONE), wait(500), look()] },
  { agent: hooks, steps: [spawn(ONE), upAndRunning(ONE), host(alt(ONE)), call('resetTerminal', ONE), exit(ONE, 1), wait(1_000), look()] },
  // A size asked for while the terminal is being made, by a first start and by one that waited in the line.
  { agent: hooks, answers: { spawn: [{ value: { ok: true, pid: 5 }, after: 500 }] }, steps: [spawn(ONE), wait(100), call('resize', ONE, 90, 33), look(), wait(1_000), look(), call('resize', ONE, 91, 34), look()] },
  { agent: hooks, answers: { spawn: [{ value: { ok: true, pid: 5 } }, { value: { ok: true, pid: 6 }, after: 500 }] }, steps: [call('setMaxConcurrent', 1), spawn(ONE), other(TWO), exit(ONE, 1), wait(100), call('resize', TWO, 90, 33), look(ONE, TWO), wait(1_000), look(ONE, TWO), call('suspend', TWO, {}), exit(TWO, 2), wait(3_000), look(ONE, TWO)] },
];

const at = (byteOffset: number, more: Fields = {}): Step => ['trail', { anchor: { agentSessionId: `agent-${ONE}`, byteOffset }, pending: false, reading: false, ...more }];

/** Where in the transcript a turn began, and the runs before this one. */
const anchors: Story[] = [
  {
    agent: hooks,
    steps: [
      at(10), spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }])), look(), call('currentTurnAnchor', ONE), call('reannounceOpenTurn', ONE), host(stream(ONE, [{ type: 'idle' }])), wait(5_000), look(), at(20), host(stream(ONE, [{ type: 'prompt' }])), look(), call('transcriptReadLanded', ONE), look(),
      at(30, { pending: true, reading: true }), host(stream(ONE, [{ type: 'idle' }])), wait(5_000), at(40, { reading: true }), host(stream(ONE, [{ type: 'prompt' }])), look(), at(50), call('transcriptReadLanded', ONE), look(), call('transcriptReadLanded', ONE), look(), call('transcriptReadDropped', ONE),
      host(stream(ONE, [{ type: 'idle' }])), wait(5_000), at(60, { reading: true }), call('transcriptReadLanded', ONE), host(stream(ONE, [{ type: 'prompt' }])), call('transcriptReadDropped', ONE), at(70), call('transcriptReadLanded', ONE), look(), call('transcriptReadDropped', TWO), call('transcriptReadLanded', TWO), call('reannounceOpenTurn', TWO),
      call('suspend', ONE, {}), wait(3_000), look(),
    ],
  },
  { agent: hooks, steps: [spawn(ONE, { openingPrompt: 'none' }), upAndRunning(ONE), look(), host(stream(ONE, [{ type: 'prompt' }])), look(), call('reannounceOpenTurn', ONE), host(stream(ONE, [{ type: 'idle' }])), wait(5_000), look()] },
  { agent: hooks, steps: [['trail', { anchor: null, pending: false, reading: true }], spawn(ONE, { openingPrompt: 'typed' }), upAndRunning(ONE), look(), host(stream(ONE, [{ type: 'idle' }])), wait(5_000), host(stream(ONE, [{ type: 'prompt' }])), look(), at(5), call('transcriptReadLanded', ONE), look()] },
  // A plan is approved while the turn goes on.
  { agent: { ...hooks, approves: 'ExitPlanMode' }, steps: [['approves', [ONE]], at(10), spawn(ONE, { permissionMode: 'plan' }), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }, { type: 'tool_start', tool: 'ExitPlanMode', toolId: 't-1' }])), look(), at(20), wait(5_000), look(), host(stream(ONE, [{ type: 'tool_end', tool: 'ExitPlanMode', toolId: 't-1' }])), look(), host(stream(ONE, [{ type: 'idle' }])), wait(5_000), look()] },
  { agent: hooks, steps: [['earlier', { toolCallCount: 4, toolBreakdown: [{ toolName: 'Bash', callCount: 4, totalDurationMs: 5, interruptedCount: 0 }] }], spawn(ONE), upAndRunning(ONE), look(), call('refreshToolBreakdownAcrossRuns', ONE), call('refreshToolBreakdownAcrossRuns', TWO), host(stream(ONE, [{ type: 'tool_start', tool: 'Read', toolId: 't-1' }, { type: 'tool_end', tool: 'Read', toolId: 't-1' }])), call('refreshToolBreakdownAcrossRuns', ONE), ['earlier', null], call('refreshToolBreakdownAcrossRuns', ONE), spawn(TWO, terminal), look(ONE, TWO)] },
  // A place that was known stays when the next look finds none.
  { agent: hooks, steps: [at(10), spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }])), host(stream(ONE, [{ type: 'idle' }])), wait(5_000), look(), ['trail', { anchor: null, pending: false, reading: false }], call('transcriptReadLanded', ONE), look(), host(stream(ONE, [{ type: 'prompt' }])), look()] },
  { agent: hooks, steps: [at(10), spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }])), host(stream(ONE, [{ type: 'idle' }])), wait(5_000), at(40, { reading: true }), host(stream(ONE, [{ type: 'prompt' }])), look(), ['trail', { anchor: null, pending: false, reading: false }], call('transcriptReadLanded', ONE), look()] },
  // Two sessions, and the transcript of one.
  { agent: hooks, steps: [at(10, { of: ONE }), spawn(ONE), other(TWO), upAndRunning(ONE), upAndRunning(TWO), host(stream(ONE, [{ type: 'prompt' }]), stream(TWO, [{ type: 'prompt' }])), look(ONE, TWO), call('currentTurnAnchor', ONE), call('currentTurnAnchor', TWO), call('transcriptReadLanded', TWO), look(ONE, TWO)] },
];

/** The line of starts, columns, and taking back sessions on a host. */
const queue: Story[] = [
  {
    agent: hooks,
    steps: [
      call('setMaxConcurrent', 1), spawn(ONE), other(TWO, { rebuilds: 'ok' }), spawn(THREE, { taskId: '00000003-0000-0000-0000-000000000000', rebuilds: 'throws' }), look(ONE, TWO, THREE), call('rebuildQueuedCommand', TWO, { model: 'opus', effort: null }), call('rebuildQueuedCommand', THREE, { model: null, effort: 'high' }), call('rebuildQueuedCommand', ONE, { model: null, effort: null }), look(ONE, TWO, THREE),
      call('drainQueue'), call('awaitAgentLaunched', TWO, 60_000), exit(ONE, 1), wait(500), look(ONE, TWO, THREE), call('setMaxConcurrent', null), wait(500), look(ONE, TWO, THREE), call('drainQueue'),
    ],
  },
  {
    // A column that takes no more.
    agent: hooks,
    steps: [
      ['gate', ['00000002-0000-0000-0000-000000000000']], spawn(ONE), other(TWO), look(ONE, TWO), ['hold', 'slot', 'holdColumnSlot', 'project-1', '00000001-0000-0000-0000-000000000000'], ['hold', 'none', 'holdColumnSlot', 'project-1', '00000009-0000-0000-0000-000000000000'], call('kill', ONE), exit(ONE, 1), wait(100), look(ONE, TWO), ['release', 'none'], ['release', 'slot'], look(ONE, TWO), ['gate', []], call('drainQueue'), wait(100), look(ONE, TWO),
    ],
  },
  { agent: hooks, steps: [call('setMaxConcurrent', 0), spawn(ONE), spawn(TWO, terminal), look(ONE, TWO), call('kill', ONE), look(ONE, TWO), call('setMaxConcurrent', 2), wait(100), look(ONE, TWO)] },
  // The app quits before the start.
  { agent: hooks, steps: [['quit'], spawn(ONE), look()] },
  // A start that fails, and one that is called off on its way.
  { agent: hooks, answers: { spawn: [{ fails: 'timeout' }, { value: { ok: false, error: { message: 'no such file', code: 'ENOENT' }, previousScrollback: '' } }, { value: { ok: true, pid: 5 }, after: 100 }] }, steps: [spawn(ONE), wait(100), look(), spawn(TWO), wait(100), look(ONE, TWO), spawn(THREE), look(THREE), call('killByTaskId', '00000001-0000-0000-0000-000000000000'), call('awaitExit', THREE), wait(200), look(ONE, TWO, THREE), exit(THREE, 3), wait(12_000), look(THREE)] },
  { agent: hooks, answers: { spawn: [{ value: { ok: true, pid: 5 }, after: 100 }] }, steps: [spawn(ONE), look(), call('suspend', ONE, {}), wait(200), look(), other(TWO), call('removeByTaskId', '00000002-0000-0000-0000-000000000000', {}), wait(200), wait(12_000), look(ONE, TWO)] },
  // A second session of the task takes the place of the first, resumed.
  { agent: hooks, steps: [spawn(ONE), upAndRunning(ONE), call('suspend', ONE, { suspendedBy: 'user' }), wait(3_000), exit(ONE, 1), wait(100), look(), spawn(TWO, { resuming: true, resumedBy: 'recovery' }), look(ONE, TWO), upAndRunning(TWO), exit(TWO, 2), spawn(THREE, { resuming: true }), look(ONE, TWO, THREE)] },
  {
    // Sessions that a host kept.
    agent: { ...hooks, usage: { model: { id: 'm-2', displayName: 'M2' } } as never },
    answers: { remote: [{ value: [{ sessionId: ONE, rejoined: true }] }, { value: [{ sessionId: TWO, rejoined: false }] }, { value: [{ sessionId: TWO, rejoined: false }] }, { value: [{ sessionId: TWO, rejoined: false }] }, { value: { hostId: 'host-0001' } }], getScrollback: [{ value: 'a screen', after: 10 }] },
    steps: [
      ['adopt', { id: ONE, remote: REMOTE, agentSessionId: 'agent-1', restoredGrid: { cols: 100, rows: 40 }, runSoFar: { toolBreakdown: [], compactionCount: 2 }, modelSoFar: { id: 'm-1', displayName: 'M' }, occupancySoFar: 12 }], ['adopt', { id: ONE, remote: REMOTE }], look(), wait(100), look(),
      ['adopt', { id: ONE, remote: REMOTE }], ['adopt', { id: TWO, taskId: '00000002-0000-0000-0000-000000000000', remote: REMOTE }], look(ONE, TWO), call('remoteHostRequest', { op: 'addHost', hostId: 'host-0001', connection: { sshPath: 'ssh', args: ['box'], remoteCommand: 'relay', installId: 'install-1', label: 'desk' }, sessions: [{ sessionId: ONE, ptyId: 1 }, { sessionId: TWO, ptyId: 2 }] }),
    ],
  },
  // The app quits while a start waits.
  { agent: hooks, steps: [call('setMaxConcurrent', 1), spawn(ONE), other(TWO), ['quit'], exit(ONE, 1), wait(1_000), look(ONE, TWO)] },
  // A lower limit ends nothing. A start waits until fewer run than it allows.
  { agent: hooks, steps: [
    call('setMaxConcurrent', 2), spawn(ONE), other(TWO), upAndRunning(ONE), upAndRunning(TWO), call('setMaxConcurrent', 1), wait(5_000), look(ONE, TWO),
    spawn(THREE, { taskId: '00000003-0000-0000-0000-000000000000' }), wait(500), look(ONE, TWO, THREE), exit(ONE, 1), wait(500), look(ONE, TWO, THREE), exit(TWO, 2), wait(500), look(ONE, TWO, THREE),
  ] },
];

/** What a start on an SSH host brings. */
const there = {
  remote: REMOTE, cliTarget: { kind: 'ssh', hostId: 'host-0001', home: '/home/box', shellName: 'bash', localHome: '/mirror/home', roots: [{ local: '/project', host: '/home/box/project' }] },
  statusOutputPath: '/project/.kangentic/sessions/a/status.json', eventsOutputPath: '/project/.kangentic/sessions/a/events.jsonl', exitSequence: ['\x03', { delayMs: 50 }, '/exit\r'],
};
export const AT_HOST = there;
const REFUSED = { value: { ok: false, error: { message: 'live', code: 'SPAWN_REFUSED_LIVE' }, previousScrollback: '' } };
const STARTED = { value: { ok: true, pid: 5 } };
const chunk = { type: 'fileChunk', sessionId: ONE, key: 'transcript', offset: 0, reset: true, size: 3, data: 'YWJj' };
const file = { type: 'hookFile', sessionId: ONE, folder: 'inbox', name: '1.json', content: '{}' };
const kept = (id: string, extra: Fields = {}): Step => ['adopt', { id, agentName: 'claude', agentSessionId: `agent-${id}`, ...there, ...extra }];
const rejoined = (...ids: string[]) => ({ value: ids.map((sessionId) => ({ sessionId, rejoined: true })) });
const addHost = call('remoteHostRequest', { op: 'addHost', hostId: 'host-0001', connection: { sshPath: 'ssh', args: ['box'], remoteCommand: 'relay', installId: 'install-1', label: 'desk' }, sessions: [{ sessionId: ONE, ptyId: 1 }] });
/** Sessions on SSH hosts. */
const remote: Story[] = [
  // The shell ends before anything is said of its silent agent, and right after its agent said goodbye.
  { agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, there), host(seen(ONE)), wait(10_000), exit(ONE, 1, 1), wait(300_000), look()] },
  { agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, { ...there, ...terminal }), upAndRunning(ONE), host(stream(ONE, [{ type: 'session_end' }])), wait(1_000), exit(ONE, 1), wait(10_000), look()] },
  {
    // From its start to its end.
    agent: { ...hooks, graceful: true }, answers: { spawn: [STARTED] },
    steps: [
      ['relay', { settles: [ONE] }], spawn(ONE, there), look(), call('liveRemotePtys', 'host-0001'), upAndRunning(ONE), host(file, { ...file, claim: true }, chunk), look(), host({ type: 'agentSessionId', sessionId: ONE, capturedId: 'agent-9' }), look(),
      ['found', ONE, 'agent-10'], look(), call('remoteTranscriptSettled', ONE), call('remoteTranscriptSettled', TWO), call('write', ONE, 'hello'), call('resize', ONE, 100, 30), host(stream(ONE, [{ type: 'prompt' }])), call('remoteHostRequest', { op: 'addHost', hostId: 'host-0001', connection: { sshPath: 'ssh', args: ['box'], remoteCommand: 'relay', installId: 'install-1', label: 'desk' }, sessions: [{ sessionId: ONE, ptyId: 1 }, { sessionId: TWO, ptyId: 2 }] }),
      call('remoteHostRequest', { op: 'removeHost', hostId: 'host-0001' }), host(link('host-0001', 'reconnecting')), wait(30_000), look(), call('suspend', ONE, { suspendedBy: 'user' }), wait(500), exit(ONE, 1), wait(3_000), look(), call('remove', ONE), look(),
    ],
  },
  {
    // An agent that is typed into at its end, and a second session that takes the place of the first.
    agent: hooks, answers: { spawn: [STARTED] },
    steps: [
      ['relay', {}], ['found', ONE, 'agent-7'], spawn(ONE, there), ['found', ONE, 'agent-7'], look(), upAndRunning(ONE), call('kill', ONE), look(), wait(2_000), exit(ONE, 1), look(),
      spawn(TWO, { ...there, resuming: true, resumedBy: 'user' }), look(ONE, TWO), call('awaitExit', TWO), call('kill', TWO, { immediate: true }), exit(TWO, 2), wait(100), look(ONE, TWO), call('removeByTaskId', TASKS[0], {}), look(ONE, TWO),
    ],
  },
  { agent: hooks, steps: [['relay', { refuses: 'The host has no room.' }], spawn(ONE, there), wait(100), look(), spawn(TWO, { ...there, startPath: 'retry' }), wait(100), look(ONE, TWO)] },
  { agent: hooks, answers: { spawn: [{ fails: 'timeout' }, { fails: 'exited' }, { fails: 'no room' }] }, steps: [['relay', {}], spawn(ONE, there), wait(100), look(), spawn(TWO, there), wait(100), look(ONE, TWO), spawn(THREE, there), wait(100), look(ONE, TWO, THREE)] },
  // Called off while the host gets the files.
  { agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', { after: 500 }], spawn(ONE, there), wait(100), call('kill', ONE), call('awaitExit', ONE), wait(1_000), look(), spawn(TWO, there), wait(100), ['quit'], wait(1_000), look(ONE, TWO)] },
  // The host still has an earlier terminal of the task.
  { agent: hooks, answers: { spawn: [REFUSED, STARTED] }, steps: [['relay', {}], spawn(ONE, there), look(), spawn(TWO, there), look(ONE, TWO)] },
  { agent: hooks, answers: { spawn: [STARTED, REFUSED, STARTED] }, steps: [['relay', {}], spawn(ONE, there), upAndRunning(ONE), ['settler', { outcome: 'cleared_by_wait', ranForMs: 750, liveSessionIds: [] }], spawn(TWO, there), look(ONE, TWO)] },
  { agent: hooks, answers: { spawn: [STARTED, REFUSED] }, steps: [['relay', {}], spawn(ONE, there), upAndRunning(ONE), ['settler', { outcome: 'cleared', ranForMs: 10, liveSessionIds: [] }], spawn(TWO, there), look(ONE, TWO), exit(ONE, 1), look(ONE, TWO)] },
  { agent: hooks, answers: { spawn: [STARTED, REFUSED] }, steps: [['relay', {}], ['settler', { outcome: 'still_live', ranForMs: 5_000, liveSessionIds: ['session-8'] }], spawn(ONE, there), exit(ONE, 1), spawn(TWO, there), look(ONE, TWO)] },
  {
    // Agents that ran on while the app was closed.
    agent: { ...hooks, usage: { model: { id: 'm-2', displayName: 'M2' } } as never }, answers: { remote: [rejoined(ONE), rejoined(TWO)], getScrollback: [{ value: 'a screen', after: 10 }] },
    steps: [
      ['relay', { after: 200 }], kept(ONE, { restoredGrid: { cols: 100, rows: 40 }, runSoFar: { toolBreakdown: [{ toolName: 'Bash', callCount: 3, totalDurationMs: 40, interruptedCount: 1 }], compactionCount: 2 }, modelSoFar: { id: 'm-1', displayName: 'M' }, occupancySoFar: 12 }), kept(ONE), look(), wait(300), look(), kept(ONE), wait(5_000), look(), host(stream(ONE, [{ type: 'prompt' }])), look(),
      kept(TWO, { taskId: TASKS[1] }), wait(300), look(ONE, TWO), host({ type: 'remoteSessions', hostId: 'host-0001', lost: [TWO], adoptable: [] }), look(ONE, TWO), call('killAll', { allowGrace: true }), look(ONE, TWO),
    ],
  },
  { agent: hooks, answers: { remote: [rejoined(ONE)] }, steps: [['relay', { refuses: 'no' }], kept(ONE), look(), call('liveRemotePtys', 'host-0001')] },
  { agent: hooks, answers: { remote: [{ fails: 'timeout' }, { fails: 'broken' }] }, steps: [['relay', {}], kept(ONE), wait(100), look(), kept(ONE), look()] },
  // A session is taken back by an agent whose screen tells no usage, when the screen cannot be read, and when it is
  // removed before the screen came.
  { agent: hooks, answers: { remote: [rejoined(ONE)] }, steps: [['relay', {}], kept(ONE), wait(100), look()] },
  { agent: { ...hooks, usage: { model: { id: 'm-2', displayName: 'M2' } } as never }, answers: { remote: [rejoined(ONE)], getScrollback: [{ fails: 'broken' }] }, steps: [['relay', {}], kept(ONE), wait(100), look()] },
  { agent: { ...hooks, usage: { model: { id: 'm-2', displayName: 'M2' } } as never }, answers: { remote: [rejoined(ONE)], getScrollback: [{ value: 'a screen', after: 500 }] }, steps: [['relay', {}], kept(ONE), wait(100), call('remove', ONE), wait(1_000), look()] },
  // A shell beside the agent has no files there.
  { agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, there), spawn(TWO, { bare: true, agentName: undefined, agentSessionId: undefined, mintedAgentSessionId: undefined, openingPrompt: undefined, taskId: 'shell-1', shellFor: { kind: 'task', taskId: TASKS[0] }, processTag: TASKS[0], remote: REMOTE, cliTarget: there.cliTarget }), look(ONE, TWO), call('listShellPanes', { kind: 'task', taskId: TASKS[0] }), exit(TWO, 2), look(ONE, TWO)] },
  { agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, { ...there, command: `claude --prompt '${'x'.repeat(4_000)}'` }), look(), exit(ONE, 1, 1), look()] },
  { agent: hooks, steps: [['relay', {}], spawn(ONE, { ...there, ...terminal }), host(link('host-0001', 'reconnecting')), call('endCommandTerminal', ONE, {}), wait(20_000), look()] },
  // An agent nobody took over yet is not told of, although it works.
  { agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, { ...there, hiddenUntilAdopted: true }), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }])), addHost, call('adoptSession', ONE), look(), addHost] },
  // The link is down when the time of a silent start is over, and nothing is said of its agent before the link is back.
  { agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, there), host(seen(ONE), line(ONE)), wait(1_000), host(link(HOST, 'reconnecting')), wait(130_000), look(), host(link(HOST, 'connected')), wait(1_000), look(), wait(130_000), look()] },
  // The agent of a Command Terminal says no goodbye, and its silence ends nothing.
  { agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, { ...there, ...terminal }), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }, { type: 'idle' }])), wait(400_000), look()] },
  // It is stopped while the link is away. The stop goes to the host, and nothing on this computer is looked for or ended.
  ...['kill', 'suspend'].map((end): Story => ({ agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, there), upAndRunning(ONE), wait(100_000), host(link(HOST, 'reconnecting')), call(end, ONE, {}), wait(20_000), look(), host(link(HOST, 'connected')), exit(ONE, 1), wait(5_000), look()] })),
  // The link is away in the middle of a turn, for longer than a silent agent counts as stuck. The turn goes on, and it ends when the agent says so.
  ...[{}, terminal].map((kind): Story => ({ agent: hooks, answers: { spawn: [STARTED] }, steps: [
    ['relay', {}], spawn(ONE, { ...there, ...kind }), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }])), wait(1_000), host(link(HOST, 'reconnecting')), wait(400_000), look(), host(link(HOST, 'connected')), wait(1_000), look(), host(stream(ONE, [{ type: 'idle' }])), wait(5_000), look(),
  ] })),
  // The agent of a Command Terminal may be gone when the link drops. The terminal stays until the link is back and its output says so.
  { agent: hooks, answers: { spawn: [STARTED], getRawScrollback: [{ value: 'dev@host:~$ clear; claude --resume abc\r\n\u001b[H\u001b[2J\u001b[3JGoodbye.\r\ndev@host:~$ ' }] }, steps: [
    ['relay', {}], spawn(ONE, { ...there, ...terminal }), host(seen(ONE), line(ONE), link(HOST, 'reconnecting')), wait(31_000), host(seen(ONE)), wait(10_000), look(), host(link(HOST, 'connected'), seen(ONE)), wait(60_000), look(),
  ] },
];

const letGoNow = call('letGoRemoteTerminals', HOST);
const killLetGo = call('killLetGoRemoteTerminal', HOST, ONE);
const saidGone = (exitCode: number | null) => call('settleGoneRemoteTerminal', HOST, ONE, exitCode);
const atHost = (steps: Step[], answers: Story['answers'] = { spawn: [STARTED] }): Story => ({ agent: hooks, answers, steps: [['relay', {}], ...steps] });
/** Terminals on a host that no session uses any more, and that did not exit. */
const letGo: Story[] = [
  // A young agent is removed: its kill follows its exit keys, what it still prints brings nothing back, and its exit removes it from the host.
  atHost([
    spawn(ONE, there), upAndRunning(ONE), letGoNow, killLetGo, call('remove', ONE), letGoNow, killLetGo, call('letGoRemoteTerminals', 'host-0002'), host(alt(ONE), { type: 'pasteMode', sessionId: ONE, bracketed: true }, { type: 'ptyData', sessionId: ONE }), look(),
    wait(2_000), letGoNow, exit(ONE, 1, 129), letGoNow, look(),
  ]),
  // A pause has sent its kill and the terminal lives on. The host says later that it is gone, and tells no exit of its own.
  ...[129, null].map((exitCode) => atHost([spawn(ONE, there), upAndRunning(ONE), wait(70_000), call('suspend', ONE, {}), letGoNow, wait(100), letGoNow, wait(10_000), letGoNow, killLetGo, letGoNow, saidGone(exitCode), wait(1_999), letGoNow, saidGone(7), wait(1), letGoNow, look(), exit(ONE, 1, 3), wait(3_000), look()])),
  // A pause is under way and has sent no kill yet. One sent for it is the first, and the one of the pause changes no time.
  atHost([spawn(ONE, there), upAndRunning(ONE), wait(70_000), call('suspend', ONE, {}), wait(60), killLetGo, letGoNow, wait(9_000), letGoNow, exit(ONE, 1), look()]),
  // The terminal's own exit comes after the host said that it is gone.
  atHost([spawn(ONE, there), upAndRunning(ONE), call('kill', ONE, { immediate: true }), letGoNow, saidGone(null), wait(500), exit(ONE, 1, 7), wait(3_000), look()]),
  // Another session of another host, and nobody's.
  atHost([spawn(ONE, there), upAndRunning(ONE), call('kill', ONE, { immediate: true }), call('settleGoneRemoteTerminal', 'host-0002', ONE, 1), call('settleGoneRemoteTerminal', HOST, TWO, 1), call('killLetGoRemoteTerminal', HOST, TWO), wait(3_000), letGoNow]),
  // The session has started again, so its old terminal is not ended by its name.
  atHost([spawn(ONE, there), upAndRunning(ONE), call('kill', ONE, { immediate: true }), letGoNow, saidGone(1), wait(100), spawn(ONE, there), letGoNow, killLetGo, saidGone(1), wait(3_000), call('liveRemotePtys', HOST), look()]),
  // A start is called off or its session is removed, before the host has answered. Its terminal counts once it was ended.
  ...['kill', 'remove'].map((end) => atHost([spawn(ONE, there), wait(100), letGoNow, call(end, ONE), letGoNow, wait(500), letGoNow, look(), exit(ONE, 1), wait(100), letGoNow, look()], { spawn: [{ ...STARTED, after: 400 }] })),
  // A start that nobody called off, and a session that is being taken back.
  atHost([spawn(ONE, there), wait(100), letGoNow, saidGone(1), killLetGo, wait(500), letGoNow, look()], { spawn: [{ ...STARTED, after: 400 }] }),
  atHost([kept(ONE), wait(100), call('liveRemotePtys', HOST), letGoNow, killLetGo, saidGone(1), wait(500), letGoNow, wait(3_000), look()], { remote: [{ ...rejoined(ONE), after: 400 }] }),
  // The app ends its manager while it waits for an exit.
  atHost([spawn(ONE, there), upAndRunning(ONE), call('kill', ONE, { immediate: true }), saidGone(1), call('dispose'), wait(3_000), call('liveRemotePtys', HOST)]),
];

const typedLine = 'dev@host:~$ clear; claude --resume abc\r\n\u001b[H\u001b[2J\u001b[3J';
const NOT_FOUND = 'sh: claude: not found\r\ndev@host:~$ ';
/** What a start that takes long has printed so far, and what is concluded from it. */
const slowStarts: Story[] = [NOT_FOUND, 'Goodbye.\r\ndev@host:~$ ', 'dev@host:~$ ', 'loading', ''].flatMap((printed): Story[] => {
  const answers = { getRawScrollback: [{ value: typedLine + printed }] };
  const slow = (start: Step): Step[] => [start, host(seen(ONE), line(ONE)), wait(29_000), look(), wait(2_000), host(seen(ONE)), look(), wait(4_000), host(seen(ONE)), wait(60_000), look(), wait(200_000), look()];
  const alone = { value: [{ pid: 4001, ppid: 1000, comm: 'bash' }] };
  const together = { value: [...alone.value, { pid: 5000, ppid: 4001, comm: 'claude' }] };
  return [
    ...[alone, together].map((processes): Story => ({ agent: hooks, answers: { ...answers, listProcesses: [processes] }, steps: slow(spawn(ONE)) })),
    { agent: hooks, answers: { ...answers, spawn: [STARTED] }, steps: [['relay', {}], ...slow(spawn(ONE, there))] },
    { agent: hooks, answers: { ...answers, spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, there), host(seen(ONE), line(ONE), link(HOST, 'reconnecting')), wait(40_000), look(), host(link(HOST, 'connected'), seen(ONE)), wait(60_000), look()] },
    { agent: { activity: 'hooks' }, answers: { ...answers, listProcesses: [alone] }, steps: slow(spawn(ONE, terminal)) },
  ];
});
// The agent is up before its output was read.
slowStarts.push({ agent: hooks, answers: { getRawScrollback: [{ value: typedLine + NOT_FOUND, after: 3_000 }], listProcesses: [{ value: [{ pid: 4001, ppid: 1000, comm: 'bash' }, { pid: 5000, ppid: 4001, comm: 'claude' }] }] }, steps: [spawn(ONE), host(seen(ONE), line(ONE)), wait(31_000), upAndRunning(ONE), wait(5_000), look()] });

// The output cannot be read, and the session is removed while the next read waits its turn.
for (const after of [200_000, 0]) {
  slowStarts.push({ agent: { activity: 'hooks' }, answers: { getRawScrollback: [{ fails: "The terminal host is busy" }], listProcesses: [{ value: [{ pid: 4001, ppid: 1000, comm: 'bash' }] }] }, steps: [spawn(ONE, terminal), host(seen(ONE), line(ONE)), wait(31_000), host(seen(ONE)), wait(after), call('remove', ONE), wait(200_000), look()] });
}

const SHELL_ONLY = { value: [{ pid: 4001, ppid: 1000, comm: 'bash' }] };
const WITH_AGENT = { value: [...SHELL_ONLY.value, { pid: 5000, ppid: 4001, comm: 'claude' }] };
/** An event the app made for the agent, which is no sign of the agent's own. */
const made = stream(ONE, [{ type: 'prompt', detail: 'pty-activity' }]);
/** What happens just before, at and just after a limit. */
const limits: Story[] = [
  // An agent that said nothing ends, and is stopped.
  ...[119_999, 120_000, 120_001].map((after): Story => ({ agent: hooks, answers: { listProcesses: [WITH_AGENT] }, steps: [spawn(ONE), host(seen(ONE), line(ONE)), wait(after), exit(ONE, 1, 1), wait(1_000), look()] })),
  ...[14_999, 15_000, 15_001].map((after): Story => ({ agent: hooks, answers: { listProcesses: [WITH_AGENT] }, steps: [spawn(ONE), host(seen(ONE)), wait(after), call('kill', ONE), exit(ONE, 1, 0, 1), wait(5_000), look()] })),
  // Its line ran late.
  ...[60_000, 119_999, 120_000].map((after): Story => ({ agent: hooks, answers: { listProcesses: [WITH_AGENT] }, steps: [spawn(ONE), host(seen(ONE)), wait(after), host(line(ONE)), wait(30_000), exit(ONE, 1, 1), wait(1_000), look()] })),
  // Somebody asks whether it is gone, with and without a sign of it.
  ...[1_000, 29_999, 30_000, 119_999, 120_000].flatMap((after): Story[] => [[], [made]].map((signs) => ({ agent: hooks, answers: { listProcesses: [WITH_AGENT] }, steps: [spawn(ONE), host(seen(ONE), line(ONE), ...signs), wait(after), ['answers', 'listProcesses', [SHELL_ONLY]], call('hasAgentLeft', ONE), wait(10_000), look()] }))),
  ...[29_999, 30_000, 120_000].flatMap((after): Story[] => [[], [made]].map((signs) => ({ agent: hooks, answers: { listProcesses: [WITH_AGENT] }, steps: [spawn(ONE), host(seen(ONE), line(ONE), ...signs), wait(after), ['answers', 'listProcesses', [SHELL_ONLY]], call('retireAgentlessSession', ONE), wait(1_000), look()] }))),
  // It ends while somebody asks.
  { agent: hooks, answers: { listProcesses: [SHELL_ONLY] }, steps: [spawn(ONE), host(seen(ONE), line(ONE), made), wait(1_000), call('hasAgentLeft', ONE), wait(1_000), exit(ONE, 1), wait(10_000), look()] },
  // Its output says at the last moment why it failed.
  ...[29_999, 30_000, 119_999, 120_000].map((after): Story => ({ agent: hooks, answers: { listProcesses: [WITH_AGENT], getRawScrollback: [{ value: 'loading' }] }, steps: [spawn(ONE), host(seen(ONE), line(ONE)), wait(after), ['answers', 'getRawScrollback', [{ value: typedLine + NOT_FOUND }]], host(seen(ONE)), wait(1), look(), wait(10_000), look()] })),
  // An agent that never started is found gone, by who asks and by the app itself, and somebody takes that on.
  ...[[], ['agent-never-started']].flatMap((hears) => [spawn(ONE), spawn(ONE, terminal)].flatMap((start): Story[] => [
    { agent: hooks, hears, answers: { listProcesses: [SHELL_ONLY] }, steps: [start, host(seen(ONE), line(ONE)), wait(130_000), look(), wait(60_000), look()] },
    { agent: hooks, hears, answers: { listProcesses: [WITH_AGENT] }, steps: [start, host(seen(ONE), line(ONE)), wait(130_000), ['answers', 'listProcesses', [SHELL_ONLY]], call('retireAgentlessSession', ONE), wait(1_000), look(), wait(60_000), look()] },
  ])),
  // An agent that is gone is taken out of its shell, whose own end says that something failed.
  { agent: hooks, answers: { listProcesses: [SHELL_ONLY] }, steps: [spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }])), wait(60_000), call('retireAgentlessSession', ONE), look(), exit(ONE, 1, 1), wait(1_000), look()] },
  // It prints all the time after its grace, and its output is not read for each line. The wait grows by half each time, and
  // the story ends before it has half milliseconds, which no real timer keeps.
  { agent: hooks, answers: { listProcesses: [WITH_AGENT], getRawScrollback: [{ value: 'loading' }] }, steps: [spawn(ONE), host(seen(ONE), line(ONE)), wait(29_000), ...Array.from({ length: 22 }).flatMap((): Step[] => [host(seen(ONE)), wait(2_000)]), look()] },
  // It waits at a screen that a person answers, for longer than a start may take.
  ...(['trust_prompt', 'sign_in'] as const).map((screen): Story => ({ agent: { ...hooks, screen, waits: true }, answers: { listProcesses: [WITH_AGENT], getRawScrollback: [{ value: 'Trust this folder?' }] }, steps: [spawn(ONE), host(seen(ONE), line(ONE)), wait(31_000), look(), host(seen(ONE)), wait(130_000), look(), upAndRunning(ONE), wait(1_000), look()] })),
  // The profile of the shell takes a minute and a half before the line runs.
  { agent: hooks, answers: { listProcesses: [WITH_AGENT] }, steps: [spawn(ONE), host(seen(ONE)), wait(90_000), look(), upAndRunning(ONE), wait(60_000), look()] },
];

const PROGRAM = { agentCliPath: '/opt/agent/claude' };
/** The shell, and a program of its profile. */
const IN_PROFILE = { value: [...SHELL_ONLY.value, { pid: 4500, ppid: 4001, comm: 'starship' }] };
const BEHIND_ANOTHER = { value: [...SHELL_ONLY.value, { pid: 4500, ppid: 4001, comm: 'script' }, { pid: 5000, ppid: 4500, comm: 'claude' }] };
const PRINTED = { nothing: '', banner: 'Welcome to the shell\r\n', prompt: 'dev@host:~$ ', question: 'Update the theme now? [Y/n] ', echoed: 'dev@host:~$ clear; claude --resume abc' };
const pending = call('isLaunchLinePending', ONE);
const awaitsLine: Step = ['signalled', 'wait', 'awaitLateLaunchLine', ONE];
const ran = (): Step => host(seen(ONE), line(ONE));
const runs = (printed: string, processes: Answer = IN_PROFILE) => ({ getRawScrollback: [{ value: printed }], listProcesses: [processes] });
/** A shell that takes long to run the line that starts its agent. 0.74.0 gives it two minutes, and the version after it four. */
const unrunLine: Story[] = [
  // What it has printed, and nothing more comes. It is looked at just before and after each limit.
  ...Object.values(PRINTED).flatMap((printed): Story[] => [hooks, { activity: 'hooks' } as const].map((agent) => ({
    agent, answers: runs(printed), steps: [spawn(ONE, PROGRAM), ...(printed ? [host(seen(ONE))] : []), wait(119_999), pending, look(), wait(2), pending, look(), wait(119_998), pending, look(), wait(2), pending, look(), wait(60_000), look()],
  }))),
  // The line runs late, and its agent comes up, says nothing, or is gone.
  ...[40_000, 125_000, 150_000, 200_000, 239_999, 241_000].flatMap((after): Story[] => [[upAndRunning(ONE)], [ran()], [ran(), ['answers', 'listProcesses', [SHELL_ONLY]]] as Step[]].map((end) => ({
    agent: hooks, answers: runs(PRINTED.echoed), steps: [spawn(ONE, PROGRAM), host(seen(ONE)), wait(after), ...end, wait(1), look(), pending, call('mayRetryLaunch', ONE), wait(29_999), look(), wait(95_000), look(), pending],
  }))),
  // It ran and its output names the cause, or the shell ends while the line waits.
  { agent: hooks, answers: runs(PRINTED.echoed), steps: [spawn(ONE, PROGRAM), host(seen(ONE)), wait(200_000), ['answers', 'getRawScrollback', [{ value: typedLine + NOT_FOUND }]], ran(), wait(6_000), look(), wait(60_000), look()] },
  ...[60_000, 130_000, 239_000].map((after): Story => ({ agent: hooks, answers: runs(PRINTED.echoed), steps: [spawn(ONE, PROGRAM), host(seen(ONE)), wait(after), exit(ONE, 1, 1), wait(1_000), look(), wait(200_000), look()] })),
  // It stops at a question only after two minutes, at a prompt that turns out to be busy, or prints while it is read.
  { agent: hooks, answers: runs(PRINTED.echoed), steps: [spawn(ONE, PROGRAM), host(seen(ONE)), wait(135_000), ['answers', 'getRawScrollback', [{ value: PRINTED.question }]], host(seen(ONE)), wait(59_999), look(), wait(2), look(), pending, wait(60_000), look()] },
  { agent: hooks, answers: runs(PRINTED.prompt), steps: [spawn(ONE, PROGRAM), wait(70_000), host(seen(ONE)), wait(50_001), look(), wait(5_000), upAndRunning(ONE), wait(130_000), look()] },
  { agent: hooks, answers: { ...runs(PRINTED.prompt), getRawScrollback: [{ value: PRINTED.prompt, after: 3_000 }] }, steps: [spawn(ONE, PROGRAM), host(seen(ONE)), wait(111_000), host(seen(ONE)), wait(20_000), look(), wait(70_000), look()] },
  { agent: hooks, answers: { ...runs(PRINTED.prompt), getRawScrollback: [{ value: PRINTED.prompt, after: 3_000 }] }, steps: [spawn(ONE, PROGRAM), host(seen(ONE)), wait(111_000), host(line(ONE)), wait(20_000), look(), wait(70_000), look()] },
  // Its output cannot be read, once and ever, or its processes cannot.
  ...[[{ fails: 'The terminal host is busy' }, { value: PRINTED.prompt }], [{ fails: 'timeout' as const }]].map((getRawScrollback): Story => ({ agent: hooks, answers: { ...runs(''), getRawScrollback }, steps: [spawn(ONE, PROGRAM), host(seen(ONE)), wait(112_000), look(), wait(10_000), look(), wait(130_000), look()] })),
  { agent: hooks, answers: { ...runs(PRINTED.echoed), listProcesses: [{ fails: 'The terminal host is busy' }] }, steps: [spawn(ONE, PROGRAM), host(seen(ONE)), wait(130_000), look(), call('automatedKeysScreenBlocker', ONE), wait(120_000), look()] },
  // The agent is up in a shell whose clear nobody recognized, under the shell or behind another program. No path, no proof.
  ...[PROGRAM, {}].flatMap((program) => [WITH_AGENT, BEHIND_ANOTHER, IN_PROFILE, SHELL_ONLY].map((processes): Story => ({
    agent: { activity: 'hooks' }, answers: runs(PRINTED.echoed, processes), steps: [spawn(ONE, program), host(seen(ONE)), wait(20_000), call('automatedKeysScreenBlocker', ONE), wait(105_000), look(), call('automatedKeysScreenBlocker', ONE), wait(120_000), look(), call('automatedKeysScreenBlocker', ONE)],
  }))),
  // The line runs while the processes are listed for the keys.
  { agent: { activity: 'hooks' }, answers: { ...runs(PRINTED.echoed), listProcesses: [{ ...IN_PROFILE, after: 500 }] }, steps: [spawn(ONE, PROGRAM), host(seen(ONE)), wait(20_000), call('automatedKeysScreenBlocker', ONE), wait(100), ran(), wait(1_000), call('automatedKeysScreenBlocker', ONE), wait(1_000)] },
  // The shell ends while the processes are listed for the keys.
  { agent: { activity: 'hooks' }, answers: { ...runs(PRINTED.echoed, SHELL_ONLY), listProcesses: [{ ...IN_PROFILE, after: 500 }] }, steps: [spawn(ONE, PROGRAM), host(seen(ONE)), wait(20_000), call('automatedKeysScreenBlocker', ONE), wait(100), exit(ONE, 1, 1), wait(1_000), look()] },
  // Its agent shows itself without that line: on the alternate screen, by its hooks, or by a stand-in of the app.
  ...[host(alt(ONE)), host(stream(ONE, [{ type: 'session_start' }])), host(made), host({ type: 'agentSessionId', sessionId: ONE, capturedId: 'agent-9' })].flatMap((sign): Story[] => [hooks, { activity: 'hooks' } as const].map((agent) => ({ agent, answers: runs(PRINTED.echoed), steps: [spawn(ONE, PROGRAM), host(seen(ONE)), wait(126_000), look(), sign, look(), pending, wait(6_000), look(), wait(120_000), look()] }))),
  // The profile prints early, which the app reads as the agent's first work. Nothing is ended for it, before its line ran and soon after.
  ...[hooks, { activity: 'hooks' } as const].flatMap((agent) => [IN_PROFILE, SHELL_ONLY].map((processes): Story => ({
    agent, answers: runs(PRINTED.banner, processes), steps: [spawn(ONE, PROGRAM), wait(5_000), host(seen(ONE)), wait(3_000), host(made), wait(22_001), look(), call('hasAgentLeft', ONE), wait(40_000), look(), ran(), wait(20_000), look(), upAndRunning(ONE), wait(10_000), look()],
  }))),
  // Somebody waits for the line: it runs, its session ends, leaves or is paused, or the wait is over.
  ...[[ran()], [upAndRunning(ONE)], [exit(ONE, 1, 1)], [call('remove', ONE)], [call('suspend', ONE, {})], [host(alt(ONE))], [wait(240_000)]].map((end): Story => ({ agent: hooks, answers: runs(PRINTED.echoed), steps: [spawn(ONE, PROGRAM), host(seen(ONE)), awaitsLine, wait(100_000), pending, ...end, wait(3_000), look()] })),
  { agent: hooks, steps: [pending, awaitsLine, call('automatedKeysScreenBlocker', ONE), wait(1_000)] },
  // It has no agent at all, or a message waits for the agent.
  { answers: runs(PRINTED.echoed), steps: [spawn(ONE, { bare: true, agentName: undefined, agentSessionId: undefined, mintedAgentSessionId: undefined, openingPrompt: undefined }), host(seen(ONE)), pending, wait(130_000), call('automatedKeysScreenBlocker', ONE), look(), wait(120_000), look()] },
  // Somebody finds it gone, ends it, or asks whether it may start once more.
  ...[20_000, 125_000, 241_000].flatMap((after): Story[] => [call('hasAgentLeft', ONE), call('retireAgentlessSession', ONE), call('kill', ONE), call('parkFailedLaunch', ONE)].map((ask) => ({
    agent: hooks, answers: runs(PRINTED.echoed, SHELL_ONLY), steps: [spawn(ONE, PROGRAM), host(seen(ONE)), wait(after), ask, wait(1_000), look(), call('mayRetryLaunch', ONE), wait(10_000), look()],
  }))),
  // On a host, whose processes nobody can see here: its line waits, it stops, or its link is down at the time of the look.
  ...[PRINTED.echoed, PRINTED.prompt].map((printed): Story => ({ agent: hooks, answers: { spawn: [STARTED], getRawScrollback: [{ value: printed }] }, steps: [['relay', {}], spawn(ONE, there), host(seen(ONE)), wait(119_999), look(), wait(2), look(), call('automatedKeysScreenBlocker', ONE), wait(60_000), look(), wait(60_000), look()] })),
  { agent: hooks, answers: { spawn: [STARTED], getRawScrollback: [{ value: PRINTED.prompt }] }, steps: [['relay', {}], spawn(ONE, there), host(seen(ONE)), wait(100_000), host(link(HOST, 'reconnecting')), wait(30_000), look(), wait(120_000), look()] },
  // A Command Terminal, a Design agent, one that nobody took yet, and a resumed agent.
  ...[terminal, { designAgentFor: TASKS[0], taskId: 'design-1' }, { hiddenUntilAdopted: true }, { resuming: true }].map((kind): Story => ({ agent: hooks, answers: runs(PRINTED.echoed, SHELL_ONLY), steps: [spawn(ONE, { ...PROGRAM, ...kind }), host(seen(ONE)), wait(125_000), look(), wait(120_000), look(), wait(60_000), look()] })),
  // The session starts again while the looks at its first start go on.
  { agent: hooks, answers: runs(PRINTED.echoed), steps: [spawn(ONE, PROGRAM), host(seen(ONE)), wait(100_000), exit(ONE, 1, 1), spawn(ONE, PROGRAM), host(seen(ONE)), wait(30_000), look(), wait(100_000), look(), wait(120_000), look()] },
  // A question of the shell holds the activity as long as its line waits.
  { agent: hooks, answers: runs(PRINTED.echoed), steps: [spawn(ONE, PROGRAM), host(seen(ONE), stream(ONE, [{ type: 'prompt' }])), call('getActivityReason', ONE), wait(190_000), call('getActivityReason', ONE), look(), wait(60_000), call('getActivityReason', ONE), look()] },
];

const STILL_LIVE: Step = ['settler', { outcome: 'still_live', ranForMs: 5_000, liveSessionIds: ['session-8'] }];
const DESIGN = { designAgentFor: TASKS[0], taskId: 'design-1' };
/** Starts that are refused, that fail or that take a grid over, and agents on a host that go quiet. */
const starts: Story[] = [
  // What an agent's command left in the folder is taken away.
  { agent: { ...hooks, releases: true }, steps: [spawn(ONE), upAndRunning(ONE), look(), exit(ONE, 1), look()] },
  { agent: { ...hooks, releases: true }, answers: { spawn: [{ fails: 'no pty' }] }, steps: [spawn(ONE), look(), call('setMaxConcurrent', 0), other(TWO, { hiddenUntilAdopted: true }), ['quit'], other(THREE), look(ONE, TWO, THREE)] },
  // A host refuses a Command Terminal, a task with a paused session, and one from the line.
  { agent: hooks, answers: { spawn: [REFUSED] }, steps: [['relay', {}], STILL_LIVE, spawn(ONE, { ...there, ...terminal }), look()] },
  { agent: hooks, answers: { spawn: [STARTED, REFUSED] }, steps: [['relay', {}], STILL_LIVE, spawn(ONE, there), upAndRunning(ONE), call('suspend', ONE, {}), exit(ONE, 1), wait(3_000), look(), spawn(TWO, there), look(ONE, TWO)] },
  ...[[], ['agent-start-refused']].map((hears): Story => ({ agent: hooks, hears, answers: { spawn: [STARTED, REFUSED] }, steps: [['relay', {}], STILL_LIVE, call('setMaxConcurrent', 1), spawn(ONE, there), other(TWO, there), look(ONE, TWO), call('kill', ONE), exit(ONE, 1), wait(3_000), look(ONE, TWO)] })),
  // The folder is gone: of a Command Terminal, a task with no session, one with a paused session, and one from the line.
  { agent: hooks, steps: [spawn(ONE, { ...terminal, cwd: '/gone' }), look(), spawn(ONE, { cwd: '/gone' }), look(), spawn(TWO, { cwd: '/gone', inputInAlternateScreen: true }), look(ONE, TWO)] },
  { agent: hooks, steps: [spawn(ONE), upAndRunning(ONE), call('suspend', ONE, {}), wait(3_000), exit(ONE, 1), look(), spawn(TWO, { cwd: '/gone' }), look(ONE, TWO)] },
  ...[[], ['agent-start-refused']].map((hears): Story => ({ agent: hooks, hears, steps: [call('setMaxConcurrent', 1), spawn(ONE), other(TWO, { cwd: '/gone' }), look(ONE, TWO), call('kill', ONE), exit(ONE, 1), wait(3_000), look(ONE, TWO)] })),
  // The next session of a task takes the grid of one that was paused, and not of one that ended.
  ...[[exit(ONE, 1)], [call('suspend', ONE, {}), wait(3_000), exit(ONE, 1)], [call('kill', ONE), wait(3_000), exit(ONE, 1)]].map((end): Story => ({ agent: hooks, steps: [spawn(ONE), upAndRunning(ONE), call('resize', ONE, 100, 40), ...end, spawn(TWO), look(ONE, TWO)] })),
  // Grids nobody can read.
  ...[{ cols: 1, rows: 40 }, { cols: 100, rows: 2 }, { cols: 2, rows: 40 }, { cols: 100, rows: 19 }, { cols: 100, rows: 20 }].map((restoredGrid): Story => ({ agent: hooks, steps: [spawn(ONE, { restoredGrid }), look()] })),
  // A Design agent whose shell ended by itself, which nobody has told of yet.
  { agent: { activity: 'hooks' }, steps: [spawn(ONE, DESIGN), host(seen(ONE), line(ONE)), wait(100), exit(ONE, 1, 3), call('noteDesignAgentExitedAtStart', ONE, false), wait(5_000), look()] },
  // The agent of a task and that of a Command Terminal say goodbye, here and on a host, and the shell stays.
  ...[{}, terminal].flatMap((kind): Story[] => [
    { agent: hooks, answers: { listProcesses: [SHELL_ONLY] }, steps: [spawn(ONE, kind), upAndRunning(ONE), wait(500), host(stream(ONE, [{ type: 'session_end' }])), call('retireAgentlessSession', ONE), wait(100), look(), wait(10_000), look()] },
    { agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, { ...there, ...kind }), upAndRunning(ONE), wait(500), host(stream(ONE, [{ type: 'session_end' }])), wait(10_000), look()] },
  ]),
  // A Command Terminal on a host is closed by hand after that goodbye, and its exit is slow to come.
  { agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, { ...there, ...terminal }), upAndRunning(ONE), wait(500), host(stream(ONE, [{ type: 'session_end' }])), wait(1_000), call('kill', ONE), look(), wait(12_000), look(), exit(ONE, 1), wait(100), look()] },
  // A hidden session of no task stays when another session of no task starts.
  { agent: hooks, steps: [spawn(ONE, { taskId: '', hiddenUntilAdopted: true }), wait(100), spawn(TWO, { taskId: '' }), wait(3_000), look(ONE, TWO)] },
  // A silent agent on a host is told of once: later when its line ran late, never when it was stopped.
  { agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, there), host(seen(ONE)), wait(100_000), host(line(ONE)), wait(50_000), look(), wait(20_000), look()] },
  { agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, there), host(seen(ONE)), wait(1_000), call('kill', ONE), wait(3_000), exit(ONE, 1), wait(200_000), look()] },
  // The agent of a Command Terminal on a host said goodbye, and another one started in its shell.
  { agent: hooks, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, { ...there, ...terminal }), upAndRunning(ONE), host(stream(ONE, [{ type: 'session_end' }])), wait(1_000), host(stream(ONE, [{ type: 'session_start' }])), wait(10_000), look()] },
];

/** What is typed, whose account it is, and what a Design agent works on. */
const typed: Story[] = [
  {
    agent: hooks,
    steps: [
      call('write', ONE, 'x'), spawn(ONE), call('write', ONE, 'hello'), call('write', ONE, 'hello', 'user'), call('write', ONE, ''), call('writeRaw', ONE, 'raw'), call('writeRaw', ONE, ''), call('drain', ONE), call('drain', TWO), call('markUserInput', ONE), call('markUserInput', ONE, { messageSent: true }), look(), call('markUserInput', TWO), call('markSystemSubmit', ONE), call('markSystemSubmit', TWO),
      call('setStartStalled', ONE, true), call('setStartStalled', ONE, true), look(), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }])), look(), host({ type: 'promptDraft', sessionId: ONE, draft: 'half' }), call('readPendingDraft', ONE), ['answers', 'getPromptDraft', [{ fails: 'timeout' }]], call('readPendingDraft', ONE), call('readPendingDraft', TWO), ['answers', 'drainWrites', [{ fails: 'exited' }]], call('drain', ONE),
      call('markStartBlocked', ONE, 'never-started'), look(), call('retireRefusedStart', ONE), exit(ONE, 1), call('write', ONE, 'late'), call('writeRaw', ONE, 'late'), look(),
    ],
  },
  { agent: hooks, steps: [call('setMaxConcurrent', 1), spawn(ONE), other(TWO), spawn(THREE, { ...terminal }), call('retireRefusedStart', TWO), look(ONE, TWO, THREE), call('retireRefusedStart', THREE), call('retireRefusedStart', 'session-9')] },
  { agent: hooks, steps: [['resolver', { a: '/home/dev/a', b: null }], spawn(ONE, { accountId: 'a', homeAccountId: 'a' }), other(TWO, { accountId: 'b', homeAccountId: 'b' }), look(ONE, TWO), call('repointAccount', 'a', 'c'), call('repointAccount', 'a', 'c'), call('repointAccount', 'z', 'c'), exit(ONE, 1), call('repointAccount', 'a', 'd'), look(ONE, TWO)] },
  {
    agent: hooks,
    steps: [
      spawn(ONE, { designAgentFor: '00000001-0000-0000-0000-000000000000', taskId: 'design-1', openingPrompt: 'none' }), upAndRunning(ONE), look(), call('markUserInput', ONE), host(stream(ONE, [{ type: 'prompt' }])), look(), wait(3_000), host(stream(ONE, [{ type: 'idle' }])), wait(5_000), look(), call('markUserInput', ONE, { messageSent: true }), look(), ['open', ['00000001-0000-0000-0000-000000000000']], look(),
      host(stream(ONE, [{ type: 'prompt' }])), wait(500), look(), call('kill', ONE), exit(ONE, 1), look(),
    ],
  },
  { agent: { activity: 'pty' }, steps: [spawn(ONE, { designAgentFor: '00000001-0000-0000-0000-000000000000', taskId: 'design-1', mintedAgentSessionId: false }), host(seen(ONE), drawn(ONE)), host({ type: 'promptDraft', sessionId: ONE, draft: 'dra' }), call('markUserInput', ONE), host({ type: 'ptyData', sessionId: ONE }), look(), host({ type: 'promptDraft', sessionId: ONE, draft: null, sent: true }), look(), host({ type: 'ptyData', sessionId: ONE }), look(), wait(30_000), look()] },
  { agent: { ...hooks, holding: 'Do you', endKeys: '\u0005', queues: true, longPaste: [1_000, 'Pasted'] }, answers: { getSeedFrame: [{ value: { frame: 'Do you want', barrierOffset: 0, settleMs: 0, serializeMs: 0 } }, { value: { frame: 'quiet', barrierOffset: 0, settleMs: 0, serializeMs: 0 } }, { fails: 'broken' }] }, steps: [call('automatedKeysScreenBlocker', ONE), spawn(ONE), look(), call('automatedKeysScreenBlocker', ONE), call('automatedKeysScreenBlocker', ONE), call('automatedKeysScreenBlocker', ONE), upAndRunning(ONE), look(), host(stream(ONE, [{ type: 'prompt' }, { type: 'tool_start', tool: 'Bash', toolId: 't-1' }])), look(), host(stream(ONE, [{ type: 'tool_end', tool: 'Bash', toolId: 't-1' }, { type: 'idle' }])), wait(5_000), look()] },
  { agent: hooks, steps: [spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }])), call('signalUserInterrupt', ONE), wait(3_000), look(), call('markIdleAuthoritative', ONE), look(), call('setTaskStopped', '00000001-0000-0000-0000-000000000000', 'turn'), look(), host(stream(ONE, [{ type: 'prompt' }])), look(), call('setTaskStopped', '00000001-0000-0000-0000-000000000000', 'visit'), host(stream(ONE, [{ type: 'idle' }])), wait(5_000), look(), call('setTaskStopped', '00000001-0000-0000-0000-000000000000', null), look()] },
  // A stop for the turn that runs, one for the next, and one for a visit that outlives a turn.
  { agent: hooks, steps: [
    spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }])), call('setTaskStopped', TASKS[0], 'turn'), look(), host(stream(ONE, [{ type: 'idle' }])), wait(5_000), look(), call('setTaskStopped', TASKS[0], 'turn'), look(), call('setTaskStopped', TASKS[0], 'turn'), host(stream(ONE, [{ type: 'prompt' }])), look(),
    host(stream(ONE, [{ type: 'idle' }])), wait(5_000), call('setTaskStopped', TASKS[0], 'visit'), look(), host(stream(ONE, [{ type: 'prompt' }])), look(), host(stream(ONE, [{ type: 'idle' }])), wait(5_000), look(),
  ] },
  // A Design agent whose output is all there is to go by was sent a message and is done. What somebody types next is echoed, and counts once it is sent.
  { agent: { activity: 'pty' }, steps: [
    spawn(ONE, { ...DESIGN, mintedAgentSessionId: false }), host(seen(ONE), drawn(ONE)), call('markUserInput', ONE, { messageSent: true }), host({ type: 'ptyData', sessionId: ONE }), look(), wait(1_000), host({ type: 'ptyIdle', sessionId: ONE }), wait(30_000), look(),
    host({ type: 'promptDraft', sessionId: ONE, draft: 'next' }), host({ type: 'ptyData', sessionId: ONE }), look(), host({ type: 'promptDraft', sessionId: ONE, draft: null, sent: true }), host({ type: 'ptyData', sessionId: ONE }), look(),
  ] },
  // A Design agent asks its user in the middle of a turn, and the turn counts on from where it began.
  { agent: hooks, steps: [
    spawn(ONE, DESIGN), upAndRunning(ONE), call('markUserInput', ONE, { messageSent: true }), host(stream(ONE, [{ type: 'prompt' }])), wait(2_000), look(), host(stream(ONE, [{ type: 'tool_start', tool: 'Bash', toolId: 't-1' }, { type: 'idle', detail: 'permission' }])), wait(20_000), look(),
    host(stream(ONE, [{ type: 'tool_end', tool: 'Bash', toolId: 't-1' }])), wait(2_000), look(), host(stream(ONE, [{ type: 'idle' }])), wait(5_000), look(),
  ] },
];

const pane = { shellFor: { kind: 'task', taskId: '00000001-0000-0000-0000-000000000000' }, taskId: 'pane-1', bare: true, agentName: undefined, agentSessionId: undefined, mintedAgentSessionId: undefined, openingPrompt: undefined };

/** Taking sessions out, and ending and pausing them. */
const endings: Story[] = [
  { agent: hooks, steps: [spawn(ONE), upAndRunning(ONE), call('remove', ONE), look(), call('remove', ONE), wait(2_000), exit(ONE, 1), look()] },
  { agent: hooks, steps: [spawn(ONE), host(alt(ONE)), call('kill', ONE), look(), call('kill', ONE), call('awaitExit', ONE), wait(500), exit(ONE, 1), wait(2_000), look()] },
  { agent: hooks, steps: [spawn(ONE), host(alt(ONE)), wait(13_000), call('kill', ONE), call('awaitExit', ONE), wait(11_000), look(), exit(ONE, 1), look()] },
  { agent: hooks, steps: [spawn(ONE), call('kill', ONE, { immediate: true }), look(), exit(ONE, 1, 0, 9), look()] },
  { agent: { ...hooks, graceful: true }, answers: { awaitAgentExit: [{ value: { found: [], stillRunning: ['node (5)'], waitedMs: 3_000 } }, { fails: 'timeout' }] }, steps: [spawn(ONE), upAndRunning(ONE), call('kill', ONE), call('awaitExit', ONE), look(), exit(ONE, 1), other(TWO), call('suspend', TWO, {}), exit(TWO, 2), wait(100), look(ONE, TWO)] },
  {
    // Shell panes of a task.
    agent: hooks,
    steps: [
      spawn(ONE), spawn(TWO, pane), look(ONE, TWO), call('listShellPanes', { kind: 'task', taskId: '00000001-0000-0000-0000-000000000000' }), call('listShellPanes', { kind: 'task', taskId: '00000001-0000-0000-0000-000000000000' }, 'project-2'), call('findLiveShellPane', 'project-1', { kind: 'task', taskId: '00000001-0000-0000-0000-000000000000' }), call('endShellPane', ONE), call('endShellPane', TWO), look(ONE, TWO), exit(TWO, 2), spawn(THREE, pane), exit(THREE, 3), look(ONE, TWO, THREE),
    ],
  },
  { agent: hooks, steps: [spawn(ONE), spawn(TWO, pane), call('removeByTaskId', '00000001-0000-0000-0000-000000000000', { keepShellPanes: true }), look(ONE, TWO), exit(ONE, 1), wait(100), call('removeByTaskId', '00000001-0000-0000-0000-000000000000', {}), look(ONE, TWO), exit(TWO, 2), wait(100), look(ONE, TWO)] },
  {
    // Command Terminals.
    agent: hooks,
    steps: [
      spawn(ONE, terminal), look(), call('getCommandTerminalName', 'project-1', 'slot-1'), call('findLiveCommandTerminalSession', 'project-1', 'slot-1'), call('findLiveCommandTerminalSession', 'project-1', 'slot-2'), call('setCommandTerminalLabel', ONE, 'fix the tests'), call('setCommandTerminalLabel', ONE, 'fix the tests'), call('renameCommandTerminal', ONE, 'mine'), call('renameCommandTerminal', ONE, '  '), call('setCommandTerminalBranch', ONE, 'work'), call('setCommandTerminalLabel', TWO, 'x'), look(),
      other(TWO), call('endCommandTerminal', TWO, {}), call('endCommandTerminal', THREE, {}), call('endCommandTerminal', ONE, { respawn: true }), look(ONE, TWO), exit(ONE, 1), wait(2_000), spawn(THREE, terminal), exit(THREE, 3), wait(100), look(ONE, TWO, THREE),
    ],
  },
  { agent: hooks, steps: [spawn(ONE, terminal), call('endCommandTerminal', ONE, { immediate: true }), look(), exit(ONE, 1), wait(100), spawn(TWO, terminal), ['quit'], exit(TWO, 2), look(ONE, TWO)] },
  { agent: hooks, steps: [spawn(ONE), upAndRunning(ONE), call('suspend', ONE, { suspendedBy: 'low_memory' }), look(), wait(400), exit(ONE, 1), wait(3_000), look(), call('suspend', ONE, {}), wait(100), look(), call('suspend', ONE, { suspendedBy: 'user' }), look(), call('suspend', TWO, {}), call('announceSessionEnded', ONE), look()] },
  { agent: { activity: 'pty', captured: 'found-1' } as never, answers: { getRawScrollback: [{ value: 'session id found-1' }] }, steps: [spawn(ONE, { mintedAgentSessionId: false, agentSessionId: null }), call('suspend', ONE, {}), wait(5_000), look()] },
  { agent: hooks, steps: [spawn(ONE), call('announceSessionEnded', ONE), look(), call('announceSessionEnded', TWO), call('killByTaskId', '00000001-0000-0000-0000-000000000000'), exit(ONE, 1), look()] },
  {
    // Rows of paused tasks.
    agent: hooks,
    steps: [
      call('registerSuspendedPlaceholder', { taskId: '00000001-0000-0000-0000-000000000000', projectId: 'project-1', cwd: '/project' }), look(), call('registerSuspendedPlaceholder', { taskId: '00000001-0000-0000-0000-000000000000', projectId: 'project-1', cwd: '/project' }), other(TWO), exit(TWO, 1), call('registerSuspendedPlaceholder', { taskId: '00000002-0000-0000-0000-000000000000', projectId: 'project-1', cwd: '/project', startBlockedReason: 'never-started', suspendedBy: 'user' }), look(TWO),
    ],
  },
  { agent: hooks, hostPid: 77, steps: [spawn(ONE), other(TWO), host(alt(TWO)), wait(13_000), spawn(THREE, { taskId: '00000003-0000-0000-0000-000000000000' }), call('killAll', { allowGrace: true }), look(ONE, TWO, THREE), wait(2_000), exit(THREE, 3), look(ONE, TWO, THREE)] },
  { agent: hooks, steps: [spawn(ONE), call('kill', ONE), call('killAll', {}), look()] },
  // It ends while it pushes a branch.
  { agent: hooks, steps: [spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }, { type: 'tool_start', tool: 'Bash', toolId: 't-1', detail: 'git push origin work' }])), exit(ONE, 1), wait(1_000), look()] },
  // Names of a Command Terminal: one the app gave, one of a person, and none.
  ...[['fix the tests', 'fix the tests'], ['fix the tests', 'other'], ['  ', 'mine'], ['fix', null], ['fix', '  ']].map(([label, name]): Story => ({ agent: hooks, steps: [
    spawn(ONE, terminal), call('setCommandTerminalLabel', ONE, label), call('getCommandTerminalName', 'project-1', 'slot-1'), look(), call('renameCommandTerminal', ONE, name), look(), call('renameCommandTerminal', ONE, name), call('setCommandTerminalLabel', ONE, 'auto'), look(), call('getCommandTerminalName', 'project-1', 'slot-1'),
  ] })),
  // The task starts again while the terminal of its first agent has its grace, and that one ends late.
  ...['suspend', 'kill'].map((end): Story => ({ agent: hooks, steps: [spawn(ONE), upAndRunning(ONE), call(end, ONE, {}), wait(500), spawn(TWO, { resuming: true }), look(ONE, TWO), upAndRunning(TWO), wait(3_000), look(ONE, TWO), exit(ONE, 1, 1), wait(1_000), look(ONE, TWO)] })),
];

const ENTRY = { taskId: '00000001-0000-0000-0000-000000000000', pid: 9, startKey: 'k', label: 'node (vite)', outcome: 'stopped', reason: null, because: null, place: 'project' };
const REAPED = { killedPids: [], unreadableCount: 0, failureReason: null, failureCode: null, failurePass: null, failureCause: null, entries: [] };
const STOPPED = { outcome: 'stopped', failureCode: null, failurePass: null, failureCause: null, failureReason: null };

/** The programs of a task, and what is read of a terminal. */
const programs: Story[] = [
  {
    agent: hooks,
    steps: [
      call('getScrollback', ONE), spawn(ONE), call('getScrollback', ONE), call('getScrollbackForRenderer', ONE, 1, 7), call('getSerializedFrame', ONE), call('getSeedFrame', ONE, 200), call('getSeedFrame', ONE), call('getRawScrollback', ONE, { tailChars: 100 }), call('getRawScrollback', ONE), call('getOutputPeek', ONE), call('openHistoryView', ONE), call('openHistoryView', TWO), ['answers', 'openHistoryView', [{ value: 'unrecognized-view' }]], call('openHistoryView', ONE), call('closeHistoryView', ONE), call('closeHistoryView', TWO),
      ['answers', 'getDiagnostics', [{ value: { pipeline: [{ sessionId: ONE, pendingBytes: 1, scrollbackBytes: 2, paused: true, inFlightBytes: 3 }], dimensions: [{ sessionId: ONE, lastCols: 80, lastRows: 24, pendingRepaintAt: null, pendingRepaintStacked: true, inAltScreen: true, geometryChangedAtRingIndex: 4 }] } }]], call('setFocusedSessions', [ONE], 1), other(TWO), call('suspend', TWO, {}), wait(3_000), call('resize', ONE, 90, 30), call('resize', TWO, 91, 31), call('getPipelineStats'), call('getTerminalDimensions'), ['answers', 'getScrollback', [{ fails: 'broken' }]], call('getScrollback', ONE), call('getShell'), call('closeProjectInPtyHost', 'project-1'), ['answers', 'closeProject', [{ fails: 'broken' }]], call('closeProjectInPtyHost', 'project-1'),
    ],
  },
  {
    agent: { ...hooks, shellFile: '/tmp/out', ended: [], rejected: [] },
    steps: [
      spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }, { type: 'background_shell_start', detail: 'shell-1' }])), look(), wait(30_000), look(), call('markBackgroundShellsAsServices', ONE, ['shell-1', 'shell-2']), look(), call('getBackgroundShellOutputBytes', ONE, 'shell-1'), host(stream(ONE, [{ type: 'idle' }])), wait(60_000), look(), call('isLatestTurn', ONE, 1), call('getActivityStatsSnapshot', ONE), call('setSessionUsage', ONE, { model: { id: 'm-1', displayName: 'M' } }), look(), call('hydrateDiscoveredContextWindows', [{ modelId: 'm-1', contextWindowSize: 1_000_000 }]), look(),
    ],
  },
  { agent: hooks, answers: { listProcesses: [{ value: [{ pid: 1, ppid: 0, comm: 'init' }] }, { fails: 'timeout' }] }, steps: [call('listProcesses'), call('listProcesses'), call('setIdleTimeout', 1), spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'idle' }])), ['open', ['00000001-0000-0000-0000-000000000000']], wait(70_000), look(), ['open', []], wait(130_000), look()] },
  {
    agent: hooks,
    answers: {
      reapTaggedProcesses: [{ value: { ...REAPED, killedPids: [9], unreadableCount: 2, entries: [ENTRY, { ...ENTRY, pid: 10, outcome: 'failed' }] } }, { fails: 'timeout' }, { value: { ...REAPED, failureReason: 'no list', failureCode: 'process_list', failurePass: 'first', failureCause: 'timeout' } }, { value: { ...REAPED, killedPids: [11] } }, { value: { ...REAPED, failureReason: 'no koffi', failureCode: 'reader_load' } }],
      probeTaskProcesses: [{ value: { entries: [{ taskId: '00000001-0000-0000-0000-000000000000', processes: [], connected: false }], failed: false } }, { value: { entries: [], failed: true } }, { fails: 'broken' }], stopReportedProcess: [{ value: STOPPED }, { fails: 'timeout' }, { value: { ...STOPPED, outcome: 'failed', failureCode: 'process_list', failurePass: 'last', failureCause: 'timeout', failureReason: 'no list' } }], checkReportedProcesses: [{ value: [] }, { fails: 'broken' }],
    },
    steps: [
      ['reap', '/project', [{ id: '00000001-0000-0000-0000-000000000000', worktreePath: null }], { stop: true, caller: 'done_move' }], ['reap', '/project', [{ id: '00000001-0000-0000-0000-000000000000', worktreePath: '/project/file' }], { stop: true, caller: 'task_cleanup' }], wait(1_000), ['reap', null, [], { stop: false, caller: 'leftover_list' }], ['reap', '/project', [{ id: '00000002-0000-0000-0000-000000000000', worktreePath: null }], { stop: false, caller: 'startup_sweep' }], wait(60_000),
      call('probeTaskProcesses', '/project', [{ id: '00000001-0000-0000-0000-000000000000', worktreePath: null }], { connections: true }), call('probeTaskProcesses', '/project', [{ id: '00000001-0000-0000-0000-000000000000', worktreePath: null }], { connections: false }), call('probeTaskProcesses', null, [], { connections: false }), ['stops', 9, 'k'], ['stops', 9, 'k'], call('checkReportedProcesses', [{ pid: 9, startKey: 'k' }]), call('checkReportedProcesses', [{ pid: 9, startKey: 'k' }]), call('checkReportedProcesses', []), call('stopProcessByCreationTime', 9, 5), wait(60_000),
      spawn(ONE), call('kill', ONE), ['reap', '/project', [{ id: '00000001-0000-0000-0000-000000000000', worktreePath: null }], { stop: true, caller: 'mcp_delete' }], wait(300), exit(ONE, 1), wait(5_000), look(),
    ],
  },
  // Paused for being idle too long: a workflow's agent, a task's, one whose task is open for a while, and none that is hidden, a Command Terminal or on a host that is gone.
  { agent: hooks, steps: [call('setIdleTimeout', 1), spawn(ONE, { workflowId: 'workflow-1' }), other(TWO), upAndRunning(ONE), upAndRunning(TWO), ...[ONE, TWO].map((id): Step => host(stream(id, [{ type: 'idle' }]))), wait(200_000), look(ONE, TWO), exit(ONE, 1), wait(5_000), look(ONE, TWO)] },
  { agent: hooks, steps: [call('setIdleTimeout', 1), ['open', [TASKS[0]]], spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'idle' }])), wait(150_000), look(), ['open', []], wait(250_000), look()] },
  { agent: hooks, steps: [call('setIdleTimeout', 1), spawn(ONE, { hiddenUntilAdopted: true, workflowId: 'workflow-1' }), spawn(TWO, terminal), spawn(THREE, { taskId: '00000003-0000-0000-0000-000000000000', remote: REMOTE }), ...[ONE, TWO, THREE].flatMap((id): Step[] => [upAndRunning(id), host(stream(id, [{ type: 'idle' }]))]), host(link(HOST, 'reconnecting')), wait(200_000), look(ONE, TWO, THREE), host(link(HOST, 'connected')), wait(200_000), look(ONE, TWO, THREE)] },
  { agent: hooks, answers: { checkReportedProcesses: [{ value: [true, false] }, { value: [true] }] }, steps: [1, 2].map((): Step => call('checkReportedProcesses', [{ pid: 9, startKey: 'k' }, { pid: 10, startKey: 'l' }])) },
  // An agent that a pause would lose is left alone, and one it would not lose is paused.
  ...[true, false].map((pauseLoses): Story => ({ agent: { ...hooks, pauseLoses }, steps: [call('setIdleTimeout', 1), spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'idle' }])), wait(200_000), look()] })),
  // The output of a background shell, which has a size.
  { agent: { ...hooks, shellFile: '/tmp/out' }, files: { '/tmp/out': 'twelve bytes' }, steps: [spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }, { type: 'background_shell_start', detail: 'shell-1' }])), call('getBackgroundShellOutputBytes', ONE, 'shell-1'), wait(30_000), ['append', '/tmp/out', ' and more'], call('getBackgroundShellOutputBytes', ONE, 'shell-1'), call('getBackgroundShellOutputBytes', TWO, 'shell-1'), look()] },
  // A task session is not renamed as a Command Terminal, a session that reported nothing has no usage, and the
  // reason is asked of a session that ended and of one nobody knows.
  { agent: hooks, steps: [spawn(ONE), call('getUsageCacheForProject', 'project-1'), call('renameCommandTerminal', ONE, 'Mine'), look(), exit(ONE, 0), call('getActivityReason', ONE), call('getActivityReason', 'nobody')] },
  // Sessions of two projects.
  { agent: hooks, steps: [
    spawn(ONE), other(TWO, { projectId: 'project-2' }), upAndRunning(ONE), upAndRunning(TWO), host(stream(ONE, [{ type: 'prompt' }], { model: { id: 'm-1', displayName: 'M' } }), stream(TWO, [{ type: 'idle' }], { model: { id: 'm-2', displayName: 'M2' } })), wait(5_000),
    ...['project-1', 'project-2', 'project-3'].flatMap((project) => ['getUsageCacheForProject', 'getActivityCacheForProject', 'getActivityReasonsCacheForProject', 'getEventsCacheForProject'].map((name) => call(name, project))),
  ] },
  // A clean-up that keeps its report until the one after it is over.
  ...['failed', 'done', 'skipped', 'none_due'].map((outcome): Story => ({ agent: hooks, answers: { reapTaggedProcesses: [{ value: { ...REAPED, failureReason: 'no list', failureCode: 'process_list', failurePass: 'first', failureCause: 'timeout' } }] }, steps: [
    ['reap', '/project', [{ id: TASKS[0], worktreePath: null }], { stop: true, caller: 'done_move', hold: 'done' }], wait(60_000), ['settle', 'done', outcome], wait(60_000),
  ] })),
  // What the user stops can fail, so can the look at a task's programs, and a task with no folder has none.
  { agent: hooks, answers: { stopReportedProcess: [{ value: { ...STOPPED, outcome: 'failed', failureCode: 'process_list', failurePass: 'last', failureCause: 'timeout', failureReason: 'no list' } }, { value: STOPPED }, { fails: 'broken' }], probeTaskProcesses: [{ fails: 'broken' }] }, steps: [
    ['stops', 9, 'k'], wait(100), call('stopProcessByCreationTime', 9, 5), wait(100), call('stopProcessByCreationTime', 9, 5), wait(100),
    call('probeTaskProcesses', '/project', [{ id: TASKS[0], worktreePath: null }], { connections: false }), wait(100),
    call('probeTaskProcesses', null, [{ id: TASKS[0], worktreePath: null }], { connections: false }), ['reap', null, [{ id: TASKS[0], worktreePath: null }], { stop: true, caller: 'done_move' }], wait(60_000),
  ] },
  // A terminal that was asked to end and has not, when the clean-up of its task comes.
  { agent: hooks, answers: { reapTaggedProcesses: [{ value: REAPED }] }, steps: [spawn(ONE), call('kill', ONE), ['reap', '/project', [{ id: TASKS[0], worktreePath: null }], { stop: true, caller: 'mcp_delete' }], wait(60_000), look()] },
  // The agent ends while its command that opens a pull request still runs.
  { agent: hooks, steps: [spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }, { type: 'tool_start', tool: 'Bash', toolId: 't-1', detail: 'gh pr create' }])), wait(100), exit(ONE, 1), wait(1_000), look()] },
  // A start that waited for a slot and then fails.
  { agent: hooks, answers: { spawn: [{ value: { ok: true, pid: 5 } }, { fails: 'broken' }] }, steps: [call('setMaxConcurrent', 1), spawn(ONE), other(TWO), exit(ONE, 1), wait(5_000), look(ONE, TWO)] },
  // A queued start that is ended while its terminal is still being made.
  { agent: hooks, answers: { spawn: [{ value: { ok: true, pid: 5 } }, { value: { ok: true, pid: 6 }, after: 500 }] }, steps: [call('setMaxConcurrent', 1), spawn(ONE), other(TWO), exit(ONE, 1), wait(100), call('kill', TWO), wait(5_000), look(ONE, TWO)] },
  // A hidden start that fails, for a session that is paused and for one that still runs.
  ...[[call('suspend', ONE, {}), wait(3_000), exit(ONE, 1), wait(100)], []].map((before: Step[]): Story => ({ agent: hooks, answers: { spawn: [{ value: { ok: true, pid: 5 } }, { fails: 'no pty' }] }, steps: [spawn(ONE), upAndRunning(ONE), ...before, spawn(ONE, { hiddenUntilAdopted: true }), wait(5_000), look()] })),
  // How the second try of a session went that nobody knows.
  { agent: hooks, steps: [['hold', 'gone', 'launchRetryReporter', ONE], ['release', 'gone', 'made'], look()] },
  // Hook lines of which there are none.
  { agent: hooks, steps: [spawn(ONE), upAndRunning(ONE), host(stream(ONE, [])), wait(100), look()] },
  // A paused session is asked to hand its background commands over, and the input of an ended one is waited for.
  { agent: hooks, steps: [spawn(ONE, { inputInAlternateScreen: true }), call('awaitInputReady', ONE, 60_000), call('markBackgroundShellsAsServices', ONE, ['shell-1']), call('suspend', ONE, {}), wait(3_000), exit(ONE, 1), wait(1_000), call('markBackgroundShellsAsServices', ONE, ['shell-1']), look()] },
  // An agent that approves its own plans.
  { agent: { ...hooks, approves: 'ExitPlanMode' }, steps: [spawn(ONE), upAndRunning(ONE), ['approves', [ONE]], host(stream(ONE, [{ type: 'prompt' }, { type: 'tool_start', tool: 'ExitPlanMode', toolId: 't-1' }])), wait(2_000), host(stream(ONE, [{ type: 'idle', detail: 'permission' }])), wait(10_000), look()] },
  // A tool that ran out of time while the app quits is not asked again.
  { agent: hooks, answers: { reapTaggedProcesses: [{ value: { ...REAPED, failureReason: 'slow', failureCode: 'process_list', failurePass: 'first', failureCause: 'timeout' } }] }, steps: [['quit'], ['reap', '/project', [{ id: TASKS[0], worktreePath: null }], { stop: true, caller: 'done_move' }], wait(60_000)] },
  // A background command whose process is gone, with the file it writes to.
  { agent: { ...hooks, shellFile: '/tmp/out' }, files: { '/tmp/out': 'twelve bytes' }, answers: { listProcesses: [WITH_AGENT] }, steps: [spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }, { type: 'background_shell_start', detail: 'shell-1' }])), wait(30_000), ['append', '/tmp/out', ' and more'], wait(30_000), look()] },
];

/** Where the hooks of an agent write. */
const FILES = { statusOutputPath: there.statusOutputPath, eventsOutputPath: there.eventsOutputPath };
const HISTORY = '/home/dev/history.jsonl';
const usageOf = (more: Fields = {}): Fields => ({ contextWindow: { usedPercentage: 10, usedTokens: 100, cacheTokens: 20, totalInputTokens: 120, totalOutputTokens: 30, contextWindowSize: 1_000 }, cost: { totalCostUsd: 0.5, totalDurationMs: 900 }, model: { id: 'm-1', displayName: 'M' }, ...more });
/** What the agent's status file says from now on. */
const says = (more: Fields = {}): Step => ['write', FILES.statusOutputPath, JSON.stringify(usageOf(more))];
/** One line of its hooks, with what the hook was told. */
const hookLine = (event: Fields, hookContext?: Fields): Step => ['append', FILES.eventsOutputPath, `${JSON.stringify({ ts: START, ...event, ...(hookContext ? { hookContext: JSON.stringify(hookContext) } : {}) })}\n`];
const FOLDERS = { [`/project/.kangentic/sessions/${ONE}/settings.json`]: '{}', [`/project/.kangentic/sessions/${ONE}/deep/file`]: 'x', [`/project/.kangentic/sessions/${TWO}/settings.json`]: '{}' };
const started = (agentSessionId: string, more: Fields = {}): Fields => ({ agentSessionId, movesConversation: false, inBackgroundSession: false, ...more });
const told = (events: Fields[], usage: Fields | null = null, activity: string | null = null): string => JSON.stringify({ usage, events: events.map((event) => ({ ts: START, ...event })), activity });

const UBUNTU = 'wsl.exe -d Ubuntu';
const reap = (tasks: number[], options: Fields = {}): Step => ['reap', '/project', tasks.map((index) => ({ id: TASKS[index], worktreePath: null })), { stop: true, caller: 'done_move', ...options }];
const RUNNING = { prints: 'Ubuntu\r\nDebian\r\n' };

/** What is only so on Windows: shells inside a WSL distro, and what tasks leave running there. */
const windows: Story[] = [
  // The app lets go of the manager between the two sizes of a repaint: the second one is never asked for.
  { agent: hooks, steps: [spawn(ONE), upAndRunning(ONE), host(alt(ONE)), call('resetTerminal', ONE), call('dispose'), wait(1_000)] },
  // And while a Command Terminal waits to close after its agent said that it ends: it does not close.
  { agent: hooks, steps: [call('setShell', UBUNTU), spawn(ONE, terminal), upAndRunning(ONE), host(stream(ONE, [{ type: 'session_end' }])), wait(100), call('dispose'), wait(10_000), look()] },
  // The shell's distro and those of the tasks' agents, each once.
  { agent: hooks, answers: { reapTaggedProcesses: [{ value: { ...REAPED, killedPids: [9] } }] }, steps: [call('setShell', UBUNTU), ['wsl', RUNNING, { prints: '12 13 \n' }, RUNNING, { prints: '\n' }], reap([0, 1], { wslDistros: ['ubuntu', 'Debian', ''] }), wait(100)] },
  // A shell that names no distro is in the one that is marked.
  { agent: hooks, answers: { reapTaggedProcesses: [{ value: REAPED }] }, steps: [call('setShell', 'wsl.exe'), ['wsl', RUNNING, { prints: '  NAME STATE VERSION\n* Debian Running 2\n' }, { prints: '7' }], reap([0]), wait(100), ['wsl', { prints: '' }], reap([0]), wait(100)] },
  // Nothing is ended, so no distro is looked at. The same with a shell of Windows.
  { agent: hooks, answers: { reapTaggedProcesses: [{ value: REAPED }] }, steps: [call('setShell', UBUNTU), reap([0], { stop: false }), wait(100), call('setShell', 'powershell.exe'), reap([0]), wait(100)] },
  // The distro does not answer.
  { agent: hooks, answers: { reapTaggedProcesses: [{ value: REAPED }, { fails: 'timeout' }] }, steps: [call('setShell', UBUNTU), ['wsl', { fails: 'no distro' }, RUNNING, { fails: 'exit 3' }], reap([0], { wslDistros: ['Debian'] }), wait(100), ['wsl', { fails: 'no distro' }], reap([0]), wait(100)] },
  // A task whose session runs is left out.
  { agent: hooks, answers: { reapTaggedProcesses: [{ value: REAPED }] }, steps: [call('setShell', UBUNTU), spawn(ONE), upAndRunning(ONE), ['wsl', RUNNING, { prints: '5' }], reap([0, 1]), wait(100), reap([0]), wait(100), call('kill', ONE), wait(2_000), exit(ONE, 1), wait(100), look()] },
  // A task that starts again while the distros are listed is left out too.
  { agent: hooks, answers: { reapTaggedProcesses: [{ value: REAPED }] }, steps: [call('setShell', UBUNTU), ['wsl', { ...RUNNING, after: 5_000 }, { prints: '5' }], reap([0, 1]), wait(100), spawn(ONE), upAndRunning(ONE), wait(10_000), look()] },
  // No process of the agent is seen. In a distro none ever is, so there it says nothing.
  ...[UBUNTU, 'powershell.exe'].map((shell): Story => ({ agent: hooks, answers: { listProcesses: [SHELL_ONLY] }, steps: [call('setShell', shell), spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }])), wait(130_000), look(), call('hasAgentLeft', ONE), wait(60_000), look()] })),
  // An agent in a distro is typed into when it ends, and only the clock can tell that it did not start.
  // Ended with no sign of its agent, whose processes can be seen from here or not.
  ...[UBUNTU, 'powershell.exe'].map((shell): Story => ({ agent: hooks, answers: { listProcesses: [{ value: [{ pid: 4001, ppid: 1000, comm: 'sh' }, { pid: 5000, ppid: 4001, comm: 'claude' }] }] }, steps: [call('setShell', shell), spawn(ONE), host(seen(ONE)), wait(100_000), call('kill', ONE), wait(100), exit(ONE, 1, 0, 1), wait(2_000), look()] })),
  ...[UBUNTU, 'powershell.exe', 'cmd.exe'].flatMap((shell): Story[] => [
    { agent: { ...hooks, graceful: true, endKeys: '/exit' }, steps: [call('setShell', shell), spawn(ONE), look(), wait(50), host(seen(ONE), drawn(ONE)), wait(35_000), look(), wait(300_000), look(), call('kill', ONE), wait(3_000), exit(ONE, 1), wait(5_000), look()] },
    { agent: { ...hooks, graceful: true }, steps: [call('setShell', shell), spawn(ONE), upAndRunning(ONE), wait(5_000), call('suspend', ONE, {}), wait(3_000), exit(ONE, 1), wait(5_000), look(), spawn(ONE), upAndRunning(ONE), call('hasAgentLeft', ONE), wait(5_000), call('kill', ONE), wait(5_000), look()] },
    { agent: { ...hooks, graceful: true }, steps: [call('setShell', shell), spawn(ONE, terminal), upAndRunning(ONE), look(), host(stream(ONE, [{ type: 'session_end' }])), wait(3_000), host(stream(ONE, [{ type: 'session_end' }])), wait(6_000), exit(ONE, 1), wait(1_000), look()] },
    { agent: hooks, steps: [call('setShell', shell), spawn(ONE), upAndRunning(ONE), call('write', ONE, 'hello'), call('resize', ONE, 100, 40), ['down'], wait(100), ['up', true], wait(1_000), look()] },
  ]),
  // The agent of a Command Terminal in a distro said goodbye, and another one started in its shell.
  { agent: hooks, steps: [call('setShell', UBUNTU), spawn(ONE, terminal), upAndRunning(ONE), host(stream(ONE, [{ type: 'session_end' }])), wait(1_000), host(stream(ONE, [{ type: 'session_start' }])), wait(10_000), look()] },
  // One in a distro that says no goodbye is not ended for its silence.
  { agent: hooks, steps: [call('setShell', UBUNTU), spawn(ONE, terminal), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }, { type: 'idle' }])), wait(400_000), look()] },
  // A start from the line that goes through a batch file nobody can read: one that cmd would misread, and one that is too long.
  ...["claude.cmd 'a&b'", `claude.cmd "a&b"`, 'claude.cmd a&b', `claude.cmd ${'x'.repeat(8_000)}`].map((command): Story => ({ agent: hooks, steps: [call('setShell', 'powershell.exe'), call('setMaxConcurrent', 1), spawn(ONE), other(TWO, { command }), look(ONE, TWO), call('kill', ONE), exit(ONE, 1), wait(3_000), look(ONE, TWO)] })),
  // An agent in a distro names its transcript as the distro sees it.
  { agent: { ...hooks, reads: true, moves: [true] }, files: { [FILES.statusOutputPath]: '' }, steps: [
    call('setShell', UBUNTU), spawn(ONE, { ...FILES, cliTarget: { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu' } }), upAndRunning(ONE), hookLine({ type: 'session_start' }, started(`agent-${ONE}`, { transcriptPath: '/home/dev/a.jsonl' })), wait(2_000), call('getAgentReportedTranscriptPath', ONE), says({ transcriptPath: '/home/dev/b.jsonl' }), wait(2_000), call('getAgentReportedTranscriptPath', ONE), look(),
  ] },
];

/** The host's answers, and ends of terminals, that come after nobody waits any more. */
const late: Story[] = [
  { agent: hooks, answers: { reapTaggedProcesses: [{ fails: 'timeout' }, { value: { ...REAPED, killedPids: [12], entries: [ENTRY] } }] }, steps: [['reap', '/project', [{ id: '00000001-0000-0000-0000-000000000000', worktreePath: null }], { stop: true, caller: 'done_move' }], wait(100), ['late', { ...REAPED, killedPids: [9], entries: [ENTRY], failureReason: 'slow', failureCode: 'process_list', failurePass: 'first', failureCause: 'timeout' }], wait(1_000)] },
  { agent: hooks, answers: { reapTaggedProcesses: [{ fails: 'timeout' }] }, steps: [spawn(ONE), ['reap', '/project', [{ id: '00000001-0000-0000-0000-000000000000', worktreePath: null }], { stop: true, caller: 'done_move' }], wait(100), ['late', { ...REAPED, failureReason: 'slow', failureCode: 'process_list', failurePass: 'first', failureCause: 'timeout' }], wait(1_000)] },
  { agent: hooks, answers: { stopReportedProcess: [{ fails: 'timeout' }] }, steps: [['stops', 9, 'k'], wait(10), ['late', { ...STOPPED, outcome: 'ended' }], wait(10), call('stopProcessByCreationTime', 9, 5), wait(10), ['late', STOPPED], wait(10)] },
  // It ends late with nothing wrong, and it ends late with a failure that asking again would not mend.
  ...[{ ...REAPED, killedPids: [9] }, { ...REAPED, failureReason: 'slow', failureCode: 'process_list', failurePass: 'last', failureCause: 'timeout' }].map((answer): Story => ({ agent: hooks, answers: { reapTaggedProcesses: [{ fails: 'timeout' }] }, steps: [['reap', '/project', [{ id: TASKS[0], worktreePath: null }], { stop: true, caller: 'done_move' }], wait(100), ['late', answer], wait(60_000)] })),
];

const reader = { ...hooks, reads: true, moves: [true] };
const here = { [FILES.statusOutputPath]: '', [FILES.eventsOutputPath]: '' };
const unknownId = { ...FILES, agentSessionId: undefined, mintedAgentSessionId: undefined };
/** What an agent's own files say: its status, the lines of its hooks and its history. */
const files: Story[] = [
  // Its status and its hooks, from start to end.
  { agent: reader, files: here, steps: [
    spawn(ONE, FILES), host(seen(ONE), line(ONE)), hookLine({ type: 'session_start' }, started(`agent-${ONE}`, { transcriptPath: '/home/dev/a.jsonl' })), wait(2_000), look(), call('getAgentReportedTranscriptPath', ONE), says(), wait(2_000), look(), hookLine({ type: 'prompt' }), hookLine({ type: 'tool_start', tool: 'Bash', toolId: 't-1' }), wait(2_000), look(),
    says({ transcriptPath: '/home/dev/b.jsonl', cost: { totalCostUsd: 0.7, totalDurationMs: 1_900 } }), wait(2_000), look(), call('getAgentReportedTranscriptPath', ONE), hookLine({ type: 'tool_end', tool: 'Bash', toolId: 't-1' }), hookLine({ type: 'idle' }), wait(5_000), look(), hookLine({ type: 'session_end' }), wait(2_000), look(), exit(ONE, 1), wait(5_000), look(),
  ] },
  // It says goodbye in its file and starts again, or stays gone.
  ...[true, false].map((isBack): Story => ({ agent: reader, files: here, answers: { listProcesses: [SHELL_ONLY] }, steps: [spawn(ONE, FILES), host(seen(ONE), line(ONE)), hookLine({ type: 'session_start' }), wait(2_000), hookLine({ type: 'session_end' }), ...(isBack ? [wait(1_500), hookLine({ type: 'session_start' })] : []), wait(20_000), look(), call('hasAgentLeft', ONE), wait(5_000), look()] })),
  // The transcript a hook names is that of the conversation the session has: of another one, of a Command Terminal, of nobody.
  { agent: reader, files: here, steps: [spawn(ONE, FILES), upAndRunning(ONE), hookLine({ type: 'session_start' }, started('agent-other', { transcriptPath: '/home/dev/other.jsonl' })), wait(2_000), call('getAgentReportedTranscriptPath', ONE), call('getAgentReportedTranscriptPath', TWO), look()] },
  { agent: reader, files: here, steps: [spawn(ONE, { ...FILES, ...terminal }), upAndRunning(ONE), hookLine({ type: 'session_start' }, started(`agent-${ONE}`, { transcriptPath: '/home/dev/a.jsonl' })), wait(2_000), call('getAgentReportedTranscriptPath', ONE), look()] },
  // The conversation moves, by hand and to the background, which is real, is not, and is real at a later look.
  ...([[false, [true]], [true, [true]], [true, [false]], [true, [false, false, true]]] as Array<[boolean, boolean[]]>).map(([inBackgroundSession, moves]): Story => ({ agent: { ...reader, moves, history: HISTORY }, files: { ...here, [HISTORY]: told([]) }, steps: [
    spawn(ONE, FILES), upAndRunning(ONE), says({ sessionId: `agent-${ONE}` }), wait(2_000), look(), says({ sessionId: 'agent-moved' }), wait(2_000), look(), hookLine({ type: 'session_start' }, started('agent-moved', { movesConversation: true, inBackgroundSession, transcriptPath: '/home/dev/moved.jsonl' })), wait(2_000), look(), says({ sessionId: 'agent-moved' }), wait(40_000), look(), call('getAgentReportedTranscriptPath', ONE),
  ] })),
  // It moves while it is being ended.
  { agent: { ...reader, history: HISTORY }, files: { ...here, [HISTORY]: told([]) }, steps: [spawn(ONE, FILES), upAndRunning(ONE), hookLine({ type: 'session_start' }, started('agent-moved', { movesConversation: true, inBackgroundSession: true })), wait(1_100), call('suspend', ONE, {}), wait(5_000), exit(ONE, 1), wait(30_000), look()] },
  // A status that names an empty path for its transcript, from an agent in a WSL distro.
  { agent: reader, files: here, steps: [spawn(ONE, { ...FILES, shellName: 'wsl.exe -d Ubuntu', cliTarget: { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu' } }), upAndRunning(ONE), says({ transcriptPath: '' }), wait(2_000), look()] },
  // It moves before its status file has said anything, so its history is followed: while it runs, and once it is paused.
  ...[[], [call('suspend', ONE, {}), wait(3_000)]].map((before: Step[]): Story => ({ agent: { ...reader, moves: [true], history: HISTORY }, files: { ...here, [HISTORY]: told([]) }, steps: [spawn(ONE, FILES), upAndRunning(ONE), wait(2_000), ...before, hookLine({ type: 'session_start' }, started('agent-moved', { movesConversation: true, inBackgroundSession: false, transcriptPath: '/home/dev/moved.jsonl' })), wait(2_000), ['write', HISTORY, told([{ type: 'prompt' }], usageOf())], wait(10_000), look()] })),
  // The history of the conversation it moved to is written only after it was looked for.
  { agent: { ...reader, history: HISTORY }, files: here, steps: [spawn(ONE, FILES), upAndRunning(ONE), hookLine({ type: 'session_start' }, started('agent-moved', { movesConversation: true })), wait(3_000), look(), ['write', HISTORY, told([{ type: 'prompt' }], usageOf())], wait(5_000), look()] },
  // Its status is the first to tell its id.
  { agent: { ...reader, givesId: 'hook' }, files: here, steps: [spawn(ONE, unknownId), upAndRunning(ONE), look(), says({ sessionId: 'agent-7' }), wait(2_000), look(), exit(ONE, 1), wait(1_000), look()] },
  { agent: { ...reader, givesId: 'hook' }, files: here, steps: [spawn(ONE, unknownId), upAndRunning(ONE), hookLine({ type: 'session_start' }, started('agent-8')), wait(2_000), look(), says({ sessionId: 'agent-8' }), wait(2_000), look()] },
  // Its history: all it does, or a part. It grows, starts over and is taken away.
  ...[false, true].map((historyIsPart): Story => ({ agent: { activity: 'hooks_and_pty', history: HISTORY, historyIsPart }, files: { [HISTORY]: told([{ type: 'prompt' }], usageOf(), 'thinking') }, steps: [
    spawn(ONE, { mintedAgentSessionId: undefined }), host(seen(ONE), line(ONE)), wait(2_000), look(), host({ type: 'ptyData', sessionId: ONE }, { type: 'ptyIdle', sessionId: ONE }), look(), ['write', HISTORY, told([{ type: 'tool_start', tool: 'Read', toolId: 't-1' }], null, 'idle')], wait(5_000), look(), ['append', HISTORY, told([{ type: 'idle' }])], wait(5_000), look(), ['append', HISTORY, 'not json'], wait(5_000), look(), exit(ONE, 1), wait(2_000), look(),
  ] })),
  // It is resumed, so what its history held is old.
  { agent: { activity: 'pty', history: HISTORY }, files: { [HISTORY]: told([{ type: 'prompt' }]) }, steps: [spawn(ONE, { resuming: true, mintedAgentSessionId: undefined }), host(seen(ONE), line(ONE)), wait(2_000), look(), ['append', HISTORY, told([{ type: 'idle' }], usageOf())], wait(5_000), look()] },
  // Its history is not there yet, and its id is found later.
  { agent: { activity: 'pty', history: HISTORY }, files: { '/home/dev/x': '' }, steps: [spawn(ONE, { mintedAgentSessionId: undefined }), host(seen(ONE), line(ONE)), wait(4_000), ['write', HISTORY, told([{ type: 'prompt' }], usageOf())], wait(10_000), look(), call('kill', ONE), exit(ONE, 1), wait(5_000), look()] },
  { agent: { activity: 'pty', history: HISTORY, givesId: 'output' }, files: { [HISTORY]: told([{ type: 'prompt' }], usageOf()) }, steps: [spawn(ONE, { agentSessionId: undefined, mintedAgentSessionId: undefined }), host(seen(ONE), line(ONE)), wait(2_000), look(), host({ type: 'agentSessionId', sessionId: ONE, capturedId: 'agent-5' }), wait(5_000), look()] },
  // Its status speaks first, and its history is left alone.
  { agent: { ...reader, history: HISTORY }, files: { ...here, [HISTORY]: told([{ type: 'prompt' }], usageOf()) }, steps: [spawn(ONE, FILES), upAndRunning(ONE), says(), wait(2_000), look(), ['append', HISTORY, told([{ type: 'idle' }])], wait(5_000), look()] },
  // An agent on a host names its transcript as the host sees it, in a file here and in what the host streams.
  { agent: { ...reader, history: HISTORY }, files: { ...here, [HISTORY]: told([]) }, answers: { spawn: [STARTED] }, steps: [
    ['relay', {}], spawn(ONE, there), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }], usageOf({ transcriptPath: '/home/box/.claude/a.jsonl' }))), wait(2_000), look(), call('getAgentReportedTranscriptPath', ONE), host(stream(ONE, [], usageOf({ transcriptPath: '' }))), wait(1_000), look(), call('getAgentReportedTranscriptPath', ONE), host(stream(ONE, [], usageOf({ transcriptPath: '/elsewhere/a.jsonl' }))), wait(1_000), look(), call('getAgentReportedTranscriptPath', ONE),
  ] },
  // What a Command Terminal leaves in its folder goes once it ended, and nothing else does.
  ...([[{}, false], [{ immediate: true }, false], [{ respawn: true }, false], [{}, true]] as Array<[Fields, boolean]>).map(([options, quits]): Story => ({ agent: hooks, files: FOLDERS, steps: [
    spawn(ONE, terminal), upAndRunning(ONE), call('endCommandTerminal', ONE, options), ['files', '/project/.kangentic'], ...(quits ? [['quit'] as Step] : []), wait(1_000), ['files', '/project/.kangentic'], exit(ONE, 1), wait(100), ['files', '/project/.kangentic'],
  ] })),
  ...[false, true].map((quits): Story => ({ agent: hooks, files: FOLDERS, steps: [spawn(ONE, terminal), upAndRunning(ONE), ...(quits ? [['quit'] as Step] : []), exit(ONE, 1), ['files', '/project/.kangentic'], wait(1_000), ['files', '/project/.kangentic']] })),
  { agent: hooks, files: FOLDERS, steps: [spawn(ONE), upAndRunning(ONE), exit(ONE, 1), wait(1_000), call('remove', ONE), wait(1_000), ['files', '/project/.kangentic']] },
];

const evidence = { store: 'absent', login: 'signed_in', hookLoad: 'events' };
const noId = { agentSessionId: undefined, mintedAgentSessionId: undefined };
/** Session ids that come late or never, and what the agent's files say of them. */
const lateIds: Story[] = [
  // It never comes: the session goes on, ends, or is removed.
  ...[[], [exit(ONE, 1, 1)], [call('remove', ONE), exit(ONE, 1)]].map((end): Story => ({ agent: { ...hooks, ...evidence, givesId: 'hook' }, answers: { getRawScrollback: [{ value: `${typedLine}hello there` }] }, steps: [spawn(ONE, noId), other(TWO), host(seen(ONE), line(ONE)), wait(31_000), look(), wait(60_000), ...end, wait(300_000), look()] })),
  // It comes late, from its output or a hook.
  ...(['output', 'hook'] as const).map((givesId): Story => ({ agent: { ...hooks, ...evidence, givesId }, answers: { getRawScrollback: [{ value: `${typedLine}hello there` }] }, steps: [spawn(ONE, noId), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }])), wait(60_000), host({ type: 'agentSessionId', sessionId: ONE, capturedId: 'agent-5' }), wait(10_000), look()] })),
  // Nobody is signed in, its files hold the id, its hooks did not load, or it says nothing of itself.
  ...[{ ...evidence, login: 'signed_out' }, { ...evidence, store: 'present' }, { ...evidence, hookLoad: 'none' }, {}, { ...evidence, idAtFirstPrompt: true }].map((said): Story => ({ agent: { ...hooks, ...said, givesId: 'hook' }, steps: [['resolver', { a: '/home/dev/a' }], spawn(ONE, { ...noId, accountId: 'a', homeAccountId: 'a', agentCliPath: '/opt/agent/claude' }), host(seen(ONE), line(ONE)), wait(400_000), look()] })),
  // Its account has no home that is known, and it runs on a host.
  { agent: { ...hooks, ...evidence, givesId: 'hook' }, steps: [['resolver', { b: null }], spawn(ONE, { ...noId, accountId: 'b', homeAccountId: 'b' }), host(seen(ONE), line(ONE)), wait(400_000), look()] },
  { agent: { ...hooks, ...evidence, givesId: 'hook' }, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, { ...there, ...noId }), host(seen(ONE), line(ONE)), wait(400_000), look()] },
  // An agent whose conversation starts with its first prompt, opened with none: it may still have been prompted, by the
  // user, by the app or by what the agent reported.
  ...[[], [call('markUserInput', ONE, {})], [call('markSystemSubmit', ONE)], [host(stream(ONE, [{ type: 'prompt' }]))]].map((prompted: Step[]): Story => ({ agent: { ...hooks, ...evidence, idAtFirstPrompt: true, givesId: 'hook' }, steps: [spawn(ONE, { ...noId, openingPrompt: 'none' }), host(seen(ONE), line(ONE)), ...prompted, wait(400_000), exit(ONE, 1, 1), wait(60_000), look()] })),
  // Its CLI runs in a WSL distro, so the sign-in is asked of the path inside it.
  { agent: { ...hooks, ...evidence, givesId: 'hook' }, steps: [spawn(ONE, { ...noId, agentCliPath: '/usr/bin/claude', shellName: 'wsl.exe -d Ubuntu', cliTarget: { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu' } }), host(seen(ONE), line(ONE)), wait(400_000), look()] },
  // A host names a conversation with what is no plain name.
  { agent: { ...hooks, givesId: 'hook' }, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, { ...there, ...noId }), host(seen(ONE), line(ONE)), host({ type: 'agentSessionId', sessionId: ONE, capturedId: '../other' }), wait(10_000), look()] },
];

const frame = (text: string): Answer => ({ value: { frame: text, barrierOffset: 0, settleMs: 0, serializeMs: 0 } });
const BOX = frame('an empty input box');
const QUESTION = frame('Continue with this account?');
const asks = { ...hooks, holding: 'account' };
const expected = (more: Fields = {}): Step => spawn(ONE, { inputInAlternateScreen: true, ...more });
const ready = (timeout: number, id = ONE): Step => call('awaitInputReady', id, timeout);
/** Returns at once while the whole screen is still expected, and waits for the drawing once it is not. */
const drawnYet: Step = ['signalled', 'drawn', 'awaitStartupDrawn', ONE];
const atBox = (steps: Step[], answers: Story['answers'] = {}, more: Partial<Story> = {}): Story => ({ agent: asks, answers: { getSeedFrame: [BOX], listProcesses: [WITH_AGENT], ...answers }, ...more, steps });
/** What can happen to the agent while its screen or its programs are being looked at. */
const meanwhile: Step[][] = [[call('remove', ONE)], [call('kill', ONE)], [exit(ONE, 1)], [host(alt(ONE))], [host(alt(ONE), alt(ONE, false))], [host(stream(ONE, [{ type: 'prompt' }]))], [['abort', 'wait']], [['down']], []];

/** An agent that was expected to take the whole screen, and draws without it. */
const inputReady: Story[] = [
  // It may take a text once its start is well past. Each look is just before or after that.
  ...[4_000, 4_999, 5_000, 5_001, 6_000].map((after) => atBox([expected(), upAndRunning(ONE), wait(after), ready(0), wait(1), drawnYet, wait(6_000), ready(0)])),
  // The wait begins at the start, and the agent tells of its own start later.
  atBox([expected(), ready(30_000), wait(1_000), upAndRunning(ONE), wait(4_900), look(), wait(1_200), drawnYet, wait(6_000), look()]),
  // A question opened after the start. The same wait reads the screen again once a second, and goes on when it is answered.
  atBox([expected(), ready(30_000), wait(1_000), upAndRunning(ONE), wait(6_500), ['answers', 'getSeedFrame', [BOX]], wait(1_100), drawnYet, wait(6_000)], { getSeedFrame: [QUESTION] }),
  atBox([expected(), upAndRunning(ONE), wait(6_000), ready(3_000), wait(3_500), drawnYet, wait(6_000)], { getSeedFrame: [QUESTION] }),
  // It never told of its start, took the whole screen and left it, or is gone while its shell stays.
  atBox([expected(), host(seen(ONE), line(ONE)), wait(10_000), ready(3_000), wait(3_500)]),
  atBox([expected(), upAndRunning(ONE), host(alt(ONE), alt(ONE, false)), wait(10_000), ready(3_000), wait(3_500), drawnYet, wait(100)]),
  atBox([expected(), upAndRunning(ONE), wait(6_000), ready(3_000), wait(3_500), drawnYet, wait(100)], { listProcesses: [SHELL_ONLY] }),
  // Its screen or the list of programs cannot be read.
  atBox([expected(), upAndRunning(ONE), wait(6_000), ready(3_000), wait(3_500)], { getSeedFrame: [{ fails: 'timeout' }] }),
  atBox([expected(), upAndRunning(ONE), wait(6_000), ready(3_000), wait(3_500)], { listProcesses: [{ fails: 'timeout' }] }),
  // An agent without questions of its own, and two waits at once.
  atBox([expected(), upAndRunning(ONE), wait(6_000), ready(0), ready(0), wait(10)], {}, { agent: hooks }),
  // It says that it ends, and starts again or not.
  ...[false, true].map((isBack) => atBox([
    expected(FILES), host(seen(ONE), line(ONE)), hookLine({ type: 'session_start' }), wait(6_000), hookLine({ type: 'session_end' }), ...(isBack ? [wait(1_500), hookLine({ type: 'session_start' })] : []), wait(2_000), ready(3_000), wait(3_500), drawnYet, wait(6_000),
  ], {}, { agent: { ...asks, reads: true, moves: [true] }, files: here })),
  // Something happens during each of the two looks.
  ...['getSeedFrame', 'listProcesses'].flatMap((method) => meanwhile.map((steps) => atBox([
    expected(), upAndRunning(ONE), wait(6_000), ['signalled', 'wait', 'awaitInputReady', ONE, 800], wait(200), ...steps, wait(1_500), look(), drawnYet, wait(100),
  ], { [method]: [{ ...(method === 'getSeedFrame' ? BOX : WITH_AGENT), after: 500 }] }))),
  atBox([expected(FILES), host(seen(ONE), line(ONE)), hookLine({ type: 'session_start' }), wait(6_500), ready(800), hookLine({ type: 'session_end' }), wait(3_000), drawnYet, wait(100)], { getSeedFrame: [{ ...BOX, after: 2_000 }] }, { agent: { ...asks, reads: true, moves: [true] }, files: here }),
  // A stalled Design agent's report says whether the agent had started, and where its screen mode was set.
  ...[...['environment', 'settings', 'default', null].map((rendererFrom): Fields => ({ rendererFrom })), {}].flatMap((more) => [[], [upAndRunning(ONE)]].map((signs): Story => ({
    agent: hooks, steps: [spawn(ONE, { designAgentFor: TASKS[0], taskId: 'design-1', ...more }), host(seen(ONE)), ...signs, wait(100), call('noteDesignAgentStalledAtStart', ONE, false), wait(1_000), look()],
  }))),
];

/** Background shells of an agent whose conversation tells of their ends. On a host nothing else does. */
const startsShells = (...ids: string[]): Step => host(stream(ONE, [{ type: 'prompt' }, ...ids.map((detail) => ({ type: 'background_shell_start', detail })), { type: 'idle' }]));
const readsShells = { ...hooks, shellFile: '/gone', ended: ['shell-1'] };
const agentShells: Story[] = [
  // One ended and the other did not.
  { agent: readsShells, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, there), upAndRunning(ONE), startsShells('shell-1', 'shell-2'), look(), wait(2_500), look(), wait(60_000), look(), exit(ONE, 1), wait(3_000), look()] },
  // The last one ended, and the turn with it.
  { agent: readsShells, answers: { spawn: [STARTED] }, steps: [['relay', {}], spawn(ONE, there), upAndRunning(ONE), startsShells('shell-1'), wait(2_500), look(), call('kill', ONE), wait(6_000), exit(ONE, 1), wait(10_000), look()] },
  // The host is out of reach while a limit runs out.
  {
    agent: { ...readsShells, ended: [] }, answers: { spawn: [STARTED] },
    steps: [
      ['relay', {}], spawn(ONE, there), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }, { type: 'background_shell_start', detail: 'watch-1', expiresAfterMs: 10_000 }, { type: 'idle' }])), host(link(HOST, 'reconnecting')), wait(120_000), look(),
      host(link(HOST, 'connected')), wait(30_000), look(), wait(40_000), look(),
    ],
  },
  // A session of the host that the app takes back.
  { agent: readsShells, answers: { remote: [rejoined(ONE)] }, steps: [['relay', {}], kept(ONE), wait(300), upAndRunning(ONE), startsShells('shell-1', 'shell-2'), wait(2_500), look()] },
  // One here, whose process starts during a tool call and ends before its conversation tells of it.
  {
    agent: { ...readsShells, ended: [] }, answers: { listProcesses: [WITH_AGENT] },
    steps: [
      spawn(ONE), upAndRunning(ONE), host(stream(ONE, [{ type: 'prompt' }, { type: 'tool_start', tool: 'Bash', toolId: 't-1' }])), wait(5_000), ['answers', 'listProcesses', [{ value: [...WITH_AGENT.value, { pid: 5100, ppid: 5000, comm: 'bash' }] }]], wait(5_000), look(),
      host(stream(ONE, [{ type: 'background_shell_start', detail: 'shell-1' }, { type: 'tool_end', tool: 'Bash', toolId: 't-1' }, { type: 'idle' }])), wait(5_000), look(), ['answers', 'listProcesses', [WITH_AGENT]], wait(10_000), look(),
    ],
  },
];

export const STORIES = { agentShells, inputReady, files, lateIds, hostEvents, readiness, launches, grids, anchors, queue, typed, endings, programs, late, remote, letGo, slowStarts, limits, unrunLine, starts, windows };
