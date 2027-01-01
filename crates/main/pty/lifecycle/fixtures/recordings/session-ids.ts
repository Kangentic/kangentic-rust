import { VirtualTime, settle } from '../../../../activity-engine/tracking/fixtures/record/virtual-time';
import { SessionIdManager, SessionIdScanner, type SessionIdCaptureSource } from '../../../../../../src/main/pty/lifecycle/session-id-manager';
import type { AgentParser, StoredCliTarget } from '../../../../../../src/shared/types';
import { expand, foldAll } from './long-text';
import { withWarnings } from './warnings';

const fromOutput = (data: string): string | null => data.match(/session id:\s+([0-9a-z-]{12})/i)?.[1] ?? null;

type ScanStep = ['chunk', string] | ['scrollback', string] | ['reset'];
const scannerStory = (bufferMax: number | null, steps: ScanStep[]) => {
  const scanner = bufferMax === null ? new SessionIdScanner() : new SessionIdScanner(bufferMax);
  let seen: string | null = null;
  const spy = (data: string) => { seen = data; return fromOutput(data); };
  return foldAll(steps.map((step) => {
    seen = null;
    let found: string | null = null;
    if (step[0] === 'chunk') found = scanner.scanChunk(expand(step[1]), spy);
    else if (step[0] === 'scrollback') found = scanner.scanScrollback(expand(step[1]), spy);
    else scanner.reset();
    return { found, seen };
  }));
};
const scannerInputs: Array<[number | null, ScanStep[]]> = [
  [null, [['chunk', 'session id: 019d60ac-b67\n']]], [null, [['chunk', 'session id: 019d'], ['chunk', '60ac'], ['chunk', '-b67']]],
  [null, [['chunk', '\x1b[2Jsession id: \x1b[0m019d60ac-b67\x1b[H\n']]], [null, [['chunk', '<x*8000>session id: 019d'], ['chunk', '60ac-b67<x*8100>']]],
  [null, [['chunk', '<x*8000>session id: 019d'], ['chunk', '60ac-b67<x*8180>']]], [null, [['chunk', '<x*9000>']]],
  [null, [['chunk', 'session id: 019d'], ['scrollback', 'old text'], ['scrollback', 'Session ID: 4231e6aa-540\r\n\r\n\r\nbye'], ['chunk', '60ac-b67']]],
  [null, [['chunk', 'session id: 019d'], ['reset'], ['chunk', '60ac-b67']]], [4, [['chunk', 'ab\u{1F600}cd'], ['chunk', 'e']]], [8, [['chunk', '\u65E5\u672C'], ['chunk', 'abcdefgh']]],
];

/** What the agent's adapter declares, and how the spawn went: `output`, `hook`, `held` or `poll` (its folder scan), `window`, `prompt`, `known`, `wsl`. */
type Parts = string[];
type Step =
  | ['spawn', string, string, string, Parts | null]
  | ['answer', number, string | null] | ['fail', number]
  | ['ask', number, string, number] | ['state', number]
  | ['file', string, number] | ['prompt', string] | ['line', string, number] | ['row', string, string] | ['refuse'] | ['reported', string]
  | ['captured', string, SessionIdCaptureSource] | ['gone', string] | ['exit', string] | ['remove', string] | ['clear', string]
  | ['data', string, string, Parts] | ['scrollback', string, string, Parts] | ['advance', number];

type ScanOptions = Parameters<NonNullable<NonNullable<NonNullable<AgentParser['runtime']>['sessionId']>['fromFilesystem']>>[0];

