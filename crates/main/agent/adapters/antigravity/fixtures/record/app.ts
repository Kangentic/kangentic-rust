// What the recordings of both adapters share: where the app is, whose home it runs in, and where an agent's CLI is.
import os from 'node:os';
import type { CliPlace, CliTarget } from '../../../../../../../src/main/agent/shared/cli-target';
import { hookNodeStateNow, resolveHookNode } from '../../../../../../../src/main/agent/shared/hook-node';
import type { SpawnCommandOptions } from '../../../../../../../src/main/agent/agent-adapter';

export type System = 'linux' | 'win32';
export const each = <Value>(values: Value[]): [Value][] => values.map((value) => [value]);

/** The scripts the app ships. An original finds them in the working folder. */
export const appFiles = (system: System): Record<string, string> =>
  Object.fromEntries(['event-bridge', 'status-bridge', 'mcp-relay-bridge', 'background-shell-hint-bridge'].map((name) => [`${system === 'win32' ? 'C:' : ''}/app/src/main/agent/${name}.js`, `// ${name}`]));

export const home = () => (process.platform === 'win32' ? 'C:\\Users\\dev' : '/home/dev');

/** Runs the work as the app would: in its own folder, for this user, once the lookup of node has found one. */
export async function inApp<Answer>(work: () => Answer | Promise<Answer>): Promise<Answer> {
  await findNode();
  const { homedir } = os;
  const { cwd } = process;
  os.homedir = home;
  process.cwd = () => (process.platform === 'win32' ? 'C:\\app' : '/app');
  try {
    return await work();
  } finally {
    os.homedir = homedir;
    process.cwd = cwd;
  }
}

async function findNode(): Promise<void> {
  if (hookNodeStateNow() === 'unknown') {
    const recorder = globalThis as { portRecordFiles?: unknown };
    const files = recorder.portRecordFiles;
    recorder.portRecordFiles = { files: new Map([['/bin/node', Buffer.from('')], ['C:/bin/node.EXE', Buffer.from('')]]), folders: new Set() };
    process.env.PATH = process.platform === 'win32' ? 'C:\\bin' : '/bin';
    // On Linux the lookup asks whether this user may run the file, which neither the recorder's files nor Windows can say.
    Object.defineProperty(Object.prototype, 'mode', { value: 0o111, configurable: true });
    process.getuid = () => 0;
    process.getgid = () => 0;
    try {
      await resolveHookNode();
    } finally {
      delete (Object.prototype as { mode?: number }).mode;
      recorder.portRecordFiles = files;
    }
  }
  if (hookNodeStateNow() !== 'yes') throw new Error('the lookup found no node');
}

const facts = { distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', interactivePath: '/usr/bin', env: {}, networkingMode: 'nat' as const };
export type PlaceName = 'here' | 'distro' | 'host';
export const placeOf = (name: PlaceName): CliPlace | null => ({
  here: null,
  distro: { kind: 'wsl' as const, distro: 'Ubuntu', facts },
  host: { kind: 'ssh' as const, hostId: 'host-a', home: '/home/dev', shellName: 'bash' as const, localHome: 'C:\\mirror', roots: [{ local: 'C:\\shop', host: '/home/dev/shop' }] },
})[name];
export const targetOf = (name: PlaceName, linuxCliPath: string): CliTarget | null => {
  const place = placeOf(name);
  return place && { ...place, linuxCliPath };
};

/** JavaScript's own words for a value of the wrong shape are not the port's. That it stops there is. */
export function orThrows<Answer>(work: () => Answer): Answer | 'throws' {
  try {
    return work();
  } catch (error) {
    if (error instanceof TypeError) return 'throws';
    throw error;
  }
}

export type Options = Partial<Omit<SpawnCommandOptions, 'cliTarget'>>;
export const whole = (options: Options, place: PlaceName, cli: string): SpawnCommandOptions =>
  ({ taskId: 'task-1', permissionMode: 'default', ...options, cliTarget: targetOf(place, cli) }) as SpawnCommandOptions;

export const PROMPT = 'Fix the "broken" test\r\nit\'s 100% $HOME `x` \u00e9\u{1F680}\\';
export const SHELLS = [undefined, '', 'bash', '/usr/bin/zsh', 'fish', 'nu', 'powershell', 'pwsh.exe', 'cmd', 'C:\\Windows\\System32\\cmd.exe', 'wsl.exe -d Ubuntu'];
export const MODES = ['plan', 'dontAsk', 'default', 'acceptEdits', 'auto', 'bypassPermissions', 'someRetiredMode'] as SpawnCommandOptions['permissionMode'][];
export const mcp = { mcpServerUrl: 'http://127.0.0.1:4100/mcp/project/session', mcpServerToken: 'token-7d20' };

interface RecordedFiles { files: Map<string, Buffer> }
/** The recorder's files in memory have no `open`. This adds one over the same files, for reads of a part. */
const openInMemory = async (file: string) => {
  const { files } = (globalThis as unknown as { portRecordFiles: RecordedFiles }).portRecordFiles;
  const bytes = files.get(file.replaceAll('\\', '/'));
  if (!bytes) throw Object.assign(new Error(`ENOENT: no such file or directory, open '${file}'`), { code: 'ENOENT' });
  return {
    stat: async () => ({ size: bytes.length }),
    read: async (buffer: Buffer, offset: number, length: number, position: number) => ({ bytesRead: bytes.copy(buffer, offset, position, position + length) }),
    close: async () => undefined,
  };
};
export async function withOpenFiles<Answer>(work: () => Promise<Answer>): Promise<Answer> {
  Object.defineProperty(Object.prototype, 'open', { configurable: true, value: openInMemory });
  Object.defineProperty(Object.prototype, 'ino', { configurable: true, value: 1 });
  try {
    return await work();
  } finally {
    Reflect.deleteProperty(Object.prototype, 'open');
    Reflect.deleteProperty(Object.prototype, 'ino');
  }
}

/** Runs the work with these variables set. */
export async function withVariables<Answer>(variables: Record<string, string>, work: () => Answer | Promise<Answer>): Promise<Answer> {
  Object.assign(process.env, variables);
  try {
    return await work();
  } finally {
    for (const name of Object.keys(variables)) delete process.env[name];
  }
}
