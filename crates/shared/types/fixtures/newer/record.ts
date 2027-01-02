// What the desktop app at d1b1d8652 answers, which is newer than 0.74.0. Record it with `--original <clone>`.
import * as types from '../../../../../src/shared/types';
import type { AgentStartupScreen, ProgramStatusFacts, ProjectFolderLeft, RendererChoiceSource, SessionEvent, SpawnSessionInput } from '../../../../../src/shared/types';

const required = { taskId: 'text 1', projectId: 'text 2', command: 'text 3', cwd: 'text 4' };
const asked = { projectId: 'text 1', taskId: 'text 2', command: 'text 3', cwd: 'text 4' };
const screens = { bypass_warning: true, trust_prompt: true, mcp_approval: true, hooks_review: true, model_migration: true, sign_in: true } satisfies Record<AgentStartupScreen, true>;

export default {
  // Each type's samples as the text JSON.stringify writes. The port reads each text and writes it again.
  samples: {
    call: (_name: string, texts: string[]) => texts.map((text) => JSON.stringify(JSON.parse(text))),
    inputs: [
      ['SpawnSessionInput', [
        { ...required, startPath: 'design_agent', inputInAlternateScreen: true, rendererFrom: 'settings' },
        { ...required, startPath: 'design_agent', rendererFrom: null },
        { ...required, startPath: 'design_agent' },
      ] satisfies SpawnSessionInput[]],
      ['SessionsSpawnInput', [{ ...asked, rendererFrom: 'environment' }, { ...asked, rendererFrom: null }] satisfies Omit<SpawnSessionInput, 'startPath'>[]],
      ['SessionEvent', [
        { ts: 1, type: 'background_shell_start', detail: 'make', detailIsCommand: true },
        { ts: 1, type: 'background_shell_start', detail: 'make' },
        { ts: 1, type: 'background_shell_start', detail: 'shell-1', shellOutputPath: '/tmp/claude/0123456789abcdef/s-1/tasks/shell-1.output' },
      ] as SessionEvent[]],
      ['ProjectFolderLeft', [
        { path: 'text 1', reported: true, blockedPath: 'text 2' },
        { path: 'text 1', reported: false },
      ] satisfies ProjectFolderLeft[]],
    ].map(([name, rows]) => [name, (rows as unknown[]).map((row) => JSON.stringify(row))]),
  },
  values: {
    call: (name: string) => ({
      AgentStartupScreen: types.AGENT_STARTUP_SCREENS,
      ProgramStatusFactsLastScreen: Object.keys({ ...screens, startup_dialog: true, blocked: true, done: true, idle: true, working: true, error: true, unknown: true } satisfies Record<NonNullable<ProgramStatusFacts['lastScreen']>, true>),
      RendererChoiceSource: Object.keys({ environment: true, settings: true, default: true } satisfies Record<RendererChoiceSource, true>),
    })[name],
    inputs: ['AgentStartupScreen', 'ProgramStatusFactsLastScreen', 'RendererChoiceSource'].map((name) => [name]),
  },
};
