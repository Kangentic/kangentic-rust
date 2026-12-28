// The app's own runs of an agent: finding the Automation agent, naming, condition checks and their record.
import * as fs from 'node:fs';
import { setAccountService } from '../../../../../src/main/accounts/account-service';
import * as agent from '../../../../../src/main/automations/automation-agent';
import { checkAutomationConditions, automationAgentUnavailableReason, warnUnanswered, type ConditionCheckCall } from '../../../../../src/main/automations/condition-check/condition-check';
import type { ConditionPromptInput } from '../../../../../src/main/automations/condition-check/condition-prompt';
import type { AgentAdapter } from '../../../../../src/main/agent/agent-adapter';
import type { AgentCallUsage, AppConfig } from '../../../../../src/shared/types';
import { scenarios, sorted, type Call, type Log, type Methods } from './steps';

interface FakeAgent {
  name: string;
  /** It cannot answer questions. */
  mute?: boolean;
  /** It cannot name things. */
  nameless?: boolean;
  capabilities?: { model?: boolean; effort?: boolean; defaultEffort?: string };
  /** What each look for its CLI finds: a path, null for none, or `fails` or `hangs`. The last one repeats. */
  detect?: Array<string | null>;
  /** What each look for its effort levels finds. The last one repeats. */
  discover?: Array<{ effortLevels?: string[]; effortLevelsByModel?: Record<string, string[]> } | 'fails' | null>;
  accounts?: string;
}

interface World {
  agents?: FakeAgent[];
  automation?: { agent?: string | null; model?: string | null; effort?: string | null } | null;
  cliPaths?: Record<string, string | null>;
  account?: { id: string; env: Record<string, string> } | null;
  /** The database refuses to write a run down. */
  recordFails?: boolean;
}

const baseName = (folder: string) => folder.split(/[\\/]/).pop() ?? '';

/** A list whose last item repeats. */
const nextOf = <Item>(items: Item[]) => (items.length > 1 ? items.shift()! : items[0]);

