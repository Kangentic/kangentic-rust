import type { SpawnCommandOptions } from '../../../../../../../src/main/agent/agent-adapter';
import { WarpAdapter } from '../../../../../../../src/main/agent/adapters/warp';
import { parseWarpCliShim, parseWarpVersion, warpVersionLaunch } from '../../../../../../../src/main/agent/adapters/warp/version-detector';
import type { CliTarget } from '../../../../../../../src/main/agent/shared/cli-target';
import { declaration, failures, sshTarget, wslTarget } from '../../../droid/fixtures/record/droid';
import { each, onDisk } from '../../../claude/adapter/fixtures/record/disk';

type Files = Record<string, string>;
const texts = () => {
  const adapter = new WarpAdapter();
  return { telemetry: adapter.liveTelemetryUnsupported, firstOutputs: ['', 'x', ' '].map((output) => adapter.detectFirstOutput(output)) };
};

// Warp's script.
const WARP = 'C:\\Users\\dev\\Warp';
const EXE = `${WARP}\\warp.exe`;
const installed = `@echo off\r\nset "WARP_CLI_MODE=1"\r\n"${EXE}" %*\r\n`;
const BIN = `${WARP}\\bin`;
const shims: [string, string, Record<string, string>][] = [
  [installed, BIN, {}], ['@echo off\nset "A=1"\n"%~dp0..\\warp.exe" %*\n', BIN, {}], ['"%~DP0warp.exe" %*\n', `${BIN}\\`, {}], ['"%~dp0warp.exe" %*', 'C:/x/', {}],
  ['@echo off\nnode "%~dp0oz.js" %*\n', BIN, {}], [`"${WARP}\\first.exe" %*\r\n"${WARP}\\second.exe" %*`, BIN, {}], [`set A=1 \n  SET  B= x y \nset C=\nset "D="\nset "E=1" x\nset F="1"\nset 1G=1\n  "${WARP}\\W.EXE"   %*  `, BIN, {}],
  [`set "WarpHome=${WARP}"\n"%WARPHOME%\\warp.exe" %*`, BIN, { WARPHOME: 'D:\\other' }], ['"%localappdata%\\Warp\\warp.exe" %*', BIN, { LOCALAPPDATA: 'C:\\Local' }], [`"%LATER%\\warp.exe" %*\nset "LATER=${WARP}"`, BIN, {}],
  ['"%NOT_SET%\\warp.exe" %*', BIN, {}], ['"warp.exe" %*', BIN, {}], ['"\\warp.exe" %*', BIN, {}], ['"%A%\\%~dp0x.exe" %*', BIN, { A: 'C:' }], ['"%~dp0a.exe" %*', 'C:\\$& $1', {}], ['', BIN, {}], [`"${EXE}" %1`, BIN, {}], [`${EXE} %*`, BIN, {}],
];
const unix = (file: string) => file.replaceAll('\\', '/');
const launches: [string, Files][] = [
  [`${BIN}\\oz.CMD`, { [unix(`${BIN}\\oz.CMD`)]: installed, [unix(EXE)]: '' }], [`${BIN}\\oz.bat`, { [unix(`${BIN}\\oz.bat`)]: installed, [unix(EXE)]: '' }], [`${BIN}\\oz.cmd`, { [unix(`${BIN}\\oz.cmd`)]: installed }],
  [`${BIN}\\oz.cmd`, { [unix(`${BIN}\\oz.cmd`)]: installed.padEnd(64 * 1024), [unix(EXE)]: '' }], [`${BIN}\\oz.cmd`, { [unix(`${BIN}\\oz.cmd`)]: installed.padEnd(64 * 1024 + 1), [unix(EXE)]: '' }], [`${BIN}\\missing.cmd`, {}],
  ['C:\\Tools\\Warp\\WARP.EXE', {}], ['C:\\Tools.exe\\oz', {}], ['C:\\Tools\\.exe', {}], ['C:/Tools/x.exe', {}], ['C:\\Tools\\oz.exe.', {}], ['oz', {}],
];

