import { mock } from 'node:test';
import { findSafeStartIndex } from '../../../../../../src/main/pty/buffer/scrollback-utils';
import { filterAltScreenContent, TranscriptWriter } from '../../../../../../src/main/pty/buffer/transcript-writer';
import launchCaptures from '../../../../../../tests/fixtures/launch-output-captures.json';
import { numbers, pick } from './random';

/** What happens to a writer: a name, the session, and what the name takes. */
type TranscriptEvent = [string, ...unknown[]];

/** Long texts by their length and their ends. */
function short(text: string): unknown {
  const characters = [...text];
  if (characters.length <= 200) return text;
  return [text.length, characters.slice(0, 60).join(''), characters.slice(-60).join('')];
}

function drive(events: TranscriptEvent[]): unknown[] {
  let log: unknown[][] = [];
  const projects = new Map<string, string | null>();
  /** Per project: `none` has no store, `closed` fails to open, `full` fails to store. */
  const stores = new Map<string, string>();
  const logError = console.error;
  console.error = () => {};
  mock.timers.enable({ apis: ['Date', 'setTimeout'], now: 0 });
  try {
    const writer = new TranscriptWriter(
      (session) => { log.push(['project-of', session]); return projects.get(session) ?? null; },
      (project) => {
        const store = stores.get(project);
        if (store === 'closed') throw new Error('it does not open');
        if (store === 'none') return null;
        return {
          appendChunk: (session, chunk) => {
            log.push(['append', project, session, short(chunk)]);
            if (store === 'full') throw new Error('it is full');
          },
        };
      },
      (error) => log.push(['failed', (error as Error).message]),
    );
    return events.map(([name, first, second, third]) => {
      log = [];
      const session = String(first);
      if (name === 'project') projects.set(session, second as string | null);
      else if (name === 'store') stores.set(session, String(second));
      else if (name === 'data') writer.onData(session, second as string);
      else if (name === 'repeat') writer.onData(session, (second as string).repeat(third as number));
      else if (name === 'wait') mock.timers.tick(first as number);
      else if (name === 'flush') writer.flush(session);
      else if (name === 'remove') writer.remove(session);
      else writer.finalizeAll();
      return log;
    });
  } finally {
    mock.timers.reset();
    console.error = logError;
  }
}

const known: TranscriptEvent[] = [['project', 'a', 'one'], ['project', 'b', 'two']];
const written: TranscriptEvent[][] = [
  // Stored after half a minute from the first text that waits, once.
  [...known, ['data', 'a', 'first '], ['wait', 20_000], ['data', 'a', 'second'], ['wait', 9_999], ['wait', 1], ['wait', 60_000], ['data', 'a', 'third'], ['wait', 30_000]],
  // Stored by hand, and not again when the time is up.
  [...known, ['data', 'a', 'first'], ['flush', 'a'], ['wait', 30_000], ['data', 'a', 'x'], ['wait', 29_999], ['wait', 1], ['flush', 'b']],
  // As much as may wait, and one less.
  [...known, ['repeat', 'a', 'é😀', 21_845], ['data', 'a', 'x'], ['wait', 30_000], ['repeat', 'a', 'x', 65_535], ['wait', 30_000]],
  // A project that is known later, never, and an empty one.
  [['data', 'a', 'x'], ['project', 'a', 'one'], ['flush', 'a'], ['data', 'a', 'y'], ['flush', 'a'], ['project', 'a', 'other'], ['data', 'a', 'z'], ['flush', 'a']],
  [['data', 'a', 'x'], ['wait', 30_000], ['project', 'a', ''], ['data', 'a', 'y'], ['wait', 30_000]],
  // The session's name used again.
  [...known, ['data', 'a', 'x\x1b[?1049h'], ['data', 'a', 'drawn'], ['remove', 'a'], ['project', 'a', 'other'], ['data', 'a', 'y'], ['remove', 'a'], ['remove', 'a'], ['wait', 30_000]],
  // Stores that fail: logged once, reported each time, and the next session goes on.
  [...known, ['store', 'one', 'closed'], ['store', 'two', 'full'], ['data', 'b', 'x'], ['data', 'a', 'y'], ['all'], ['data', 'a', 'z'], ['store', 'one', 'none'], ['flush', 'a'], ['store', 'one', 'works'], ['data', 'a', 'w'], ['all']],
  // Codes cut between two outputs, and one that never ends.
  [...known, ['data', 'a', 'x\x1b[3'], ['data', 'a', '1mred\x1b]0;ti'], ['data', 'a', 'tle\x1b'], ['data', 'a', '\\text'], ['flush', 'a']],
  [...known, ['repeat', 'a', '\x1b]0;t', 1], ['repeat', 'a', 't', 5_000], ['data', 'a', 't\x07after'], ['flush', 'a']],
  // Only codes, and only the alternate screen.
  [...known, ['data', 'a', '\x1b[31m'], ['data', 'a', '\x1b[?1049hdrawn\x1b[?1049l'], ['wait', 30_000], ['data', 'a', '\x1b[?47hdrawn'], ['data', 'a', 'more'], ['data', 'a', '\x1b[?1047lback'], ['wait', 30_000]],
];