function app(world: World, log: Log): Methods {
  // The recorder's files in memory have everything but this.
  let folders = 0;
  Object.assign(fs.promises, {
    mkdtemp: async (prefix: string) => {
      const folder = prefix + String(++folders).padStart(6, '0');
      await fs.promises.mkdir(folder);
      return folder;
    },
  });
  const held: Array<{ resolve: (reply: string) => void; reject: (error: Error) => void; onUsage?: (usage: AgentCallUsage) => void }> = [];
  const run = (kind: string, prompt: string, cliPath: string, cwd: string, options: { model?: string | null; effort?: string | null; runDirectory?: string; onUsage?: (usage: AgentCallUsage) => void; accountEnv?: Record<string, string> }) =>
    new Promise<string>((resolve, reject) => {
      const folders = [baseName(cwd).startsWith('kangentic-ask-home'), baseName(options.runDirectory ?? '').startsWith('kangentic-answer-')];
      log([kind, held.length, { prompt, cliPath, folders, model: options.model ?? null, effort: options.effort ?? null, accountEnv: options.accountEnv ?? null }]);
      held.push({ resolve, reject, onUsage: options.onUsage });
    });
  const agents = (world.agents ?? [{ name: 'fake' }]).map((fake) => {
    const detect = [...(fake.detect ?? [`/bin/${fake.name}`])];
    const discover = fake.discover ? [...fake.discover] : null;
    const adapter = {
      name: fake.name,
      displayName: fake.name.toUpperCase(),
      ...(fake.capabilities ? { answerCapabilities: { streaming: false, search: false, model: false, effort: false, ...fake.capabilities } } : {}),
      ...(fake.accounts ? { accounts: { kind: fake.accounts } } : {}),
      detect: async (override: string | null) => {
        log(['detect', fake.name, override]);
        const found = nextOf(detect);
        if (found === 'fails') throw new Error('spawn EACCES');
        if (found === 'hangs') return new Promise(() => undefined);
        return { found: found !== null, path: found, version: null };
      },
      ...(discover ? {
        discoverCapabilities: async (cliPath: string) => {
          log(['discover', fake.name, cliPath]);
          const found = nextOf(discover);
          if (found === 'fails') throw new Error('It does not say.');
          return found ?? undefined;
        },
      } : {}),
      ...(fake.mute ? {} : { answerFromContext: (prompt: string, cliPath: string, cwd: string, model: string | null, options: object) => run('ask', prompt, cliPath, cwd, { ...options, model }) }),
      ...(fake.nameless ? {} : { summarize: (prompt: string, cliPath: string, cwd: string, options: object) => run('name', prompt, cliPath, cwd, options) }),
    } as unknown as AgentAdapter;
    return { name: fake.name, adapter };
  });
  const deps = {
    loadConfig: () => ({ automation: world.automation === undefined ? { agent: 'fake', model: null, effort: null } : world.automation, agent: { cliPaths: world.cliPaths ?? {} } }) as unknown as AppConfig,
    listAgents: async () => agents,
    resolveAccount: async (name: string, cliPath: string) => {
      log(['account', name, cliPath]);
      return world.account ?? null;
    },
  };
  const recordCall = (projectId: string, call: object) => {
    log(['record', projectId, call]);
    if (world.recordFails) throw new Error('database is locked');
  };
  setAccountService({ checkPlanWhenInDoubt: (id: string, cause: string) => log(['check-plan', id, cause]) } as never);
  agent.resetAutomationAgentCacheForTests();
  const signals: Record<string, AbortController> = {};
  const signalOf = (name: string) => (signals[name] ??= new AbortController());
  const facts = (resolved: agent.ResolvedAutomationAgent) => {
    if (!resolved.ok) return resolved;
    const { adapter, ...rest } = resolved;
    return { ...rest, display: adapter.displayName };
  };
  const CALL: ConditionCheckCall = { projectId: 'project', taskId: 'task', swimlaneId: 'column', job: 'condition_check' };
  return {
    resolve: async (job: agent.AutomationAgentJob) => facts(await agent.resolveAutomationAgent(deps, job)),
    unavailable: () => automationAgentUnavailableReason(deps),
    name: async (prompt: string, call: agent.NamingCall) => {
      const resolved = await agent.resolveAutomationAgent(deps, 'drafting');
      if (!resolved.ok) throw new Error(resolved.reason);
      return agent.runNamingCall(resolved, prompt, recordCall, call);
    },
    check: (input: ConditionPromptInput, limits: { signal?: string; timeoutMs?: number } = {}, call: Partial<ConditionCheckCall> = {}) =>
      checkAutomationConditions({ ...deps, recordCall }, input, { signal: limits.signal ? signalOf(limits.signal).signal : undefined, timeoutMs: limits.timeoutMs }, { ...CALL, ...call }),
    abort: (name: string) => { signalOf(name).abort(); },
    reply: (index: number, reply: string) => { held[index].resolve(reply); },
    fail: (index: number, message: string, name?: string) => { held[index].reject(Object.assign(new Error(message), name ? { name } : {})); },
    usage: (index: number, usage: AgentCallUsage) => { held[index].onUsage?.(usage); },
    end: () => { for (const { resolve } of held) resolve(''); },
  };
}

const question = (changes: Partial<ConditionPromptInput> = {}): ConditionPromptInput => ({
  task: { title: 'Fix it', description: '', labels: [], prUrl: null, prState: null, prMergeReadiness: null },
  column: 'Code Review', trigger: 'enter', move: null, agentReply: null,
  rows: [{ automationId: 'clean', name: 'Clean', condition: 'The review is clean' }, { automationId: 'revise', name: 'Revise', condition: 'There is work to do' }],
  ...changes,
});
const BOTH = 'C1: yes - fine\nC2: no - none';
const usage = (tokens: number): AgentCallUsage => ({ model: 'm', inputTokens: tokens, cacheCreationInputTokens: 0, cacheReadInputTokens: 1, outputTokens: 2, costUsd: 0.5 });

const levels: FakeAgent = {
  name: 'fake', capabilities: { effort: true, model: true, defaultEffort: 'low' }, accounts: 'folder',
  discover: [{ effortLevels: ['low', 'high'], effortLevelsByModel: { big: ['high', 'max'], small: [] } }],
};
const settings = (model: string | null, effort: string | null = null) => ({ agent: 'fake', model, effort });
const account = { id: 'account-2', env: { AGENT_HOME: '/accounts/2' } };

