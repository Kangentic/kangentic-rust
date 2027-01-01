/** The name of a shell and the short name of a branch. */
import { shellDisplayName } from '../../../../../../../src/renderer/utils/shell-display-name';
import { slugify } from '../../../../../../../src/renderer/utils/slugify';

/** Every way to pick one value from each list. */
const everyWay = (...lists: readonly unknown[][]): unknown[][] =>
  lists.reduce<unknown[][]>((ways, list) => ways.flatMap((way) => list.map((value) => [...way, value])), [[]]);

const shells = [
  null, '', 'C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe', 'C:/Program Files/PowerShell/7/pwsh.exe', 'pwsh', 'CMD.EXE',
  'C:\\Program Files\\Git\\bin\\bash.exe', '/bin/bash', 'bash', '/usr/bin/zsh', '/usr/bin/fish', '/usr/bin/nu', 'nu.exe', '/bin/dash', '/bin/ksh', '/bin/sh',
  'wsl -d Ubuntu', 'WSL  -D  Ubuntu 24.04 ', 'wSl\t-d\tDebian', 'wsl -d', 'wsl -d ', 'wsl.exe -d Ubuntu', 'w l -d Ubuntu', 'wsl -x Ubuntu', 'wsl -d Two\nLines',
  '/opt/elvish', 'C:\\shells\\', '.exe', 'a.exe.exe', 'xonsh.EXE', '/bin/Straße', '/bin/ÉCOLE',
];

function shellName(shellPath: string | null, onHost: boolean, platform: string): string {
  const electronAPI = window.electronAPI as unknown as { platform: string };
  const before = electronAPI.platform;
  electronAPI.platform = platform;
  try {
    return shellDisplayName(shellPath, { onHost });
  } finally {
    electronAPI.platform = before;
  }
}

export default {
  'shell-display-name': { call: shellName, inputs: everyWay(shells, [false, true], ['win32', 'linux']) },
  slugify: { call: slugify, inputs: [['Fix the login button on Safari'], [''], ['ÀÉ!'], ['a'.repeat(40)], ['exactly eighteen c'], ['  Trim -- me  '], [`${'a'.repeat(17)} b`]] },
};
