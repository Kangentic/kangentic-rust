import { CodexCommandBuilder, codexEffortExecArgs, type CodexCommandOptions } from '../../../../../../../src/main/agent/adapters/codex/command-builder';
import { helpListsFlag, helpListsModelFlag } from '../../../../../../../src/main/agent/adapters/codex/help-features';
import * as hooks from '../../../../../../../src/main/agent/adapters/codex/hook-manager';
import { trustEntriesOf } from '../../../../../../../src/main/agent/adapters/codex/hook-trust';
import { migrateCodexProjectData } from '../../../../../../../src/main/agent/adapters/codex/project-relocation';
import { ensureWorktreeTrust, removeWorktreeTrust, sweepRemovedFolderTrust } from '../../../../../../../src/main/agent/adapters/codex/trust-manager';
import { resolveBridgeScript } from '../../../../../../../src/main/agent/shared/bridge-utils';
import type { PermissionMode, SessionIdHookLoadPhase } from '../../../../../../../src/shared/types';
import execHelp from '../../../../../../../tests/fixtures/codex-help/codex-0.171.0-exec-help.txt';
import help from '../../../../../../../tests/fixtures/codex-help/codex-0.171.0-help.txt';
import listed171 from '../../../../../../../tests/fixtures/codex-hooks/codex-0.171.0-hooks-list.json';
import listed176 from '../../../../../../../tests/fixtures/codex-hooks/codex-0.176.0-alpha.30-hooks-list.json';
import { each, onDisk, put, remove } from './disk';
import { placeNamed, type PlaceName } from './places';

interface RecordedFiles { files: Map<string, Buffer> }
const files = () => (globalThis as unknown as { portRecordFiles: RecordedFiles }).portRecordFiles.files;

