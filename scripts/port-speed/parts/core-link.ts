// A question and a push between the two processes of the original. It needs a page, so this starts Electron as itself,
// with a window that is never shown (../messages/main.cjs). The port's cases stop at the window's process: how a page
// gets it from there is `crates/app`'s, and is not in these numbers.
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { inputFolder } from '../kit';

export default (async (): Promise<void> => {
  const { ELECTRON_RUN_AS_NODE: _asNode, ...environment } = process.env;
  const { PORT_SPEED_ROOT: root = '', PORT_SPEED_HOME: home = '', PORT_SPEED_CYCLES: cycles = '' } = environment;
  const { stdout, stderr, status } = spawnSync(process.execPath, [path.join(root, 'scripts/port-speed/messages/main.cjs'), inputFolder, home, root, cycles], { env: environment, encoding: 'utf8', timeout: 60_000 });
  if (status !== 0) throw new Error(`the message program ended with ${status}\n${stderr}`);
  process.stdout.write(stdout);
})();
