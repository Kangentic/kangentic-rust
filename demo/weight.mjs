/**
 * What the web demo costs the page that shows it, for one build or several side by side:
 *
 *   node demo/weight.mjs --dist=electron=dist/demo-original,rust=dist/demo [--runs=3]
 *
 * The files are sent as the site's host sends them (`demo/static-server.mjs`, `asHost`), and the page around the frames
 * lies on another site than they do, as kangentic.com does. So the browser gives the frames a process of their own.
 *
 *   download        every byte sent before the frame says that it is ready, packed as the host packs it
 *   first frame     from opening the page until the frame is ready, on this computer and over a line of 20 Mbit/s
 *   another page    the same for a second page of the site, whose frame finds its files kept by the browser
 *   eight frames    until the last of eight is ready
 *   memory          what the frames' process holds after a collection: its own private memory, and in it the JavaScript
 *                   heap and the program's memory
 *   stutter         the longest time the page around the frames went without drawing, from opening until 5 s after ready
 *
 * `demo/heap.mjs` reads the JavaScript heap alone, the number the site's figures were budgeted by before.
 */
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { argValue, numberArg, parseBuildEntries } from './measure-args.mjs';
import { SLOW_LINE, measureWeight } from './weight-read.mjs';
import { isEntrypoint } from '../scripts/lib/is-entrypoint.mjs';

const demoDir = path.dirname(fileURLToPath(import.meta.url));

function median(values) {
  const sorted = [...values].sort((first, second) => first - second);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
}

async function main() {
  const builds = parseBuildEntries(argValue(process.argv, 'dist'), path.resolve(demoDir, '..', 'dist', 'demo'), (dir) => path.basename(dir));
  const runs = numberArg(process.argv, 'runs', { fallback: 3, min: 1, integer: true });
  const cases = [
    { name: 'one', count: 1 },
    { name: 'slow', count: 1, line: SLOW_LINE },
    { name: 'again', count: 1, isSecondPage: true },
    { name: 'eight', count: 8 },
    { name: 'loop', count: 1, mode: /** @type {const} */ ('loop') },
  ];
  /** @type {Map<string, Awaited<ReturnType<typeof measureWeight>>[]>} */
  const reads = new Map();
  for (let run = 1; run <= runs; run++) {
    for (const { name, ...what } of cases) {
      for (const build of builds) {
        const read = await measureWeight({ distDir: build.dir, ...what });
        const key = `${build.label}/${name}`;
        reads.set(key, [...(reads.get(key) ?? []), read]);
        console.error(`run ${run}/${runs} ${key.padEnd(24)} ready ${read.readyMs} ms, ${(read.downloadBytes / 1024).toFixed(0)} KB, ${read.memoryMb.toFixed(0)} MB (${read.jsHeapMb.toFixed(1)} JavaScript, ${read.programMb.toFixed(1)} program), gap ${read.longestGapMs} ms`);
      }
    }
  }
  const of = (build, name, field) => median(reads.get(`${build.label}/${name}`).map((read) => read[field]));
  const rows = [
    ['Download before the first picture, gzip', (build) => `${(of(build, 'one', 'downloadBytes') / 1024).toFixed(0)} KB`],
    ['First frame ready', (build) => `${of(build, 'one', 'readyMs')} ms`],
    [`First frame ready over ${SLOW_LINE.megabitsPerSecond} Mbit/s`, (build) => `${of(build, 'slow', 'readyMs')} ms`],
    ['First frame of another page ready', (build) => `${of(build, 'again', 'readyMs')} ms`],
    ['Eight frames ready', (build) => `${of(build, 'eight', 'readyMs')} ms`],
    ['Memory of the first frame', (build) => `${of(build, 'one', 'memoryMb').toFixed(0)} MB`],
    ['Memory of each further frame', (build) => `${((of(build, 'eight', 'memoryMb') - of(build, 'one', 'memoryMb')) / 7).toFixed(0)} MB`],
    ['of the first frame: JavaScript heap + program', (build) => `${of(build, 'one', 'jsHeapMb').toFixed(1)} + ${of(build, 'one', 'programMb').toFixed(1)} MB`],
    ['Longest gap of the page around one frame', (build) => `${of(build, 'one', 'longestGapMs')} ms`],
    ['Longest gap of the page around eight frames', (build) => `${of(build, 'eight', 'longestGapMs')} ms`],
    ['Longest gap of the page around a moving frame', (build) => `${of(build, 'loop', 'longestGapMs')} ms`],
  ];
  console.log(`| Board scene, median of ${runs} | ${builds.map((build) => build.label).join(' | ')} |`);
  console.log(`|---|${builds.map(() => '---').join('|')}|`);
  for (const [name, cell] of rows) console.log(`| ${name} | ${builds.map(cell).join(' | ')} |`);
}

if (isEntrypoint(import.meta.url)) {
  main().catch((error) => {
    console.error(error);
    process.exit(1);
  });
}
