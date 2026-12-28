import { LABEL_BYTES, WATCHDOG_BUFFER_BYTES, WATCHDOG_THREAD_SOURCE } from '../../../../../../src/main/utility-process/event-loop-watchdog';
import { lateTimerBucket } from '../../../../../../src/main/utility-process/late-timer';
import * as tail from '../../../../../../src/main/utility-process/stderr-tail';

const homes: [string, string, boolean][] = [
  ['Require stack:\n- C:\\Users\\dev\\AppData\\x.js\n- c:/users/DEV/app/y.js', 'C:\\Users\\dev', true],
  ['at /home/dev/app/index.js and /home/DEV/app', '/home/dev', false],
  ['/home/developer/x /home/dev-x /home/dev_x /home/dev.x /home/devé', '/home/dev', false],
  ['/home/dev/x', '/home/dev//', false], ['/home/dev/x', '', false], ['/home/dev/x', '/', false], ['', '/home/dev', false],
  ['file:///C:/Users/Dev%20User/AppData/x.js file:///c%3a/Users/Dev%20User/y.js ?path=C%3A%5CUsers%5CDev%20User%5Cz', 'C:\\Users\\Dev User', true],
  ['?p=%2Fhome%2Fd%C3%A9v%2Fx and /home/d%c3%a9v/y and /home/DÉV/z', '/home/dév', false], ['/home/DÉV/z', '/home/dév', true],
  ['?path=C%3A%5CUsers%5CDev+User%5Cz', 'C:\\Users\\Dev User', true],
  ['C%3A%5CUsers%5CDEVUSE%7E1%5Cx c%3a%5cusers%5cdevuse%7e1%5cx C:\\Users\\DEVUSE~1\\x', 'C:\\Users\\DEVUSE~1', true],
  ["C:\\Users\\Dev (1)\\App's!*\\z C%3A%5CUsers%5CDev%20(1)%5CApp's!*%5Cz C%3A%5CUsers%5CDev+%281%29%5CApp%27s%21*%5Cz", "C:\\Users\\Dev (1)\\App's!*", true],
  ['%2fhome%2fdev%2fx //home///dev', '/home/dev', false],
  // What the i flag folds without the u flag.
  ['/home/\u212Aim /home/KIM /home/kim', '/home/kim', true], ['/home/\u017Fam /home/SAM', '/home/sam', true], ['/home/ΣΑΣ /home/σας /home/σασ', '/home/σας', true],
  ['/home/straße /home/STRASSE /home/STRAẞE', '/home/straße', true], ['/home/ı /home/I /home/i /home/İ', '/home/ı', true], ['/home/I /home/ı /home/i', '/home/i', true],
  ['/home/😀x /home/😀 %F0%9F%98%80 /home/%F0%9F%98%80/', '/home/😀', true], ['/home/𐐀 /home/𐐨', '/home/𐐀', true], ['/home/100% /home/100%25 /home/100%25/x', '/home/100%', false], ['/home/ǆ /home/ǅ /home/Ǆ', '/home/ǆ', true],
  ['/home/a#b&c /home/a%23b%26c', '/home/a#b&c', false], ['/home/a b\tc', '/home/a b\tc', false], ['~/x', '~', false], ['/home/µ /home/μ /home/Μ', '/home/µ', true],
];

const held = '[pty-host] event loop held 5 s in a';
const gap = '[retrieval-worker] process not scheduled for 6 s';
const tails = [
  '', '\n  \n', '\n\n  onnxruntime: warning about initializers  \nmore', "node:internal/modules/cjs/loader:1228\n  throw err;\n  ^\n\nError: Cannot find module 'onnxruntime-common'\nRequire stack:",
  `Error: ${'x'.repeat(300)}`, `ERROR ${'é'.repeat(300)}`, `😀${'x'.repeat(38)}`, 'x'.repeat(160), 'x'.repeat(161), `warming up\r\n${held}\r\nexit\r\n`, `${held}\nnoise\n[pty-host] event loop held 6 s in b\nnoise`,
  'event loop held, event loop held', `${held}\n${gap}\n`, '\ufeff first\u00a0\n', 'a\rTerror\rb', 'one\u2028two',
];