const resolving: Array<[World, Call[]]> = [
  ...(['check', 'naming', 'drafting'] as const).flatMap((job): Array<[World, Call[]]> => [
    [{ automation: null }, [['resolve', job]]],
    [{ automation: { agent: 'other', model: 'm', effort: null } }, [['resolve', job]]],
    [{ agents: [{ name: 'fake', capabilities: { model: true } }] }, [['resolve', job]]],
    [{ agents: [{ name: 'fake', nameless: true }] }, [['resolve', job]]],
    [{ agents: [{ name: 'fake', mute: true }] }, [['resolve', job]]],
    [{ agents: [{ name: 'fake', detect: [null] }] }, [['resolve', job]]],
    [{ agents: [{ name: 'fake', detect: ['fails', '/bin/fake'] }] }, [['resolve', job], ['resolve', job]]],
  ]),
  [{ agents: [{ name: 'fake', detect: [''] }] }, [['resolve', 'check']]],
  [{ automation: {} }, [['resolve', 'check'], ['unavailable']]],
  [{ cliPaths: { fake: '/opt/fake', other: '/opt/other' } }, [['resolve', 'check'], ['unavailable']]],
  [{ cliPaths: { fake: null } }, [['resolve', 'check']]],
  // The CLI is looked for again after five minutes, and after half a minute when it did not say its levels.
  [{ agents: [levels], automation: settings('m') }, [['resolve', 'check'], ['tick', 300_000], ['resolve', 'naming'], ['tick', 1], ['resolve', 'check']]],
  [{ agents: [{ ...levels, discover: ['fails', { effortLevels: ['low'] }] }], automation: settings('m') }, [['resolve', 'check'], ['tick', 30_000], ['resolve', 'check'], ['tick', 1], ['resolve', 'check']]],
  ...[settings('m', 'high'), settings('m', 'max'), settings('big', 'max'), settings('big', 'low'), settings('small', 'high'), settings('m', ''), settings('')].map((automation): [World, Call[]] => [{ agents: [levels], automation, account }, [['resolve', 'check']]]),
  [{ agents: [{ ...levels, discover: [null] }], automation: settings('m', 'high') }, [['resolve', 'check']]],
  [{ agents: [{ ...levels, discover: undefined }], automation: settings('m', 'high') }, [['resolve', 'check']]],
  [{ agents: [{ ...levels, accounts: 'key-file' }], automation: settings('m'), account }, [['resolve', 'check']]],
  [{ agents: [{ name: 'fake', capabilities: { effort: false }, discover: [{ effortLevels: ['low'] }] }], automation: settings(null, 'low') }, [['resolve', 'check']]],
];

const NAMING = { projectId: 'project', job: 'task_title', taskId: 'task' };
const naming: Array<[World, Call[]]> = [
  [{ agents: [levels], automation: settings('big', 'max'), account }, [['name', 'Name this', NAMING], ['usage', 0, usage(3)], ['usage', 0, usage(4)], ['tick', 1_234], ['reply', 0, 'A name']]],
  [{ agents: [levels], automation: settings('m'), account }, [['name', 'Name this', NAMING], ['fail', 0, 'exit 1']]],
  [{ agents: [levels], automation: settings('m'), account }, [['name', 'Name this', NAMING], ['fail', 0, 'This operation was aborted', 'AbortError']]],
  [{}, [['name', 'Name this', { projectId: null, job: 'terminal_name', taskId: null }], ['fail', 0, 'exit 1']]],
  [{}, [['name', 'Name this', { projectId: '', job: 'terminal_name', taskId: null }], ['reply', 0, 'A name']]],
  [{}, [['name', 'Name this', { projectId: 'project', job: 'terminal_name', taskId: null }], ['usage', 0, usage(1)], ['fail', 0, 'the agent timed out']]],
  [{}, [['name', 'Name this', NAMING], ['fail', 0, 'antigravity print run timed out']]],
  [{}, [['name', 'Name this', NAMING], ['fail', 0, 'Error: the agent timed out']]],
  [{ recordFails: true }, [['name', 'Name this', NAMING], ['reply', 0, 'A name']]],
  [{ agents: [{ name: 'fake', nameless: true }] }, [['name', 'Name this', NAMING]]],
];

