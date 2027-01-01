// What the messages about SSH hosts do to the projects of a host, and the messages that read a conversation. The hosts,
// the projects and the process that reads conversations are made up.
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { PATHS } from '../../../../../../src/main/config/paths';
import { projectDbs } from '../../../../../../src/main/db/database';
import { createSshHostAdmin } from '../../../../../../src/main/ipc/handlers/ssh-hosts';
import { cleanupProject, revealHostProjects } from '../../../../../../src/main/ipc/handlers/projects';
import { registerTranscriptHandlers } from '../../../../../../src/main/ipc/handlers/transcripts';
import { suspendProjectForHiding, takeHiddenProjectOutOfApp } from '../../../../../../src/main/ipc/helpers/hide-project';
import { SshHostAdmin, type SshHostAdminDeps } from '../../../../../../src/main/remote/ssh-host-admin';
import { defaultSshSetupDeps } from '../../../../../../src/main/remote/ssh-setup';
import { collectRemoteTargets } from '../../../../../../src/main/retrieval/remote-targets';
import { retrievalClient, RetrievalUnavailableError } from '../../../../../../src/main/retrieval/retrieval-client';
import type { Session } from '../../../../../../src/shared/types';
import { contextOf, Fake, openDatabases, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { EXECUTING, session as sessionRow, task } from '../../../../db/repositories/fixtures/record/harness';
import { Messages, provideElectron } from '../../../task-handlers/fixtures/record/messages';
import { live } from './small';

interface HostWorld extends World {
  files?: Record<string, string>;
}

type Project = Parameters<SshHostAdminDeps['removeProject']>[0];

function app(world: HostWorld, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  const memory = globalThis as { portRecordFiles?: unknown };
  const filesBefore = memory.portRecordFiles;
  const files = new Map(Object.entries(world.files ?? {}).map(([path, text]) => [path, Buffer.from(text)]));
  memory.portRecordFiles = { files, folders: new Set() };
  const { configDir } = PATHS;
  PATHS.configDir = '/config';

  let deps: SshHostAdminDeps | undefined;
  class Admin {
    constructor(given: SshHostAdminDeps) {
      deps = given;
    }
  }
  const restore = replace({
    SshHostAdmin: Admin,
    defaultSshSetupDeps: (folder: string) => ({ folder }),
    cleanupProject: async (_context: unknown, projectId: string, path: string) => {
      const left = await fake.later('clean-up-project', projectId, path);
      return () => fake.later('remove-folder', path, left);
    },
    revealHostProjects: (_context: unknown, hostId: string) => fake.later('reveal', hostId),
    suspendProjectForHiding: async (_context: unknown, project: Project, tasks: () => Array<{ id: string }>) => { await fake.later('suspend', project.id, tasks().map(({ id }) => id)); },
    takeHiddenProjectOutOfApp: (_context: unknown, project: Project) => { fake.ask('take-out', project.id); },
    collectRemoteTargets: (agents: unknown) => { if (agents !== agentRegistry) throw new ReferenceError('other agents'); return fake.quiet('targets') ?? []; },
  }, () => ({ SshHostAdmin, defaultSshSetupDeps, cleanupProject, revealHostProjects, suspendProjectForHiding, takeHiddenProjectOutOfApp, collectRemoteTargets }));
  const { call } = retrievalClient;
  Object.assign(retrievalClient, {
    call: async (method: string, params: unknown) => {
      try {
        return await fake.later('ask-worker', method, params);
      } catch (error) {
        if (error instanceof Error && error.message.startsWith('unavailable')) throw new RetrievalUnavailableError(error.message);
        throw error;
      }
    },
  });
  const { getBySessionType } = agentRegistry;
  Object.assign(agentRegistry, { getBySessionType: (type: string) => (type === 'claude_agent' ? { displayName: 'Claude Code' } : undefined) });

  const context = contextOf(fake, { getSession: (id: string) => ((fake.quiet('sessions') ?? []) as Session[]).find((session) => session.id === id) }, { remoteHosting: {} });
  Object.assign(context.projectRepo, {
    listOnHost: (hostId: string) => fake.ask('on-host', hostId) ?? [],
    delete: (projectId: string) => { fake.ask('delete-project', projectId); },
  });
  const messages = new Messages(() => {
    createSshHostAdmin(context);
    registerTranscriptHandlers(context);
  });
  provideElectron({ app: { getVersion: () => '0.74.0' } });
  const folderRemovals: Array<() => Promise<unknown>> = [];
  const projects = () => deps!;
  return {
    end: () => {
      restore();
      Object.assign(retrievalClient, { call });
      Object.assign(agentRegistry, { getBySessionType });
      memory.portRecordFiles = filesBefore;
      PATHS.configDir = configDir;
      projectDbs.clear();
    },
    send: (channel: string, ...values: unknown[]) => messages.send({ id: 1 }, channel, ...values),
    // What the class with the hosts asks of the app.
    places: () => ({ root: projects().remoteProjectsRoot, folder: projects().newShellFolder() }),
    list: (hostId: string) => projects().projects.listOnHost(hostId),
    remove: async (project: Project) => { folderRemovals.push(await projects().removeProject(project) as () => Promise<unknown>); },
    'remove-its-folder': () => folderRemovals.shift()!(),
    suspend: (project: Project) => projects().suspendProjectSessions(project),
    hide: (project: Project) => projects().hideProject(project),
    live: (hostId: string) => projects().hasLiveSessions(hostId),
    reveal: (hostId: string) => projects().revealProjects(hostId),
    changed: () => projects().projectsChanged(),
    'remove-mirror': (hostId: string) => projects().removeHomeMirror(hostId),
    files: () => [...files.keys()],
  };
}

const failed = (message: string) => ({ $throws: message });
const at = (id: string) => ({
  id, name: id.toUpperCase(), path: `/config/remote-projects/${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: 't', created_at: 't',
  remote: { hostId: 'h', path: `/srv/${id}` },
});
const PROJECTS: Array<[HostWorld, Call[]]> = [
  [{ answers: { 'on-host': { $by: { h: [at('a'), at('b')] } } } }, [['places'], ['places'], ['list', 'h'], ['list', 'other'], ['changed']]],
  [{ answers: { 'on-host': failed('The database is locked') } }, [['list', 'h'], ['live', 'h']]],
  // A project goes for good. Its folder goes last.
  [{ answers: { 'remove-folder': { $each: [{ path: '/config/remote-projects/a', reported: true }, null, failed('It is locked')] } } }, [
    ['remove', at('a')], ['remove', at('b')], ['remove', at('c')], ['remove-its-folder'], ['remove-its-folder'], ['remove-its-folder'],
  ]],
  [{ answers: { 'clean-up-project': failed('An agent works there') } }, [['remove', at('a')]]],
  [{ answers: { 'delete-project': failed('The database is locked') } }, [['remove', at('a')]]],
  // A project leaves the app and keeps what it has.
  [{ sql: { a: [task('t1', { display_id: 1 }), task('t2', { display_id: 2, swimlane_id: EXECUTING }), task('t3', { display_id: 3, archived_at: 't' })] }, answers: { suspend: { $each: [null, null, failed('An agent works there')] } } }, [
    ['suspend', at('a')], ['suspend', at('b')], ['suspend', at('a')], ['suspend', at('nowhere')], ['hide', at('a')],
  ]],
  ...(['running', 'queued', 'suspended', 'exited'] as const).map((status): [HostWorld, Call[]] => [{ answers: { 'on-host': { $by: { h: [at('a'), at('b')] } }, sessions: [live('x', { projectId: 'c' }), live('y', { projectId: 'b', status })] } }, [['live', 'h'], ['live', 'other']]]),
  // A host comes back, or its copy goes.
  [{ answers: { reveal: { $each: [null, failed('A project cannot start')] } } }, [['reveal', 'h'], ['reveal', 'h']]],
  [{ windowGone: true }, [['reveal', 'h'], ['changed']]],
  [{ files: { '/config/remote-homes/h/home/dev/.claude/a.jsonl': 'a', '/config/remote-homes/h2/b': 'b' } }, [['remove-mirror', 'h'], ['remove-mirror', 'none'], ['files']]],
];

const get = (values: object = {}): Call => ['send', 'transcript:get', { sessionId: 's', ...values }];
const page = (values: object | null): Call => ['send', 'transcript:page', values && { conversationId: 'c', direction: 'before', ...values }];
const locate = (values: object | null): Call => ['send', 'transcript:locate', values && { sessionId: 's', turnUuid: 'u', ...values }];
const timeline = (values: object | null): Call => ['send', 'transcript:timeline', values && { conversationId: 'c', ...values }];
const OPEN = { open: { id: 'p', path: '/p' }, projects: [{ id: 'p', path: '/p' }] };
const NUMBERS = [0, 3, 2.7, -1, -0.5, 1e21, '3', null];
const readAll: Call[] = [get(), page({}), locate({}), timeline({})];

const SERVER = { url: 'http://box.example.com:4096', auth: { kind: 'basic', username: 'dev', password: 'secret' }, workingDirectory: null };
const SAMPLES = { status: 'ok', conversationId: 'c', samples: [{ position: 3, ts: 5 }] };
const CONVERSATIONS: Array<[HostWorld, Call[]]> = [
  [{ answers: { 'ask-worker': { $by: { 'transcript.task': '{}', 'transcript.page': '{}', 'transcript.locate': '{}', 'transcript.timeline': SAMPLES } } } }, [...readAll, get({ projectId: 'q' }), page({ projectId: 'q' }), locate({ projectId: 'q' }), timeline({ projectId: 'q' }), get({ projectId: '' }), ['send', 'transcript:listSessions', 't']]],
  [{ ...OPEN, answers: { 'ask-worker': '{"entries":[]}', sessions: [live('s'), live('terminal', { taskId: '' })], targets: [{ adapter: 'claude', targets: [['wsl', SERVER]] }] } }, [
    get(), get({ sessionId: 'terminal' }), get({ sessionId: 'gone', knownRevision: 4, projectId: null }), get({ projectId: 'q' }), page({}), locate({}),
  ]],
  // What a page may ask with.
  [{ ...OPEN, answers: { 'ask-worker': '{}' } }, [
    page(null), page({ conversationId: '' }), page({ conversationId: 5 }), page({ direction: 'sideways' }), page({ direction: null }), ...['before', 'after', 'around'].map((direction) => page({ direction })),
    page({ cursor: 'a', sourceToken: 'b', requestKey: 'c', position: 1, untilPosition: 9 }), page({ cursor: '', sourceToken: 5, requestKey: null }), ...NUMBERS.map((position) => page({ position, untilPosition: position })),
    locate(null), locate({ sessionId: 5 }), locate({ turnUuid: null }), locate({ sessionId: '', turnUuid: '' }), locate({ requestKey: 'k' }), locate({ requestKey: '' }), ...NUMBERS.map((number) => locate({ turnTs: number, chunkId: number })),
  ]],
  [{ ...OPEN, answers: { 'ask-worker': SAMPLES } }, [
    timeline(null), timeline({}), timeline({ requestKey: 'k' }), timeline({ requestKey: '' }), timeline({ conversationId: '' }), timeline({ conversationId: 5 }), timeline({ projectId: 'q' }),
  ]],
  ...['The read failed', 'unavailable: it restarts'].map((why): [HostWorld, Call[]] => [{ ...OPEN, answers: { 'ask-worker': failed(why) } }, readAll]),
  [{ ...OPEN, sql: { p: [
    task('t'), task('u'), sessionRow('s1', 't', { started_at: '2026-12-01T00:00:00.000Z', agent_session_id: 'a', status: 'exited', exited_at: '2026-12-02T00:00:00.000Z' }),
    sessionRow('s2', 't', { started_at: '2026-12-03T00:00:00.000Z', session_type: 'some_agent', isolated_swimlane_id: EXECUTING }), sessionRow('s3', 'u'),
  ] } }, [
    ['send', 'transcript:listSessions', 't'], ['send', 'transcript:listSessions', 't', null], ['send', 'transcript:listSessions', 't', 'nowhere'], ['send', 'transcript:listSessions', 'none', 'p'],
  ]],
];

export default {
  'host-projects': { ...scenarios(app, PROJECTS), platform: 'linux' },
  conversations: scenarios(app, CONVERSATIONS),
};