type TrustStep = ['ensure' | 'remove', string, PlaceName] | ['sweep'] | ['move', string, string] | ['put', string, string];
const LONG = '\\\\?\\';
const table = (folder: string, body = 'trust_level = "trusted"') => `[projects.'${folder}']\n${body}\n`;
const trustRuns = (home: string, repo: string, slash: string): [string | null, TrustStep[]][] => {
  const inside = (...names: string[]) => [repo, ...names].join(slash);
  const worktree = inside('.kangentic', 'worktrees', 'task-1');
  const live = inside('.kangentic', 'worktrees', 'live');
  const forward = (folder: string) => folder.replaceAll('\\', '/');
  const moved = [home, 'moved'].join(slash);
  const ensure: TrustStep = ['ensure', worktree, 'here'];
  const drop: TrustStep = ['remove', worktree, 'here'];
  const move: TrustStep = ['move', repo, moved];
  const texts = [
    null, '', 'model = "gpt-5.5"', '# mine\nmodel = "gpt-5.5"\n\n[projects.\'/other/project\']\ntrust_level = "trusted"\n', table(worktree), table(worktree, 'trust_level = "untrusted"'), table(worktree, 'other = 1'), table(worktree, 'trust_level = "Trusted"'),
    table(repo), table(repo, 'trust_level = "untrusted"'), table(repo, "trust_level = 'untrusted'"), `[projects."${forward(worktree)}"]\ntrust_level = "untrusted"\n`, table(`${LONG}${worktree}`), table(`${worktree}${slash}`), table(worktree.toUpperCase()),
  ];
  const removals = [
    table(worktree, "trust_level = 'trusted'"), `${table(worktree, 'trust_level = "trusted"  # note\n')}\n${table(repo, "trust_level = 'trusted' # kept")}`, table(worktree, 'trust_level = "trusted"\nsome_future_key = 42'), table(worktree, 'trust_level = "untrusted"'), table(worktree, 'trust_level = \'trusted"'), table(worktree, ''),
    `a = 1\n\n\n${table(worktree)}\n\n[tui]\nx = 1\n`, `a = 1\r\n\r\n${table(worktree).replaceAll('\n', '\r\n')}[tui]\r\n`, `${table(worktree)}${table(worktree)}`, `x = 1\n${table(worktree)}  [tui]\n`, 'model = "gpt-5.5"\n', `${table(worktree, 'trust_level = "trusted"\n\n[projects.other]\ny = 1')}`,
  ];
  const swept = [worktree, live, `${LONG}${worktree}`, [home, 'checkout', '.kangentic', 'data', 'preview-projects', 'project-1'].join(slash), [home, 'user-folder-gone'].join(slash), [home, 'unmounted', '.kangentic', 'worktrees', 'task-1'].join(slash)];
  const moves = [
    table(repo), table(forward(repo)), `[projects."${forward(repo)}"]\ntrust_level = "trusted"\n`, `[projects."${repo.replaceAll('\\', '\\\\')}"]\r\nx = 1\r\n`, table(`${LONG}${repo}`), table(worktree), table(`${repo}2`), `${table(repo)}\n${table(moved)}`, `${table(repo)}\n${table(forward(moved))}`, `  [projects.'${repo}']  \n`,
    table(repo.toUpperCase()), 'model = "gpt-5.5"\n', `${table(repo)}${table(live)}${table('/other')}`,
  ];
  return [
    ...texts.map((text): [string | null, TrustStep[]] => [text, [ensure, ensure, drop]]), ...removals.map((text): [string, TrustStep[]] => [text, [drop]]),
    [null, [['ensure', repo, 'here'], ensure, drop]], ['a = 1', [ensure, drop, ensure, drop]], [null, [['ensure', inside('.kangentic', 'worktrees', "owner's-task"), 'here']]], [null, [['ensure', inside('x', '..', 'y'), 'here'], ['remove', `${inside('y')}${slash}`, 'here']]],
    [['model = 1', '', ...swept.map((folder) => table(folder)), table(inside('.kangentic', 'worktrees', 'deliberate'), 'trust_level = "untrusted"')].join('\n'), [['sweep'], ['sweep']]], ['model = 1\n', [['sweep']]], [null, [['sweep'], drop, move]],
    ...moves.map((text): [string, TrustStep[]] => [text, [move]]), [table(repo), [['move', repo, [home, "owner's-project"].join(slash)]]], [`[projects."${forward(repo)}"]\n`, [['move', repo, [home, "owner's-project"].join(slash)]]], [`[projects."${forward(repo)}"]\n`, [['move', repo, [home, 'a"b'].join(slash)]]],
    ...(['wsl', 'ssh'] as const).flatMap((place): [null, TrustStep[]][] => [...(slash === '\\' ? ['C:\\Users\\dev\\project\\.kangentic\\worktrees\\task-1'] : []), worktree].map((folder) => [null, [['ensure', folder, place], ['ensure', folder, place], ['ensure', folder.toLowerCase(), place], ['remove', folder, place]]])),
  ];
};
const changeTrust = onDisk(async (_text: string | null, steps: TrustStep[]) => {
  const answers: unknown[] = [];
  for (const step of steps) {
    if (step[0] === 'put') { put(step[1], step[2]); answers.push(null); }
    else if (step[0] === 'sweep') answers.push(await sweepRemovedFolderTrust());
    else if (step[0] === 'move') answers.push((await migrateCodexProjectData(step[1], step[2])) ?? null);
    else answers.push((await (step[0] === 'ensure' ? ensureWorktreeTrust : removeWorktreeTrust)(step[1], placeNamed(step[2]))) ?? null);
  }
  return answers;
});
const trustFiles = (home: string, repo: string) => (text: string | null): Record<string, string> => ({ [`${repo}/.kangentic/worktrees/live/a.txt`]: 'a', [`${home}/checkout/a.txt`]: 'a', ...(text === null ? {} : { [`${home}/.codex/config.toml`]: text }) });

/** A distro and a host have a config of their own, with their own paths in it. */
const placedRuns: [null, TrustStep[]][] = ([['wsl', '//wsl.localhost/Ubuntu/home/dev/.codex/config.toml', '/mnt/c/Users/dev/project'], ['ssh', 'C:/Users/dev/hosts/host-1/.codex/config.toml', '/home/dev/shop']] as const).flatMap(([place, config, seen]) => {
  const local = 'C:\\Users\\dev\\project';
  const untrusted = 'trust_level = "untrusted"';
  const worktree = '/.kangentic/worktrees/task-1';
  const tables = [table(seen, untrusted), table(seen), table(local, untrusted), table(`${seen}${worktree}`), table(`${seen}${worktree}`, untrusted), table(`${seen}${worktree}/`.toUpperCase()), `[projects."${seen}${worktree}"]\ntrust_level = "trusted"\n\n[tui]\nx = 1\n`];
  return tables.map((text): [null, TrustStep[]] => [null, [['put', config, text], ['ensure', `${local}${worktree.replaceAll('/', '\\')}`, place], ['remove', `${local}${worktree.replaceAll('/', '\\')}`, place]]]);
});

/** The hook program takes the place of `node <script>`, so the two are one word here. */
const asHook = (text: string) => text.replaceAll('node .kangentic/codex-event-bridge.cjs', 'HOOK');
const PLAIN_KEY = 'C:\\<session-flags>\\config.toml:stop:0:0';
const HASH = `sha256:${'a'.repeat(64)}`;
const STATE = hooks.codexHookStateOverride([{ key: PLAIN_KEY, hash: HASH }]);

