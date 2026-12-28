import type { AutomationTrigger, PermissionMode, Swimlane, SwimlaneRole, Task } from '../../../../../../src/shared/types';
import type { SpawnCommandOptions } from '../../../../../../src/main/agent/agent-adapter';
import { agentCwdFor, automationTaskView } from '../../../../../../src/main/transition-engine/agent-cwd';
import { resolveTargetAgent } from '../../../../../../src/main/transition-engine/agent-resolver';
import { createEarlyAgentHandle, launchKeyOf } from '../../../../../../src/main/transition-engine/early-agent';
import { isHeldPause } from '../../../../../../src/main/transition-engine/held-pause';
import { owedMessagesOf } from '../../../../../../src/main/transition-engine/owed-messages';
import { owedQueuedPromptOf } from '../../../../../../src/main/transition-engine/owed-queued-prompt';
import { sessionOutputPaths } from '../../../../../../src/main/transition-engine/session-paths';
import {
  keepsSessionPermissionMode,
  previewSpawnPreamble,
  projectModelDefaultsApply,
  resolveEffectivePermissionMode,
  runSpawnPreamble,
  type SpawnPreambleProjectDefaults,
} from '../../../../../../src/main/transition-engine/spawn-preamble';
import { lane, record, task } from './rows';

const OPTIONS: SpawnCommandOptions = {
  agentPath: 'claude',
  taskId: 'task-1',
  cwd: '/some/project/.kangentic/worktrees/7',
  permissionMode: 'default',
};

type EarlyAgentEvent = 'isSettled' | 'markAdopted' | 'discard' | 'discardTwiceAtOnce';

/** What an early agent answers to a list of events, and how often its session was ended. */
async function earlyAgentStory(events: EarlyAgentEvent[], teardownFails: boolean): Promise<unknown> {
  const answers: unknown[] = [];
  let teardowns = 0;
  const handle = createEarlyAgentHandle({
    sessionId: 'session-1',
    taskId: 'task-1',
    agentName: 'claude',
    agentSessionId: null,
    command: 'claude',
    cwd: '/repo',
    launchKey: 'key',
    launchedAt: 1,
    teardown: async () => {
      teardowns += 1;
      answers.push(`teardown, settled ${handle.isSettled()}`);
      if (teardownFails) throw new Error('no such session');
    },
  });
  for (const event of events) {
    if (event === 'isSettled') answers.push(handle.isSettled());
    if (event === 'markAdopted') answers.push(handle.markAdopted());
    if (event === 'discard') await handle.discard();
    if (event === 'discardTwiceAtOnce') await Promise.all([handle.discard(), handle.discard()]);
  }
  return { answers, teardowns };
}

interface PreambleInput {
  task: Task;
  hasSessionRecord: boolean;
  settingsLane: Swimlane | null;
  destinationLane: Swimlane | null;
  project: SpawnPreambleProjectDefaults | null;
  globalMode: PermissionMode;
  updateFails?: boolean;
}

/** The preview, then the real run: what it wrote, what it left on the task, and whether it read the global mode. */
function preambleStory(input: PreambleInput): unknown {
  let globalReads = 0;
  const written: unknown[] = [];
  const shared = {
    hasSessionRecord: input.hasSessionRecord,
    settingsLane: input.settingsLane,
    destinationLane: input.destinationLane,
    project: input.project,
    globalPermissionMode: (): PermissionMode => {
      globalReads += 1;
      return input.globalMode;
    },
  };
  const preview = previewSpawnPreamble({ ...shared, task: input.task });
  const previewReads = globalReads;
  const started: Task = { ...input.task };
  let run: unknown;
  try {
    run = runSpawnPreamble({
      ...shared,
      task: started,
      tasks: {
        update: (fields) => {
          written.push(fields);
          if (input.updateFails) throw new Error('database is locked');
          return started;
        },
      },
    });
  } catch (error) {
    run = (error as Error).message;
  }
  return { preview, previewReads, run, task: started, written, globalReads };
}

