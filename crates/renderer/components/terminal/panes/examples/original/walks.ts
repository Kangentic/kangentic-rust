/** What `scripts/port-walk.ts` plays in the original's terminals and monitor and in the port's: what no recording of a drawing shows. */
import { project, reasons, session, task } from '../../../../board/fixtures/record/scenarios';
import type { Scenario } from '../../fixtures/record/draw';
import { LIMITS, PRICED, PROFILES, TOOLS, agentTask, bar, base, every, latest, limit, terminal, usage } from '../../fixtures/record/scenarios';
import { EVENTS, log, panel, second, shell, tab, third } from '../../fixtures/record/terminals';
import { monitors } from './monitor-walks';
import type { Answers, Step, Walk } from '../../../../../../../scripts/port-walk';

/** One of them turns it on for all: the bar folds and the lists scroll by what the page tells of sizes. */
const drawn = (name: string, { component, props, ...state }: Scenario, steps: Step[], answers: Answers = {}, more: Partial<Walk> = {}): Walk => ({
  name, draw: component, props, width: 1240, state: { ...state, ...more.state }, answers, steps, moves: true, ...(more.width ? { width: more.width } : {}),
});
const click = (name: string): Step => ({ click: name });
const wait = (milliseconds: number): Step => ({ wait: milliseconds });
/** The tip of an element. */
const tip = (name: string): Step[] => [{ moveOn: name }, wait(500)];
const refused = { error: 'The database is busy' };
const live = { ok: { ok: true, mode: 'persisted' } };

const everything = (more: Partial<Scenario> = {}) => bar({
  ...more,
  board: { ...agentTask('claude'), boardProfiles: PROFILES, ...more.board }, config: { ...base({ component: '' }).config, config: { contextBar: every(true) }, ...more.config },
  session: { latestRateLimits: latest(LIMITS), ...more.session },
});
const counted = { 'sessions.getToolBreakdown': { ok: TOOLS }, 'sessions.getToolResultTokens': { ok: { Bash: 5, Read: 99_000 } } };
const MODEL = 'context-bar-model-trigger';
const EFFORT = 'context-bar-effort-trigger';
const TOOL_CALLS = 'context-bar-tool-calls-trigger';
const MORE = 'context-bar-overflow';
const pickedModel = (id: string): Step[] => [click(MODEL), click(`context-bar-model-popover-option-${id}`)];

/** Two of them, since the name of the only one says nothing. */
function accountsCard() {
  const account = (id: string, position: number, email: string) => ({
    id, agent: 'claude', kind: 'folder', folderPath: 'C:\\Users\\dev\\accounts\\' + id, keyFilePath: null, keyNames: [], email, orgId: null, plan: 'Pro', status: 'ok', position,
    historyPrivate: false, lastUsage: null, lastUsageAt: null, absentWindowIds: [], refusedAt: null, refusalText: null, createdAt: '2026-01-01T00:00:00.000Z',
  });
  return {
    agent: 'claude', kind: 'folder', accounts: [account('account-1', 1, 'dev@example.com'), account('account-2', 2, 'other@example.com')], activeAccountId: 'account-1', reportsUsage: true,
    usageWindows: [], signInIsInteractive: false, switchMovesSessions: true, overrides: [], unsupportedTarget: false,
  };
}

