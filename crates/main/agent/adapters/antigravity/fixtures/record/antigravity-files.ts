// What Antigravity's adapter reads and writes, over the recorder's files in memory.
import { AntigravityAdapter } from '../../../../../../../src/main/agent/adapters/antigravity/antigravity-adapter';
import { resetAntigravityCapabilityCacheForTests, setAntigravityHelpFeaturesForTests } from '../../../../../../../src/main/agent/adapters/antigravity/capability-discovery';
import { buildHooks, filterOurHooks, removeHooks, spaceFreeAgentsToken, wslAgentsHookCommand, type AntigravityHooksFile } from '../../../../../../../src/main/agent/adapters/antigravity/hook-manager';
import { migrateAntigravityProjectData } from '../../../../../../../src/main/agent/adapters/antigravity/project-relocation';
import { ensureWorkspaceTrust, removeWorkspaceTrust } from '../../../../../../../src/main/agent/adapters/antigravity/trust-manager';
import type { SessionIdHookLoadPhase, StoredCliTarget } from '../../../../../../../src/shared/types';
import { appFiles, each, inApp, mcp, MODES, orThrows, placeOf, PROMPT, SHELLS, whole, type Options, type PlaceName, type System } from './app';

const json = JSON.stringify;
const ID = '6f0c1a52-4c1e-4b6e-9d7f-0a1b2c3d4e5f';
const OTHER = '11111111-2222-4333-8444-555555555555';
type Files = Record<string, string>;
type Features = { sessionSettings: boolean; modes: string[] } | null;
type Launch = [options: Options, place: PlaceName, features: Features, files: Files];

const own = (event: string) => ({ type: 'command', command: `node event-bridge.cjs ../.kangentic/e.jsonl ${event}` });
const users = { type: 'command', command: './notify.sh' };
const roots: Record<string, unknown>[] = [
  {}, { 'kangentic-events': { Stop: [users] }, renamed: { Stop: [own('idle')] }, mine: { Stop: [users] } }, { mixed: { x: 1, PreInvocation: [users, own('prompt')], enabled: true, Stop: [own('idle')], SessionStart: null } }, { off: { enabled: false } }, { allOurs: { PreInvocation: [own('prompt')], Stop: [own('idle')] } },
  { groups: { PreToolUse: [{ matcher: 'a', hooks: [own('tool_start')] }, { matcher: 'b', extra: 1, hooks: [own('tool_start'), users] }, { matcher: 'c' }, 5], PostToolUse: [{ hooks: [users] }] } }, { onlyGroup: { PostToolUse: [{ matcher: '*', hooks: [own('tool_end')] }] } },
  { '10': { Stop: [users] }, b: 'text', '9': 5, c: [], d: true }, { odd: { Stop: [{ type: 'command' }, 7, { command: 5 }] } }, { 'kangentic-old': null, x: { PostInvocation: [own('x'), users] } },
  // Falsy where a list belongs.
  { mine: { SessionStart: false } }, { mine: { Stop: '' } }, { mine: { Stop: 0, PreInvocation: [users] } }, { mine: { PostInvocation: false, Stop: [own('idle')] } }, { mine: { Stop: '', PreInvocation: [own('prompt')] } }, { mine: false, other: { Stop: [users] }, zero: 0, empty: '' },
];
const malformed: Record<string, unknown>[] = [{ bad: null }, { bad: { Stop: 'x' } }, { bad: { Stop: [null] } }, { bad: { PreToolUse: {} } }, { bad: { PreToolUse: [null] } }, { bad: { PreToolUse: [{ hooks: 'x' }] } }, { bad: { PreToolUse: false } }, { bad: { PostToolUse: 0 } }, { bad: { PreToolUse: '' } }];

