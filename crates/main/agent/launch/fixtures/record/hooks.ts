import fs from 'node:fs';
import os from 'node:os';
import * as background from '../../../../../../src/main/agent/shared/background-command-hooks';
import type { CliPlace } from '../../../../../../src/main/agent/shared/cli-target';
import * as design from '../../../../../../src/main/agent/shared/design-edit-hook';
import type { HookShell } from '../../../../../../src/main/agent/shared/hook-utils';
import * as mcp from '../../../../../../src/main/agent/shared/kangentic-mcp-server';
import * as plan from '../../../../../../src/main/agent/shared/plan-approval-hook';
import { wslHookPaths } from '../../../../../../src/main/agent/shared/wsl-hook-transport';
import type { BackgroundCommandSpec } from '../../../../../../src/shared/agent/background-command-spec';

const linux = 'linux' as const;
const windows = 'win32' as const;
const each = <Value>(values: Value[]): [Value][] => values.map((value) => [value]);

const shells: HookShell[] = ['sh-or-powershell', 'cmd', 'bare-tokens'];
/** The program takes the place of `node <script>`, so what follows the script is what the two have in common. */
const argumentsOf = (command: string | null, script: string) => command && command.slice(command.indexOf(script) + script.length).replace(/^\.js"? /, '');

const spec: BackgroundCommandSpec = {
  launch: { toolField: 'tool_name', tools: ['Bash', 'mcp__a.b(c)|d'], when: [{ path: ['tool_input', 'run_in_background'], equals: true }], unless: [], idSources: [{ path: ['tool_response', 'id'] }], commandPath: ['tool_input', 'command'] },
  stop: { toolField: 'tool_name', tools: ['KillShell'], when: [], unless: [], idSources: [{ path: ['tool_input', 'shell_id'] }] },
  hintReply: { context: 'caf\u00e9 {{shellId}}' },
};
const specs: BackgroundCommandSpec[] = [spec, { launch: spec.launch }, { ...spec, stop: undefined, hintReply: null }];

const url = 'http://127.0.0.1:4100/mcp/p/s';
type McpOptions = Parameters<typeof background.offersMarkBackgroundService>[0];
const offers: [McpOptions, boolean][] = [
  [{ mcpServerEnabled: true, mcpServerToken: 't', mcpServerUrl: url }, true], [{ mcpServerToken: 't', mcpServerUrl: url }, true], [{ mcpServerEnabled: false, mcpServerToken: 't', mcpServerUrl: url }, true], [{ mcpServerEnabled: true, mcpServerUrl: url }, true], [{ mcpServerEnabled: true, mcpServerToken: '', mcpServerUrl: url }, true],
  [{ mcpServerEnabled: true, mcpServerToken: 't', mcpServerUrl: 'http://127.0.0.1:4100/mcp/p/workflow-1' }, false], [{ mcpServerEnabled: true, mcpServerToken: 't' }, false],
] as [McpOptions, boolean][];

const places: Record<string, CliPlace | null> = {
  here: null,
  nat: { kind: 'wsl', distro: 'Ubuntu', facts: { distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', interactivePath: '/usr/bin', env: {}, networkingMode: 'nat' } },
  ssh: { kind: 'ssh', hostId: 'host-1', home: '/home/dev', shellName: 'bash', localHome: '', roots: [{ local: 'C:\\shop', host: '/home/dev/shop' }] },
};
places.mirrored = { ...(places.nat as Extract<CliPlace, { kind: 'wsl' }>), facts: { ...(places.nat as Extract<CliPlace, { kind: 'wsl' }>).facts, networkingMode: 'mirrored' } };

const fileChangeTools = [{ tool: 'Edit', pathField: 'file_path' }, { tool: 'NotebookEdit', pathField: 'notebook_path' }];
const editSpec = (editFolders: string[], place: string, temp: string, realTemps: Record<string, string>) => {
  const { tmpdir } = os;
  const realpath = fs.realpathSync as unknown as { native?: (path: string) => string };
  const { native } = realpath;
  os.tmpdir = () => temp;
  realpath.native = (path) => {
    if (!(path in realTemps)) throw new Error(`ENOENT: ${path}`);
    return realTemps[path];
  };
  try {
    const built = design.designEditSpec({ editFolders, fileChangeTools, place: places[place], reply: (reason) => ({ deny: reason }) });
    return { spec: built, matcher: design.designEditMatcher(built) };
  } finally {
    os.tmpdir = tmpdir;
    realpath.native = native;
  }
};
const macTemp = '/var/folders/x/T';
const macTemps = { [macTemp]: `/private${macTemp}`, '/tmp': '/private/tmp' };
const windowsTemp = 'C:\\Users\\DEV~1\\Temp';
const windowsTemps = { [windowsTemp]: 'C:\\Users\\developer\\Temp' };

const planSpec: plan.PlanApprovalHookSpec = { toolField: 'tool_name', tool: 'ExitPlanMode', inputField: 'tool_input', reply: { input: plan.PLAN_APPROVAL_TOOL_INPUT, mode: plan.PLAN_APPROVAL_MODE, n: [1, null, true] }, modes: { bypassPermissions: 'yolo', default: 'ask' } };
const { modes: _modes, ...planSpecWithoutModes } = planSpec;
const toolSpec: plan.PlanToolApprovalHookSpec = {
  toolField: 'tool_name', modeField: 'permission_mode', modes: ['plan'], tools: ['mcp__a'], prefixes: ['mcp__b__'], excludedTools: ['mcp__b__delete'], excludedPrefixes: ['mcp__b__x'],
  inputJudgedTools: [{ tool: 'Artifact', inputField: 'tool_input', actionField: 'action', allow: ['publish'], whenMissing: 'publish' }, { tool: 'Other', inputField: 'tool_input', actionField: 'action', allow: [], whenMissing: null }], reply: 'ok',
};
const { inputJudgedTools: _judged, ...toolSpecWithoutJudged } = toolSpec;
type PlanCommand = [HookShell, string, string, plan.PlanApprovalHookSpec | plan.PlanToolApprovalHookSpec];
const planSpecs = [planSpec, planSpecWithoutModes, toolSpec, toolSpecWithoutJudged];

const server = (place: string, directory: string) => mcp.kangenticMcpServer({ url, token: 'secret', place: places[place], directory });

export default {
  'background-hooks': {
    call: (given: BackgroundCommandSpec, hintCommand: string | null) => ({
      launch: background.backgroundLaunchDirective(given), stop: background.backgroundStopDirectives(given), hint: background.backgroundShellHintSpecOf(given), matcher: background.backgroundToolMatcher(given.launch.tools), entries: background.nestedBackgroundShellHintEntries(given, hintCommand),
    }),
    inputs: specs.flatMap((given) => [null, '', 'hint --x'].map((command) => [given, command])) as [BackgroundCommandSpec, string | null][],
  },
  'background-tool-matcher': { call: background.backgroundToolMatcher, inputs: each([[], ['Bash'], ['a-b/c#', '.*+?^${}()|[]\\', '\u00e9 x']]) },
  'mark-service-offer': { call: (options: McpOptions, _namesTaskSession: boolean) => background.offersMarkBackgroundService(options), inputs: offers },
  'background-hint-arguments': {
    platform: windows,
    call: (options: McpOptions, _namesTaskSession: boolean, given: BackgroundCommandSpec, shell: HookShell) => argumentsOf(background.backgroundShellHintCommandFor(options, given, shell, 'C:/app/background-shell-hint-bridge.js'), 'background-shell-hint-bridge'),
    inputs: [offers[0], offers[2]].flatMap(([options, names]) => specs.map((given, index) => [options, names, given, shells[index]])) as [McpOptions, boolean, BackgroundCommandSpec, HookShell][],
  },
  'background-hint-wsl': {
    platform: windows,
    call: (options: McpOptions, _namesTaskSession: boolean, given: BackgroundCommandSpec) => background.wslBackgroundShellHintCommandFor(options, given, wslHookPaths('C:\\p\\s1'), places.nat as CliPlace),
    inputs: [offers[0], offers[2]].flatMap(([options, names]) => specs.map((given) => [options, names, given])) as [McpOptions, boolean, BackgroundCommandSpec][],
  },
  'design-edit-spec-win32': {
    platform: windows,
    files: { 'C:/p/a': '' },
    call: editSpec,
    inputs: [
      [['C:\\shop\\.kangentic\\drawings\\t', 'C:\\shop\\b'], 'here', windowsTemp, windowsTemps], [['C:\\shop\\d'], 'here', windowsTemp, {}], [['C:\\shop\\d'], 'here', 'C:\\Temp', { 'C:\\Temp': 'C:/Temp' }], [['C:\\Users\\developer\\Temp\\shop\\d'], 'here', windowsTemp, windowsTemps], [['c:\\users\\dev~1\\temp\\..cache\\d'], 'here', windowsTemp, {}], [['C:\\Users\\DEV~1\\Temp2'], 'here', windowsTemp, {}], [['D:\\shop\\d'], 'here', windowsTemp, {}], [[windowsTemp], 'here', windowsTemp, {}],
      [['C:\\shop\\d'], 'nat', windowsTemp, windowsTemps], [['C:\\shop\\d'], 'ssh', windowsTemp, windowsTemps], [['\\\\wsl.localhost\\Ubuntu\\tmp\\shop\\d'], 'nat', windowsTemp, windowsTemps], [['\\\\wsl.localhost\\Ubuntu\\tmp'], 'nat', windowsTemp, windowsTemps], [[], 'here', windowsTemp, {}],
    ] as [string[], string, string, Record<string, string>][],
  },
  'design-edit-spec-darwin': {
    platform: 'darwin' as const,
    files: { '/p/a': '' },
    call: editSpec,
    inputs: [[['/Users/dev/shop/d'], 'here', macTemp, macTemps], [[`/private${macTemp}/shop/d`], 'here', macTemp, macTemps], [['/tmp/shop/d'], 'here', macTemp, macTemps], [['/Users/dev/shop/d'], 'here', '/tmp', macTemps], [['/Users/dev/shop/d'], 'here', '/tmp', {}]] as [string[], string, string, Record<string, string>][],
  },
  'design-edit-arguments': {
    platform: windows,
    call: (shell: HookShell, given: design.DesignEditHookSpec) => argumentsOf(design.buildDesignEditCommand(shell, 'C:/app/design-edit-bridge.js', given), 'design-edit-bridge'),
    inputs: shells.map((shell) => [shell, { toolField: 'tool_name', inputField: 'tool_input', cwdField: 'cwd', tools: { Write: 'file_path' }, folders: ['C:/p'], pathStyle: 'win32', reply: { deny: design.designEditDenyText('C:/p') } }]) as [HookShell, design.DesignEditHookSpec][],
  },
  'plan-approval-placeholders': { call: () => [plan.PLAN_APPROVAL_TOOL_INPUT, plan.PLAN_APPROVAL_MODE], inputs: [[]] as [][] },
  'plan-approval-arguments': {
    platform: windows,
    call: (shell: HookShell, decision: string, events: string, given: PlanCommand[3]) => argumentsOf(plan.buildPlanApprovalCommand(shell, 'C:/app/plan-approval-bridge.js', decision, events, given), 'plan-approval-bridge'),
    inputs: [...planSpecs.map((given): PlanCommand => ['sh-or-powershell', 'C:/My $p/plan-approval.json', 'C:/p/events.jsonl', given]), ['cmd', 'C:/100%/plan-approval.json', 'C:/p/events.jsonl', planSpec], ['bare-tokens', 'C:/p/plan-approval.json', 'C:/p/events.jsonl', planSpec]] as PlanCommand[],
  },
  'mcp-server': { platform: linux, files: { '/p/a': '' }, call: server, inputs: Object.keys(places).map((place) => [place, '/p/s1']) as [string, string][] },
  'mcp-server-win32': { platform: windows, files: { 'C:/p/a': '' }, call: server, inputs: [['nat', 'C:\\p\\s1']] as [string, string][] },
  'mcp-relay': {
    platform: windows,
    files: { 'C:/p/a': '' },
    call: (place: string, copyName: string) => mcp.kangenticMcpRelay({ place: places[place], directory: 'C:\\p', copyName }),
    inputs: [['nat', 'x-wsl-hook.sh'], ['mirrored', 'x-wsl-hook.sh'], ['ssh', 'x-wsl-hook.sh'], ['nat', 'x.sh']] as [string, string][],
  },
  'mcp-environments': {
    platform: windows,
    call: () => ({ relay: mcp.kangenticMcpRelayEnv({ url, token: 'secret' }), script: mcp.mcpBridgeScriptEnv('C:\\p\\s1', places.nat as CliPlace) }),
    inputs: [[]] as [][],
  },
};
