// Which agent takes a message, and what it does. tests/agent.rs asks the port the same.
import { designerStateOf, selectArtifactAgentSession } from '../../../../../../src/renderer/components/artifacts/artifact-agent-state';
import { resolveArtifactAgent } from '../../../../../../src/renderer/components/artifacts/view/artifact-agent';
import { nextArtifactTool, readArtifactTool } from '../../../../../../src/renderer/components/artifacts/view/artifact-tool-choice';
import type { Session, SessionStatus } from '../../../../../../src/shared/types';

const session = (id: string, fields: Partial<Session> = {}): Session => ({
  id, taskId: 'task-1', projectId: 'project-1', pid: null, status: 'running', shell: 'bash', cwd: '/work', startedAt: '2026-12-01T10:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null, accountId: null, ...fields,
});
const design = (id: string, fields: Partial<Session> = {}) => session(id, { taskId: `design:${id}`, designAgentFor: 'task-1', ...fields });
const lists: Session[][] = [
  [], [session('own')], [session('own'), design('drawer')], [design('drawer', { projectId: 'project-2' }), session('own')],
  [session('own', { status: 'exited' }), design('drawer', { status: 'suspended' })], [session('own', { projectId: 'project-2' })],
  [session('own', { status: 'queued' })], [design('drawer', { status: 'exited' }), design('second')], [session('other', { taskId: 'task-2' }), design('else', { designAgentFor: 'task-2' })],
];
const statuses: (SessionStatus | null)[] = [null, 'running', 'queued', 'suspended', 'exited'];
const both = [true, false];

/** What `asking` is now was `waiting` in 0.74.0: `../newer` records these. */
export const designerStates = {
  call: designerStateOf,
  inputs: [null, session('own'), design('drawer'), design('drawer', { status: 'suspended' })].flatMap((of) => ([undefined, 'thinking', 'idle', 'permission'] as const).flatMap((activity) => both.flatMap((messageOnItsWay) => both.map((waitsOnPerson): Parameters<typeof designerStateOf> => [{ session: of, activity, messageOnItsWay, waitsOnPerson }])))),
};

export const agent = {
  'agent-session': {
    call: (sessions: Session[], projectId: string, taskId: string, designAgent: string | null) => selectArtifactAgentSession(sessions, projectId, taskId, designAgent)?.id ?? null,
    inputs: lists.flatMap((list) => [null, 'codex'].map((name): [Session[], string, string, string | null] => [list, 'project-1', 'task-1', name])),
  },
  'agent-resolved': {
    call: resolveArtifactAgent,
    inputs: [null, 'codex'].flatMap((designAgent) => statuses.flatMap((sessionStatus) => both.flatMap((spawning) => both.map((hydrated): Parameters<typeof resolveArtifactAgent> => [{ designAgent, taskAgent: 'claude', sessionStatus, spawning, hydrated }])))),
  },
  'tool-read': {
    call: (stored: string | null) => {
      const before = Object.getOwnPropertyDescriptor(globalThis, 'window');
      Object.defineProperty(globalThis, 'window', { configurable: true, value: { localStorage: { getItem: () => stored } } });
      try {
        return readArtifactTool();
      } finally {
        if (before) Object.defineProperty(globalThis, 'window', before);
        else Reflect.deleteProperty(globalThis, 'window');
      }
    },
    inputs: [null, '', 'lasso', 'draw', 'select', 'none', 'box'].map((stored): [string | null] => [stored]),
  },
  'tool-pressed': {
    call: nextArtifactTool,
    inputs: (['draw', 'select', 'none'] as const).flatMap((current) => (['draw', 'select'] as const).map((pressed): Parameters<typeof nextArtifactTool> => [current, pressed])),
  },
};
