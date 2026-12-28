// The log of the console and the log of the messages between the app and its windows.
import { PATHS } from '../../../../src/main/config/paths';
import { flushAllForTest } from '../../../../src/main/diagnostics/async-file-queue';
import {
  __INTERNAL,
  boundOversizedPayload,
  serializeAndQueue,
} from '../../../../src/main/diagnostics/ipc-recorder';
import { formatLogTimestamp, mirrorRendererConsole, startLogMirror } from '../../../../src/main/diagnostics/log-mirror';
import { runWithProjectLogContext } from '../../../../src/main/diagnostics/project-log-context';
import type { IpcLogEntry } from '../../../../src/shared/types';

const NOW = '2026-11-24T23:30:05.007Z';
PATHS.configDir = '/config/kangentic';

type ConsoleLevel = 'log' | 'info' | 'warn' | 'error' | 'debug';
type Line =
  | { level: ConsoleLevel; args: string[]; project?: { name: string; path?: string } }
  | { renderer: string; message: string };

interface MirrorState { projectRoot: string | null; persists: boolean }
const mirrorState: MirrorState = { projectRoot: null, persists: false };
const printed: string[] = [];
const realConsole = { ...console };
let isMirrorStarted = false;
type ConsoleListener = (details: { level: string; message: string }) => void;
let rendererListener: ConsoleListener = () => undefined;

/** The mirror installs once and takes over the console, so the first case starts it and each puts the real one back. */
const mirrored: Partial<Record<ConsoleLevel, (...args: unknown[]) => void>> = {};
function startOnce(): void {
  if (isMirrorStarted) return;
  isMirrorStarted = true;
  const levels: ConsoleLevel[] = ['log', 'info', 'warn', 'error', 'debug'];
  for (const level of levels) console[level] = (...args: unknown[]) => { printed.push(`${level}: ${args.join(' ')}`); };
  mirrorRendererConsole({ on: (_name: string, listener: ConsoleListener) => { rendererListener = listener; } } as unknown as Parameters<typeof mirrorRendererConsole>[0]);
  startLogMirror({ getProjectRoot: () => mirrorState.projectRoot, getPersistInfoDebug: () => mirrorState.persists });
  for (const level of levels) {
    mirrored[level] = console[level];
    console[level] = realConsole[level];
  }
}

async function logMirror(projectRoot: string | null, persists: boolean, lines: Line[]): Promise<string[]> {
  startOnce();
  Object.assign(mirrorState, { projectRoot, persists });
  for (const line of lines) {
    if ('renderer' in line) rendererListener({ level: line.renderer, message: line.message });
    else if (line.project) runWithProjectLogContext(line.project, () => mirrored[line.level]?.(...line.args));
    else mirrored[line.level]?.(...line.args);
  }
  await flushAllForTest();
  return printed.splice(0);
}

const everyLevel: Line[] = [
  { level: 'log', args: ['plain'] },
  { level: 'info', args: ['chat'] },
  { level: 'warn', args: ['careful', 'second'] },
  { level: 'error', args: ['boom "quoted" \u{1f600}\n\tnext line \u2028'] },
  { level: 'debug', args: ['verbose'] },
  { level: 'warn', args: [] },
  { level: 'warn', args: ['about another'], project: { name: 'other', path: '/repos/other' } },
  { level: 'warn', args: ['no folder'], project: { name: 'other' } },
  { renderer: 'error', message: 'Uncaught TypeError: boom' },
  { renderer: 'warning', message: 'careful' },
  { renderer: 'info', message: 'board loaded' },
  { renderer: 'debug', message: 'hot updated' },
  { renderer: 'verbose', message: 'a level nobody knows' },
  { renderer: 'error', message: 'x'.repeat(9_000) },
];

/** The members in the order the recorder writes them. */
const entry = ({ channel = 'task:list', direction, args = [], durationMs = 1.25, error, ...rest }: Partial<IpcLogEntry>): IpcLogEntry => ({
  ts: NOW,
  channel,
  ...(direction ? { direction } : {}),
  args,
  ...('result' in rest ? { result: rest.result } : {}),
  durationMs,
  ...(error ? { error } : {}),
});

/** Each entry goes to the queue as the recorder sends it. Answers nothing: the files say it. */
async function recordEntries(entries: IpcLogEntry[]): Promise<void> {
  __INTERNAL.resetForTest();
  for (const recorded of entries) serializeAndQueue('/repos/app', recorded);
  await __INTERNAL.awaitPendingPruneForTest();
  await flushAllForTest();
}

