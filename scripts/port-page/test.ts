/**
 * What a page test of a part in `crates/libraries` takes in place of Playwright's own `test`. `scripts/port-page-tests.mjs` plays it, on our
 * page or, with `--record`, on the page of the library that the part stands in for.
 *
 *   test('a card follows the mouse', async ({ page, same }) => {
 *     await page.mouse.down();
 *     same('where it is', await page.locator('.card').first().boundingBox());
 *   });
 *
 * `same` keeps what the library's page answered under the name of the test, and compares ours with that. Use it wherever the library
 * has an answer, and `expect` only for what is ours alone. `page` is open and started when a test begins.
 */
import fs from 'node:fs';
import path from 'node:path';
import { expect, test as plain } from 'playwright/test';
import type { Page } from 'playwright/test';

const records = Boolean(process.env.PORT_PAGE_RECORDS);

/** An example page looks for the server of a live update, and there is none. */
const HARMLESS = /\/_dioxus\?build_id=/;

type Answers = Record<string, Record<string, unknown>>;

/** `crates/libraries/<part>/tests/page/<name>.spec.ts` has its answers in `recorded/<name>.json` beside it. */
function placesOf(spec: string) {
  const folder = path.dirname(spec);
  return { part: path.basename(path.resolve(folder, '..', '..')), file: path.join(folder, 'recorded', `${path.basename(spec, '.spec.ts')}.json`) };
}

const read = (file: string): Answers => (fs.existsSync(file) ? (JSON.parse(fs.readFileSync(file, 'utf8')) as Answers) : {});

/** Two pages differ in the last digits of a place, so two of them after the point count. */
function rounded(value: unknown): unknown {
  if (typeof value === 'number') return Math.round(value * 100) / 100 + 0;
  if (Array.isArray(value)) return value.map(rounded);
  if (value && typeof value === 'object') return Object.fromEntries(Object.entries(value).map(([key, inner]) => [key, rounded(inner)]));
  return value ?? null;
}

interface PartFixtures {
  /** Compares with the library's answer of this name, or keeps it when the library's page plays. */
  same: (name: string, value: unknown) => void;
  /** Texts of errors a test expects its page to report. Any other one fails the test. */
  expected: RegExp[];
}

declare global { interface Window { shortTimers?: { waiting: Set<number>; isThere: () => boolean } } }

/**
 * Keeps count of the timers of up to 250 ms that our page still waits for, so that a test can go on as soon as none is left. `isThere` is
 * false once a test has set a clock of its own.
 */
function countShortTimers() {
  const waiting = new Set<number>();
  const [start, stop] = [window.setTimeout, window.clearTimeout];
  const counted = ((work: () => void, wait = 0, ...rest: unknown[]) => {
    const timer: number = start.call(window, () => { waiting.delete(timer); work.call(window, ...(rest as [])); }, wait);
    if (wait <= 250) waiting.add(timer);
    return timer;
  }) as unknown as typeof window.setTimeout;
  window.setTimeout = counted;
  window.clearTimeout = (timer) => { waiting.delete(timer as number); stop.call(window, timer); };
  window.shortTimers = { waiting, isThere: () => window.setTimeout === counted };
}

/** Sends which lines ran in the page until now. The library has no counters. */
async function sendCounters(page: Page, part: string) {
  if (records) return;
  await page.evaluate(async (name) => {
    const { part: loaded } = window as unknown as { part: { pageCounters(): Uint8Array<ArrayBuffer> } };
    await fetch(`/counters/${name}`, { method: 'POST', body: loaded.pageCounters() });
  }, part);
}

export const test = plain.extend<PartFixtures>({
  expected: async ({}, use) => { await use([]); },
  page: async ({ page, expected }, use, info) => {
    const { part } = placesOf(info.file);
    const errors: string[] = [];
    page.on('pageerror', (error) => errors.push(error.message));
    page.on('console', (message) => { if (message.type() === 'error') errors.push(message.text()); });
    const address = process.env.PORT_PAGE_ADDRESS;
    if (!records) await page.addInitScript(countShortTimers);
    await page.goto(records ? `${address}/crates/libraries/${part}/examples/original/index.html` : `${address}/${part}/`);
    await page.locator('html[data-started=yes]').waitFor({ state: 'attached' });
    await use(page);
    await sendCounters(page, part);
    expect(errors.filter((error) => ![HARMLESS, ...expected].some((known) => known.test(error)))).toEqual([]);
  },
  same: async ({}, use, info) => {
    const { file } = placesOf(info.file);
    const title = info.titlePath.slice(1).join(' > ');
    const known = read(file)[title] ?? {};
    const answers: Record<string, unknown> = {};
    await use((name, value) => {
      if (Object.hasOwn(answers, name)) throw new Error(`${name} is compared twice in one test`);
      answers[name] = rounded(value);
      if (records) return;
      if (!Object.hasOwn(known, name)) throw new Error(`the library's answer to ${name} is not recorded: node scripts/port-page-tests.mjs --record`);
      expect(answers[name], name).toEqual(known[name]);
    });
    if (!records && info.status === info.expectedStatus) expect(Object.keys(answers).sort(), 'every recorded answer is compared').toEqual(Object.keys(known).sort());
    // A test that failed before its last answer keeps the old ones.
    if (!records || info.status !== info.expectedStatus) return;
    const all = { ...read(file), [title]: answers };
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, `${JSON.stringify(Object.fromEntries(Object.entries(all).sort(([one], [other]) => (one < other ? -1 : 1))), null, 1)}\n`);
  },
});

export { expect };
