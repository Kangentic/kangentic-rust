import { agentRegistry } from '../../../../../src/main/agent/agent-registry';
import { createRecordAdopter, rejoinRunningRemoteSessions } from '../../../../../src/main/remote/rejoin-sessions';
import { createRemoteLaunchResolver, setRemoteLaunchResolver } from '../../../../../src/main/remote/remote-launch';
import { remoteHostReporter } from '../../../../../src/main/remote/remote-report';
import type { SessionRecord } from '../../../../../src/shared/types';
import { describeError, outcomeOf } from './host-access';

const cliTarget = (hostId: string): string => JSON.stringify({ kind: 'ssh', hostId, home: '/home/dev', shellName: 'zsh', localHome: '/data/mirror', roots: [{ local: '/data/shell', host: '/home/dev/api' }] });
const recordOf = (id: string, more: Partial<SessionRecord> = {}): SessionRecord => ({
  id, task_id: `task-${id}`, session_type: 'fake_agent', isolated_swimlane_id: null, start_head_sha: null, agent_session_id: `agent-${id}`, command: 'claude', cwd: '/data/shell/.kangentic/worktrees/1', permission_mode: 'default', prompt: null,
  status: 'running', exit_code: null, started_at: '2026-01-01T00:00:00.000Z', suspended_at: null, exited_at: null, suspended_by: null, launch_failed_at: null, agent_never_ran_at: null, conversation_missing_at: null, prompt_owed_swimlane_id: null,
  owed_messages: null, queued_at: null, start_blocked_reason: null, total_cost_usd: null, total_input_tokens: null, total_output_tokens: null, model_id: null, model_display_name: null, used_percentage: null, applied_model: null, applied_effort: null,
  total_duration_ms: null, tool_call_count: null, lines_added: null, lines_removed: null, files_changed: null, tool_breakdown: null, compaction_count: 0, last_pty_cols: null, last_pty_rows: null, result_tokens_read_at: null, transcript_path: null,
  cli_target: cliTarget('host-a'), account_id: null, ...more,
} as SessionRecord);

/** `hosts` says what each host lists: a session's id with whether it lives, or what the ask fails with. */
async function runRejoin(records: SessionRecord[], hosts: Record<string, Record<string, boolean> | string>, adopts: Record<string, string>): Promise<unknown> {
  const asked: unknown[] = [];
  const { report } = remoteHostReporter;
  remoteHostReporter.report = ((error: unknown, options: unknown) => { asked.push({ report: [describeError(error), options] }); return false; }) as never;
  try {
    const outcomes = await rejoinRunningRemoteSessions(records, {
      snapshot: async (hostId) => {
        asked.push(['snapshot', hostId]);
        const listed = hosts[hostId];
        if (typeof listed === 'string') throw new Error(listed);
        return { sessions: Object.entries(listed).map(([sessionId, alive]) => ({ sessionId, alive })) as never };
      },
      adopt: async ({ id }) => {
        asked.push(['adopt', id]);
        if (adopts[id] === 'lost') return null;
        if (adopts[id]) throw new Error(adopts[id]);
        return { id } as never;
      },
      log: (line) => { asked.push({ log: line }); },
    });
    return { outcomes: [...outcomes], asked };
  } finally {
    remoteHostReporter.report = report;
  }
}

interface AdoptSetting { exit?: unknown[]; noResolver?: boolean; noCli?: boolean; fails?: string; removed?: boolean }
/** The input's parts are sorted by name, since their order says nothing. */
async function runAdopt(projectPath: string, record: SessionRecord, setting: AdoptSetting): Promise<unknown> {
  const { getBySessionType } = agentRegistry;
  const taken: unknown[] = [];
  agentRegistry.getBySessionType = ((type: string) => (type !== 'fake_agent' ? undefined : {
    name: 'fake', displayName: 'Fake agent', remoteCliName: setting.noCli ? undefined : 'fake', ...(setting.exit ? { getExitSequence: () => setting.exit } : {}),
  })) as never;
  const unasked = async (): Promise<never> => { throw new Error('nothing asks this'); };
  setRemoteLaunchResolver(setting.noResolver ? null : createRemoteLaunchResolver({
    remoteOfProjectPath: (path) => (path.endsWith('shell') ? { hostId: 'host-a', path: '/home/dev/api' } : null),
    hostInfo: async () => ({ home: '/home/dev', shellPath: '/usr/bin/fish', shellName: 'fish' }),
    readFile: unasked, jsonPatch: unasked, writeFiles: unasked, removeFiles: unasked, pathPresence: unasked, runCommand: unasked,
    homeMirror: () => '/data/mirror', probeAgent: async () => ({ status: 'found', version: null, detail: null }), hostName: () => 'Lab box', isHostRemoved: () => setting.removed ?? false, isHostUpdating: () => false,
  }));
  const sessionManager = { adoptRemoteSession: async ({ agentParser, ...input }: Record<string, unknown>) => {
    const parts = Object.entries({ ...input, parserOf: (agentParser as { name: string }).name });
    taken.push(Object.fromEntries(parts.filter(([, value]) => value !== undefined).sort(([left], [right]) => (left < right ? -1 : 1))));
    if (setting.fails) throw new Error(setting.fails);
    return null;
  } };
  try {
    return { outcome: await outcomeOf(createRecordAdopter({ sessionManager: sessionManager as never, projectId: 'project-1', projectPath })(record)), taken };
  } finally {
    agentRegistry.getBySessionType = getBySessionType;
    setRemoteLaunchResolver(null);
  }
}