const PROJECT: SpawnPreambleProjectDefaults = { default_agent: 'claude', default_model: 'opus', default_effort: 'high' };
const TODO = lane({ id: 'todo', role: 'todo' });
const SETTINGS = lane({ agent_override: 'codex', model_override: 'gpt-5', effort_override: 'low', permission_mode: 'plan' });
const OWN = (fields: Partial<Task> = {}): Task => task({ run_mode: 'agent_override', ...fields });

const PREAMBLES: PreambleInput[] = [
  { task: OWN(), hasSessionRecord: false, settingsLane: TODO, destinationLane: SETTINGS, project: PROJECT, globalMode: 'acceptEdits' },
  { task: OWN(), hasSessionRecord: false, settingsLane: SETTINGS, destinationLane: null, project: PROJECT, globalMode: 'default' },
  { task: OWN(), hasSessionRecord: false, settingsLane: null, destinationLane: SETTINGS, project: PROJECT, globalMode: 'default' },
  { task: OWN(), hasSessionRecord: false, settingsLane: null, destinationLane: null, project: null, globalMode: 'default' },
  { task: OWN({ permission_mode: 'bypassPermissions' }), hasSessionRecord: false, settingsLane: TODO, destinationLane: null, project: PROJECT, globalMode: 'default' },
  { task: OWN({ agent_override: 'gemini' }), hasSessionRecord: false, settingsLane: TODO, destinationLane: SETTINGS, project: PROJECT, globalMode: 'default' },
  { task: OWN({ model_override: 'sonnet', effort_override: '' }), hasSessionRecord: false, settingsLane: SETTINGS, destinationLane: null, project: PROJECT, globalMode: 'default' },
  { task: OWN({ agent: 'claude' }), hasSessionRecord: true, settingsLane: TODO, destinationLane: SETTINGS, project: PROJECT, globalMode: 'default' },
  { task: OWN({ agent: 'claude' }), hasSessionRecord: true, settingsLane: lane(), destinationLane: SETTINGS, project: PROJECT, globalMode: 'default' },
  { task: OWN({ agent: 'claude' }), hasSessionRecord: false, settingsLane: lane(), destinationLane: SETTINGS, project: PROJECT, globalMode: 'default' },
  { task: OWN(), hasSessionRecord: true, settingsLane: lane(), destinationLane: null, project: PROJECT, globalMode: 'default' },
  { task: task({ model_override: 'sonnet' }), hasSessionRecord: false, settingsLane: TODO, destinationLane: SETTINGS, project: PROJECT, globalMode: 'default' },
  { task: OWN({ profile_id: 'profile-1' }), hasSessionRecord: false, settingsLane: TODO, destinationLane: SETTINGS, project: PROJECT, globalMode: 'default' },
  { task: OWN({ profile_id: '' }), hasSessionRecord: false, settingsLane: TODO, destinationLane: null, project: PROJECT, globalMode: 'default' },
  { task: OWN(), hasSessionRecord: false, settingsLane: TODO, destinationLane: null, project: { default_agent: null, default_model: 'opus', default_effort: null }, globalMode: 'default' },
  { task: OWN(), hasSessionRecord: false, settingsLane: TODO, destinationLane: SETTINGS, project: PROJECT, globalMode: 'default', updateFails: true },
  { task: OWN({ agent_override: '', model_override: '' }), hasSessionRecord: false, settingsLane: TODO, destinationLane: SETTINGS, project: PROJECT, globalMode: 'default' },
];

const OWED = JSON.stringify({ swimlaneId: 'lane-1', messages: [{ message: '/review', mode: 'immediate' }, { message: 'then caf\u00e9 \u{1F680}', mode: 'deferred', runId: 'run-1' }] });

