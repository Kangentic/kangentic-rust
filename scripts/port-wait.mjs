// Waits until a line of a log matches, and then ends:
//
//   node scripts/port-wait.mjs <log> <pattern> [minutes]     10 minutes by default
//
// Start it in the background after a server. A server never ends, so no notice comes when it is ready, and the
// notice of this script does. It prints the line. When the time is up it prints the end of the log and fails.
import fs from 'node:fs';
import { setTimeout as pause } from 'node:timers/promises';

const [file, pattern, minutes = '10'] = process.argv.slice(2);
if (!file || !pattern || !(Number(minutes) > 0)) {
  console.error('Use: node scripts/port-wait.mjs <log> <pattern> [minutes]');
  process.exit(2);
}
const wanted = new RegExp(pattern, 'i');
const until = Date.now() + Number(minutes) * 60_000;
const read = () => (fs.existsSync(file) ? fs.readFileSync(file, 'utf8').split(/\r?\n/) : []);
for (;;) {
  const found = read().find((line) => wanted.test(line));
  if (found !== undefined) {
    console.log(found.trim());
    break;
  }
  if (Date.now() > until) {
    console.error(`Nothing in ${file} matched ${pattern} in ${minutes} minutes. It ends on:\n${read().slice(-8).join('\n')}`);
    process.exitCode = 1;
    break;
  }
  await pause(500);
}
