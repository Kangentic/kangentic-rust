// The rows the scenes of the layout are made of. Every date is before NOW.
import { LANES, project, session, task } from '../../board/fixtures/record/scenarios';
import type { AnnouncementArchiveEntry } from '../../../../../src/shared/release/announcements';
import type { AgentDetectionInfo, UpdateStatus, WorkflowListEntry } from '../../../../../src/shared/types';

export { LANES, project, session, task };

const DAY = 24 * 60 * 60_000;
export const before = (now: string, days: number): string => new Date(Date.parse(now) - days * DAY).toISOString();

export const agent = (name: string, displayName: string, { authenticated, ...more }: Partial<AgentDetectionInfo> = {}): AgentDetectionInfo => ({
  name, displayName, found: true, path: `/bin/${name}`, version: '1.2.3',
  ...(authenticated === undefined ? {} : { authenticated }),
  permissions: [], defaultPermission: 'default', ...more,
});
export const missing = (name: string, displayName: string): AgentDetectionInfo => agent(name, displayName, { found: false, path: null, version: null });
export const signedOut = (name: string, displayName: string): AgentDetectionInfo => agent(name, displayName, { authenticated: false });

export const git = (more: object = {}) => ({ found: true, path: '/bin/git', version: '2.47.1', meetsMinimum: true, ...more });
export const NO_GIT = { found: false, path: null, version: null, meetsMinimum: false };

export const update = (phase: UpdateStatus['phase'], more: Partial<UpdateStatus> = {}): UpdateStatus => ({
  phase, passwordRequired: false, supported: true, ...more,
});

export const news = (id: string, title: string, readAt: string | null, more: Partial<AnnouncementArchiveEntry['announcement']> = {}, firstSeenAt = '2026-10-01T09:00:00.000Z'): AnnouncementArchiveEntry => ({
  announcement: { id, title, body: `About **${title}** and [a link](https://example.com/a).\n\nMore \`words\`.`, links: [], ...more },
  firstSeenAt,
  readAt,
});

/** A workflow of the first project, with what the rail's mark reads of it. */
export const workflow = (id: string, state: 'draft' | 'running' | 'paused' | 'finished', stalled = false, pausedTasks = 0): WorkflowListEntry => ({
  homeProjectId: 'project-1',
  projectIds: ['project-1'],
  summary: {
    workflow: {
      id, title: `Workflow ${id}`, brief: null, source_task_id: null, state, draft: null, color_slot: 1, revision: 1,
      created_at: '2026-10-01T09:00:00.000Z', started_at: null, finished_at: null, paused_at: null, reopened_tasks: null,
      agent_name: null, agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null,
    },
    taskCount: 2, doneCount: 0, inProgressCount: 1, queuedCount: 0, blockedCount: 1, neverStartedCount: 1, boardTasks: {}, agent: null,
    stalledTasks: stalled ? [{ taskId: 'task-1', displayId: 41, reason: 'needs you' }] : [],
    hiddenBoards: [],
    pausedTasks: Array.from({ length: pausedTasks }, (_, place) => ({ taskId: `task-${place}`, displayId: place, columnName: 'Executing', suspendedBy: 'user', pausedAt: null })),
  } as unknown as WorkflowListEntry['summary'],
});
