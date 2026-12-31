// Plays one check on a computer of GitHub as at a person's desk: a screen of 1920 x 1080, and another program in front that has the
// keyboard. Such a computer comes with a small screen and no window at all. Windows then gives the front to whoever opens
// one, and the checks that no window of the app takes the keyboard would say nothing.
//
//   node scripts/port-ci/window-hand/at-a-desk.mjs <the program> [its words]
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { until } from '../../port-bench/app-window.mjs';
import { sleep } from '../../port-bench/cdp.mjs';
import { foregroundPid, windowStatesOf } from '../../port-bench/system.mjs';
import * as hand from './input.mjs';

const LONGEST_COLD_START_MS = 60_000;

const [program, ...words] = process.argv.slice(2);
if (!hand.resizeScreen(1920, 1080)) throw new Error('the screen did not take 1920 x 1080');
await sleep(1_000);

const script = fileURLToPath(new URL('other-program.ps1', import.meta.url));
// Never with `windowsHide`, which hides the first window of the program too.
const other = spawn('powershell', ['-NoProfile', '-STA', '-ExecutionPolicy', 'Bypass', '-File', script], { stdio: 'inherit' });
let status = 1;
try {
  const began = Date.now();
  // The first PowerShell of a new computer took more than 20 s twice.
  await until('the other program', () => other.exitCode !== null || windowStatesOf(other.pid).some((one) => one.isVisible && one.hasTitle), LONGEST_COLD_START_MS);
  if (other.exitCode !== null) throw new Error(`the other program ended with ${other.exitCode}`);
  console.log(`the other program was there after ${Date.now() - began} ms`);
  await sleep(300);
  // A click brings it to the front whatever was there.
  await hand.click({ x: 1700, y: 900 });
  await until('the other program in front', () => foregroundPid() === other.pid);
  ({ status } = spawnSync(program, words, { stdio: 'inherit' }));
} finally {
  other.kill();
}
process.exitCode = status ?? 1;