async function sessionIdStory(steps: Step[]) {
  const time = new VirtualTime();
  const restore = time.install();
  let log: unknown[] = [];
  const lines = { push: (line: string) => log.push(line) } as unknown as string[];
  try {
    return await withWarnings(lines, async () => {
      const rows = new Set<string>();
      const reported = new Set<string>();
      const held = new Map<string, string>();
      const prompted = new Set<string>();
      const lineRanAt = new Map<string, number>();
      const files: Array<{ id: string; stampedAt: number }> = [];
      const scans: Array<{ options: ScanOptions; resolve: (found: string | null) => void; reject: (error: Error) => void }> = [];
      let refuses = false;
      const manager = new SessionIdManager({
        hasAgentSessionId: (id) => reported.has(id),
        notifyAgentSessionId: (id, capturedId, source) => {
          log.push(['notify', time.now, id, capturedId, source]);
          if (refuses) return;
          reported.add(id);
          held.set(id, capturedId);
          manager.noteCaptured(id, source);
        },
        sessionExists: (id) => rows.has(id),
        agentSessionIdOf: (id) => (rows.has(id) ? held.get(id) ?? null : null),
        claimedSessionIdsBesides: (id) => new Set([...held].filter(([holder]) => holder !== id).map(([, agentSessionId]) => agentSessionId)),
        typedLineRanAt: (id) => (rows.has(id) ? lineRanAt.get(id) ?? null : null),
        mayHaveBeenPrompted: (id) => !rows.has(id) || prompted.has(id),
        onCaptureWindowPassed: (id) => { log.push(['window', time.now, id]); },
        onCaptureOutcome: (id, outcome) => { log.push(['outcome', id, outcome]); },
      });
      const poll = async (options: ScanOptions): Promise<string | null> => {
        const spawnedAt = options.spawnedAt.getTime();
        for (;;) {
          for (const file of files) {
            if (options.claimedSessionIds?.().has(file.id)) continue;
            if (file.stampedAt < spawnedAt - 1_000 || file.stampedAt > (options.typedLineRanAt?.()?.getTime() ?? spawnedAt) + 30_000) continue;
            if (options.mayBeAnotherSessions?.({ agentSessionId: file.id, startedAt: new Date(file.stampedAt) })) continue;
            return file.id;
          }
          if (Date.now() - spawnedAt > 298_000) return null;
          await new Promise((resolve) => { setTimeout(resolve, 1_000); });
          if (!options.shouldContinue?.()) return null;
        }
      };
      const parserOf = (parts: Parts | null) => ({
        runtime: parts === null ? {} : {
          sessionId: {
            fromHook: parts.includes('hook') ? () => null : undefined,
            fromOutput: parts.includes('output') ? fromOutput : undefined,
            fromFilesystem: parts.includes('held')
              ? (options: ScanOptions) => new Promise<string | null>((resolve, reject) => { scans.push({ options, resolve, reject }); })
              : parts.includes('poll') ? poll : undefined,
            filesystemMatchWithinSpawnWindow: parts.includes('window') || undefined,
            conversationStartsAtFirstPrompt: parts.includes('prompt') || undefined,
          },
        },
      }) as unknown as AgentParser;

      const story = [];
      for (const step of steps) {
        log = [];
        let answer: unknown = null;
        switch (step[0]) {
          case 'spawn': {
            const [, sessionId, agentName, folder, parts] = step;
            rows.add(sessionId);
            manager.init(sessionId, parserOf(parts), folder, agentName, parts?.includes('known'), parts?.includes('wsl') ? { kind: 'wsl', distro: 'Ubuntu' } as StoredCliTarget : null);
            break;
          }
          case 'answer': scans[step[1]]?.resolve(step[2]); break;
          case 'fail': scans[step[1]]?.reject(new Error('boom')); break;
          case 'ask': answer = scans[step[1]]?.options.mayBeAnotherSessions?.({ agentSessionId: step[2], startedAt: new Date(time.now + step[3]) }) ?? false; break;
          case 'state': {
            const options = scans[step[1]]?.options;
            answer = !options ? null : {
              spawnedAt: options.spawnedAt.getTime(), cwd: options.cwd, goesOn: options.shouldContinue?.(),
              claimed: [...options.claimedSessionIds?.() ?? []].sort(), lineRanAt: options.typedLineRanAt?.()?.getTime() ?? null,
            };
            break;
          }
          case 'file': files.push({ id: step[1], stampedAt: time.now + step[2] }); break;
          case 'prompt': prompted.add(step[1]); break;
          case 'line': lineRanAt.set(step[1], time.now + step[2]); break;
          case 'row': held.set(step[1], step[2]); break;
          case 'reported': reported.add(step[1]); break;
          case 'refuse': refuses = true; break;
          case 'captured': manager.noteCaptured(step[1], step[2]); break;
          case 'gone': rows.delete(step[1]); break;
          case 'exit': manager.noteExited(step[1]); break;
          case 'remove': manager.removeSession(step[1]); break;
          case 'clear': manager.clearDiagnostic(step[1]); break;
          case 'data': manager.onData(step[1], step[2], parserOf(step[3])); break;
          case 'scrollback': manager.scanScrollback(step[1], parserOf(step[3]), step[2]); break;
          case 'advance': await time.advanceAsync(step[1]); break;
        }
        await settle();
        story.push(answer === null ? log : [answer, ...log]);
      }
      return story;
    });
  } finally {
    restore();
  }
}

