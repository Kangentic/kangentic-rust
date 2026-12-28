// The app's own logs, crashes and worktrees.
import { registerDiagnosticsTools } from '../../../../../../src/main/agent/mcp-http/diagnostics-tools';
import { PATHS } from '../../../../../../src/main/config/paths';
import { ProjectRepository } from '../../../../../../src/main/db/repositories/project-repository';
import { callTool, collect, open, OWN, type World } from './world';

async function diagnose(name: string, args: Record<string, unknown>, world: World, _files: Record<string, string>): Promise<unknown> {
  Object.assign(PATHS, { configDir: '/config' });
  const { resolver, projects, log } = open(world);
  Object.assign(ProjectRepository.prototype, { list: () => projects, getById: (id: string) => projects.find((project) => project.id === id) });
  const result = await callTool(collect((server) => registerDiagnosticsTools(server, resolver)), name, args);
  // The bundle of a recording numbers names that two files share, and an error quotes the name.
  return { result: JSON.parse(JSON.stringify(result).replace(/entry\d+\.args/g, 'entry.args')), reports: log.filter((entry) => 'reporter' in entry) };
}

const REMOTE: World = { projects: [{ id: OWN, name: 'Remote', path: '/shell/r', remote: { hostId: 'h1', path: '/srv/r' } }] };
const entry = (ts: string | undefined, level: string, args: unknown, more: object = {}): string => JSON.stringify({ ts, level, source: 'main', args, ...more });
const LOGS = '/repos/kangentic/.kangentic/logs';
const DAY: Record<string, string> = {
  [`${LOGS}/2026-03-04.log`]: [
    entry('2026-03-04T10:00:00.000Z', 'info', ['one', 'two'], { extra: { b: 1, 2: 'x' } }), 'not json', '', entry('2026-03-04T12:00:00.000Z', 'error', ['three', null, 4, [1, null, [2]], { a: 1 }, true]),
    entry('2026-03-04T11:00:00.000Z', 'warn', [], { source: 'renderer' }), ' ',
  ].join('\r\n'),
  '/config/logs/2026-03-04.log': `${entry('2026-03-04T11:30:00.000Z', 'info', ['app'])}\n${entry('2026-03-04T12:00:00.000Z', 'info', ['same time'])}\n`,
  [`${LOGS}/2026-03-01.log`]: `${entry('2026-03-01T10:00:00.000Z', 'info', ['\u{1F600}'])}\n${entry('soon', 'log', ['no time'])}`,
  [`${LOGS}/2026-02-01.log`]: 'null\n', [`${LOGS}/2026-02-02.log`]: entry('x', 'info', undefined), [`${LOGS}/2026-02-03.log`]: entry('x', 'info', 'text'), [`${LOGS}/2026-02-04.log`]: entry('x', 'info', null),
  [`${LOGS}/2026-02-05.log`]: entry(undefined, 'info', ['a']),
  [`${LOGS}/ipc-2026-03-04.jsonl.1`]: '{"ts":"2026-03-04T09:00:00.000Z","channel":"task:list","args":[1.0]}\n',
  [`${LOGS}/ipc-2026-03-04.jsonl`]: '{"ts":"2026-03-04T10:00:00.000Z","channel":"task:create","args":[{"b":1,"1":2}]}\n{"ts":"2026-03-04T08:00:00.000Z","channel":"task:list","error":{"name":"E"}}\n',
  [`${LOGS}/ipc-2026-03-03.jsonl`]: 'null',
};
/** Forms of a time that `Date.parse` takes besides its own. */
const FORMS: Record<string, string> = {
  [`${LOGS}/2026-03-04.log`]: ['2026-03-04 11:15:00Z', '2026-03-04T11:45:00+0000', '2026-03-04 05:50', '2026-03-04 11:29:59.5 +00:00', '2026-03-04T11:20:00 +00:00'].map((ts) => entry(ts, 'info', [ts])).join('\n'),
};
const LONG: Record<string, string> = {
  [`${LOGS}/2026-03-02.log`]: Array.from({ length: 205 }, (_, index) => entry(`2026-03-02T10:00:00.${String(index).padStart(3, '0')}Z`, 'info', [`${index}`])).join('\n'),
};
const CRASHES: Record<string, string> = {
  [`${LOGS}/crashes/2026-03-01T00.json`]: '{"ts":"2026-03-01T00:00:00.000Z","kind":"a","1":[]}', [`${LOGS}/crashes/2026-03-03T00.json`]: '{"ts":"2026-03-03T00:00:00.000Z","kind":"b","stack":""}',
  [`${LOGS}/crashes/note.txt`]: 'x', [`${LOGS}/crashes/2026-03-02T00.json`]: 'broken', [`${LOGS}/crashes/2026-03-05T00.json`]: 'null', [`${LOGS}/crashes/2026-03-06T00.json`]: '{"kind":"no time"}',
  '/config/logs/crashes/2026-03-04T00.json': '{"ts":"2026-03-04T00:00:00.000Z","kind":"c"}', '/config/logs/crashes/2026-03-03T00.json': '{"ts":"2026-03-03T00:00:00.000Z","kind":"app"}',
};
const DAILY = Object.fromEntries(Array.from({ length: 12 }, (_, index) => String(index + 1).padStart(2, '0')).map((day) => [`/config/logs/crashes/2026-02-${day}T00.json`, `{"ts":"2026-02-${day}T00:00:00.000Z"}`]));
const SINCE = [
  '2026-03-04T06:30:00-0500', '2026-03-04T06:30-0500', '2026-03-04 11:30:00Z', '2026-03-04 06:30:00-05:00', '2026-03-04 06:30:00 -0500', '2026-03-04 11:30:00 Z', '2026-03-04 11:30', '2026-03-04   11:30:00.25', '2026-03-04t11:30:00z',
  '2026-03-03 24:00:00Z', '2026-02-30 10:00:00Z', '2026-03-04T06:30:00 -05:00', '2026-03-04T06:30:00-05', '2026-03-32 10:00:00', '2026-13-04 10:00:00', '2026-03-04 25:00:00', '2026-03-04 10:00:60', '2026-03-04 10:00:00-0560', '2026-03-04 10:00:00-2500',
  '2026-03-04 11:30:00+00', '2026-03-04 17:00:00 +5:30', '2026-03-04 17:00:00+530', '2026-03-04 11:30:00-05:60', '2026-03-04T11:30:00-1260', '2026-03-04 11:30+',
];
type Case = [string, Record<string, unknown>, World, Record<string, string>];
const logs = (args: Record<string, unknown>, world: World = {}, files = DAY): Case => ['kangentic_tail_logs', args, world, files];
const crashes = (args: Record<string, unknown>, world: World = {}, files = CRASHES): Case => ['kangentic_get_recent_crashes', args, world, files];
const ipc = (args: Record<string, unknown>, world: World = {}, files = DAY): Case => ['kangentic_get_ipc_log', args, world, files];
const trees = (args: Record<string, unknown>, world: World = {}): Case => ['kangentic_list_worktrees', args, world, {}];

