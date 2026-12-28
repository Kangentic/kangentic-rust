import type { CliTarget, SshPlaceFiles } from '../../../../../../../src/main/agent/shared/cli-target';

/** Where a recorded CLI is: on this computer, in a distro, or on a host. `target_named` makes the same three. */
export type PlaceName = 'here' | 'wsl' | 'ssh';

/** The distro's own variables, or what reaches the host's files, go with the place. */
export const placeNamed = (name: PlaceName, env: Record<string, string> = {}, files?: SshPlaceFiles, networkingMode = 'nat'): CliTarget | null => {
  if (name === 'here') return null;
  if (name === 'ssh') return { kind: 'ssh', hostId: 'host-1', home: '/home/dev', shellName: 'bash', localHome: process.platform === 'win32' ? 'C:\\Users\\dev\\hosts\\host-1' : '/home/dev/hosts/host-1', roots: [{ local: 'C:\\Users\\dev\\project', host: '/home/dev/shop' }], linuxCliPath: 'codex', ...(files ? { files } : {}) } as CliTarget;
  const facts = { distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', interactivePath: '/usr/bin', env, networkingMode };
  return { kind: 'wsl', distro: 'Ubuntu', linuxCliPath: '/home/dev/.local/bin/codex', facts } as CliTarget;
};