const codex: Parts = ['poll', 'window', 'prompt'];
const wait = (seconds: number): Step => ['advance', seconds * 1_000];
const start = (id: string, parts: Parts | null = codex, agentName = 'codex', folder = '/project'): Step => ['spawn', id, agentName, folder, parts];
/** The first prompt, and the file the agent stamps a moment after it. */
const turn = (id: string, stamp = 300): Step[] => [['prompt', id], ['file', `${id}-id`, stamp]];
const close = (id: string): Step[] => [['remove', id], ['gone', id]];
const LINE = 'session id: 019d60ac-b67\n';

const stories: Step[][] = [
  // Output and scrollback.
  [start('s1', ['output']), ['data', 's1', LINE, ['output']], ['data', 's1', LINE, ['output']], wait(400)],
  [start('s1', ['output']), ['data', 's1', 'session id: 019d60', ['output']], ['data', 's1', 'ac-b67\n', ['output']]],
  [['data', 's1', LINE, []], ['data', 's1', LINE, ['output']]],
  [start('s1', ['output']), ['scrollback', 's1', LINE, ['output']], ['scrollback', 's1', LINE, ['output']], ['scrollback', 's2', LINE, []]],
  [start('s1', ['output']), ['data', 's1', 'session id: 019d60', ['output']], ['remove', 's1'], ['data', 's1', 'ac-b67\n', ['output']], wait(31)],
  [start('s1', ['output']), ['refuse'], ['data', 's1', LINE, ['output']], ['data', 's1', 'x', ['output']]],
  // The window and its outcome.
  [start('s1', ['output']), wait(29), wait(1), wait(269), wait(1), wait(400), ['remove', 's1']],
  [start('s1', ['hook']), wait(30), ['row', 's1', 'quiet'], wait(270), ['remove', 's1']],
  [start('s1', ['hook']), wait(31), ['row', 's1', 'quiet'], ['remove', 's1'], wait(400)],
  [start('s1', ['output']), wait(31), ['remove', 's1'], wait(400)], [start('s1', ['output']), wait(31), ['data', 's1', LINE, ['output']], wait(400)],
  [start('s1', ['output']), wait(31), ['captured', 's1', 'hook'], ['captured', 's1', 'index'], wait(400)], [start('s1', ['output']), ['row', 's1', 'x'], ['captured', 's1', 'status_first'], wait(400)],
  // The scan has ended with nothing when the hook names the id, just before nobody waits for it any more, and after that.
  ...[299, 310].map((seconds): Step[] => [start('s1', ['hook', 'poll']), wait(seconds), ['row', 's1', 'x'], ['captured', 's1', 'hook'], wait(20), ['remove', 's1']]),
  [start('s1', null), wait(31)], [start('s1', []), wait(31)], [start('s1', ['output', 'known']), wait(31)], [start('s1', ['output']), ['clear', 's1'], ['clear', 's1'], wait(31)],
  [start('s1', ['output']), ['gone', 's1'], wait(31)], [start('s1', ['output']), ['reported', 's1'], wait(31), ['remove', 's1']],
  [start('s1', ['output']), wait(31), start('s1', ['output']), wait(268), wait(2), wait(400)], [start('s1', ['output']), wait(31), start('s1', null), wait(400)],
  [start('s1', ['output']), wait(10), start('s1', ['output']), wait(20), wait(10), wait(250), wait(30)],
  [start('session-with-a-long-name', ['output'], 'some-agent'), wait(30)],
  // A folder scan's answer.
  [start('s1', ['held']), ['answer', 0, 'found-id-longer-than-sixteen'], wait(31)], [start('s1', ['held']), ['answer', 0, ''], wait(31), ['remove', 's1']], [start('s1', ['held']), ['answer', 0, null], wait(31), ['remove', 's1']],
  [start('s1', ['held']), ['fail', 0], wait(31), ['remove', 's1']], [start('s1', ['held']), wait(31), ['remove', 's1']], [start('s1', ['held']), ['gone', 's1'], ['answer', 0, 'late']],
  [start('s1', ['held']), wait(31), ['answer', 0, 'late'], wait(400)], [start('s1', ['held']), ['refuse'], ['answer', 0, 'x'], wait(31), ['remove', 's1']],
  [start('s1', ['held']), ['reported', 's1'], ['answer', 0, 'x'], wait(31), ['remove', 's1']], [start('s1', ['held']), ['remove', 's1'], start('s1', ['held']), ['answer', 0, 'stale'], ['state', 0], ['state', 1], ['answer', 1, 'fresh']],
  // What a scan may ask.
  [start('s1', ['held']), ['state', 0], ['row', 's2', 'theirs'], ['state', 0], ['line', 's1', -1_000], ['state', 0], ['line', 's1', 5_000], ['state', 0], ['reported', 's1'], ['state', 0], ['row', 's1', 'mine'], ['state', 0]],
  [start('s1', ['held']), ['exit', 's1'], ['state', 0], start('s1', ['held']), ['state', 0], ['state', 1], ['gone', 's1'], ['state', 1]],
  [start('s1', ['held', 'known']), ['row', 's1', 'resumed'], ['state', 0]], [start('s1', ['held']), ['line', 's1', 500], ['remove', 's1'], ['state', 0]],
  [start('a', ['held', 'wsl', 'window', 'prompt']), start('b', ['held', 'window', 'prompt']), ['ask', 0, 'x', 10], ['ask', 1, 'x', 10]],
  // A match that another session could own.
  ...['codex', 'gemini'].map((other): Step[] => [start('other', ['held'], other), ['answer', 0, null], start('s1', ['held']), ['answer', 1, 'found'], wait(31), ['remove', 's1']]),
  ...['/Project', '/project/', '/project/../project', '/project/sub', 'project'].map((folder): Step[] => [start('other', ['held'], 'codex', folder), start('s1', ['held']), ['answer', 1, 'found']]),
  [start('other', ['held']), ['answer', 0, null], wait(60), start('s1', ['held']), ['answer', 1, 'found']], [start('other', ['held']), ['line', 'other', 0], ['answer', 0, null], wait(61), start('s1', ['held']), ['answer', 1, 'found']],
  [start('other', ['held'], 'kimi'), ['line', 'other', 0], wait(61), start('s1', ['held'], 'kimi'), ['answer', 1, 'found']], [start('other', ['held', 'window']), ['line', 'other', 0], wait(61), start('s1', ['held', 'window']), ['answer', 1, 'found']],
  ...[61, 299, 300].map((seconds): Step[] => [start('blocker', ['held'], 'kimi'), ['line', 'blocker', 0], ['answer', 0, null], start('other', ['held'], 'kimi'), ['line', 'other', 0], ['answer', 1, 'theirs'], wait(seconds), start('s1', ['held'], 'kimi'), ['answer', 2, 'found']]),
  [start('other', ['held']), ['row', 'other', 'theirs'], start('s1', ['held']), ['answer', 1, 'found']], [start('other', ['held']), ['row', 'other', 'found'], wait(61), start('s1', ['held']), ['answer', 1, 'found']],
  [start('other', ['held']), ['remove', 'other'], start('s1', ['held']), ['answer', 1, 'found']], [start('other', ['held']), ['gone', 'other'], start('s1', ['held']), ['answer', 1, 'found']],
  // By launch.
  [start('s1', ['held', 'window']), ['line', 's1', 44_000], wait(61), start('other', ['held', 'window']), ['line', 'other', 1_000], wait(9), ['answer', 0, 'found']],
  [start('s1', ['held', 'window']), ['line', 's1', 1_000], wait(10), start('other', ['held', 'window']), ['line', 'other', 90_000], wait(100), ['answer', 0, 'found']],
  [start('s1', ['held', 'window']), ['line', 's1', 90_000], wait(20), start('other', ['held', 'window']), ['line', 'other', 5_000], wait(80), ['answer', 0, 'found']],
  [start('s1', ['held', 'window']), ['line', 's1', 44_000], wait(75), start('other', ['held', 'window']), wait(15), ['answer', 0, 'found']],
  [start('other', ['held', 'window']), wait(100), start('s1', ['held', 'window']), wait(10), ['answer', 1, 'found']],
  // A scan that asks about each file.
  [start('a'), wait(18), start('b'), wait(10), ...turn('a'), wait(5), ...turn('b'), wait(5)], [start('a'), wait(18), start('b'), wait(10), ...turn('b'), wait(5), ...turn('a'), wait(5)],
  [start('a'), wait(51), start('b'), wait(18), start('c'), start('d'), start('e'), wait(5), ...['b', 'c', 'd', 'e', 'a'].flatMap((id) => turn(id, id === 'a' ? -73_000 : id === 'b' ? -22_000 : -4_000)), wait(300)],
  [start('a'), start('b'), start('c'), wait(20), ...turn('b', -19_000), wait(300)], [start('a'), start('b'), start('c'), ...turn('a'), ...turn('b'), ...turn('c'), wait(10), ['row', 'a', 'a-id'], ['row', 'b', 'b-id'], wait(2)],
  [start('a'), start('b'), ...turn('a'), ['prompt', 'b'], wait(300)], [start('a'), start('b'), ['prompt', 'a'], ['file', 'b-id', 300], ['advance', 1_500], ['prompt', 'b'], wait(300)],
  [start('a'), wait(10), start('b'), ['prompt', 'a'], ...turn('b'), wait(5), ...close('b'), wait(60), ['file', 'a-id', -74_000], wait(5)], [start('a'), start('b'), ['advance', 5_200], ...turn('b', -4_900), ...close('b'), wait(300)],
  [start('a'), ['prompt', 'a'], wait(5), ...close('a'), start('a'), ['file', 'earlier-id', -200], wait(300)], [start('b'), ['prompt', 'b'], wait(5), ...close('b'), wait(5), start('a'), ...turn('a'), wait(5)],
  [start('b'), ['prompt', 'b'], wait(3), ['exit', 'b'], ...close('b'), start('a'), ...turn('a'), wait(5)], [start('b'), ['prompt', 'b'], wait(3), ...close('b'), ['advance', 200], ['exit', 'b'], start('a'), ...turn('a'), wait(5)],
  [start('a'), ['file', 'foreign-id', 2_000], wait(5), ...turn('a', -4_700), wait(5)], [start('a'), start('b'), ['advance', 5_200], ...turn('a', -4_900), wait(1), ...close('b'), wait(5)],
  [start('a'), start('b'), ...turn('a'), ...turn('b'), wait(5), ['row', 'b', 'b-id'], ['captured', 'b', 'output'], ...close('b'), wait(2)], [start('a'), ['prompt', 'a'], wait(61), start('b'), ...turn('b'), wait(5)],
  [start('a'), start('b'), ...turn('a'), ...turn('b'), wait(31), ...close('b'), wait(300)], [start('a'), start('b'), ...turn('b'), wait(301)], [start('a', ['poll', 'window']), start('b', ['poll', 'window']), ['file', 'b-id', 300], ['prompt', 'a'], wait(300)],
  [start('a'), start('b'), ['prompt', 'a'], ['prompt', 'b'], ['file', 'b-id', 300], wait(2), ['row', 'b', 'b-id'], wait(301)],
  ...[['claude', '/project'], ['codex', '/elsewhere']].flatMap(([agentName, folder]): Step[][] => [[start('a'), start('x', ['held', 'window', 'prompt'], agentName, folder), ['prompt', 'x'], ...turn('a'), wait(5)], [start('a'), start('x', ['held', 'window', 'prompt'], agentName, folder), ['prompt', 'x'], ...close('x'), ...turn('a'), wait(5)]]),
  [start('a'), start('x'), ['prompt', 'x'], ['row', 'x', 'x-id'], ['captured', 'x', 'output'], ['gone', 'x'], ['remove', 'x'], ...turn('a'), wait(5)], [start('a'), start('x'), ['prompt', 'x'], ['row', 'x', 'x-id'], ...close('x'), ...turn('a'), wait(5)],
  [start('a'), start('x', [...codex, 'known']), ['prompt', 'x'], ['gone', 'x'], ['remove', 'x'], ...turn('a'), wait(5)], [start('a'), start('x'), ['prompt', 'x'], ['gone', 'x'], ['remove', 'x'], ...turn('a'), wait(5)],
  [start('b', ['held', 'window', 'prompt']), ['line', 'b', 0], wait(61), start('a', ['held', 'window', 'prompt']), ['prompt', 'a'], ['ask', 1, 'shared', 300], ['row', 'b', 'shared'], ['answer', 1, 'shared']],
  ...[-1_000, -1_001].map((offset): Step[] => [start('a'), wait(2), start('b', ['held', 'window', 'prompt']), ['prompt', 'a'], ['prompt', 'b'], ['file', 'a-id', offset], wait(5)]),
  ...[[1_500, false], [1_501, false], [0, true], [1, true]].map(([offset, exited]): Step[] => [start('a'), start('b'), ['prompt', 'a'], ['prompt', 'b'], wait(10), ...(exited ? [['exit', 'b'] as Step] : []), ...close('b'), ['file', 'a-id', Number(offset)], wait(5)]),
  [start('b'), ['prompt', 'b'], wait(100), start('a'), ['prompt', 'a'], ['line', 'b', 0], wait(30), ...close('b'), wait(20), ['file', 'b-id', -49_700], wait(5)], [start('b'), ['prompt', 'b'], wait(100), start('a'), ['prompt', 'a'], wait(5), ...close('b'), wait(20), ['file', 'b-id', -24_700], wait(5)],
  [start('b'), ['prompt', 'b'], wait(1), ...close('b'), wait(302), start('a'), wait(1), ['remove', 'a'], ['exit', 'b'], ['exit', 'nobody']],
];

