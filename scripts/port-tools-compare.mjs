#!/usr/bin/env node
/**
 * Asks Electron 0.74.0 and the port the same and compares what they answer and what they leave behind. It starts agents, so it runs in the test container:
 *
 *   node scripts/port-box.mjs tools            every check
 *   node scripts/port-box.mjs tools tools      only the ones named
 *
 * Each line says `equal` or `DIFFERS`, and the last one how many differ. It writes them to `dist/port-tools/results.txt`.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { buildOriginalProgram } from './port-spec/programs.mjs';
import { isTestBox } from './port-spec/box.mjs';
import { ROOT } from './port-tools/program.mjs';
import { checkAddresses } from './port-tools/checks/addresses.mjs';
import { checkFaults } from './port-tools/checks/faults.mjs';
import { checkHosts } from './port-tools/checks/hosts.mjs';
import { checkMovedOver } from './port-tools/checks/moved-over.mjs';
import { checkPhone } from './port-tools/checks/phone.mjs';
import { checkSystem } from './port-tools/checks/system.mjs';
import { checkTools } from './port-tools/checks/tools.mjs';

const CHECKS = { tools: checkTools, phone: checkPhone, 'moved-over': checkMovedOver, hosts: checkHosts, faults: checkFaults, addresses: checkAddresses, system: checkSystem };

const asked = process.argv.slice(2);
const unknown = asked.filter((name) => !(name in CHECKS));
if (unknown.length > 0) {
  console.error(`port-tools: there is no check ${unknown.join(', ')}. There are: ${Object.keys(CHECKS).join(', ')}`);
  process.exit(2);
}
if (!isTestBox()) {
  console.error('port-tools: this starts agents, so it runs in the test container only: node scripts/port-box.mjs tools');
  process.exit(2);
}

const out = path.join(ROOT, 'dist', 'port-tools');
fs.mkdirSync(out, { recursive: true });
const lines = [];
let equal = 0;
let differ = 0;
const say = (line) => {
  lines.push(line);
  console.log(line);
};
const count = ({ lines: said, open }) => {
  if (open === 0) equal += 1;
  else differ += 1;
  said.forEach(say);
};

// The original quits when it cannot read its list of projects. A question that Playwright itself asks its page just then fails
// with nobody to hear it, and would end this script. Our own questions are all awaited.
process.on('unhandledRejection', (error) => {
  if (error?.type === 'closed' && typeof error.method === 'string') return;
  throw error;
});

await buildOriginalProgram(ROOT);
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'port-tools-'));
for (const name of asked.length > 0 ? asked : Object.keys(CHECKS)) {
  say(`== ${name}`);
  try {
    await CHECKS[name]({ work, say, count });
  } catch (error) {
    differ += 1;
    say(`FAILED  ${name}: ${error.stack ?? error}`);
  }
}
say(`${equal} equal, ${differ} differ`);
fs.writeFileSync(path.join(out, 'results.txt'), `${lines.join('\n')}\n`);
process.exit(differ === 0 ? 0 : 1);