const pieces = ['text ', 'é😀', '\r\n', '\x1b[31m', '\x1b[', '?1049h', '\x1b[?1049h', '\x1b[?1049l', '\x1b[?1047l', '\x1b]0;title', '\x07', '\x1b', '\\', '  \n\n\n\n'];
function random(seed: number): TranscriptEvent[] {
  const next = numbers(seed);
  const session = () => pick(next, ['a', 'b', 'c']);
  return [...known, ...Array.from({ length: 50 }, () => pick<() => TranscriptEvent>(next, [
    ...Array.from({ length: 8 }, () => (): TranscriptEvent => ['data', session(), Array.from({ length: 1 + next(4) }, () => pick(next, pieces)).join('')]),
    () => ['repeat', session(), pick(next, pieces), 3_000 + next(20_000)],
    () => ['wait', next(20_000)], () => ['wait', next(20_000)], () => ['flush', session()], () => ['remove', session()], () => ['all'],
    () => ['project', session(), pick(next, ['one', 'two', null])],
    () => ['store', pick(next, ['one', 'two']), pick(next, ['works', 'works', 'none', 'closed', 'full'])],
  ])())];
}

const captures = Object.values(launchCaptures).filter((value): value is string => typeof value === 'string');
const screenTexts = [
  '', 'plain', 'before\x1b[?1049hdrawn', 'drawn\x1b[?1049lafter', '\x1b[?1049h\x1b[?1049l', 'a\x1b[?1047hb\x1b[?47lc\x1b[?1049hd', 'a\x1b[?1049lb', 'a\x1b[?1049;25hb', 'é\x1b[?47h😀\x1b[?47lé',
  ...captures.filter((capture) => /\x1b\[\?(1049|1047|47)[hl]/.test(capture)).slice(0, 8),
];
const cutTexts = [
  '', '\x1b[31mred', 'a', '~', 'plain text', '31mred', '1;31mred', ' q', '38;2;1;2;3', '38;2;1;2;3é', '\nline', '\rline', 'é', '😀', '\x7f', '\x07', 'title\x07after', 'title\x1b\\after', 'é😀\x07after', 'title\x1b[31m', 'a\nb\x07',
  '0'.repeat(31), '0'.repeat(31) + 'm', '0'.repeat(32) + 'm', '0'.repeat(5_000) + '\x07', '0'.repeat(4_095) + '\x07x', '0'.repeat(4_096) + '\x07x', '😀'.repeat(2_048) + '\x07x', '😀'.repeat(2_047) + 'x\x07x',
  ...captures.slice(0, 20).flatMap((capture) => [3, 7, 20, 41, 90, 133].map((at) => capture.slice(at, at + 300))),
];

export default {
  'filter-alt-screen-content': {
    call: filterAltScreenContent,
    inputs: screenTexts.flatMap((text) => [[text, false], [text, true]]),
  },
  'find-safe-start': {
    call: (text: string) => { const rest = text.slice(findSafeStartIndex(text)); return [rest.length, rest.slice(0, 80)]; },
    inputs: cutTexts.map((text) => [text]),
  },
  'transcript-writer': { call: drive, inputs: [...written, ...Array.from({ length: 40 }, (_, seed) => random(seed + 1))].map((events) => [events]) },
};