/** One folder that Windows spells two ways, and two folders. */
const windowsFolders = [['C:\\Project', 'c:/project/'], ['C:\\Project\\sub\\..', 'C:\\project'], ['\\\\server\\Share\\p', '//server/share/P/'], ['C:\\project', 'D:\\project']]
  .map(([folder, other]): Step[] => [start('other', ['held'], 'codex', other), start('s1', ['held'], 'codex', folder), ['answer', 1, 'found']]);

/** Stories nobody thought of, the same ones on every run. */
function randomStories(count: number, length: number): Step[][] {
  let seed = 20_261_224;
  const next = (below: number) => { seed = (Math.imul(seed, 1_103_515_245) + 12_345) & 0x7fffffff; return (seed >>> 8) % below; };
  const pick = <T>(items: readonly T[]): T => items[next(items.length)];
  const parts: Parts[] = [codex, codex, codex, ['poll'], ['held'], ['held', 'window', 'prompt'], ['output'], ['poll', 'window', 'prompt', 'known'], ['held', 'wsl', 'window', 'prompt']];
  return Array.from({ length: count }, () => {
    const steps: Step[] = [start('a', pick(parts)), start('b', pick(parts))];
    while (steps.length < length) {
      const id = pick(['a', 'b', 'c']);
      const step = next(16);
      if (step < 2) steps.push(start(id, pick(parts), pick(['codex', 'codex', 'kimi'])));
      else if (step < 6) steps.push(['advance', pick([200, 1_000, 1_500, 5_000, 20_000, 31_000, 61_000, 120_000, 300_000])]);
      else if (step < 8) steps.push(...turn(id, pick([-2_000, -300, 0, 300, 1_501])));
      else if (step === 8) steps.push(...close(id));
      else if (step === 9) steps.push(['remove', id]);
      else if (step === 10) steps.push(['exit', id]);
      else if (step === 11) steps.push(['line', id, pick([-500, 0, 1_000, 40_000])]);
      else if (step === 12) steps.push(['answer', next(4), pick(['a-id', 'b-id', 'other-id', null])]);
      else if (step === 13) steps.push(['ask', next(4), pick(['a-id', 'b-id', 'other-id']), pick([-2_000, 0, 300])]);
      else if (step === 14) steps.push(['row', id, `${id}-id`], ['captured', id, 'hook']);
      else steps.push(['state', next(4)]);
    }
    return steps;
  });
}