const bars: Walk[] = [
  // Which pills fit, and the list of the others.
  ...[1240, 1000, 820, 700, 600, 480, 360, 200].map((width) => drawn(`a bar ${width} wide`, everything(), [wait(100)], {}, { width })),
  drawn('the pills that do not fit, in a list', everything(), [
    wait(100), click(MORE), ...tip('css:[data-overflow-item="shell"] span'), ...tip('css:[data-overflow-item="rate-limits"] span'), { press: 'page' },
    click(MORE), { key: 'Escape' }, click(MORE), click(MORE),
  ], {}, { width: 420 }),
  drawn('the tool calls, from the list', everything(), [
    wait(100), click(MORE), click('context-bar-tool-calls-overflow'), wait(50), click(MORE), click('context-bar-tool-calls-overflow'), { key: 'Escape' },
  ], counted, { width: 420 }),
  drawn('a bar whose session ends while its list is open', everything(), [
    wait(100), click(MORE), { set: { session: { sessionUsage: {} } } }, wait(100), { set: { session: { sessionUsage: { 'session-1': usage() } } } }, wait(100),
  ], {}, { width: 420 }),
  drawn('a bar whose pills grow and go', everything(), [
    wait(100), { set: { session: { sessionUsage: { 'session-1': usage({ cost: { totalCostUsd: 12_345.678 }, toolCallCount: 98_765 }) } } } }, wait(100),
    { set: { config: { ...everything().config, config: { contextBar: { ...every(true), showCost: false, showTokens: false } } } } }, wait(100),
  ], {}, { width: 760 }),
  // The tips.
  drawn('the tips of the bar', everything(), [
    ...['shell', 'rate-limits', 'cost', 'agent-active', 'tokens', 'context-fraction', 'elapsed'].flatMap((id) => tip(`css:[data-fold-id="${id}"]`)),
    ...tip('css:[data-meter-track]'), ...tip('css:[data-meter-track] + span'), ...tip(TOOL_CALLS), ...tip('context-bar-profile-trigger'), ...tip(MODEL),
  ], {}, { width: 1700 }),
  drawn('the limits of an account', everything({
    accounts: { cards: [accountsCard()] },
    session: { sessions: [session({ accountId: 'account-1' } as never)], latestRateLimits: latest([limit('five-hour', { accountId: 'account-1' })]) },
  }), tip('rate-limits-pill'), {}, { width: 1700 }),
  // What goes on by the clock.
  drawn('the time goes on', everything(), [{ set: { passes: 1000 } }, wait(1000), { set: { passes: 3_600_000 } }, wait(1000)], {}, { width: 1700 }),
  drawn('a limit starts again', everything({ session: { latestRateLimits: latest([limit('five-hour', { resetsAt: Date.UTC(2026, 0, 2, 12, 0, 20) / 1000 }), limit('seven-day')]) } }), [
    ...tip('rate-limits-pill'), { set: { passes: 30_000 } }, wait(30_000),
  ], {}, { width: 1700 }),
  drawn('the tip of the limits goes on by the clock', everything(), [...tip('rate-limits-pill'), { set: { passes: 120_000 } }, wait(30_000)], {}, { width: 1700 }),
  drawn('a pill grows while the list of the others is open', everything(), [
    wait(100), click(MORE), { set: { session: { sessionUsage: { 'session-1': usage({ cost: { totalCostUsd: 12_345.678 }, model: { displayName: 'A model with a long name' } }) } } } }, wait(100), click(MORE), wait(100),
  ], {}, { width: 560 }),
  drawn('numbers that change light up, and another session does not', everything(), [
    { set: { session: { sessionUsage: { 'session-1': usage({ cost: { totalCostUsd: 2 }, toolCallCount: 13, window: { usedPercentage: 50, usedTokens: 100_000, totalInputTokens: 90_000 } }) } } } },
    wait(100), { set: { session: { latestRateLimits: latest([limit('five-hour', { usedPercentage: 55 })]) } } }, wait(800),
  ], {}, { width: 1700 }),
  // The tool calls.
  drawn('the tool calls', everything(), [
    click(TOOL_CALLS), wait(50), click('by-tool-sort-calls'), click('by-tool-sort-tool'), click('by-tool-sort-tool'), { press: 'page' }, click(TOOL_CALLS), click(TOOL_CALLS),
  ], counted, { width: 1700 }),
  drawn('the tool calls come late, and once more', everything(), [
    click(TOOL_CALLS), wait(300), { answers: { 'sessions.getToolBreakdown': { ok: PRICED }, 'sessions.getToolResultTokens': { ok: null } } },
    { set: { session: { sessionUsage: { 'session-1': usage({ toolCallCount: 13 }) } } } }, wait(50), { answers: { 'sessions.getToolBreakdown': refused } },
    { set: { session: { sessionUsage: { 'session-1': usage({ toolCallCount: 14 }) } } } }, wait(50), { key: 'Escape' },
  ], { 'sessions.getToolBreakdown': { ok: TOOLS, after: 200 }, 'sessions.getToolResultTokens': { ok: { Bash: 7 }, after: 250 } }, { width: 1700 }),
  drawn('nobody counts the tool calls', everything(), [click(TOOL_CALLS), wait(50)], { 'sessions.getToolBreakdown': refused, 'sessions.getToolResultTokens': refused }, { width: 1700 }),
];

