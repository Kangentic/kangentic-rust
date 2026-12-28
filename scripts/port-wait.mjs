// Waits until a line of a log matches, and then ends:
//
//   node scripts/port-wait.mjs <log> <pattern> [minutes] [--new]     10 minutes by default
//
// Start it in the background after a server. A server never ends, so no notice comes when it is ready, and the
// notice of this script does. It prints the line. When the time is up it prints the end of the log and fails.
//
// A bare "error" also finds the crate `thiserror` in the log of a build. Write (^|\s)error\b in its place.
//
// --new looks only at what is written after the wait began. Take it for a log that an earlier run filled, such as
// target/port-check.log: without it a line of that run ends the wait at once.
import fs from 'node:fs';
import { setTimeout as pause } from 'node:timers/promises';

const given = process.argv.slice(2);
const onlyNew = given.includes('--new');
const [file, pattern, minutes = '10'] = given.filter((argument) => argument !== '--new');
if (!file || !pattern || !(Number(minutes) > 0)) {
  console.error('Use: node scripts/port-wait.mjs <log> <pattern> [minutes] [--new]');
  process.exit(2);
}
const wanted = new RegExp(pattern, 'i');
const began = Date.now();
const until = began + Number(minutes) * 60_000;
let known = onlyNew && fs.existsSync(file) ? fs.statSync(file).size : 0;
const read = () => {
  const bytes = fs.existsSync(file) ? fs.readFileSync(file) : Buffer.alloc(0);
  // Shorter than before: the next run emptied the log and began anew.
  if (bytes.length < known) known = 0;
  return bytes.subarray(known).toString('utf8').split(/\r?\n/);
};
for (;;) {
  const found = read().find((line) => wanted.test(line));
  if (found !== undefined) {
    console.log(found.trim());
    const age = began - fs.statSync(file).mtimeMs;
    if (age > 30_000) console.log(`Nothing was written to this log for ${Math.round(age / 1000)} s before the wait began, so the line may be of an earlier run. --new waits for the next one.`);
    break;
  }
  if (Date.now() > until) {
    console.error(`Nothing in ${file} matched ${pattern} in ${minutes} minutes. It ends on:\n${read().slice(-8).join('\n')}`);
    process.exitCode = 1;
    break;
  }
  await pause(500);
}