const TAG = '7a1f2c3d-4b5e-4f60-8a71-92b3c4d5e6f7';
const URL = 'http://127.0.0.1:41000/mcp/p1/s1';
type Launch = Omit<CodexCommandOptions, 'cliTarget'>;
const launches = (cwd: string, slash: string): [Launch, PlaceName, string][] => {
  const events = [cwd, '.kangentic', 'sessions', 's1', 'events.jsonl'].join(slash);
  const base: Launch = { codexPath: 'codex', taskId: 'task-1', cwd, permissionMode: 'default' };
  const modes: PermissionMode[] = ['plan', 'dontAsk', 'default', 'acceptEdits', 'auto', 'bypassPermissions'];
  const features = [null, { modelOverride: true, approveForMe: true, execApproveForMe: false }, { modelOverride: true, approveForMe: false, execApproveForMe: true }];
  const mcp = { mcpServerEnabled: true, mcpServerUrl: URL, mcpServerToken: 'secret-token' };
  const hooked = { eventsOutputPath: events, codexHookStateOverride: STATE, codexHookSet: 'extended' as const };
  const everything = { ...mcp, sessionId: 'thr_1', prompt: 'Fix the "broken" test\nand $HOME `x` it\'s 100%', model: ' gpt 5 ', effort: ' high ', taskProcessTag: TAG, launchOptions: { disableApps: true } };
  const here = (launch: Partial<Launch>): [Launch, PlaceName, string] => [{ ...base, ...launch }, 'here', 'nat'];
  const kinds = [{}, { sessionId: 'thr_1', resume: true }, { nonInteractive: true }, { nonInteractive: true, sessionId: 'thr_1', resume: true }];
  const shells = [undefined, '', 'bash', 'pwsh', 'powershell', 'cmd.exe', 'fish', 'nu', 'wsl -d Ubuntu'];
  return [
    ...modes.flatMap((permissionMode) => features.flatMap((codexHelpFeatures) => kinds.map((kind) => here({ ...kind, permissionMode, codexHelpFeatures })))),
    ...modes.flatMap((permissionMode) => [false, true].map((nonInteractive) => here({ ...hooked, nonInteractive, permissionMode, codexHelpFeatures: features[nonInteractive ? 2 : 1] }))), here({ ...hooked, permissionMode: 'auto' }), here({ ...hooked, permissionMode: 'auto', nonInteractive: true, codexHelpFeatures: features[1] }), here({ ...hooked, permissionMode: 'auto', codexHelpFeatures: features[2] }),
    ...shells.flatMap((shell) => [here({ ...everything, shell }), here({ ...everything, ...hooked, resume: true, shell })]),
    here({ resume: true }), here({ sessionId: 'thr_1' }), here({ sessionId: '', model: '  ', effort: 'very high', prompt: '', launchOptions: { disableApps: false }, taskProcessTag: 'x' }), here({ effort: 'é' }), here({ effort: ' ' }), here({ effort: 'x-High_2' }), here({ codexPath: 'C:\\Program Files\\codex.cmd', shell: 'pwsh' }),
    here({ ...mcp, mcpServerEnabled: undefined }), here({ ...mcp, mcpServerEnabled: false }), here({ ...mcp, mcpServerUrl: '' }), here({ ...mcp, mcpServerToken: '' }), here({ eventsOutputPath: events }), here({ ...hooked, codexHookStateOverride: '' }), here({ codexHookStateOverride: STATE }), here({ ...hooked, codexHookSet: undefined }), here({ ...hooked, codexHookSet: 'base', projectRoot: [cwd, 'root'].join(slash) }),
    ...(['wsl', 'ssh'] as const).flatMap((place) => ['nat', 'mirrored'].flatMap((mode): [Launch, PlaceName, string][] => [[{ ...base, ...everything, ...hooked, shell: 'bash' }, place, mode], [{ ...base, ...mcp, shell: 'wsl -d Ubuntu' }, place, mode], [{ ...base, ...mcp, eventsOutputPath: `C:\\Users\\dev\\it's\\events.jsonl` }, place, mode]])),
  ];
};
const LEGACY = '[{"event":"Stop","command":"node \\"/x/event-bridge.js\\" /p/.kangentic/sessions/s/events.jsonl idle"},{"event":"Stop","command":"mine"}]';
const buildLaunch = (copyName: string) => onDisk((launch: Launch, place: PlaceName, networkingMode: string) => {
  const bridge = resolveBridgeScript('event-bridge');
  put(bridge.replaceAll('\\', '/'), 'the hook program');
  const target = placeNamed(place, {}, undefined, networkingMode);
  const builder = new CodexCommandBuilder();
  const { command, hooksPassed } = builder.buildCodexCommandWithHooks({ ...launch, cliTarget: target });
  remove(bridge.replaceAll('\\', '/'));
  for (const [file, bytes] of [...files()]) {
    if (file.endsWith('codex-event-bridge.cjs')) { files().delete(file); put(file.replace('codex-event-bridge.cjs', copyName), bytes.toString()); }
    if (file.endsWith('hook.sh')) put(file, `a script of ${bytes.length} bytes`);
  }
  return { command: asHook(command), hooksPassed, env: builder.buildCodexEnv({ ...launch, cliTarget: target }) };
});
const launchFiles = (cwd: string) => (): Record<string, string> => ({ [`${cwd}/.git/HEAD`]: 'ref: refs/heads/main\n', [`${cwd}/.git/info/exclude`]: '# git ls-files', [`${cwd}/.codex/hooks.json`]: LEGACY, [`${cwd}/root/.codex/hooks.json`]: LEGACY.replace(/,\{.*mine"\}/, '') });

const definitions = hooks.codexHookDefinitions();
const hook = (key: string, command: string, more: object = {}) => ({ key, source: 'sessionFlags', command, timeoutSec: 10, currentHash: HASH, ...more });
const listing = (listedHooks: unknown, more: object = {}) => ({ data: [{ cwd: 'x', hooks: listedHooks, warnings: [], errors: [], ...more }] });
const [first, second] = definitions.map(({ command }) => command);
const both = [hook('k2', second), hook('k1', first)];
const listings: unknown[] = [
  listing(both), listing([hook('k1', first), hook('k9', 'mine', { source: 'user' }), hook('k2', second)]), listing([hook('k1', first)]), listing(both, { warnings: ['clamped'] }), listing(both, { errors: [{ message: 'x' }] }), listing([hook('k1', first, { timeoutSec: 3 }), hook('k2', second)]), listing([...both, hook('k3', first)]), listing([...both, hook('k3', 'other')]),
  listing([hook('k1', first, { currentHash: 7 }), hook('k2', second)]), listing([hook('k1', first, { key: null }), hook('k2', second)]), listing('x'), listing(both, { warnings: undefined }), listing(both, { errors: null }), listing([null, ...both]), listing([]), { data: [] }, { data: [...listing([both[0]]).data, ...listing([both[1]]).data] }, { data: 'x' }, {}, null, 'x', [], { data: [null] },
];

const EVENTS = '/home/dev/project/session/events.jsonl';
const COPY = '/home/dev/project/.kangentic/codex-event-bridge';
const loadFiles = [{}, { [EVENTS]: '' }, { [EVENTS]: ' \n' }, { [EVENTS]: '{"type":"session_start"}\n' }, { [EVENTS]: '', [COPY]: 'x' }, { [`${EVENTS}/a`]: 'x', [COPY]: 'x' }, { [COPY]: 'x' }, { '/home/dev/project/session/a': 'x', [COPY]: 'x' }, { '/home/dev/project/session/a': 'x' }];
type LoadPlace = 'ssh' | 'wsl' | null;

const legacyFiles = [LEGACY, LEGACY.replace(/,\{.*mine"\}/, ''), '[{"event":"Stop","command":"mine"}]', '[]', '{"hooks":{}}', 'no json', '[{"event":"Stop"},{"command":"node /x/event-bridge.js"}]', '[{"command":"node C:\\\\p\\\\.kangentic\\\\event-bridge.js a"},{"command":"node event-bridge.js"},{"command":"sh .kangentic/codex-wsl-hook.sh event idle"},{"command":"node activity-bridge.js .kangentic"}]', null, '[{"event":"Stop"},{"command":"node /p/.kangentic/event-bridge.js"}]', '[{"command":5},"x",{"command":"node .kangentic/event-bridge.js"}]', '[null,{"command":"node .kangentic/event-bridge.js"}]'];
const legacyFile = '/home/dev/project/.codex/hooks.json';

export default {
  'codex-help-lists-flag': { call: (text: string, flag: string) => ({ flag: helpListsFlag(text, flag), model: helpListsModelFlag(text) }), inputs: [help, execHelp, '', '--model', '  -m, --model <MODEL>', '\t--approve-for-me,', '  --approve-for-me-too', 'x --approve-for-me', '      --approve-for-me=<X>', '-m,--model x', '--models', '  --model\u2028', '  -m <MODEL>', '  -m MODEL', '        --approve-for-me', '         --approve-for-me'].flatMap((text) => ['--approve-for-me', '--sandbox'].map((flag) => [text, flag])) as [string, string][] },
  'codex-hook-definitions': { call: (runner: hooks.CodexHookRunner, hookSet: hooks.CodexHookSet, approvalWait: boolean) => ({ definitions: hooks.codexHookDefinitions(runner, hookSet).map(({ command, timeoutSeconds, override }) => ({ command: asHook(command), timeoutSeconds, override: asHook(override) })), overrides: hooks.buildCodexHookOverrides(runner, hookSet, { approvalWait }).map(asHook) }), inputs: (['node', 'wsl'] as const).flatMap((runner) => (['extended', 'base'] as const).flatMap((hookSet) => [true, false].map((wait) => [runner, hookSet, wait]))) as [hooks.CodexHookRunner, hooks.CodexHookSet, boolean][] },
  'codex-hook-state': { call: hooks.codexHookStateOverride, inputs: each<{ key: string; hash: string }[]>([[], [{ key: PLAIN_KEY, hash: HASH }], [{ key: PLAIN_KEY, hash: HASH }, { key: 'b', hash: HASH }], ...['"', '%', '`', '$', "'", '\r', '\n', '\u2028', 'é '].map((character) => [{ key: PLAIN_KEY, hash: HASH }, { key: `a${character}b`, hash: HASH }]), [{ key: '', hash: HASH }], ...['md5:abc', HASH.toUpperCase(), `${HASH}0`, HASH.slice(0, -1), `${HASH}\n`, 'sha256:'].map((hash) => [{ key: 'k', hash }])]) },
  'codex-hook-trust-entries': { call: (result: unknown, passed: hooks.CodexHookDefinition[]) => trustEntriesOf(result, passed), inputs: [...listings.map((result) => [result, definitions.slice(0, 2)]), ...[listed171, listed176].flatMap((captured) => [definitions, hooks.codexHookDefinitions('node', 'base'), hooks.codexHookDefinitions('wsl')].map((passed) => [(captured as { result: unknown }).result, passed]))] as [unknown, hooks.CodexHookDefinition[]][] },
  'codex-hook-load': {
    platform: 'linux', files: (found: Record<string, string>) => found,
    call: onDisk((_found: Record<string, string>, eventsOutputPath: string | null, cliTargetKind: LoadPlace, phase: SessionIdHookLoadPhase) => {
      const copy = files().get(COPY);
      if (copy) { files().delete(COPY); files().set(`${COPY}.cjs`, copy); }
      return hooks.readCodexHookLoadEvidence({ cwd: '/home/dev/project', eventsOutputPath, cliTargetKind, phase });
    }),
    inputs: loadFiles.flatMap((found) => ([null, 'wsl', 'ssh'] as const).flatMap((place) => (['window', 'outcome'] as const).map((phase) => [found, EVENTS, place, phase]))).concat([[loadFiles[3], null as never, null, 'window'], [loadFiles[3], '', null, 'window']]) as [Record<string, string>, string | null, LoadPlace, SessionIdHookLoadPhase][],
  },
  'codex-legacy-hooks': { platform: 'linux', files: (text: string | null): Record<string, string> => (text === null ? {} : { [legacyFile]: text }), call: onDisk((_text: string | null) => { hooks.removeHooks('/home/dev/project'); return null; }), inputs: each(legacyFiles) },
  'codex-trust-changes-linux': { platform: 'linux', files: trustFiles('/home/dev', '/home/dev/repo'), call: changeTrust, inputs: trustRuns('/home/dev', '/home/dev/repo', '/') },
  'codex-trust-changes-win32': { platform: 'win32', files: trustFiles('C:/Users/dev', 'C:/Users/dev/repo'), call: changeTrust, inputs: [...trustRuns('C:\\Users\\dev', 'C:\\Users\\dev\\repo', '\\'), ...placedRuns] },
  'codex-command-linux': { platform: 'linux', files: launchFiles('/home/dev/project'), call: buildLaunch('codex-event-bridge'), inputs: launches('/home/dev/project', '/') },
  'codex-command-win32': { platform: 'win32', files: launchFiles('C:/Users/dev/project'), call: buildLaunch('codex-event-bridge.exe'), inputs: launches('C:\\Users\\dev\\project', '\\') },
  'codex-effort-args': { call: codexEffortExecArgs, inputs: each<string | null>([null, '', ' ', 'high', ' high\n', 'very high', 'x"y', 'a_B-9']) },
};
