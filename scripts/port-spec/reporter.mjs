/**
 * Writes the cases of a file as one line of JSON as soon as the file is over, so a run that ends early keeps what
 * it has. `results.mjs` reads the lines.
 */
import fs from 'node:fs';
import path from 'node:path';
import { specOf } from './files.mjs';
import { textKey } from './results.mjs';

/** Colors and cursor moves of Playwright's messages. */
// eslint-disable-next-line no-control-regex
const ESCAPES = /\u001b\[[0-9;]*[A-Za-z]/g;

function plain(text) {
  return (text ?? '').replace(ESCAPES, '');
}

/** The names of the groups a case is in, and its own. A file can hold two of one name in two groups. */
function caseName(test) {
  // The first three are the root, the project and the file.
  return test.titlePath().slice(3).join(' > ');
}

/** The step a case was in when its time was up. Playwright names it only when the case has something to close. */
function hangingStep(steps) {
  const open = steps.findLast((step) => step.duration === -1 || step.error);
  if (!open) return null;
  return hangingStep(open.steps) ?? `${open.title}${open.location ? ` ${sourceLine(open.location)}` : ''}`;
}

/** The line of the spec a failure is at, such as `at toast.spec.ts:12: await toast.waitFor()`. */
function sourceLine({ file, line }) {
  let text = '';
  try {
    text = fs.readFileSync(file, 'utf8').split('\n')[line - 1]?.trim() ?? '';
  } catch {
    // A step of Playwright's own code has a file that is not on the disk.
  }
  return `at ${path.basename(file)}:${line}: ${text}`;
}

/** The assertions of Playwright that ask the page. All others compare a value that the case has already. */
const ASKS_THE_PAGE = /^to(?:Be(?:Attached|Checked|Disabled|Editable|Empty|Enabled|Focused|Hidden|InViewport|Visible)|ContainText|ContainClass|Have(?:Accessible(?:Description|Name|ErrorMessage)|Attribute|Class|Count|CSS|Id|JSProperty|Role|Text|Title|URL|Values?|Screenshot)|MatchAriaSnapshot)\b/;

/** The kind of an assertion, from the title of its step. `counted.rs` of the screen tests in Rust has the same kinds. */
function kindOf(title) {
  const said = /^Expect "(poll )?(?:soft )?(not )?(\w+)/.exec(title);
  // An assertion with a title of its own is a kind that no other file has, so it shows as a difference.
  if (!said) return title;
  const [, poll, not = '', name] = said;
  if (poll) return 'poll';
  if (name === 'toPass') return name;
  return ASKS_THE_PAGE.test(name) ? `${not}${name}` : 'value';
}

/**
 * How many assertions of each kind a case ran. What runs inside of one is not counted, because a poll tries as often as it needs to. Neither
 * is what runs once for the whole file, which Playwright gives to whichever case came first.
 */
export function countedIn(steps, counted = {}) {
  for (const step of steps) {
    if (step.category === 'expect') counted[kindOf(step.title)] = (counted[kindOf(step.title)] ?? 0) + 1;
    else if (step.category !== 'hook' || !/^(before|after)All hook/.test(step.title)) countedIn(step.steps, counted);
  }
  return counted;
}

/** What the results keep of one case. */
export function read(test, result) {
  const errors = (result?.errors ?? []).map((error) => {
    const message = plain(error.message ?? error.value).slice(0, 2000);
    return error.location ? `${message}\n${sourceLine(error.location)}` : message;
  });
  const step = result?.status === 'timedOut' ? hangingStep(result.steps) : null;
  if (step) errors.push(`waiting in: ${plain(step)}`);
  const isSkippedByTheSpec = test.annotations.some(({ type }) => type === 'skip' || type === 'fixme');
  const kept = (type) => (result?.annotations ?? [])
    .filter((one) => one.type === type)
    .map((one) => one.description);
  let status = result?.status ?? 'skipped';
  if (status === 'skipped' && !isSkippedByTheSpec) status = 'not-run';
  if (status !== 'skipped' && status !== 'not-run' && test.expectedStatus === 'failed') {
    status = status === 'failed' ? 'passed' : 'failed';
  }
  return {
    name: caseName(test),
    status,
    ms: Math.round(result?.duration ?? 0),
    errors,
    notes: kept('port-rig'),
    console: kept('port-console'),
    pageErrors: kept('port-page-error'),
    // Without the variable a message stands in place of the name of an assertion (`playwright-shim.ts`).
    ...(process.env.PORT_SPEC_COUNT ? { counted: countedIn(result?.steps ?? []) } : {}),
  };
}

export default class PortSpecReporter {
  constructor({ results }) {
    this.results = results;
    this.files = new Map();
  }

  onBegin(_config, suite) {
    for (const test of suite.allTests()) {
      const file = specOf(test.location.file);
      // `listCases` of `results.mjs` reads these.
      if (process.env.PORT_SPEC_LIST) console.log(JSON.stringify({ spec: file, name: caseName(test) }));
      const entry = this.files.get(file) ?? { left: 0, tests: [], text: textKey(test.location.file) };
      entry.left += 1;
      entry.tests.push(test);
      this.files.set(file, entry);
    }
    this.count = this.files.size;
    this.done = 0;
  }

  onTestEnd(test) {
    const name = specOf(test.location.file);
    const entry = this.files.get(name);
    entry.left -= 1;
    if (entry.left > 0) return;
    // Somebody stopped the run in the last case. The next run plays the file.
    if (entry.tests.some(({ results }) => results.at(-1)?.status === 'interrupted')) this.files.delete(name);
    else this.write(name, entry);
  }

  write(name, entry) {
    this.files.delete(name);
    this.done += 1;
    const cases = entry.tests.map((test) => read(test, test.results.at(-1)));
    fs.appendFileSync(this.results, `${JSON.stringify({ spec: name, text: entry.text, cases })}\n`);
    const passed = cases.filter((one) => one.status === 'passed').length;
    console.log(`${this.done}/${this.count} ${name}: ${passed} of ${cases.length} passed`);
  }

  onError(error) {
    console.error(plain(error.message ?? error.value));
  }

  onEnd(result) {
    // What a stopped run never reached is played by the next one.
    if (result.status === 'interrupted' || process.env.PORT_SPEC_LIST) return;
    for (const [name, entry] of [...this.files]) this.write(name, entry);
  }

  printsToStdio() {
    return true;
  }
}
