/**
 * Files a case that failed on the port under its cause. The cause says who has to look at it, and it is a guess from
 * the words of the failure: only `port` is counted as a difference, and a check card confirms it.
 *
 * - `rig`      the rig cannot do what the case asks for
 * - `refused`  the mock answered or the spec wrote a value the port's types do not read
 * - `app name` the page does not draw its name yet, which every case waits for
 * - `waiting`  the case looks for something that the app drew in no case of the run
 * - `port`     anything else
 */
export const CAUSES = {
  rig: 'the rig cannot play it',
  refused: "a value the port's types refuse",
  'app name': 'the page does not draw its name yet',
  waiting: 'the app drew it in no case, so its screen has not joined or never opens',
  port: 'another difference, in the port or in a part that has no test id and has not joined',
  original: 'the original failed it here, so it is a fault of the rig or a case that does not always pass',
};

/** What serde says about a value of another type. `LinkError` is the name `Core::request` gives it. */
const REFUSED = /LinkError|missing field `|unknown variant `|unknown field `|invalid type: |invalid value: |invalid length \d/;
/** What only the original's build has on its window, and React's own tree. */
const ORIGINAL_ONLY = /__kangenticTestModules|__kangenticTerminalTrace|no React fiber/;
const NAME_WAIT = /waiting for (locator\('text=Kangentic'\)|getByText\('Kangentic')/;

/** The spec's own line, which `reporter.mjs` adds. */
const AT = /^(waiting in: .*)?at [\w.-]+:\d+: /;

/** The test ids a failure names. */
function lookedFor(text) {
  const ids = [...text.matchAll(/data-testid(?:\^|\*|\$)?=\\?["']([\w:.-]+)\\?["']|getByTestId\('([\w:.-]+)'\)/g)];
  return [...new Set(ids.map((match) => match[1] ?? match[2]))];
}

/** The part of a failure that says what it waited for. The code around it can name other things, and so can what a file in Rust found there. */
function firstLines(error) {
  const lines = error.split('\n').filter((line) => !line.startsWith('it found '));
  return [...lines.slice(0, 12), ...lines.filter((line) => AT.test(line))].join('\n');
}

export function causeOf(one, { isDrawn }) {
  const errors = one.errors.join('\n');
  const said = [errors, ...one.pageErrors, ...one.console].join('\n');
  const notes = one.notes.map((note) => {
    try {
      return JSON.parse(note);
    } catch {
      return { kind: 'unknown', about: note };
    }
  });
  if (NAME_WAIT.test(errors)) return { cause: 'app name', about: 'text=Kangentic' };
  const rig = /rig: [^\n]*/.exec(errors) ?? /rig: [^\n]*/.exec(one.pageErrors.join('\n'));
  if (rig) return { cause: 'rig', about: rig[0].slice(5) };
  const original = ORIGINAL_ONLY.exec(errors);
  if (original) return { cause: 'rig', about: original[0].startsWith('__') ? `needs window.${original[0]}` : "reads React's own tree" };
  const refused = said.split('\n').find((line) => REFUSED.test(line));
  if (refused) return { cause: 'refused', about: refused.trim().slice(0, 200) };
  const missing = notes.find(({ kind }) => kind === 'no-mock' || kind === 'no-command' || kind === 'no-topic');
  if (missing) return { cause: 'rig', about: `${missing.kind} ${missing.about}` };
  const ids = lookedFor(one.errors.map(firstLines).join('\n'));
  const undrawn = ids.find((id) => !isDrawn(id));
  if (undrawn) return { cause: 'waiting', about: undrawn };
  const lines = errors.split('\n').map((text) => text.trim()).filter((text) => text !== '');
  const at = lines.find((text) => AT.test(text)) ?? '';
  const first = at.startsWith('waiting in: ') ? '' : `${lines[0] ?? 'no message'} `;
  return { cause: 'port', about: `${first}${at}`.trim().slice(0, 240) };
}

/**
 * A case that never ran because the setup before it failed has no error of its own. It takes the ones of the last
 * case that failed, which Playwright charges with the setup.
 */
export function withSetupErrors(cases) {
  let last = null;
  return cases.map((one) => {
    if (one.status !== 'not-run') {
      if (one.errors.length > 0) last = one;
      return one;
    }
    return last ? { ...one, errors: last.errors, notes: last.notes, console: last.console, pageErrors: last.pageErrors } : one;
  });
}

/** Tells whether the app drew a test id in the run, by the list `playwright-shim.ts` keeps. */
export function drawnIds(text) {
  const ids = new Set(text.split('\n').filter((id) => id !== ''));
  return (id) => ids.has(id) || (id.endsWith('-') && [...ids].some((one) => one.startsWith(id)));
}