const bytes = (text: string) => [...Buffer.from(text)];
const lines = (count: number, line: (index: number) => string) => Array.from({ length: count }, (_, index) => bytes(line(index)));
const cafe = bytes('café error\n');
const chunks: [number, (number[] | null)[]][] = [
  [8192, [bytes('first line\n'), bytes('second line\n')]], [64, lines(20, (index) => `line-${String(index).padStart(2, '0')}\n`)], [16, [bytes(`${'a'.repeat(40)}END`)]], [16, [bytes(`${'a'.repeat(40)}END\n`)]],
  [10, [bytes('😀'.repeat(5))]], [11, [bytes('😀'.repeat(5))]], [8192, [cafe.slice(0, 4), cafe.slice(4)]], [8192, [bytes('- /home/dev/app/x.js\n'), null, bytes('after')]],
  [64, [bytes(`${held}\n`), bytes(`${'z'.repeat(60)}\n`), bytes(`${held}\n`), null, bytes(`${held}\n`)]], [64, [bytes(`${gap}\n`), bytes(`${'z'.repeat(60)}\n`), bytes(`${gap}\n`), null]],
  [8192, [bytes('[w] sqlite-vec unavailable\n'), ...lines(8, (index) => `[w] process not scheduled for ${index} s\n`)]],
  [8192, [...lines(4, () => `${gap}\n`), bytes('[w] process not sch'), bytes('eduled for 7 s\n')]], [8192, [...lines(4, () => `${gap}\n`), bytes(gap), bytes('\n'), bytes('end')]],
  [8192, [bytes(`${gap} ${gap}\n`), ...lines(4, () => `${gap}\n`)]], [8192, [bytes(`${gap} ${gap} ${gap} ${gap} ${gap}`)]], [0, [bytes('a\nb')]], [3, [bytes('a\n\n\nb\n')]], [8192, [bytes('text \t\u00a0\ufeff\n')]],
];

type Look = [at: number, beat: number, label: string | null];
const looks = (count: number, from: number, step: number, beat: (index: number) => number, label: string | null = null): Look[] => Array.from({ length: count }, (_, index) => [from + index * step, beat(index), label]);
const watchdogCases: [number, number, number, Look[]][] = [
  [1000, 5, 3000, [[1000, 1, null], [6000, 2, null], ...looks(20, 7000, 1000, (index) => index + 3), [32000, 30, null], [33000, 31, null], [36000, 32, null], [39999, 33, null], [43999.5, 34, null]]],
  [1000, 5, 3000, [...looks(7, 1000, 1000, () => 0, 'pty:data'), [8000, 1, null], ...looks(6, 9000, 1000, () => 1)]],
  [1000, 2, 3000, [...looks(1, 1000, 1000, () => 0), [9000, 0, 'late and held'], [10000, 0, 'x']]],
  [500, 3, 3000, looks(4, 500, 500, () => 0, `é${'x'.repeat(200)}`)], [500, 5, 3000, looks(6, 500, 500, () => 0, 'é'.repeat(100))], [1000, 1, 3000, looks(2, 1000, 1000, () => 0, '')],
];

export const recordings = {
  'late-timer-bucket': { call: lateTimerBucket, inputs: [-5, 0, 999, 999.9, 1000, 5000, 5000.5, 5001, 29999, 30000, 86400000].map((late) => [late]) },
  'redact-home-directory': { call: tail.redactHomeDirectory, inputs: homes },
  'read-stderr-tail': {
    call: (text: string, length: number) => [tail.summarizeStderrTail(text), tail.summarizeStderrTail(text, length), tail.watchdogLine(text), tail.watchdogLineCount(text), tail.notScheduledLineCount(text)],
    inputs: tails.map((text) => [text, 40]),
  },
  'stderr-tail': {
    call: (maxBytes: number, steps: (number[] | null)[]) => {
      const kept = new tail.StderrTail(maxBytes, '/home/dev', false);
      return steps.map((step) => {
        if (step) kept.append(Buffer.from(step));
        else kept.clear();
        return [kept.snapshot(), kept.watchdogLineCount(), kept.watchdogLinesSeen(), kept.notScheduledLinesSeen()];
      });
    },
    inputs: chunks,
  },
  'watchdog-lines': {
    call: (checkIntervalMs: number, heldChecks: number, notScheduledMs: number, checks: Look[]) => {
      const buffer = new SharedArrayBuffer(WATCHDOG_BUFFER_BYTES);
      const header = new Int32Array(buffer, 0, 2);
      const labelBytes = new Uint8Array(buffer, WATCHDOG_BUFFER_BYTES - LABEL_BYTES, LABEL_BYTES);
      let now = 0;
      let written: string[] = [];
      let check = (): void => undefined;
      const modules: Record<string, unknown> = {
        'node:worker_threads': { workerData: { buffer, fd: 2, checkIntervalMs, heldChecks, notScheduledMs, prefix: '[model]' } },
        'node:fs': { writeSync: (_descriptor: number, text: string) => written.push(text) },
      };
      new Function('require', 'setInterval', 'performance', WATCHDOG_THREAD_SOURCE)((name: string) => modules[name], (callback: () => void) => (check = callback), { now: () => now });
      return checks.map(([at, beat, label]) => {
        now = at;
        written = [];
        header[0] = beat;
        header[1] = label === null ? 0 : new TextEncoder().encodeInto(label, labelBytes).written;
        check();
        return written;
      });
    },
    inputs: watchdogCases,
  },
};
