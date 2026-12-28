// Artifacts, links and sessions that more than one recording uses.
import type { LocalArtifact, LocalArtifactOriginal, Project, Swimlane, TaskArtifact } from '../../../../../../src/shared/types';

const savedAt = '2026-12-01T10:00:00.000Z';

/** The same value with its keys in the order of the alphabet, for an object whose key order nobody sees. */
export const sorted = (value: unknown): unknown => {
  if (Array.isArray(value)) return value.map(sorted);
  if (typeof value !== 'object' || value === null) return value;
  return Object.fromEntries(Object.entries(value).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, sorted(member)]));
};

export const original = (fields: Partial<LocalArtifactOriginal> = {}): LocalArtifactOriginal => ({ kind: 'image', file: 'sketch.png', bytes: 40, savedAt, ...fields });

export const artifact = (versions: number[], fields: Partial<LocalArtifact> = {}): LocalArtifact => ({
  id: 'art-1', taskId: 'task-1', name: 'Pricing page', kind: 'page', original: original(),
  versions: versions.map((number) => ({ number, savedAt, bytes: number * 100, ...(number === 2 ? { prompt: ['Bluer'], promptFrom: ['owner'] } : {}) })),
  nextVersion: Math.max(0, ...versions) + 1, createdAt: savedAt, updatedAt: savedAt, ...fields,
}) as LocalArtifact;

export const link = (url: string, fields: Partial<TaskArtifact> = {}): TaskArtifact => ({ url, name: null, source: 'user', added_at: savedAt, ...fields }) as TaskArtifact;

export const project = (id: string, fields: Partial<Project> = {}): Project => ({
  id, name: `Project ${id}`, path: `/repos/${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0,
  last_opened: savedAt, created_at: savedAt, ...fields,
}) as Project;

export const lane = (id: string, position: number, fields: Partial<Swimlane> = {}): Swimlane => ({
  id, name: id, description: null, role: null, position, color: '#6b7280', icon: null, is_archived: false, is_ghost: false, permission_mode: null,
  auto_spawn: false, auto_command: null, auto_command_mode: 'immediate', first_message_enabled: true, first_message: null, first_message_filter: null,
  first_message_condition: null, plan_exit_target_id: null, plan_approval: 'automatic', agent_override: null, model_override: null, effort_override: null,
  handoff_context: false, session_target: 'main', session_spawn_strategy: 'create_or_resume', max_agents: null, created_at: savedAt, ...fields,
}) as Swimlane;

/** The first three columns of a new board. */
export const toDo = lane('lane-todo', 0, { name: 'To Do', role: 'todo' });
export const planning = lane('lane-planning', 1, { name: 'Planning', auto_spawn: true, permission_mode: 'plan' });
export const executing = lane('lane-executing', 2, { name: 'Executing', auto_spawn: true });