const launches = (system: System): Launch[] => {
  const here = (linux: string, windows: string) => (system === 'win32' ? windows : linux);
  const cwd = here('/work/my app', 'C:\\work\\my app');
  const root = cwd.replaceAll('\\', '/');
  const settings = here('/home/dev', 'C:/Users/dev') + '/.gemini/antigravity-cli/settings.json';
  const session = here('/sessions/s1', 'C:\\sessions\\s1');
  const sep = here('/', '\\');
  const base = { agentPath: here('/opt/my apps/agy', 'C:\\Program Files\\agy.exe'), cwd };
  const wired = { eventsOutputPath: session + sep + 'events.jsonl', statusOutputPath: session + sep + 'status.json' };
  const git = { [`${root}/.git/HEAD`]: 'ref: refs/heads/main\n' };
  const all: Features = { sessionSettings: true, modes: ['plan', 'accept-edits', 'auto'] };
  const on = (options: Options, features: Features = null, files: Files = {}, place: PlaceName = 'here'): Launch => [{ ...base, ...options }, place, features, files];
  const saved = (value: unknown) => ({ [settings]: json(value) });
  return [
    ...SHELLS.flatMap((shell) => [on({ shell, prompt: PROMPT, model: ' my model ', effort: ' low' }), on({ shell, sessionId: ID, resume: true, prompt: 'go', nonInteractive: true })]),
    ...MODES.flatMap((permissionMode) => [on({ permissionMode }), on({ permissionMode }, all)]),
    on({ sessionId: ID }), on({ sessionId: '', resume: true, model: ' ', effort: '', prompt: '' }),
    on({ ...wired, ...mcp, shell: 'bash' }, all, git), on({ ...wired, ...mcp, shell: 'powershell' }, all, { ...git, [`${root}/.agents/hooks.json`]: json({ mine: { Stop: [users] } }) }), on({ ...wired }, null, git), on({ ...wired }, { sessionSettings: false, modes: [] }), on({ statusOutputPath: wired.statusOutputPath }, all), on({ ...mcp }, all, git),
    ...['not json {', '"text"', '[]'].map((text) => on({ eventsOutputPath: wired.eventsOutputPath }, null, { [`${root}/.agents/hooks.json`]: text })), ...malformed.slice(0, 2).map((hooks) => on({ eventsOutputPath: wired.eventsOutputPath }, null, { [`${root}/.agents/hooks.json`]: json(hooks) })),
    on({ eventsOutputPath: wired.eventsOutputPath }, null, { [`${root}/.agents/hooks.json`]: json({ mine: { SessionStart: false, Stop: [users] }, off: false }) }), on({ ...wired, eventsOutputPath: '' }, all),
    on({ statusOutputPath: wired.statusOutputPath }, all, { [settings]: '{"big":1e999,"text":"1e999","permissions":{"deny":["a"]}}' }),
    ...[{ mcpServerEnabled: false }, { mcpServerEnabled: true }, { mcpServerUrl: '' }, { mcpServerToken: undefined }].map((options) => on({ ...mcp, ...options })),
    ...[{ z: 1, agentMode: 'plan', permissions: { deny: ['a'], allow: ['b'] }, trustedWorkspaces: ['/a'], toolPermission: null, enableTerminalSandbox: false }, { permissions: { allow: ['mcp(kangentic_kangentic/*)'] } }, { permissions: { allow: 'x' } }, { permissions: { allow: null } }, { permissions: {} }, { permissions: null }, { permissions: ['x'] }, { permissions: 'x' }, ['x']]
      .map((value) => on({ ...mcp, statusOutputPath: wired.statusOutputPath }, all, saved(value))),
    on({ statusOutputPath: wired.statusOutputPath }, all, saved({ permissions: { deny: ['a'] } })), on({ statusOutputPath: here('/my sessions/s1/status.json', 'C:\\my sessions\\s1\\status.json') }, all),
    ...(system === 'win32' ? (['distro', 'host'] as PlaceName[]).flatMap((place) => [
      on({ ...wired, ...mcp, shell: 'bash', cwd: 'C:\\shop\\app' }, all, { 'C:/shop/app/.git/HEAD': '' }, place), on({ ...wired, ...mcp, cwd: 'C:\\shop\\app', prompt: PROMPT, shell: 'bash' }, null, {}, place), on({ ...mcp, statusOutputPath: wired.statusOutputPath, cwd: 'C:\\shop\\app' }, all, {}, place), on({ ...mcp, cwd: 'C:\\shop\\app' }, all, {}, place), on({ ...wired, eventsOutputPath: '', cwd: 'C:\\shop\\app' }, all, {}, place),
    ]) : []),
  ];
};