/** A line that nobody saw run may still run. 0.74.0 waits two minutes for it, so these have another answer there. */
const longerWaits: Step[][] = [
  ...[20_000, 139_999, 140_000, 140_001].map((after): Step[] => [start('other', ['held', 'window']), wait(100), start('s1', ['held', 'window']), ['advance', after], ['answer', 1, 'found']]),
  randomStories(2, 24)[1],
];

const inputs = (all: Step[][]) => all.map((steps) => [steps] as [Step[]]);

export const longerWait = { 'session-ids-longer-wait': { call: sessionIdStory, inputs: inputs(longerWaits), platform: 'linux' } };

export const recordings = {
  'session-id-scanner': { call: scannerStory, inputs: scannerInputs },
  'session-ids-win32': { call: sessionIdStory, inputs: inputs([...stories, ...windowsFolders]), platform: 'win32' },
  'session-ids-darwin': { call: sessionIdStory, inputs: inputs(stories.filter((steps) => steps[0][0] === 'spawn' && steps[0][1] === 'other')), platform: 'darwin' },
  'session-ids-linux': { call: sessionIdStory, inputs: inputs(stories.filter((steps) => steps[0][0] === 'spawn' && steps[0][1] === 'other')), platform: 'linux' },
  'session-ids-random': { call: sessionIdStory, inputs: inputs(randomStories(60, 24).filter((_, index) => index !== 1)), platform: 'linux' },
};
