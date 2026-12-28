// A phone starts, resumes and stops a Command Terminal, and lists the conversations it can resume.
import type { CommandTerminalHistoryEntry } from '../../../../../../src/shared/types';
import type { World } from './app';
import { runPhone, type Step } from './phone';
import { project, terminal } from './rows';

const VERB = 'command-terminal';
const world = (more: World = {}): World => ({ projects: [project('p1'), project('p2')], ...more });
const asks = (action: string, more: object = {}): Step => ['asks', VERB, { action, ...more }];
const starts = (projectId = 'p1', more: object = {}): Step => asks('start', { projectId, ...more });
const resumes = (agentSessionId = 'talk-1', projectId = 'p1'): Step => asks('resume', { projectId, agentSessionId });
const lists = (projectId = 'p1'): Step => asks('list-earlier', { projectId });
const stops = (sessionId: string): Step => asks('stop', { sessionId });
const began = (slot: string, label: string | null = null): Step => ['gives', { session: terminal('terminal-number-9', slot, { commandTerminalLabel: label }), slot, branch: 'main' }];
const talk = (number: number, more: Partial<CommandTerminalHistoryEntry> = {}): CommandTerminalHistoryEntry =>
  ({ agentSessionId: `talk-${number}`, label: null, firstPrompt: null, agentName: 'claude', endedAt: '2026-01-02T03:04:05.678Z', ...more });

/** What the original refuses a start with. */
const REFUSALS: Array<[string, string]> = [
  ['unknown-project', 'Cannot spawn transient session: project not found'],
  ['command-terminal-limit', 'This project already has 4 Command Terminals running.'],
  ['spawn-failed', 'The shell did not start.'],
  ['conversation-gone', 'That conversation can no longer be resumed.'],
  ['conversation-open', 'That conversation is already open in another terminal.'],
];

const cases: Array<[World, string[], Step[]]> = [
  // Started, with the name of its slot or its own.
  [world(), [VERB], [starts(), began('slot-3'), starts('p2'), began('slot-1', 'Fix the login'), starts('p1', { branch: 'other', model: 'm', effort: 'e', slot: 'slot-2' }), began('slot-2', ''), resumes(), began('slot-2', 'Fix the login')]],
  // Two at once.
  [world(), [VERB], [starts(), resumes(), began('slot-1'), began('slot-2')]],
  // A slot without a number.
  ...['slot-x', 'slot-0', 'slot-', ''].map((slot): [World, string[], Step[]] => [world(), [VERB], [starts(), began(slot)]]),
  // Refused.
  [world(), [VERB], REFUSALS.flatMap((refused): Step[] => [starts(), ['gives', { refused }], resumes(), ['gives', { refused }]])],
  [world(), [VERB], [starts(), ['gives', { missing: 'Claude Code' }], resumes(), ['gives', { missing: 'Codex CLI' }]]],
  [world(), [VERB], [starts(), ['fails', 'other', 'EACCES: permission denied, mkdir'], resumes(), ['fails', 'other', 'it broke']]],
  [world(), [VERB], [starts('a project nobody knows'), resumes('talk-1', 'p9'), lists('p9')]],
  // Listed.
  [world({ earlier: { p1: [talk(3, { label: 'Fix the login', firstPrompt: 'please fix' }), talk(2, { firstPrompt: 'how are you' }), talk(1), talk(0, { label: '', firstPrompt: '' })] } }), [VERB], [lists(), lists('p2')]],
  [world(), [VERB], [lists()]],
  [world({ earlier: { p1: 'gone' } }), [VERB], [lists()]],
  [world({ earlier: { p1: Array.from({ length: 502 }, (_, number) => talk(number)) } }), [VERB], [lists()]],
  // Stopped.
  [world({ ends: { t1: 'ended', s1: 'not-command-terminal' } }), [VERB], [stops('t1'), stops('s1'), stops('a session that is over')]],
  // Bad, and not allowed.
  ...[{}, { action: 'start' }, { action: 'resume', projectId: 'p1' }, { action: 'resume', projectId: 'p1', agentSessionId: '' }, { action: 'list-earlier' }, { action: 'stop' }, { action: 'dance' }]
    .map((payload): [World, string[], Step[]] => [world(), [VERB], [['asks', VERB, payload]]]),
  [world(), ['read-board'], [starts()]],
];

export default {
  'command-terminal': { call: runPhone, inputs: cases },
};