// Command lines.
const spawn = (more: Partial<SpawnCommandOptions> = {}): SpawnCommandOptions => ({ agentPath: '/opt/my oz/oz', taskId: 'task-1', cwd: '/home/dev/my app', permissionMode: 'default', ...more });
const server = { mcpServerUrl: 'http://127.0.0.1:47123/mcp/project-1', mcpServerToken: 'x' };
const command = (options: SpawnCommandOptions, cliTarget: CliTarget | null = null) => {
  const adapter = new WarpAdapter();
  const built = adapter.buildCommand({ ...options, cliTarget });
  return [built, adapter.configuredModelFromCommand(built)];
};
const localCommands = each([
  ...['bash', 'pwsh', 'cmd.exe', 'fish', undefined].map((shell) => spawn({ shell, prompt: '--model "x"\nthen `$y` stop', model: ' my model/1 ', ...server, statusOutputPath: '/s/s 1/status.json', eventsOutputPath: '/other/events.jsonl' })),
  spawn({ shell: '', prompt: '"x"', model: 'gpt' }), spawn({ cwd: '', taskId: '', model: '  ', prompt: '' }), spawn({ resume: true, sessionId: 'x', permissionMode: 'plan', systemPrompt: 'x' }), spawn({ cwd: '/a -- b', model: 'm', prompt: 'go' }),
  spawn({ ...server, eventsOutputPath: '/s/1/events.jsonl' }), spawn({ ...server, statusOutputPath: '', eventsOutputPath: '/s/1/events.jsonl' }), spawn(server), spawn({ ...server, mcpServerEnabled: false, eventsOutputPath: '/s/1/events.jsonl' }), spawn({ mcpServerUrl: 'http://x', mcpServerToken: '', eventsOutputPath: '/s/1/events.jsonl' }),
]);
const inDistro = spawn({ agentPath: '\\\\wsl.localhost\\Ubuntu\\home\\dev\\.local\\bin\\oz', cwd: 'C:\\Users\\dev\\site', shell: 'wsl -d Ubuntu', prompt: 'Fix the "login" race', model: 'gpt 5', eventsOutputPath: 'C:\\Users\\dev\\site\\.kangentic\\sessions\\s 1\\events.jsonl', ...server });
const distroCommands: [SpawnCommandOptions, CliTarget][] = [[inDistro, wslTarget('oz')], [inDistro, wslTarget('oz', 'mirrored')], [{ ...inDistro, mcpServerEnabled: false }, wslTarget('oz')]];
// From `warp-ssh-remote.test.ts`.
const onHost = { ...inDistro, agentPath: 'oz', shell: 'bash' };
const hostCommands: [SpawnCommandOptions, CliTarget][] = [[onHost, sshTarget('oz')], [{ ...onHost, mcpServerEnabled: false }, sshTarget('oz')]];

export default {
  'warp-declaration': { call: () => declaration(new WarpAdapter()), inputs: [[]] },
  'warp-texts': { call: texts, inputs: [[]] },
  'warp-capabilities': { call: () => new WarpAdapter().discoverCapabilities('oz'), inputs: [[]] },
  'warp-version': { call: parseWarpVersion, inputs: each(['Warp version: Some("v0.2026.04.08.08.36.stable_02")\ngpu_power_preference: HighPerformance\n', 'x\nWarp version:Some("1")', 'Warp version: None\n', 'Warp version: Some("")', 'gpu: x', '']) },
  'warp-setup-failure': {
    call: (output: string) => new WarpAdapter().identifyUserSetupFailure(output),
    inputs: failures([
      "Your API key is invalid. Please provide a valid key via '--api-key' or the WARP_API_KEY environment variable.", "Failed to authenticate with server - please log in via 'oz login', provide an API key via '--api-key <key>', or set the WARP_API_KEY environment variable",
      'You are not logged in - please log in with `oz login` to continue.', 'Your credentials are invalid. Please log in again with `warp-cli login`.', "Authentication required. Log in via 'oz login', provide an API key via '--api-key', or set the WARP_API_KEY environment variable.", 'You are not logged in - please log in with ` login` to continue.',
    ]),
  },
  'warp-shim': { call: parseWarpCliShim, inputs: shims },
  'warp-version-launch': { platform: 'win32', files: (_path: string, files: Files) => files, call: (path: string, _files: Files) => warpVersionLaunch(path), inputs: launches },
  'warp-command-linux': { platform: 'linux', files: {}, call: onDisk((options: SpawnCommandOptions) => command(options)), inputs: localCommands },
  'warp-command-win32': { platform: 'win32', files: {}, call: onDisk((options: SpawnCommandOptions) => command(options)), inputs: localCommands },
  'warp-command-wsl': { platform: 'win32', files: {}, call: onDisk((options: SpawnCommandOptions, target: CliTarget) => command(options, target)), inputs: distroCommands },
  'warp-command-ssh': { platform: 'win32', files: {}, call: onDisk((options: SpawnCommandOptions, target: CliTarget) => command(options, target)), inputs: hostCommands },
  'warp-model-of-command': {
    call: (text: string) => new WarpAdapter().configuredModelFromCommand(text),
    inputs: each(['oz agent run --model gpt-5 -- --prompt x', "oz --model 'a b' '--' --prompt --model c", 'oz --model "a b" "--" --prompt', 'oz -- --prompt "--model x"', 'oz -- --prompt "use --model x"', 'oz -C "/a -- b" --model m -- --prompt x', 'oz --model', 'oz --model " " x', '--model x', 'oz --model "a', 'oz --model a --model b', '']),
  },
};