const picker = (props: object = {}, more: Partial<Scenario> = {}) => base({
  component: 'ModelEffortPicker', props: { target: { kind: 'task', taskId: 'task-1' }, agent: 'claude', mode: 'prespawn', ...props }, ...more,
});
const running = { mode: 'live', liveModelName: 'Opus 5.5', liveModelId: 'claude-opus-5-5', liveEffort: 'high', telemetryLanded: true };
const forCommandTerminal = bar({ board: { tasks: [] }, session: terminal() }, { agentFallback: 'claude' });
const choose: Walk[] = [
  drawn('a model is chosen', picker(running), [
    ...tip(MODEL), click(MODEL), ...tip('context-bar-model-popover-option-opus'), ...tip('context-bar-model-popover-option-claude-haiku-4-5'), { press: 'page' },
    ...pickedModel('sonnet'), wait(50), click(MODEL), { key: 'Escape' }, click(MODEL), click(MODEL),
  ], { 'agents.list': { ok: base({ component: '' }).config?.agentList }, 'tasks.setRuntimeOverride': live }),
  drawn('an older model, and one with the large window', picker(running), [
    click(MODEL), click('context-bar-model-popover-pinned-toggle'), ...tip('context-bar-model-popover-option-claude-opus-4-8'), click('context-bar-model-popover-option-claude-opus-4-8'),
    click(MODEL), click('context-bar-model-popover-pinned-toggle'), click('context-bar-model-popover-option-1m-claude-opus-5-5[1m]'), click(MODEL),
  ], { 'tasks.setRuntimeOverride': live }),
  drawn('back to the default of the column', picker(running, { board: { ...agentTask('claude', { model_override: 'fable' }), swimlanes: withDefaults() } }), [
    click(MODEL), ...tip('context-bar-model-popover-option-clear'), click('context-bar-model-popover-option-clear'), click(EFFORT), click('context-bar-effort-popover-option-clear'), click(EFFORT),
  ], { 'tasks.setRuntimeOverride': live }),
  drawn('the default of the column while the agent runs another', picker(running, { board: { ...agentTask('claude'), swimlanes: withDefaults() } }), [
    ...tip(MODEL), click(MODEL), { set: { board: { tasks: [task({ agent: 'claude', model_override: 'fable' })] } } }, click(EFFORT), ...tip('context-bar-effort-popover-option-clear'),
  ]),
  drawn('an effort is chosen', picker(running), [...tip(EFFORT), click(EFFORT), click(MODEL), click(EFFORT), click('context-bar-effort-popover-option-max'), click(EFFORT)], { 'tasks.setRuntimeOverride': live }),
  drawn('a model that does not hold', picker(running), [...pickedModel('sonnet'), wait(50), ...pickedModel('fable'), wait(50)], { 'tasks.setRuntimeOverride': refused }),
  ...['task not found', 'suspend failed: busy', 'respawn failed: busy', 'respawn aborted'].map((reason) => (
    drawn(`a model that does not hold: ${reason}`, picker(running), [...pickedModel('sonnet'), wait(50)], { 'tasks.setRuntimeOverride': { ok: { ok: false, reason } } })
  )),
  drawn('a model that starts the agent again', picker(running), [...pickedModel('sonnet'), wait(50)], {
    'tasks.setRuntimeOverride': { ok: { ok: true, mode: 'restart' } }, 'tasks.list': { ok: [task({ model_override: 'sonnet', session_id: 'session-2' })] },
    'swimlanes.list': { ok: base({ component: '' }).board?.swimlanes }, 'tasks.listArchivedPreview': { ok: { tasks: [], totalCount: 0, olderLabelCounts: [] } },
  }),
  ...['opencode', 'claude'].map((agent) => drawn(`the pickers of ${agent}`, picker({ ...running, agent, telemetryLanded: false }, { board: agentTask(agent) }), [
    { tabTo: 'css:button' }, { key: 'Enter' }, wait(20), { key: 'Escape' },
  ])),
  ...[true, false].map((telemetryLanded) => drawn(`the tips of an agent that takes no other, ${telemetryLanded ? 'live' : 'waiting'}`, picker({ ...running, agent: 'gemini', telemetryLanded }, { board: agentTask('gemini') }), [
    ...tip('context-bar-model-static'), ...tip('context-bar-effort-static'),
  ])),
  drawn('the tips of an agent that has not reported', picker({ ...running, telemetryLanded: false, liveEffort: null }, { board: { swimlanes: withDefaults() } }), [...tip(MODEL), ...tip(EFFORT)]),
  drawn('the model of a session', picker({ ...running, target: { kind: 'session', sessionId: 'session-1' } }), [...pickedModel('sonnet'), click(EFFORT), click('context-bar-effort-popover-option-low')]),
  drawn('the model of a Command Terminal', forCommandTerminal, [...pickedModel('sonnet'), wait(50), click(EFFORT), click('context-bar-effort-popover-option-low'), wait(50)], { 'sessions.injectSettings': { ok: { ok: true, injected: true } } }),
  drawn('a Command Terminal that takes no model', forCommandTerminal, [
    ...pickedModel('sonnet'), wait(50), { answers: { 'sessions.injectSettings': refused } }, ...pickedModel('fable'), wait(50),
  ], { 'sessions.injectSettings': { ok: { ok: false, reason: 'the agent is busy' } } }),
  // The profiles.
  ...['ProfilePicker', 'PreSpawnContextBar'].map((component) => drawn(`a profile is chosen: ${component}`, base({ component, props: { taskId: 'task-1' }, board: { ...agentTask('claude'), boardProfiles: PROFILES } }), [
    ...tip('context-bar-profile-trigger'), click('context-bar-profile-trigger'), click('context-bar-profile-popover-option-fast'), wait(50), click('context-bar-profile-trigger'),
    click('context-bar-profile-popover-option-fast'), click('context-bar-profile-trigger'), click('context-bar-profile-popover-option-__default__'), wait(50),
  ], { 'tasks.update': { ok: task({ profile_id: 'fast' }) } })),
  drawn('two profiles with one name', base({ component: 'ProfilePicker', props: { taskId: 'task-1' }, board: { ...agentTask('claude'), boardProfiles: [PROFILES[0], PROFILES[0]] } }), [
    click('context-bar-profile-trigger'), { set: { board: { tasks: [task({ agent: 'claude', profile_id: 'fast' })] } } }, wait(50),
  ]),
  drawn('a queued bar', base({
    component: 'QueuedContextBar', props: { task: task({ profile_id: 'fast' }), host: { projectId: 'project-1', defaultAgent: 'aider', swimlanes: withDefaults() } }, board: { boardProfiles: PROFILES },
  }), [...tip('css:[data-testid="queued-context-bar"] > span'), ...tip('queued-context-bar-model'), ...tip('queued-context-bar-effort')]),
];
function withDefaults() {
  return (base({ component: '' }).board?.swimlanes as { id: string }[]).map((lane) => (lane.id === 'lane-code' ? { ...lane, model_override: 'opus', effort_override: 'low' } : lane));
}

