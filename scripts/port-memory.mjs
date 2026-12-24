// Holds a build back while the computer is short of memory. Several builds can run at once on one computer,
// and twelve compilers together once left 2.3 GB of it.
import { spawnSync } from 'node:child_process';
import os from 'node:os';

const GIGABYTE = 1024 ** 3;

// Windows refuses memory once RAM and page file are promised, which can be long before the RAM is full, so
// os.freemem() does not show it there.
function freeBytes() {
  if (process.platform !== 'win32') return os.freemem();
  const { stdout } = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', '(Get-CimInstance Win32_OperatingSystem).FreeVirtualMemory'], { encoding: 'utf8', windowsHide: true });
  const kilobytes = Number.parseInt(stdout ?? '', 10);
  return Number.isNaN(kilobytes) ? os.freemem() : kilobytes * 1024;
}

const sleep = (milliseconds) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, milliseconds);

/**
 * Makes a function that waits until `needed` bytes are free. All its waits together take `longest` milliseconds
 * at most, so a check always goes on in the end.
 */
export function memoryGate({ needed = 6 * GIGABYTE, longest = 4 * 60_000, free = freeBytes, pause = sleep, say = console.log } = {}) {
  let left = longest;
  return () => {
    let available = free();
    if (available >= needed || left <= 0) return;
    say(`== waiting for memory: ${(available / GIGABYTE).toFixed(1)} GB free, ${needed / GIGABYTE} needed`);
    while (available < needed && left > 0) {
      // Not the same for every card, or all of them would go on in the same second.
      const milliseconds = Math.min(left, 5_000 + Math.floor(Math.random() * 10_000));
      pause(milliseconds);
      left -= milliseconds;
      available = free();
    }
  };
}