const CASES: Case[] = [
  logs({}), logs({ level: 'info' }), logs({ source: 'renderer' }), logs({ limit: 2 }), logs({ limit: 1, level: 'info' }), logs({ since: '2026-03-04T11:00:00Z' }), logs({ since: ' 2026-03-04T11:30:00+00:00 ' }),
  logs({ since: '2026-03-05' }), logs({ since: '' }), logs({ since: '  ', date: '2026-01-01' }), logs({ since: 'yesterday' }), logs({ date: '2026-03-01', since: '2027-01-01' }), logs({ date: '2026-03-01' }), logs({ date: '' }),
  ...SINCE.map((since) => logs({ since })), logs({}, {}, FORMS), logs({ since: '2026-03-04T11:20:00Z' }, {}, FORMS),
  logs({ date: '2026-03-02' }, {}, LONG), logs({ date: '../logs/2026-03-01' }), logs({ project: 'website' }), logs({ project: 'nope' }), logs({ project: 'nope', since: 'x' }), logs({}, REMOTE),
  ...['01', '02', '03', '04', '05'].map((day) => logs({ date: `2026-02-${day}` })), logs({}, { projectsFail: 'disk I/O error' }), logs({ project: 'x' }, { projectsFail: 'disk I/O error' }),
  crashes({}), crashes({}, {}, DAILY), crashes({ limit: 1 }), crashes({ limit: 3 }), crashes({ sinceTs: '2026-03-03T00:00:00Z' }), crashes({ sinceTs: '2030-01-01' }), crashes({ sinceTs: 'x' }), crashes({}, {}, {}), crashes({ project: 'Website' }, {}, {}), crashes({ project: 'Website' }), crashes({ project: 'nope' }),
  crashes({ sinceTs: '2030-01-01' }, {}, { '/config/logs/crashes/a.json': '{"ts":"2026-03-04T00:00:00.000Z"}' }), crashes({}, REMOTE), crashes({}, REMOTE, {}),
  ipc({}), ipc({ channel: 'task:list' }), ipc({ channel: '' }), ipc({ channel: 'none' }), ipc({ limit: 1 }), ipc({ since: '2026-03-04T09:00:00Z' }), ipc({ since: 'x' }), ipc({ date: '2026-03-03' }), ipc({ date: '2026-01-01', channel: 'c' }), ipc({ project: 'nope' }), ipc({}, REMOTE),
  trees({}), trees({ project: '' }), trees({ project: 'website' }), trees({ project: 'nope' }), trees({}, REMOTE), trees({}, { projects: [] }),
];
const files = (_name: string, _args: Record<string, unknown>, _world: World, given: Record<string, string>): Record<string, string> => given;
const now = '2026-03-04T23:59:59.999Z';
export default {
  diagnostics: { call: diagnose, files, now, platform: 'linux', inputs: CASES },
  'diagnostics-windows': { call: diagnose, files, now, platform: 'win32', timeZone: 'America/New_York', inputs: [logs({}), logs({ date: '2026-01-01' }), logs({ since: '2026-03-04T06:30:00' }), logs({ since: '2026-03-04 06:30' }), logs({ since: '2026-03-04 11:30Z' }), crashes({}), ipc({})] },
};
