// Command Terminals: how one starts, resumes, moves to another account and comes back after a restart.
import type { Session, StoredCliTarget } from '../../../../../../src/shared/types';
import { session } from '../../../task-lifecycle/fixtures/record/small';
import { scenarios, type Call } from '../../../../automations/fixtures/record/steps';
import { row } from '../../../../db/repositories/fixtures/record/harness';
import { app, type AgentFacts, type TerminalWorld } from './terminal-app';

const throws = (message: string) => ({ $throws: message });
const after = (milliseconds: number, value: unknown = null) => ({ $after: milliseconds, $value: value });
const each = (...answers: unknown[]) => ({ $each: answers });
const by = (answers: Record<string, unknown>) => ({ $by: answers });
const agents = (claude: AgentFacts, more: Record<string, AgentFacts> = {}) => by({ claude, ...more });
const now = (name: string, answer: unknown): Call => ['now', name, answer];

const ONE = 'aaaaaaaa-0000-4000-8000-000000000001';
const TWO = 'bbbbbbbb-0000-4000-8000-000000000002';
const THREE = 'cccccccc-0000-4000-8000-000000000003';
/** What the original calls its first terminal. The database takes seven ids and its tag the eighth. */
const FIRST = '00000000-0000-4000-8000-000000000009';
const HOST: StoredCliTarget = { kind: 'ssh', hostId: 'host', home: '/home/dev', shellName: 'bash', localHome: '', roots: [], linuxCliPath: 'claude' };
const REMOTE = { hostId: 'host', cwd: '/home/dev/app', shellName: 'bash' };
const WSL = { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', linuxCliPath: '/usr/bin/claude' };
const alive = () => ({ sessionId: FIRST, taskId: '00000000-0000-4000-8000-000000000008', projectId: 'p', pid: 5, alive: true, exitCode: null, wirePtyId: 1, inAltScreen: true });
const BASE = { 'agent-name': 'claude', available: true, agents: agents({}) };

const stored = (agentSessionId: string, changes: Record<string, unknown> = {}) => row('command_terminal_history', {
  agent_session_id: agentSessionId, agent_name: 'claude', cwd: '/p', started_at: '2026-12-01T00:00:00.000Z', touched_at: '2026-12-01T00:00:01.000Z', ended_at: '2026-12-01T00:00:02.000Z',
  updated_at: '2026-12-01T00:00:03.000Z', ...changes,
});
const open = (agentSessionId: string, slot: string | null, changes: Record<string, unknown> = {}) => stored(agentSessionId, { ended_at: null, slot, task_tag: `tag-of-${agentSessionId.slice(0, 4)}`, ...changes });
const terminal = (id: string, changes: Record<string, unknown> = {}) => session(id, { transient: true, commandTerminalSlot: 'slot-1', ...changes } as Partial<Session>);
const used = (id: string, changes: Record<string, unknown> = {}) => terminal(id, { hasUserInput: true, agentSessionId: ONE, ...changes });
const world = (answers: Record<string, unknown> = {}, project: Record<string, unknown> = {}, rows: string[] = []): TerminalWorld => ({
  projects: [{ id: 'p', path: '/p', default_agent: 'claude', ...project }, { id: 'nowhere', path: '/nowhere' }], sql: { p: rows }, answers: { ...BASE, ...answers },
});
const onHost = (answers: Record<string, unknown> = {}, rows: string[] = []) => world(
  { 'find-cli': { target: HOST, remote: REMOTE }, 'resolve-launch': { target: HOST, remote: REMOTE }, ...answers }, { remote: { hostId: 'host', path: '/home/dev/app' } }, rows,
);
const start = (input: Record<string, unknown> = {}, how?: Record<string, unknown>): Call => (how ? ['start', { projectId: 'p', ...input }, how] : ['start', { projectId: 'p', ...input }]);
const restored = { processTag: 'old-tag', grid: { cols: 100, rows: 30 } };

const starts: Array<[TerminalWorld, Call[]]> = [
  [world(), [start({ cols: 80, rows: 24 }), ['live'], ['rows'], ['slot-starting', 'p', 'slot-1']]],
  [world(), [start({ slot: 'slot-3' }), start(), start(), start(), start(), ['live']]],
  [world(), [start({ projectId: 'q' }), start({ slot: 'window' }), start({ slot: 'slot-2' }), start({ slot: 'slot-2' })]],
  // Who holds a place, and who does not.
  [world({ sessions: [
    terminal('a'), terminal('b', { commandTerminalSlot: undefined }), terminal('c', { commandTerminalSlot: 'slot-2', status: 'exited' }), terminal('d', { projectId: 'q', commandTerminalSlot: 'slot-3' }),
    session('w', { transient: true, workflowId: 'w' } as Partial<Session>), session('t'),
  ] }), [start(), start(), start(), ['live']]],
  // Side by side: each has a place before the other's start ends.
  [world({ spawn: after(50) }), [['start', { projectId: 'p' }], ['slot-starting', 'p', 'slot-1'], ['start', { projectId: 'p', slot: 'slot-1' }], ['tick', 60], ['live'], ['slot-starting', 'p', 'slot-1']]],
  [world({ tools: 'http://127.0.0.1:1/mcp', config: { agent: { permissionMode: 'plan', cliPaths: { claude: '/opt/claude' } }, mcpServer: { enabled: false }, browserAutomation: { enabled: false } } }, { default_model: 'opus', default_effort: 'high' }), [start()]],
  [world({ agents: agents({}, { codex: { byId: false, creates: true, exitSequence: ['/quit', { delayMs: 5 }], env: { A: 'agent', B: 'agent' } } }), 'fresh-id': { agentSessionId: TWO, sessionIdCreation: 'ok' }, 'agent-name': 'codex', 'resolve-account': { id: 'account', agent: 'codex', kind: 'folder', env: { B: 'account' } } }, { default_agent: 'codex' }), [start(), ['rows'], ['tell-conversation', FIRST, THREE], ['rows']]],
  [world({ agents: agents({ byId: false }) }), [start()]],
  [world({}, { default_agent: '' }), [start()]],
  // What ends a start.
  [world({}, { default_agent: 'gone' }), [start(), ['live'], ['slot-starting', 'p', 'slot-1']]],
  [world({ 'find-cli': { missing: true } }), [start(), ['slot-starting', 'p', 'slot-1']]],
  [world({ 'find-cli': throws('no program') }), [start(), start({ unattended: true })]],
  [world({ shell: throws('no shell') }), [start()]],
  [world({ trust: throws('no trust') }), [start()]],
  [world({ 'pull-files': true, trust: throws('no trust') }), [start()]],
  [world({ 'pull-files': throws('no files') }), [start()]],
  [world({ build: throws('no command') }), [start()]],
  [world({ 'pull-files': true, 'push-files': throws('not pushed') }), [start()]],
  [world({ 'pull-files': true }), [start()]],
  [world({ spawn: throws('no terminal') }), [start(), start({ unattended: true }), start({}, restored), start({}, { ...restored, accountId: 'account' })]],
  [world({ spawn: throws('too long') }), [start()]],
  [world({ spawn: throws('shim') }), [start()]],
  [world({ spawn: { status: 'exited' }, shell: 'zsh' }), [start(), ['live'], ['slot-starting', 'p', 'slot-1']]],
  [world({ spawn: { status: 'queued' } }), [start(), ['live']]],
  // A start of the app's own.
  [world({ 'resolve-account': { id: 'account', agent: 'claude', kind: 'key-file', env: {} } }), [
    start({}, restored), start({}, { ...restored, processTag: null, grid: null, accountId: 'account', prompt: 'Continue.', sessionStartContext: 'You moved.' }),
  ]],
];

const checkouts: Array<[TerminalWorld, Call[]]> = [
  [world({ head: 'trunk\n' }), [start()]],
  [world({ 'board-branch': 'develop' }), [start(), start({ branch: 'feature' })]],
  [world({ fetch: 'trunk' }), [start()]],
  [world({ merge: throws('Not possible to fast-forward') }), [start()]],
  [world({ status: { files: [{ index: '?', working_dir: '?' }] } }), [start()]],
  [world({ status: { files: [{ index: ' ', working_dir: 'M' }] } }), [start(), start({ branch: 'feature' })]],
  [world({ status: { files: [{ index: '?', working_dir: 'M' }] } }), [start()]],
  [world({ status: throws('no status') }), [start()]],
  [world({ 'check-out': throws('pathspec') }), [start({ branch: 'feature' }), start({ branch: 'feature', unattended: true })]],
  // A hook fails after the switch.
  [world({ head: each('main\n', 'trunk\n'), 'check-out': throws('hook failed') }), [start()]],
  [world({ head: throws('no repository') }), [start()]],
  [world({ head: each(throws('busy'), 'main') }), [start()]],
  // Nobody is there.
  [world(), [start({ unattended: true })]],
  [world({ sessions: [session('t')] }), [start({ unattended: true }), start({ unattended: true, branch: 'main' }), start()]],
  [world({ sessions: [session('t', { status: 'queued', cwd: '/p/.' } as Partial<Session>)], head: throws('no repository') }), [start({ unattended: true })]],
  [world({ sessions: [session('t', { status: 'exited' } as Partial<Session>), session('u', { cwd: '/p/.kangentic/worktrees/x' } as Partial<Session>)] }), [start({ unattended: true })]],
  [world({ fetch: after(6001) }), [start({ unattended: true }), ['tick', 6001], ['live']]],
  [world({ fetch: after(6001), head: 'trunk' }), [start({ unattended: true }), ['tick', 6001]]],
  [world({ fetch: after(6001) }), [start(), ['tick', 6001]]],
  [world({ fetch: after(6000) }), [start({ unattended: true }), ['tick', 6000]]],
  [world({ status: after(6001) }), [start({ unattended: true }), ['tick', 6001]]],
  [world({ 'check-out': after(6001) }), [start({ unattended: true }), ['tick', 6001]]],
];

const resume = (agentSessionId: string, input: Record<string, unknown> = {}, how?: Record<string, unknown>) => start({ resumeAgentSessionId: agentSessionId, ...input }, how);
const resumes: Array<[TerminalWorld, Call[]]> = [
  [world({ head: 'topic\n' }, { default_model: 'opus' }, [stored(ONE)]), [resume(ONE), ['rows'], ['live'], resume(ONE)]],
  [world({}, { default_effort: 'low' }, [stored(ONE, { label: 'Named', named_by_user: 1, model: 'sonnet', effort: 'max' })]), [resume(ONE), ['kill', FIRST], ['rows']]],
  [world({}, {}, [stored(ONE, { label: 'Suggested' }), stored(TWO, { named_by_user: 1 })]), [resume(ONE), resume(TWO)]],
  [world({}, {}, [stored(ONE)]), [resume(TWO), resume(ONE, { projectId: 'nowhere' })]],
  [world({ available: false }, {}, [stored(ONE)]), [resume(ONE), ['rows']]],
  [world({}, {}, [stored(ONE, { agent_name: 'gone' })]), [resume(ONE)]],
  [world({ agents: agents({}, { other: { byId: false }, creates: { byId: false, creates: true }, captures: { byId: false, captures: true } }) }, {}, [stored(ONE, { agent_name: 'other' }), stored(TWO, { agent_name: 'creates' }), stored(THREE, { agent_name: 'captures' })]), [resume(ONE), resume(TWO), resume(THREE)]],
  // Two at a time: the second hears that it is open.
  [world({ spawn: after(50) }, {}, [stored(ONE)]), [resume(ONE), resume(ONE), ['list', 'p'], ['tick', 50], ['rows']]],
  [world({ spawn: throws('no terminal') }, {}, [stored(ONE)]), [resume(ONE), ['list', 'p'], resume(ONE), ['rows']]],
  // The place of its CLI.
  [world({}, {}, [stored(ONE, { cli_target: JSON.stringify(HOST) })]), [resume(ONE), ['list', 'p']]],
  [world({ 'find-cli': { target: HOST } }, {}, [stored(ONE, { cli_target: JSON.stringify(HOST) }), stored(TWO)]), [resume(ONE), resume(TWO)]],
  // Its agent moved it to the background.
  [world({ agents: agents({ background: true, stops: true, resumes: true }), 'background-of': 'short', resumable: TWO, 'stop-background': true }, {}, [stored(ONE), stored(TWO)]), [resume(ONE), ['list', 'p'], ['rows']]],
  [world({ agents: agents({ background: true, stops: true, resumes: true }), 'background-of': 'short', resumable: TWO, 'stop-background': true, sessions: [used('s', { agentSessionId: TWO })] }, {}, [stored(ONE), open(TWO, 'slot-1')]), [resume(ONE), ['live']]],
  // It moved to a conversation that another start is bringing back.
  [world({ agents: agents({ background: true, stops: true, resumes: true }), 'background-of': 'short', resumable: TWO, 'stop-background': true, spawn: after(50) }, {}, [stored(ONE), stored(TWO)]), [resume(TWO), resume(ONE), ['list', 'p'], ['tick', 50], ['rows']]],
  // The app's own claim, which the start gives back.
  [world({}, {}, [stored(ONE)]), [resume(ONE, { slot: 'slot-2' }, restored), ['rows']]],
];

const prompt = (input: Record<string, unknown> = {}): Call => start({ boardPromptId: 'prompt', ...input });
const saved = (text: unknown, answers: Record<string, unknown> = {}, project: Record<string, unknown> = {}) => world({ 'saved-prompt': text, ...answers }, project);
const prompts: Array<[TerminalWorld, Call[]]> = [
  [saved('Look at the build'), [prompt(), ['live']]],
  [saved('Look at {{title}} in {{project_name}} on {{branch}}, {{task_xml}}'), [prompt()]],
  [saved(throws('That prompt is gone.')), [prompt(), ['slot-starting', 'p', 'slot-1']]],
  [saved('say "it"'), [prompt()]],
  [saved('one\ntwo'), [prompt()]],
  [saved('-dash'), [prompt()]],
  [saved('-dash', { agents: agents({ typed: false }) }), [prompt(), ['live']]],
  [saved('-dash', { agents: agents({ typed: true }) }), [prompt(), ['live']]],
  [saved('-dash', { deliver: true }), [prompt()]],
  [saved('-dash', { deliver: after(50) }), [prompt(), ['slot-starting', 'p', 'slot-1'], ['live'], ['tick', 50]]],
  [saved('-dash', { deliver: after(50) }), [prompt(), ['kill', FIRST], start(), ['slot-starting', 'p', 'slot-1'], ['tick', 50], ['live']]],
  [saved('-dash', { spawn: { status: 'queued' }, 'queued-started': true }), [prompt()]],
  [saved('-dash', { spawn: { status: 'queued' }, 'queued-started': false }), [prompt()]],
  [saved('/review'), [prompt()]],
  [saved('Look', { agents: agents({ freshDelivery: 'typed' }) }), [prompt()]],
  [saved('Look', { agents: agents({ byId: false }) }), [prompt()]],
  [saved('x'.repeat(40_000)), [prompt()]],
  [saved('x'.repeat(40_000), { agents: agents({ typed: true }) }), [prompt()]],
  [saved('x'.repeat(40_000), { agents: agents({ typed: true }), build: each(null, throws('no command')) }), [prompt(), ['live']]],
  // A resume has no prompt of the board's.
  [{ ...saved('Look'), sql: { p: [stored(ONE)] } }, [prompt({ resumeAgentSessionId: ONE })]],
];

const hosts: Array<[TerminalWorld, Call[]]> = [
  [onHost(), [start({ cols: 80, rows: 24 }), ['remotes'], ['live'], start({ slot: 'slot-1' })]],
  [onHost({ agents: agents({ remoteCliName: 'claude', byId: true }), 'fresh-id': { agentSessionId: TWO, sessionIdCreation: 'no_id' } }), [start(), ['remotes'], ['rows']]],
  [onHost({ spawn: throws('no link') }), [start(), ['remotes']]],
  [onHost({ spawn: throws('no link'), snapshot: [alive()] }), [start(), ['remotes'], start()]],
  [onHost({ spawn: throws('no link'), 'host-state': 'reconnecting' }), [start(), ['remotes']]],
  [onHost({ spawn: { status: 'exited' } }), [start(), ['remotes']]],
  // A terminal that cannot be written down is not started, and its command is let go.
  [onHost(), [['sql', 'p', "CREATE TRIGGER refused BEFORE INSERT ON remote_command_terminals BEGIN SELECT RAISE(ABORT, 'refused'); END"], start(), ['live'], ['slot-starting', 'p', 'slot-1']]],
  // A host that says no is no failure to report. One without the agent is.
  ...['old program', 'no agent there'].flatMap((why) => ['find-cli', 'pull-files'].map((name): [TerminalWorld, Call[]] => [onHost({ [name]: throws(why) }), [start()]])),
  [onHost({ 'saved-prompt': 'say "it"\nand more' }), [prompt()]],
  [world({ 'find-cli': { target: HOST, version: '2.1.0' } }), [start()]],
  // What waits for a host's terminals.
  [onHost({ sessions: [] }), [['wait', 'p']]],
  [onHost({ snapshot: [alive()], adopt: terminal(FIRST, { agentSessionId: ONE }) }), [
    start(), now('sessions', []), ['start-restore', 'p'], ['wait', 'p'], ['live'], ['remotes'],
  ]],
  [onHost({ 'host-state': 'connecting', snapshot: [] }), [
    start(), now('sessions', []), ['start-restore', 'p'], ['wait', 'p'], ['link', 'other', 'connected'], now('host-state', 'connected'), ['link', 'host', 'connected'], ['remotes'],
  ]],
  [onHost({ 'host-state': 'connecting' }), [start(), now('sessions', []), ['start-restore', 'p'], ['wait', 'p'], ['link', 'host', 'connecting'], ['link', 'host', 'reconnecting'], ['link', 'host', 'connected']]],
  [onHost({ 'host-state': 'unreachable' }), [start(), now('sessions', []), ['start-restore', 'p'], ['wait', 'p']]],
  ...['stopped', 'reconnecting'].map((state): [TerminalWorld, Call[]] => [onHost({ 'host-state': state }), [start(), now('sessions', []), ['start-restore', 'p'], ['wait', 'p'], now('host-state', 'connected'), ['link', 'host', 'connected'], ['remotes']]]),
  [onHost({ 'host-state': 'connecting' }), [start(), now('sessions', []), ['start-restore', 'p'], ['wait', 'p'], ['link', 'host', 'stopped'], ['tick', 10_000]]],
  [onHost({ snapshot: throws('no answer') }), [start(), now('sessions', []), ['start-restore', 'p'], ['wait', 'p'], ['remotes']]],
  [onHost(), [start(), now('sessions', []), ['sql', 'p', 'DROP TABLE remote_command_terminals'], ['start-restore', 'p'], ['wait', 'p']]],
  [onHost({ 'host-state': 'connecting' }), [start(), now('sessions', []), ['start-restore', 'p'], ['wait', 'p'], ['tick', 10_000], now('host-state', 'connected'), ['link', 'host', 'connected']]],
  [onHost({ 'host-state': 'connecting' }), [start(), ['start-restore', 'p'], ['wait', 'p']]],
  [onHost({ 'host-state': 'connecting' }), [['skip-restore', 'p'], ['wait', 'p']]],
];

const change = (input: Record<string, unknown> = {}): Call => ['inject', { sessionId: 's', agent: 'claude', ...input }];
const messages: Array<[TerminalWorld, Call[]]> = [
  [world({}, {}, [stored(ONE), stored(TWO, { touched_at: null })]), [['list', 'p'], ['list', 'q'], ['list', null], ['list', 'nowhere']]],
  [world({}, {}, [stored(ONE)]), [['rename-row', 'p', ONE, ' A  name '], ['rename-row', 'p', ONE, null], ['rename-row', 'p', TWO, 'x'], ['rename-row', 'q', ONE, 'x'], ['rename-row', 1, ONE, 'x'], ['rename-row', 'p', 1, 'x'], ['rename-row', 'p', ONE, 1], ['rows']]],
  [world({}, {}, [stored(ONE)]), [['remove-row', 'q', ONE], ['remove-row', null, ONE], ['remove-row', 'p', null], ['remove-row', 'p', TWO], ['remove-row', 'p', ONE], ['rows']]],
  [world({ search: { indexingOff: false, hits: [] } }), [['search-rows', 'p', 'word'], ['search-rows', 'q', 'word'], ['search-rows', 1, 'word'], ['search-rows', 'p', null]]],
  [world(), [['wait', 'q'], ['wait', null], ['wait', 'p']]],
  [world(), [['spawn', { projectId: 'p', cols: 80, rows: 24 }], ['set-branch', FIRST, 'topic'], ['rename-terminal', FIRST, 'A name'], ['rename-terminal', FIRST, null], ['rename-terminal', 1, 'x'], ['rename-terminal', FIRST, 1]]],
  [world({ rename: false }), [['rename-terminal', 'gone', 'x']]],
  [world({ 'send-prompt': { outcome: 'sent' } }), [['send-prompt', 's', 'prompt'], ['send-prompt', null, null]]],
  [world({ sessions: [used('s')] }, {}, [open(ONE, 'slot-1')]), [['kill', 's'], ['rows'], ['kill', 's'], ['kill', 'gone', { respawn: true }]]],
  // The slot starts again: its browser stays until nothing is in it.
  [world({ sessions: [used('s')] }, {}, [open(ONE, 'slot-1')]), [['kill', 's', { respawn: true }], start({ slot: 'slot-1' }), ['kill', FIRST, { respawn: false }]]],
  [world({ sessions: [session('t')], end: 'not-command-terminal' }), [['kill', 't'], ['kill', 't', { respawn: true }]]],
  // Its settings.
  [world({ sessions: [used('s')], agents: agents({ injects: true }), injection: ['/model opus', '/effort high'] }, {}, [open(ONE, 'slot-1')]), [
    change({ model: 'opus', effort: 'high' }), change({ model: 'opus', currentModel: 'opus' }), change({ model: null, currentModel: 'opus', currentEffort: 'low' }), change({ effort: 'low', currentModel: 'sonnet' }), change(), ['rows'],
  ]],
  [world({ sessions: [used('s')], agents: agents({ injects: true }) }), [change({ model: 'opus' })]],
  [world({ sessions: [used('s')] }), [change({ model: 'opus' })]],
  [world({ sessions: [session('s', { transient: true, workflowId: 'w' } as Partial<Session>)], agents: agents({ injects: true }), injection: ['/model opus'] }), [change({ model: 'opus' })]],
  [world({ 'agent-name': null }), [change({ agent: 'gone' }), change({ agent: 'claude' })]],
  [world({ 'agent-name': 'lost' }), [change()]],
];

const moving = (answers: Record<string, unknown> = {}, rows: string[] = [open(ONE, 'slot-1', { label: 'Named', named_by_user: 1, model: 'opus' })]) => world(
  { sessions: [used('s', { taskId: 'tag', accountId: 'old' })], 'resolve-account': { id: 'new', agent: 'claude', kind: 'folder', env: { A: '1' } }, ...answers }, {}, rows,
);
const restarts: Array<[TerminalWorld, Call[]]> = [
  [world({ sessions: [used('s'), terminal('unused', { hasUserInput: false }), terminal('no-id', { hasUserInput: true }), used('no-slot', { commandTerminalSlot: undefined }), used('no-row', { agentSessionId: TWO }), used('ended', { status: 'exited' }), session('t')] }, {}, [open(ONE, 'slot-1')]),
    ['s', 'unused', 'no-id', 'no-slot', 'no-row', 'ended', 't', 'gone'].map((one): Call => ['restartability', one])],
  [world({ sessions: [used('s'), terminal('unused', { hasUserInput: false }), terminal('no-id', { hasUserInput: true }), used('no-slot', { commandTerminalSlot: undefined }), used('no-row', { agentSessionId: TWO }), session('t')] }, {}, [open(ONE, 'slot-1')]),
    ['unused', 'no-id', 'no-slot', 'no-row', 't', 'gone'].map((one): Call => ['restart-on', one, 'new', null, null])],
  [world({ sessions: [used('s')], agents: agents({ byId: false }) }, {}, [open(ONE, 'slot-1')]), [['restartability', 's'], ['restart-on', 's', 'new', null, null]]],
  [world({ sessions: [used('s')], 'agent-name': null }, {}, [open(ONE, 'slot-1')]), [['restartability', 's'], ['restart-on', 's', 'new', null, null]]],
  [moving({ 'still-safe': false }), [['restart-on', 's', 'new', null, null], ['live']]],
  [moving({ 'desktop-grid': { cols: 90, rows: 20 }, grid: { cols: 10, rows: 5 } }), [['restart-on', 's', 'new', 'Continue.', 'You moved.'], ['live'], ['rows']]],
  [moving({ grid: { cols: 10, rows: 5 } }), [['restart-on', 's', 'other', null, null], ['live']]],
  [moving({ 'resolve-account': null }), [['restart-on', 's', 'new', null, null]]],
  [moving({ spawn: throws('no terminal') }), [['restart-on', 's', 'new', null, null], ['rows'], ['slot-starting', 'p', 'slot-1'], ['list', 'p']]],
  [moving({ available: false }), [['restart-on', 's', 'new', null, null], ['slot-starting', 'p', 'slot-1']]],
  // The slot is held while the old agent goes.
  [moving({ 'await-exit': after(100) }), [['restart-on', 's', 'new', null, null], ['slot-starting', 'p', 'slot-1'], start({ slot: 'slot-1' }), ['list', 'p'], ['tick', 100], ['live']]],
  // Stop while it moves.
  [moving({ 'await-exit': after(100) }), [['restart-on', 's', 'new', null, null], ['kill', 's'], ['tick', 100], ['live'], ['slot-starting', 'p', 'slot-1'], ['list', 'p']]],
  [moving({ 'await-exit': after(100) }), [['restart-on', 's', 'new', null, null], ['kill', 's', { respawn: true }], ['tick', 100], ['live']]],
  [moving({ spawn: after(100) }), [['restart-on', 's', 'new', null, null], ['kill', 's'], ['tick', 100], ['live']]],
  // Another terminal has the same conversation open, so it cannot be claimed for this one.
  [moving({ sessions: [used('s', { taskId: 'tag', accountId: 'old' }), used('u', { commandTerminalSlot: 'slot-2' })] }), [['restart-on', 's', 'new', null, null], ['slot-starting', 'p', 'slot-1'], ['live']]],
  // For a host's new program.
  [moving(), [['end-for-restart', 's'], ['live'], ['slot-starting', 'p', 'slot-1'], ['start-again', {}], ['live'], ['start-again', {}], ['give-up'], ['live']]],
  [moving(), [['end-for-restart', 's'], ['give-up'], ['slot-starting', 'p', 'slot-1'], ['start-again', {}], ['list', 'p'], ['live']]],
  [moving({ 'await-exit': after(100) }), [['end-for-restart', 's'], ['start-again', {}], ['give-up'], ['tick', 100], ['live']]],
  [moving(), [['end-for-restart', 's'], ['start-again', { accountId: 'new', prompt: 'Go on', sessionStartContext: 'You moved.' }], ['live'], ['rows']]],
  // On a host.
  [onHost({ sessions: [used('s')], 'resolve-account': null }, [open(ONE, 'slot-1')]), [['restart-on', 's', 'new', null, null], ['live'], ['remotes']]],
  // The slot cannot be taken back: three others and a start hold every place.
  [moving({ sessions: [used('s'), terminal('x', { commandTerminalSlot: 'slot-1' }), terminal('y', { commandTerminalSlot: 'slot-2' })] }), [['restart-on', 's', 'new', null, null], ['list', 'p'], ['live']]],
];

const LAST = 'dddddddd-0000-4000-8000-000000000004';
const OLDEST = 'eeeeeeee-0000-4000-8000-000000000005';
const four = [open(ONE, 'slot-3', { updated_at: '2026-12-05T00:00:00.000Z' }), open(TWO, null, { updated_at: '2026-12-04T00:00:00.000Z', last_pty_cols: 100, last_pty_rows: 40 }), open(THREE, 'slot-1', { updated_at: '2026-12-03T00:00:00.000Z' }), open(LAST, 'slot-3', { updated_at: '2026-12-02T00:00:00.000Z', task_tag: 'tag-of-aaaa' })];
const lostWorld = (answers: Record<string, unknown> = {}, rows: string[] = [open(ONE, 'slot-1')]) => world({ sessions: [used('s', { taskId: 'tag' })], ...answers }, {}, rows);
const restoring: Array<[TerminalWorld, Call[]]> = [
  [world({}, {}, four), [['claim', 'p'], ['claim', 'p'], ['list', 'p'], ['start-restore', 'p'], ['live'], ['start-restore', 'p'], ['wait', 'p'], ['rows']]],
  [world({}, {}, [...four, open(OLDEST, 'slot-2', { updated_at: '2026-12-01T00:00:00.000Z' })]), [['list', 'p'], ['start-restore', 'p'], ['live'], ['rows']]],
  // One whose model and effort were picked goes on with them, not with those of the project.
  [world({}, { default_model: 'opus', default_effort: 'low' }, [open(ONE, 'slot-1', { model: 'sonnet', effort: 'max' })]), [['claim', 'p'], ['start-restore', 'p'], ['live'], ['rows']]],
  [world({ config: { agent: { autoResumeSessionsOnRestart: false } } }, {}, four), [['wait', 'p'], ['start-restore', 'p'], ['live']]],
  [world({ paths: ['/other'] }, {}, four), [['claim', 'p'], ['wait', 'p'], ['start-restore', 'p'], ['live']]],
  [world({}, {}, [stored(ONE)]), [['wait', 'p'], ['start-restore', 'p'], ['live']]],
  [world(), [['claim', 'q'], ['claim', 'broken'], ['wait', 'p'], ['start-restore', 'broken']]],
  [{ ...world(), sql: {} }, [['claim', 'nowhere'], ['start-restore', 'nowhere']]],
  [world({}, {}, four), [['claim', 'p'], ['skip-restore', 'p'], ['wait', 'p'], ['start-restore', 'p'], ['live']]],
  [world({}, {}, four), [['claim', 'p'], ['wait', 'p'], ['forget', 'p'], ['claim', 'p'], ['start-restore', 'p'], ['live']]],
  [world({}, {}, four), [['wait', 'p'], ['tick', 9999], ['tick', 1], ['start-restore', 'p'], ['wait', 'p']]],
  [world({ spawn: after(100) }, {}, [open(ONE, 'slot-1')]), [['start-restore', 'p'], ['wait', 'p'], ['list', 'p'], ['tick', 100], ['live']]],
  [world({ spawn: after(100) }, {}, [open(ONE, 'slot-1')]), [['start-restore', 'p'], ['forget', 'p'], ['wait', 'p'], ['tick', 100], ['live']]],
  // Too many agents run already.
  [world({ spawn: { status: 'queued' } }, {}, [open(ONE, 'slot-1')]), [['start-restore', 'p'], ['live'], ['rows'], ['slot-starting', 'p', 'slot-1']]],
  // The app quits between two of them.
  [world({ spawn: after(100) }, {}, [open(ONE, 'slot-1'), open(TWO, 'slot-2')]), [['start-restore', 'p'], now('shutting-down', true), ['tick', 100], ['live'], ['rows']]],
  // Only a part of its size is known.
  [world({}, {}, [open(ONE, 'slot-1', { last_pty_cols: 100 }), open(TWO, 'slot-2', { last_pty_rows: 40 })]), [['claim', 'p'], ['start-restore', 'p'], ['live']]],
  // What does not come back.
  // The folder of the project went away while the terminal host was lost.
  [lostWorld({ paths: ['/other'] }), [['lose', 's'], ['restore-lost', 'p'], ['live'], ['rows'], ['list', 'p']]],
  // A second app that is told to leave the terminals, after this one began to bring them back.
  [world({ spawn: after(100) }, {}, [open(ONE, 'slot-1')]), [['start-restore', 'p'], ['skip-restore', 'p'], ['wait', 'p'], ['tick', 100], ['live']]],
  [world({ available: each(false, true) }, {}, [open(ONE, 'slot-1'), open(TWO, 'slot-2')]), [['start-restore', 'p'], ['live'], ['rows'], ['list', 'p']]],
  [world({ spawn: throws('no terminal') }, {}, [open(ONE, 'slot-1')]), [['start-restore', 'p'], ['rows'], ['list', 'p']]],
  [world({ sessions: [terminal('phone')] }, {}, [open(ONE, 'slot-1')]), [['start-restore', 'p'], ['live']]],
  [world({ sessions: ['slot-1', 'slot-2', 'slot-3', 'slot-4'].map((slot) => terminal(slot, { commandTerminalSlot: slot })) }, {}, [open(ONE, 'slot-1')]), [['start-restore', 'p'], ['live'], ['rows']]],
  [world({}, {}, four), [['claim', 'p'], now('shutting-down', true), ['start-restore', 'p'], ['live'], ['rows']]],
  // The host of the terminals went down.
  [lostWorld(), [['lose', 's'], ['wait', 'p'], ['list', 'p'], ['restore-lost', 'p'], ['live'], ['wait', 'p'], ['rows']]],
  [lostWorld({ 'cli-target': WSL, sessions: [used('s', { shell: 'wsl -d Ubuntu', commandTerminalLabel: 'Named' })] }), [['lose', 's']]],
  [lostWorld({ sessions: [used('s', { commandTerminalSlot: undefined }), terminal('unused', { hasUserInput: false }), terminal('no-id', { hasUserInput: true }), session('t', { hasUserInput: true, agentSessionId: TWO } as Partial<Session>)] }), [['lose', 's'], ['lose', 'unused'], ['lose', 'no-id'], ['lose', 't'], ['restore-lost', 'p']]],
  [lostWorld({ config: { agent: { autoResumeSessionsOnRestart: false } } }), [['lose', 's'], ['restore-lost', 'p'], ['wait', 'p']]],
  [lostWorld({ available: false }), [['lose', 's'], ['restore-lost', 'p'], ['rows'], ['tick', 60_000]]],
  [lostWorld({ available: false, agents: agents({ background: true, stops: true }), 'background-of': 'short', 'stop-background': true, 'home-account': 'home' }), [['lose', 's'], ['restore-lost', 'p']]],
  [lostWorld({}, []), [['lose', 's'], ['restore-lost', 'p'], ['live']]],
  [lostWorld({ available: false, reap: 'failed' }), [['lose', 's'], ['restore-lost', 'p'], ...Array.from({ length: 12 }, (): Call => ['tick', 5000])]],
  [lostWorld({ available: false, reap: each(throws('no reap'), null) }), [['lose', 's'], ['restore-lost', 'p'], ...Array.from({ length: 12 }, (): Call => ['tick', 5000])]],
  [lostWorld({ available: false, reap: 'failed', 'tag-live': true }), [['lose', 's'], ['restore-lost', 'p'], ...Array.from({ length: 12 }, (): Call => ['tick', 5000])]],
  [lostWorld({ available: false, reap: 'failed' }), [['lose', 's'], ['restore-lost', 'p'], now('shutting-down', true), ...Array.from({ length: 12 }, (): Call => ['tick', 5000])]],
  [lostWorld({ available: false, reap: 'failed', }), [['lose', 's'], ['restore-lost', 'p'], now('shell', after(100_000)), start({ slot: 'slot-1' }), ...Array.from({ length: 12 }, (): Call => ['tick', 5000]), ['tick', 100_000]]],
  [lostWorld({ available: false }), [['lose', 's'], now('shutting-down', true), ['restore-lost', 'p'], ['rows']]],
  [lostWorld({ sessions: [used('s'), used('u', { commandTerminalSlot: 'slot-2', taskId: 'other' })], available: after(10, false) }), [['lose', 's'], ['lose', 'u'], ['restore-lost', 'p'], ['tick', 10]]],
];

const windows: Array<[TerminalWorld, Call[]]> = [
  // The same folder, written in another case.
  [world({ 'find-cli': { cliPath: 'C:\\claude.exe' }, shell: 'pwsh', head: 'trunk', sessions: [session('t', { cwd: '/P' } as Partial<Session>)] }), [start({ unattended: true })]],
  [{ ...world({ 'find-cli': { cliPath: 'C:\\npm\\claude.cmd' }, shell: 'C:\\Program Files\\Git\\bin\\bash.exe' }), files: { 'C:/npm/claude.cmd': '@echo off' } }, [start()]],
  [{ ...world({ 'find-cli': { cliPath: 'C:\\npm\\claude.cmd' }, shell: 'pwsh', 'saved-prompt': 'one\ntwo' }), files: { 'C:/npm/claude.cmd': '@echo off' } }, [prompt()]],
  [{ ...world({ 'find-cli': { cliPath: 'C:\\npm\\claude.cmd' }, shell: 'pwsh', 'saved-prompt': 'x'.repeat(9000), agents: agents({ typed: true }) }), files: { 'C:/npm/claude.cmd': '@echo off' } }, [prompt()]],
  [world({ 'find-cli': { cliPath: 'C:\\claude.exe' }, shell: 'pwsh', 'saved-prompt': 'say "it"' }), [prompt()]],
  // A shim that cannot be read gets no words on its command line. They are typed.
  [world({ 'find-cli': { cliPath: 'C:\\gone\\claude.cmd' }, shell: 'pwsh', 'saved-prompt': 'one\ntwo', agents: agents({ typed: true }) }), [prompt()]],
  [world({ 'find-cli': { cliPath: 'C:\\claude.exe' }, shell: 'C:\\Program Files\\Git\\bin\\bash.exe', 'saved-prompt': 'say "it"' }), [prompt()]],
  [world({ 'find-cli': { cliPath: 'C:\\claude.exe' }, shell: 'cmd.exe', 'saved-prompt': 'one\ntwo' }), [prompt()]],
  [world({ 'find-cli': { target: WSL }, 'saved-prompt': 'say "it"' }, {}, [stored(ONE, { cli_target: JSON.stringify(WSL) }), stored(TWO)]), [start(), resume(ONE), resume(TWO), prompt()]],
];

const linux = (inputs: Array<[TerminalWorld, Call[]]>) => ({ ...scenarios(app, inputs), platform: 'linux' });

export default {
  'command-terminal-starts': linux(starts),
  'command-terminal-checkouts': linux(checkouts),
  'command-terminal-resumes': linux(resumes),
  'command-terminal-prompts': linux(prompts),
  'command-terminal-hosts': linux(hosts),
  'command-terminal-messages': linux(messages),
  'command-terminal-restarts': linux(restarts),
  'command-terminal-restores': linux(restoring),
  'command-terminal-windows': { ...scenarios(app, windows), platform: 'win32' },
};