const TOOLS = JSON.stringify([{ toolName: 'Bash', callCount: 12, totalDurationMs: 900, interruptedCount: 1 }]);
const adoptions = (project: string, cwd: string): Array<[string, SessionRecord, AdoptSetting]> => {
  const of = (more: Partial<SessionRecord> = {}): SessionRecord => recordOf('record-1', { cwd, cli_target: null, ...more });
  return [
    [project, of(), {}],
    [project, of({ last_pty_cols: 140, last_pty_rows: 40, tool_breakdown: TOOLS, compaction_count: 2, isolated_swimlane_id: 'lane-1', permission_mode: null, agent_session_id: null }), { exit: ['\x1b', { delayMs: 200 }, '/exit\r'] }],
    [project, of({ tool_breakdown: 'not json', permission_mode: 'someday', model_id: 'model-2', model_display_name: 'Model 2', used_percentage: 9.2 }), { exit: [] }],
    [project, of({ tool_breakdown: '{}', model_id: 'model-2', used_percentage: 0 }), {}],
    [project, of({ model_id: 'model-2', model_display_name: '', used_percentage: -1 }), {}],
    [project, of({ model_id: '', model_display_name: 'Model 2' }), {}],
    [project, of({ session_type: 'an_agent_from_the_future' }), {}],
    [project, of(), { noResolver: true }],
    [`${project}2`, of(), {}],
    [project, of(), { noCli: true }],
    [project, of(), { removed: true }],
    [project, of({ cwd: `${project}-copy` }), {}],
    [project, of(), { fails: 'the link dropped' }],
    [project, of({ command: 'claude -- "see a1b2c3d4"', prompt: 'Look at e5f6a7b8 too.' }), {}],
    [project, of({ command: '', prompt: 'Look at e5f6a7b8.' }), {}],
    [project, of({ command: '', prompt: '' }), {}],
  ];
};

export const rejoin = {
  'rejoin-sessions': {
    call: runRejoin,
    inputs: [
      [[recordOf('a')], { 'host-a': { a: true } }, {}],
      [[recordOf('dead'), recordOf('unknown'), recordOf('lost')], { 'host-a': { dead: false, lost: true } }, { lost: 'lost' }],
      [[recordOf('session-number-1'), recordOf('b')], { 'host-a': 'the host is not connected' }, {}],
      [[recordOf('session-number-1'), recordOf('b')], { 'host-a': { 'session-number-1': true, b: true } }, { 'session-number-1': 'the link dropped' }],
      [[recordOf('a'), recordOf('b', { cli_target: cliTarget('host-b-is-down') }), recordOf('c')], { 'host-a': { a: true, c: true }, 'host-b-is-down': 'unreachable' }, {}],
      [[recordOf('here', { cli_target: null }), recordOf('wsl', { cli_target: '{"kind":"wsl","distro":"Ubuntu"}' }), recordOf('odd', { cli_target: 'not json' }), recordOf('nameless', { cli_target: cliTarget('') })], {}, {}],
      [[], {}, {}],
    ],
  },
};

/** Recorded in `newer/`, because 0.74.0 does not tell what an agent was opened with. */
export const adopters = {
  'record-adopter-linux': { call: runAdopt, inputs: adoptions('/data/shell', '/data/shell/.kangentic/worktrees/1'), platform: 'linux' },
  'record-adopter-win32': { call: runAdopt, inputs: adoptions('C:\\data\\shell', 'C:\\data\\shell\\.kangentic\\worktrees\\1'), platform: 'win32' },
};