export const recordings = {
  'agent-cwd-for': {
    call: (worktreePath: string | null, projectPath?: string | null): string => {
      const folder = agentCwdFor({ worktree_path: worktreePath }, projectPath);
      return folder === process.cwd() ? '<app>' : folder;
    },
    inputs: [['/repo/.kangentic/worktrees/7', '/repo'], [null, '/repo'], ['', '/repo'], ['', ''], [null, null], [null, undefined]],
  },
  'automation-task-view': {
    call: (row: Task, role: SwimlaneRole | null, trigger: AutomationTrigger): Task => automationTaskView(row, { role }, trigger),
    inputs: (['done', 'todo', null] as const).flatMap((role) => (['enter', 'exit', 'turn_end'] as const).flatMap((trigger): Array<[Task, SwimlaneRole | null, AutomationTrigger]> => [
      [task({ worktree_path: '/repo/.kangentic/worktrees/7' }), role, trigger],
      [task(), role, trigger],
    ])),
  },
  'resolve-target-agent': {
    call: resolveTargetAgent,
    inputs: [
      [{ columnAgent: 'codex', taskAgent: null, projectDefaultAgent: 'gemini' }],
      [{ columnAgent: null, taskAgent: null, projectDefaultAgent: 'gemini' }],
      [{ columnAgent: null, taskAgent: null, projectDefaultAgent: null }],
      [{ columnAgent: null, taskAgent: 'codex', projectDefaultAgent: null }],
      [{ columnAgent: 'codex', taskAgent: 'codex', projectDefaultAgent: null }],
      [{ taskAgentOverride: 'aider', columnAgent: 'codex', taskAgent: 'aider', projectDefaultAgent: 'gemini' }],
      [{ taskAgentOverride: null, columnAgent: 'claude', taskAgent: 'codex', projectDefaultAgent: null }],
      [{ taskAgentOverride: '', columnAgent: 'claude', taskAgent: '', projectDefaultAgent: null }],
    ],
  },
  'launch-key-of': {
    call: launchKeyOf,
    inputs: [
      ['claude', OPTIONS],
      ['codex', OPTIONS],
      ['claude', { ...OPTIONS, prompt: 'Fix it', mcpServerToken: 'token', taskId: 'task-9' }],
      ['claude', { resume: false, model: 'opus', effort: 'high', ...OPTIONS }],
      ['claude', { ...OPTIONS, launchOptions: { zoom: true, fullscreen: false }, readableDirectories: ['/b', '/a'], cliTarget: null, systemPrompt: '' }],
      ['claude', { ...OPTIONS, model: undefined, someOptionAddedLater: 'caf\u00e9 \u{1F680} "quoted"\n' }],
    ] as Array<[string, SpawnCommandOptions]>,
  },
  'early-agent': {
    call: earlyAgentStory,
    inputs: [
      [['isSettled', 'markAdopted', 'isSettled', 'markAdopted', 'discard'], false],
      [['discard', 'isSettled', 'markAdopted', 'discard'], false],
      [['discard', 'isSettled'], true],
      [['discardTwiceAtOnce', 'markAdopted'], false],
    ] as Array<[EarlyAgentEvent[], boolean]>,
  },
  'is-held-pause': {
    call: isHeldPause,
    inputs: [
      [null],
      ...(['user', 'auto', 'low_memory', 'system', null] as const).map((source) => [record({ suspended_by: source })]),
      ...(['running', 'queued', 'exited', 'orphaned'] as const).map((status) => [record({ status, suspended_by: 'user' })]),
    ],
  },
  'owed-messages-of': {
    call: (stored: string | null, swimlaneId: string) => owedMessagesOf({ owed_messages: stored }, { swimlane_id: swimlaneId }),
    inputs: [
      [OWED, 'lane-1'],
      [OWED, 'lane-2'],
      ...[
        null,
        '',
        'not json',
        '[]',
        'null',
        '4',
        '{"swimlaneId":"lane-1"}',
        '{"swimlaneId":4,"messages":[]}',
        '{"swimlaneId":"lane-1","messages":{}}',
        '{"swimlaneId":"lane-1","messages":[{"message":""},{"mode":"immediate"},4,null,[],"x"]}',
        '{"swimlaneId":"lane-1","messages":[{"message":" \\ufeff\\u00a0","mode":"immediate"},{"message":" kept ","mode":"deferred"}]}',
        '{"swimlaneId":"lane-1","messages":[{"message":"a","mode":"later"},{"message":"b","mode":"immediate","runId":null},{"message":"c","mode":"immediate","runId":""}]}',
        '{"swimlaneId":"lane-1","messages":[{"message":"cut \\ud83d","mode":"immediate"}]}',
      ].map((stored): [string | null, string] => [stored, 'lane-1']),
    ],
  },
  'owed-queued-prompt-of': {
    call: (row: ReturnType<typeof record> | null, swimlaneId: string) => owedQueuedPromptOf(row, { swimlane_id: swimlaneId }),
    inputs: [
      [null, 'lane-1'],
      [record({ prompt: 'Go on' }), 'lane-1'],
      [record({ prompt: ' Go on ', prompt_owed_swimlane_id: 'lane-1' }), 'lane-1'],
      [record({ prompt: 'Go on', prompt_owed_swimlane_id: 'lane-1' }), 'lane-2'],
      [record({ prompt: null, prompt_owed_swimlane_id: 'lane-1' }), 'lane-1'],
      [record({ prompt: ' \n\ufeff', prompt_owed_swimlane_id: 'lane-1' }), 'lane-1'],
      [record({ prompt: 'Go on', prompt_owed_swimlane_id: '' }), ''],
    ],
  },
  'session-output-paths-win32': {
    call: sessionOutputPaths,
    platform: 'win32',
    inputs: [['C:\\repo\\.kangentic\\sessions\\one'], ['C:/repo/sessions/../two/'], ['']],
  },
  'session-output-paths-linux': {
    call: sessionOutputPaths,
    platform: 'linux',
    inputs: [['/repo/.kangentic/sessions/one'], ['/repo/sessions/../two/'], ['']],
  },
  'spawn-preamble': { call: preambleStory, inputs: PREAMBLES.map((input): [PreambleInput] => [input]) },
  'project-model-defaults-apply': {
    call: projectModelDefaultsApply,
    inputs: [['claude', 'claude'], ['codex', 'claude'], ['claude', null], ['claude', undefined], ['codex', null], ['', '']],
  },
  'resolve-effective-permission-mode': {
    call: resolveEffectivePermissionMode,
    inputs: [
      ['bypassPermissions', 'plan', 'default'],
      ['plan', 'acceptEdits', 'default'],
      ['auto', 'acceptEdits', 'default'],
      [null, 'acceptEdits', 'default'],
      [null, null, 'dontAsk'],
      [undefined, undefined, 'plan'],
    ],
  },
  'keeps-session-permission-mode': {
    call: keepsSessionPermissionMode,
    inputs: [
      [{ isResume: true, sameColumnResume: true, adapterRestores: true, columnMode: 'plan', lastLaunchedMode: 'plan' }],
      [{ isResume: true, sameColumnResume: false, adapterRestores: true, columnMode: 'plan', lastLaunchedMode: 'plan' }],
      [{ isResume: false, sameColumnResume: true, adapterRestores: true, columnMode: 'plan', lastLaunchedMode: 'plan' }],
      [{ isResume: true, sameColumnResume: true, adapterRestores: false, columnMode: 'plan', lastLaunchedMode: 'plan' }],
      [{ isResume: true, sameColumnResume: true, adapterRestores: true, columnMode: 'acceptEdits', lastLaunchedMode: 'plan' }],
      [{ isResume: true, sameColumnResume: true, adapterRestores: true, columnMode: 'bypassPermissions', lastLaunchedMode: 'bypassPermissions' }],
      [{ isResume: true, sameColumnResume: true, adapterRestores: true, columnMode: 'plan', lastLaunchedMode: null }],
    ],
  },
};
