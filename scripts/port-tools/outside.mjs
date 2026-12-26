/** Compiles `outside.c`, and gives what starts a program with it, reads the addresses it asked for and moves its clock. */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { ROOT } from './program.mjs';

export function watchOutside(work, name) {
  const library = path.join(work, 'outside.so');
  if (!fs.existsSync(library)) {
    execFileSync('cc', ['-shared', '-fPIC', '-O1', '-Wall', '-o', library, path.join(ROOT, 'scripts', 'port-tools', 'outside.c'), '-ldl'], { stdio: ['ignore', 'inherit', 'inherit'] });
  }
  const addresses = path.join(work, `${name}-addresses.txt`);
  const clock = path.join(work, `${name}-clock.bin`);
  fs.writeFileSync(addresses, '');
  fs.writeFileSync(clock, Buffer.alloc(8));
  return {
    environment: { LD_PRELOAD: library, PORT_TOOLS_ADDRESSES: addresses, PORT_TOOLS_CLOCK: clock },
    /** Of each address that is not this computer: who asked, once each. */
    asked() {
      const lines = fs.readFileSync(addresses, 'utf8').split('\n').filter(Boolean).map((line) => line.split(' '));
      const found = {};
      // The program's name can have a space in it.
      for (const line of lines) {
        const [what, address, port] = line.slice(-3);
        if (/^(127\.|::1$|::ffff:127\.|localhost$|0\.0\.0\.0$|::$)/.test(address)) continue;
        const by = line.slice(0, -3).join(' ');
        const key = what === 'name' ? address : `${address}:${port}`;
        found[key] = [...new Set([...(found[key] ?? []), by])].sort();
      }
      return found;
    },
    /** In place, because the programs have the file mapped. */
    moveClock(seconds) {
      const bytes = Buffer.alloc(8);
      bytes.writeBigInt64LE(BigInt(seconds));
      const file = fs.openSync(clock, 'r+');
      fs.writeSync(file, bytes, 0, 8, 0);
      fs.closeSync(file);
    },
  };
}
