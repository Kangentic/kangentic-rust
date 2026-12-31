/**
 * Which end to end files may run where, and the programs they start.
 *
 * Most of them start agents and shells and end processes. A fault there can end the user's own agents, so outside
 * the test container (`scripts/port-box.mjs`) and a virtual machine only the files of `RUNS_HERE` play, for the port and for the original alike. It is a list and not a
 * search for words: the `browser-*` files start agents through `shared-app.ts` and never say so. A file in Rust is never on it, because its
 * program starts in the container only.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { isTestBox } from './box.mjs';

/** Each starts the app, asks its window something, and closes it. */
export const RUNS_HERE = new Set([
  // A project of its own in the test folder, and requests to 127.0.0.1. Skips itself on a production build.
  'e2e/devtools-inspection.spec.ts',
  // The same, and it opens a dialog of its own window. The original never had it.
  'e2e/devtools-page.spec.ts',
  'e2e/ipc-rejection-text.spec.ts',
  'e2e/local-font-list.spec.ts',
  // Skips itself everywhere but on Linux, where it writes GTK settings to a temporary folder for its own app.
  'e2e/os-reduced-motion.spec.ts',
  'e2e/push-callback-guard.spec.ts',
]);

/** `--vm` writes it into its folder. A checkout never has it. */
export const VM_MARK = 'port-spec-vm.json';

const VIRTUAL = /virtual|vmware|qemu|kvm|bochs|parallels|xen|hyper-v/i;

/** What the computer says it is. */
function machineModel() {
  if (process.platform !== 'win32') return '';
  const { stdout } = spawnSync('powershell.exe', [
    '-NoProfile', '-NonInteractive', '-Command',
    '$computer = Get-CimInstance Win32_ComputerSystem; "$($computer.Manufacturer) $($computer.Model)"',
  ], { encoding: 'utf8', windowsHide: true });
  return stdout ?? '';
}

/**
 * True only in the folder `--vm` wrote, on a computer that says it is virtual. A flag cannot say so, because an
 * agent could pass one.
 */
export function isVirtualMachine(root, model = machineModel) {
  return fs.existsSync(path.join(root, VM_MARK)) && VIRTUAL.test(model());
}

/** True in the test container and in the virtual machine, each by what it is. */
export function mayStartAgents(root, model = machineModel) {
  return isTestBox() || isVirtualMachine(root, model);
}

export function mayRunHere(spec, { isVm }) {
  return isVm || RUNS_HERE.has(spec);
}

/** Throws for a file that has to wait for the virtual machine. The launcher asks again before it starts a program. */
export function refuseOutsideVm(root, spec, model = machineModel) {
  if (RUNS_HERE.has(spec) || mayStartAgents(root, model)) return;
  throw new Error(`${spec} needs the VM: it starts an agent or a shell, or nobody has read it to say that it does not`);
}