const checking: Array<[World, Call[]]> = [
  [{}, [['check', question({ rows: [] })]]],
  [{ agents: [levels], automation: settings('m'), account }, [['check', question()], ['usage', 0, usage(9)], ['tick', 50], ['reply', 0, BOTH]]],
  [{ automation: null }, [['check', question()]]],
  [{ agents: [{ name: 'fake', detect: ['fails'] }] }, [['check', question()]]],
  // Limits.
  [{}, [['check', question(), { timeoutMs: 1_000 }], ['tick', 999], ['tick', 1], ['reply', 0, BOTH]]],
  [{}, [['check', question(), { timeoutMs: 1_000 }], ['tick', 999], ['reply', 0, BOTH], ['tick', 5]]],
  [{}, [['check', question(), { timeoutMs: -5 }], ['tick', 1]]],
  [{}, [['abort', 's'], ['check', question(), { signal: 's', timeoutMs: 100 }], ['tick', 100]]],
  [{}, [['check', question(), { signal: 's', timeoutMs: 100 }], ['abort', 's'], ['tick', 100], ['fail', 0, 'exit 1']]],
  [{ agents: [{ name: 'fake', detect: ['hangs'] }] }, [['check', question(), { timeoutMs: 100 }], ['tick', 100]]],
  [{ agents: [{ name: 'fake', detect: ['hangs'] }] }, [['check', question(), { signal: 's' }], ['abort', 's']]],
  // Failures.
  [{ agents: [levels], automation: settings('m'), account }, [['check', question(), {}, { job: 'workflow_step', projectId: null }], ['fail', 0, 'CLI exited 1']]],
  [{}, [['check', question(), {}, { projectId: '' }], ['reply', 0, BOTH]]],
  [{ recordFails: true }, [['check', question(), {}, { taskId: null, swimlaneId: null }], ['reply', 0, BOTH]]],
  // The line: two at once, one that gives up in it, and one whose run goes on without it.
  [{}, [['check', question()], ['check', question()], ['check', question(), { timeoutMs: 1_000 }], ['tick', 1_000], ['reply', 0, BOTH], ['check', question()], ['reply', 1, BOTH], ['reply', 2, BOTH]]],
  [{}, [['check', question(), { timeoutMs: 1_000 }], ['check', question()], ['tick', 1_000], ['check', question()], ['check', question(), { signal: 's' }], ['abort', 's'], ['reply', 0, BOTH], ['reply', 2, BOTH], ['reply', 1, BOTH]]],
  [{}, [['check', question()], ['check', question()], ['check', question()], ['reply', 0, 'C2: yes - fine'], ['reply', 1, BOTH], ['reply', 2, BOTH], ['reply', 3, 'C1: yes - all clean']]],
  // A reply that leaves some out.
  [{}, [['check', question()], ['reply', 0, 'C1: no - not clean'], ['reply', 1, 'C1: yes - two failures to fix']]],
  [{}, [['check', question()], ['reply', 0, 'C2: yes - fine'], ['reply', 1, 'I still cannot tell.']]],
  [{}, [['check', question()], ['reply', 0, '  I could not tell. \n'], ['reply', 1, 'C2: yes - fine']]],
  [{}, [['check', question()], ['reply', 0, 'C2: yes - fine'], ['fail', 1, 'CLI exited 1']]],
  [{}, [['check', question(), { timeoutMs: 1_000 }], ['reply', 0, 'C2: yes - fine'], ['tick', 1_000]]],
  [{}, [['check', question(), { signal: 's' }], ['reply', 0, 'C2: yes - fine'], ['abort', 's'], ['reply', 1, 'C1: yes']]],
  [{}, [['check', question()], ['check', question()], ['check', question()], ['check', question(), { signal: 's' }], ['reply', 0, ''], ['abort', 's'], ['reply', 1, BOTH], ['reply', 2, BOTH], ['reply', 3, BOTH]]],
];

/** What a check writes to the log about a reply that leaves some out. */
const warning = (positions: number[], callId: string, reply: string, consequence: string) => {
  const lines: unknown[] = [];
  const { warn } = console;
  console.warn = (line: unknown) => { lines.push(line); };
  warnUnanswered(positions.map((position) => `C${position + 1}`), callId, reply, consequence);
  console.warn = warn;
  return sorted(lines[0]);
};

export default {
  'automation-agent': scenarios(app, resolving),
  'naming-call': scenarios(app, naming),
  'condition-check': scenarios(app, checking),
  'unanswered-warning': {
    call: warning,
    inputs: [
      [[0], 'call-1', 'C2: yes - "fine"\n', 'so it is asked once more'], [[0, 2], 'call-2', ' \u{feff}', 'again, so it counts as not met'],
      [[1], 'call-3', 'x'.repeat(1_000), 'x'], [[1], 'call-3', `${'\u{1f680}'.repeat(500)}y`, 'x'],
    ],
  },
};