const launch = (options: Options, place: PlaceName, features: Features) => inApp(() => {
  resetAntigravityCapabilityCacheForTests();
  if (features) setAntigravityHelpFeaturesForTests(options.agentPath as string, features);
  const adapter = new AntigravityAdapter();
  const given = whole(options, place, '/usr/bin/agy');
  return orThrows(() => ({ command: adapter.buildCommand(given), env: adapter.buildEnv(given) }));
});
const recordLaunches = (platform: System) => ({ platform, files: (...[, , , files]: Launch) => ({ ...appFiles(platform), ...files }), call: launch, inputs: launches(platform) });

type Trust = [action: 'ensure' | 'remove' | 'migrate', folder: string, other: string, place: PlaceName, settings: string | null, conversations: string | null];
const trusts = (system: System): Trust[] => {
  const folder = system === 'win32' ? 'C:\\Shop\\App' : '/shop/App';
  const variants = [folder, folder.toLowerCase(), folder.replaceAll('\\', '/') + '//', folder + 'x'];
  const moved = folder + '-moved';
  const lists = [null, '{', '[]', 'null', '{}', json({ trustedWorkspaces: 'x' }), json({ a: 1, trustedWorkspaces: ['/other', 5, folder.toLowerCase(), folder], b: 2 }), json({ trustedWorkspaces: [folder.replaceAll('\\', '/') + '/', moved] }), '{"big":-1e999,"trustedWorkspaces":["/other"]}'];
  const change = (action: 'ensure' | 'remove', places: PlaceName[]) => places.flatMap((place) => [...lists.map((settings): Trust => [action, folder, '', place, settings, null]), ...variants.map((name): Trust => [action, name, '', place, json({ trustedWorkspaces: [folder] }), null])]);
  const maps = [null, '{', '[]', json({ x: ID }), json({ [folder]: ID, z: OTHER }), json({ [folder.toLowerCase()]: ID, [folder]: OTHER, [moved]: 'old', z: 5 })];
  return [
    ...change('ensure', system === 'win32' ? ['here', 'distro', 'host'] : ['here']), ...change('remove', system === 'win32' ? ['here', 'distro', 'host'] : ['here']),
    ...lists.map((settings): Trust => ['migrate', folder, moved, 'here', settings, null]), ...maps.map((conversations): Trust => ['migrate', folder, moved, 'here', null, conversations]), ['migrate', folder, folder + '/', 'here', json({ trustedWorkspaces: [folder] }), json({ [folder]: ID })],
  ];
};
const trustFiles = (...[, , , place, settings, conversations]: Trust): Files => {
  const root = `${place === 'distro' ? '//wsl.localhost/Ubuntu/home/dev' : place === 'host' ? 'C:/mirror' : process.platform === 'win32' ? 'C:/Users/dev' : '/home/dev'}/.gemini/antigravity-cli`;
  return { ...(settings === null ? {} : { [`${root}/settings.json`]: settings }), ...(conversations === null ? {} : { [`${root}/cache/last_conversations.json`]: conversations }) };
};
const trust = (...[action, folder, other, place]: Trust) => inApp(() => (action === 'ensure' ? ensureWorkspaceTrust(folder, placeOf(place)) : action === 'remove' ? removeWorkspaceTrust(folder, placeOf(place)) : migrateAntigravityProjectData(folder, other)));