const FIELD = 'terminal-field';
const FIND = 'terminal-find-input';
const hears = (terminalState: object): Step => ({ set: { terminal: terminalState } });
const ready = { sessionFirstOutput: { 'session-1': true } };
const find = (name: string, terminalState: object, steps: Step[], answers?: Answers) => (
  drawn(name, tab(ready), [wait(150), { focus: FIELD }, ...steps], answers, { width: 800, state: { terminal: terminalState } })
);
const MATCHES = { npm: { resultIndex: 1, resultCount: 3 }, no: { resultIndex: -1, resultCount: 0 }, lots: { resultIndex: -1, resultCount: 1000 }, some: { resultIndex: -1, resultCount: 12 } };
const inBuffer = { finds: MATCHES, reach: { alternate: false, lines: 5000 } };
const onScreen = { finds: MATCHES, reach: { alternate: true, lines: 40 } };

const terminals: Walk[] = [
  drawn('a terminal arrives', tab(ready), [wait(20), wait(100), wait(100)], {}, { width: 800 }),
  drawn('a terminal that may not take the keyboard', tab(ready), [wait(150)], {}, { width: 800, state: { terminal: { mayFocus: false } } }),
  drawn('what it printed before comes late', tab(ready), [wait(300), hears({ settle: true }), wait(50)], {}, { width: 800, state: { terminal: { holdReplay: true } } }),
  drawn('an agent starts', tab({ pendingCommandLabel: { 'task-1': '/code-review' } }), [
    wait(150), { set: { session: { spawnProgress: { 'task-1': 'Creating worktree...' } } } }, { set: { session: ready } }, wait(150), { set: { session: { sessionFirstOutput: {} } } }, wait(50),
  ], {}, { width: 800 }),
  drawn('an agent ends before it said anything', tab(), [wait(150), { set: { session: { sessions: [session({ status: 'exited' })] } } }, wait(50)], {}, { width: 800 }),
  drawn('a terminal behind another', tab(ready, { props: { active: false } }), [wait(200), hears({ resizeSettled: true })], {}, { width: 800 }),
  drawn('a terminal in a window', tab(ready, { props: { releaseEscapeWhenPointerOutside: true, deferContainerResize: true, immediatePanelResize: true } }), [wait(150), hears({ resizeSettled: true }), wait(50)], {}, { width: 800 }),
  drawn('the settings of a terminal change', tab(ready), [
    wait(150), { set: { config: { config: { terminal: { fontSize: 18, cursorStyle: 'bar', colors: { background: '#102030' } } } } } }, wait(150),
  ], {}, { width: 800 }),
  drawn('files are dragged over a terminal', tab(ready), [wait(150)], {}, { width: 800, state: { terminal: { fileDrag: true } } }),
  // The bar that finds.
  find('find in a terminal', inBuffer, [
    { key: 'Mod+f' }, { type: 'npm' }, { key: 'Enter' }, { key: 'Shift+Enter' }, click('terminal-find-older'), click('terminal-find-newer'), ...tip('terminal-find-older'),
    ...tip('terminal-find-newer'), ...tip('terminal-find-close'), { key: 'Escape' }, { key: 'Mod+f' }, click('terminal-find-close'),
  ]),
  ...Object.keys(MATCHES).flatMap((text) => [find(`find ${text}`, inBuffer, [{ key: 'Mod+f' }, { type: text }]), find(`find ${text} on the screen`, onScreen, [{ key: 'Mod+f' }, { type: text }])]),
  find('nothing found in one line', { ...inBuffer, reach: { alternate: false, lines: 1 } }, [{ key: 'Mod+f' }, { type: 'no' }]),
  find('the matches come later', { reach: { alternate: false, lines: 10 } }, [
    { key: 'Mod+f' }, { type: 'npm' }, hears({ results: { resultIndex: 0, resultCount: 2 } }), hears({ reach: { alternate: false, lines: 11 }, results: { resultIndex: -1, resultCount: 0 } }),
  ]),
  find('the shortcut again marks the text', inBuffer, [{ key: 'Mod+f' }, { type: 'npm' }, { focus: FIELD }, { key: 'Mod+f' }, { type: 'no' }]),
  find('Escape in the terminal closes it', inBuffer, [{ key: 'Mod+f' }, { type: 'npm' }, { focus: FIELD }, { key: 'Escape' }, { key: 'Escape' }]),
  find('a press on its empty space keeps the keyboard', inBuffer, [{ key: 'Mod+f' }, { type: 'no' }, click('terminal-find-no-matches'), { type: 'w' }]),
  find('the conversation opens to be searched', onScreen, [{ key: 'Mod+f' }, { type: 'np' }, hears({ reach: { alternate: false, lines: 900 } }), wait(300), { type: 'm' }, { key: 'Escape' }], { 'terminal.openHistory': { ok: true, after: 200 } }),
  find('the conversation does not open', onScreen, [{ key: 'Mod+f' }, wait(50), { type: 'no' }], { 'terminal.openHistory': { ok: false } }),
  find('nobody opens the conversation', onScreen, [{ key: 'Mod+f' }, wait(50), { type: 'no' }], { 'terminal.openHistory': refused }),
  find('it closes before the conversation opens', onScreen, [{ key: 'Mod+f' }, { key: 'Escape' }, wait(300), { key: 'Mod+f' }], { 'terminal.openHistory': { ok: true, after: 200 } }),
  find('the conversation closes by itself', onScreen, [{ key: 'Mod+f' }, wait(50), hears({ reach: { alternate: false, lines: 900 } }), hears({ reach: { alternate: true, lines: 40 } }), { type: 'npm' }], { 'terminal.openHistory': { ok: true } }),
  // The shell beside a task.
  drawn('a shell', shell({ popOutParams: { taskId: 'task-1', projectId: 'project-1' }, panelMode: 'split', canExpand: true, canCollapse: true }), [
    wait(150), ...tip('shell-cwd'), ...tip('shell-expand'), click('shell-expand'), { focus: FIELD }, { key: 'Mod+f' }, { type: 'x' }, { key: 'Escape' },
  ], {}, { width: 800 }),
  drawn('a shell over the whole window', shell({ popOutParams: { taskId: 'task-1', projectId: 'project-1' }, panelMode: 'expanded', canExpand: true, canCollapse: true }), [
    wait(150), ...tip('shell-collapse'), click('shell-collapse'),
  ], {}, { width: 800 }),
  drawn('a shell that may not take the keyboard', shell(), [wait(150)], {}, { width: 800, state: { terminal: { mayFocus: false, fileDrag: true } } }),
];