const deep = (levels: number): unknown => (levels === 0 ? 'bottom' : { next: [deep(levels - 1)] });
const payloads: unknown[] = [
  null,
  true,
  [],
  {},
  'text',
  [1, 2.5, null, false, 'five'],
  { b: 1, a: { nested: [] }, 10: 'ten', 2: 'two' },
  'x'.repeat(32 * 1024 - 2),
  'x'.repeat(32 * 1024 - 1),
  '"'.repeat(20_000),
  ['\u{1f600}'.repeat(17_000)],
  Array.from({ length: 5_000 }, (_, index) => index % 10),
  Array.from({ length: 20_000 }, (_, index) => index % 10),
  Array.from({ length: 200 }, (_, index) => ({ id: `task-${index}`, 7: null, description: 'd'.repeat(900), 3: [true, index] })),
  [deep(40), 'y'.repeat(33_000)],
  { first: 'z'.repeat(1_000), second: 'z'.repeat(40_000), third: 'never seen' },
];

const logs = '/repos/app/.kangentic/logs';

export default {
  'log-timestamp-new-york': {
    call: (ms: number) => formatLogTimestamp(new Date(ms)),
    timeZone: 'America/New_York',
    inputs: ['2026-06-03T13:04:05.007Z', '2026-01-03T04:23:01.123Z', '2026-06-03T04:00:00.000Z', '2026-11-01T05:59:59.999Z', '2026-11-01T06:00:00.000Z'].map((time) => [Date.parse(time)]),
  },
  'log-mirror': {
    call: logMirror,
    // The original remembers the folders it made, past the end of a case, so they are there from the start.
    files: Object.fromEntries(['/repos/open/.kangentic', '/repos/other/.kangentic', '/config/kangentic'].map((folder) => [`${folder}/logs/kept`, ''])),
    now: NOW,
    platform: 'linux',
    inputs: [
      ['/repos/open', false, everyLevel],
      ['/repos/open', true, everyLevel],
      [null, true, everyLevel],
      ['', false, everyLevel],
      ['/repos/open', false, [{ renderer: 'error', message: '\u{1f600}'.repeat(4_500) }]],
    ],
  },
  'ipc-safe-channels': { call: () => [[...__INTERNAL.SAFE_CHANNELS], [...__INTERNAL.SAFE_PUSH_CHANNELS]], inputs: [[]] },
  'ipc-payload-marker': {
    call: (value: unknown) => {
      const bounded = boundOversizedPayload(value);
      return bounded === value ? null : bounded;
    },
    inputs: payloads.map((payload) => [payload]),
  },
  'ipc-log': {
    call: recordEntries,
    now: NOW,
    platform: 'linux',
    files: {
      [`${logs}/ipc-2026-11-16.jsonl`]: 'too old\n',
      [`${logs}/ipc-2026-11-16.jsonl.1`]: 'too old\n',
      [`${logs}/ipc-2026-11-17.jsonl`]: 'the last day that stays\n',
      [`${logs}/ipc-2026-11-16.jsonl.2`]: 'not a log\n',
      [`${logs}/2026-11-16.log`]: 'another log\n',
      [`${logs}/ipc-2026-11-24.jsonl`]: 'already here\n',
    },
    inputs: [
      [[entry({ args: ['project-id'], result: [{ id: 1, 5: 'five', title: 'caf\u00e9' }] }), entry({ result: null }), entry({}), entry({ error: { name: 'Error', message: 'database locked' } })]],
      [[
        entry({ direction: 'out', channel: 'task:spawnProgress', args: ['task-1', null], durationMs: 0 }),
        entry({ channel: 'config:set', args: { redacted: true, channel: 'config:set' }, result: { redacted: true, channel: 'config:set' } }),
        entry({ args: ['y'.repeat(40_000)], result: ['ok'] }),
        entry({ args: ['small'], result: '"'.repeat(20_000) }),
        entry({ args: ['a'.repeat(20_000)], result: 'b'.repeat(20_000) }),
      ]],
      [[entry({ channel: 'config:set', args: { redacted: true, channel: 'config:set' }, error: { name: 'TypeError', message: 'no such setting' } })]],
    ],
  },
};