const spawned = Date.UTC(2026, 0, 1);
type Store = [conversations: string[] | null, map: string | null, target: StoredCliTarget | null, spawnedAt: number | null, claimed: string[]];
const distro = { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu' } as unknown as StoredCliTarget;
const host = { kind: 'ssh', hostId: 'host-a', home: '/home/dev', shellName: 'bash', localHome: 'C:\\mirror', roots: [], linuxCliPath: 'agy' } as unknown as StoredCliTarget;
const CWD = 'C:\\Shop\\App';
const stores: Store[] = [
  [null, null, null, spawned, []], [[], null, null, spawned, []], [[ID], null, null, spawned, []], [[ID], json({ [CWD]: ID }), null, spawned, []], [[ID], json({ 'c:/shop/app/': ID }), null, spawned, []], [[ID], json({ '/other': ID }), null, spawned, []], [[ID, OTHER], json({ '/other': ID }), null, spawned, []],
  [[ID], json({ [CWD]: ID }), null, spawned, [ID]], [[ID, OTHER], json({ '/other': OTHER, x: 5 }), null, spawned, [ID]], [[ID], json({ [CWD]: ID }), null, spawned + 1000, []], [[ID], json({ [CWD]: ID }), null, spawned + 1001, []], [[ID], json({ [CWD]: ID }), null, null, []], [[ID], '[]', null, spawned, []], [[ID], json({ [CWD]: ID, '/other': ID }), null, spawned, []],
  [[ID], json({ [CWD]: ID }), host, spawned, []], [['x', `${ID}.db-wal`], null, null, spawned, []],
  ...['/mnt/c/Shop/App', '/mnt/c/shop/app', CWD].map((folder): Store => [[ID], json({ [folder]: ID }), distro, spawned, []]), [[ID], null, distro, spawned, []], [null, null, distro, spawned, []], ...[30_000, 30_001].map((late): Store => [[ID], json({ '/mnt/c/Shop/App/': ID }), distro, spawned + late, []]),
];

type Load = [events: string | null, hooks: string | null, target: 'wsl' | 'ssh' | null, phase: SessionIdHookLoadPhase | null, eventsPath: string | null];
const EVENTS = '/work/.kangentic/sessions/s1/events.jsonl';
const hooksNaming = (word: string) => json({ 'kangentic-events': { PreToolUse: [{ hooks: [{ command: `node x ${word} tool_start` }] }], Stop: [{ command: 5 }] } });
const loads: Load[] = [
  ['{}\n', null, null, null, EVENTS], [' \n', null, null, null, EVENTS], [null, null, null, null, EVENTS], [null, null, null, null, null], [null, null, null, null, ''], ['x', null, 'ssh', null, EVENTS], ['x', null, 'wsl', null, EVENTS], [null, hooksNaming('env:KANGENTIC_EVENTS_PATH'), 'wsl', 'window', EVENTS],
  [null, hooksNaming('env:KANGENTIC_EVENTS_PATH'), null, 'window', EVENTS], [null, hooksNaming('env:KANGENTIC_EVENTS_PATH'), null, 'outcome', EVENTS], [null, hooksNaming('../.kangentic/sessions/s1/events.jsonl'), null, null, EVENTS], [null, hooksNaming('../.kangentic/sessions/s2/events.jsonl'), null, null, EVENTS],
  ...['{', '[]', 'null', '{}', '{"kangentic-events":null}', '{"kangentic-events":{}}', '{"kangentic-events":{"Stop":[{"command":"node\\u00a0env:KANGENTIC_EVENTS_PATH"}]}}', '{"kangentic-events":{"Stop":{"command":"node env:KANGENTIC_EVENTS_PATH"}}}', '{"kangentic-events":{"PreToolUse":{"hooks":{"command":"node env:KANGENTIC_EVENTS_PATH"}}}}'].map((hooks): Load => [null, hooks, null, null, EVENTS]), [null, null, null, null, '/gone/events.jsonl'],
];

const tokens = (platform: System) => ({
  platform,
  call: spaceFreeAgentsToken,
  inputs: (platform === 'win32'
    ? [['C:\\repo\\ws', 'D:\\shared\\x.cjs'], ['C:\\repo\\my ws', 'C:\\repo\\my ws\\.kangentic\\x.cjs'], ['C:\\repo\\ws', 'C:\\repo\\my ws\\x.cjs'], ['C:\\repo', 'D:\\my dir\\x.cjs'], ['C:\\Repo', 'c:\\repo\\.agents\\x']]
    : [['/repo/ws', '/repo/ws/.kangentic/x'], ['/repo/ws', '/repo/other project/x'], ['/my repo/ws', '/my repo/ws/x'], ['/a', '/b/c']]) as [string, string][],
});

export default {
  'agy-launch-linux': recordLaunches('linux'),
  'agy-launch-win32': recordLaunches('win32'),
  'agy-trust-linux': { platform: 'linux' as const, files: trustFiles, call: trust, inputs: trusts('linux') },
  'agy-trust-win32': { platform: 'win32' as const, files: (...given: Trust) => trustFiles(...given), call: trust, inputs: trusts('win32') },
  'agy-hooks-filter': { platform: 'linux' as const, call: (root: AntigravityHooksFile) => orThrows(() => filterOurHooks(root)), inputs: each([...roots, ...malformed]) as [AntigravityHooksFile][] },
  'agy-hooks-build': {
    platform: 'linux' as const,
    call: (root: AntigravityHooksFile, elsewhere: boolean) => inApp(() => buildHooks('B', 'E', root, elsewhere ? (type, ...directives) => wslAgentsHookCommand('S', type, ...directives) : undefined)),
    inputs: [[{}, false], [{}, true], [roots[1], false]] as [AntigravityHooksFile, boolean][],
  },
  'agy-hooks-remove': {
    platform: 'linux' as const,
    files: (hooks: string | null, others: string[]) => ({ '/work/readme': '', ...(hooks === null ? {} : { '/work/.agents/hooks.json': hooks }), ...Object.fromEntries(others.map((file) => [`/work/.agents/${file}`, 'x'])) }),
    call: (_hooks: string | null, _others: string[]) => removeHooks('/work'),
    inputs: [
      [null, []], ['{', ['plugins/kangentic/plugin.json']], ['[]', []], ...[...roots, malformed[0]].map((root) => [json(root), ['plugins/kangentic/mcp_config.json']]), [json(roots[4]), ['plugins/theirs/x', 'plugins/kangentic/x']], [json(roots[4]), ['rules.md', 'plugins/kangentic/x']],
    ] as [string | null, string[]][],
  },
  'agy-space-free-linux': tokens('linux'),
  'agy-space-free-win32': tokens('win32'),
  'agy-store': {
    platform: 'win32' as const,
    files: (...[conversations, map, target]: Store): Files => {
      const root = `${target?.kind === 'wsl' ? '//wsl.localhost/Ubuntu/home/dev' : 'C:/Users/dev'}/.gemini/antigravity-cli`;
      return { 'C:/Shop/App/x': '', ...Object.fromEntries((conversations ?? []).map((id) => [`${root}/conversations/${id}.db`, ''])), ...(conversations ? { [`${root}/conversations/readme`]: '' } : {}), ...(map === null ? {} : { [`${root}/cache/last_conversations.json`]: map }) };
    },
    call: (...[, , cliTarget, spawnedAt, claimed]: Store) => inApp(() => new AntigravityAdapter().runtime.sessionId?.storeEvidence?.({ cwd: CWD, cliTarget, spawnedAt: spawnedAt === null ? undefined : new Date(spawnedAt), claimedSessionIds: new Set(claimed) } as never)),
    inputs: stores,
  },
  'agy-hook-load': {
    platform: 'linux' as const,
    files: (events: string | null, hooks: string | null): Files => ({ '/work/.kangentic/sessions/s1/settings.json': '', ...(events === null ? {} : { [EVENTS]: events }), ...(hooks === null ? {} : { '/work/.agents/hooks.json': hooks }) }),
    call: (...[, , kind, phase, eventsOutputPath]: Load) => new AntigravityAdapter().runtime.sessionId?.hookLoadEvidence?.({ cwd: '/work', eventsOutputPath, cliTarget: kind && (kind === 'wsl' ? distro : host), phase: phase ?? undefined } as never),
    inputs: loads,
  },
};