const ACTIVITY = 'terminal-activity-tab';
const TAB = 'terminal-session-tab';
const busy = { ...ready, sessionActivity: { 'session-1': 'thinking', 'session-2': 'idle' }, sessionActivityReason: { 'session-1': reasons.tool, 'session-2': reasons.idle } };
const lines = (from: number, count: number, sessionTs = 0) => Array.from({ length: count }, (_, index) => ({ ts: Date.UTC(2026, 0, 2, 11) + (from + index) * 1000 + sessionTs, type: 'tool_start', tool: 'Bash', detail: `step ${from + index}` }));
const LIST = 'activity-log-list';

const panels: Walk[] = [
  drawn('the tabs of the panel', panel({ ...busy, sessionEvents: { 'session-1': EVENTS } }), [
    wait(150), ...tip(TAB), ...tip(`${TAB}@1`), click(`${TAB}@1`), wait(150), click(ACTIVITY), wait(50), click(TAB), wait(150), { doubleClick: `${TAB}@1` }, wait(150),
  ]),
  ...[null, { hostId: 'build', path: '/srv/sample' }].map((remote) => drawn(`the shell in the tip of a tab, ${remote ? 'on a host' : 'on this computer'}`, panel(
    { ...busy, sessions: [session({ shell: 'C:\\Program Files\\Git\\bin\\bash.exe' }), second()] }, {}, { projects: { currentProject: project({ remote } as never) } },
  ), [wait(150), ...tip(TAB)])),
  drawn('a log that was scrolled is hidden and shows again', panel({ ...busy, activeSessionId: 'activity', sessionEvents: { 'session-1': lines(0, 100) } }), [
    wait(100), { scroll: [LIST, 200] }, wait(100), click(TAB), wait(150), { set: { session: { sessionEvents: { 'session-1': lines(0, 105) } } } }, wait(50), click(ACTIVITY), wait(200),
  ]),
  drawn('the panel folds', panel({ ...busy, activeSessionId: 'session-1' }), [
    wait(150), ...tip('css:[role="presentation"]'), click('css:[role="presentation"]'), ...tip('css:[aria-label="Expand terminal panel"]'), click('css:[aria-label="Expand terminal panel"]'), wait(150),
  ]),
  drawn('sessions come and go', panel({ ...busy, activeSessionId: 'session-1' }), [
    wait(150), { set: { session: { sessions: [second()] } } }, wait(150), { set: { session: { sessions: [second(), third()] } } }, { set: { session: { sessions: [] } } },
    { set: { session: { sessions: [third()] } } }, wait(150),
  ]),
  drawn('a window shows the session of the panel', panel({ ...busy, activeSessionId: 'session-1' }), [
    wait(150), { set: { session: { dialogSessionIds: ['session-1'] } } }, wait(150), { set: { session: { dialogSessionIds: ['session-1', 'session-2'] } } },
    { set: { session: { dialogSessionIds: [] } } }, wait(150),
  ]),
  drawn('the marks of a tab go on by the clock', panel({ ...busy, activeSessionId: 'activity' }), [...tip(`${TAB}@1`), { set: { passes: 120_000 } }, wait(30_000)]),
  // The log.
  drawn('a log follows its end', log(['session-1'], { 'session-1': lines(0, 100) }), [
    wait(100), { set: { session: { sessionEvents: { 'session-1': lines(0, 101) } } } }, wait(100), { scroll: [LIST, 200] }, wait(50),
    { set: { session: { sessionEvents: { 'session-1': lines(0, 101) } } } }, wait(50), { set: { session: { sessionEvents: { 'session-1': lines(0, 102) } } } }, wait(100),
  ]),
  drawn('a log goes back to its end when the pointer leaves', log(['session-1'], { 'session-1': lines(0, 100) }), [
    wait(100), { moveOn: LIST }, { scroll: [LIST, 100] }, { moveOn: 'css:[data-walk]' }, wait(1000), { moveOn: LIST }, wait(3000), { moveOn: 'css:[data-walk]' }, wait(3100),
  ]),
  drawn('a log goes to one line', log(['session-1'], { 'session-1': lines(0, 100) }), [
    wait(100), { set: { session: { scrollToEventKey: `session-1-${lines(20, 1)[0].ts}` } } }, wait(100), wait(1600), { set: { session: { scrollToEventKey: 'session-9-1' } } },
    { set: { session: { scrollToEventKey: 'session-1-1' } } },
  ]),
  drawn('the log of one session', log(['session-1', 'session-2'], { 'session-1': lines(0, 30), 'session-2': lines(0, 5, 500) }), [
    wait(100), { choose: ['activity-filter', 'session-2'] }, wait(100), { choose: ['activity-filter', ''] }, wait(100),
  ]),
  drawn('a log that has nothing yet', log(['session-1', 'session-2'], {}), [{ choose: ['activity-filter', 'session-1'] }, { set: { session: { sessionEvents: { 'session-1': lines(0, 40) } } } }, wait(100)]),
  drawn('an agent tries again', log(['session-1'], { 'session-1': [{ ts: Date.UTC(2026, 0, 2, 11), type: 'turn_retrying', detail: 'Attempt 2 of 10' }] }), [wait(50)]),
];

export const walks: Walk[] = [...bars, ...choose, ...terminals, ...panels, ...monitors];
