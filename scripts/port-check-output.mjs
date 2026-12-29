// What port-check.mjs shows of a step's output. A full run prints thousands of lines, and an agent that
// reads only the end of them has to run it again to see why it failed.

// What was built, what passed, what was recorded, and what git says of line ends.
const NOISE = /LF will be replaced by CRLF the next time Git touches it$|^[·x-]+$|^\s*(Compiling|Checking|Blocking|Downloading|Downloaded|Locking|Updating|Adding|Running|Finished|Doc-tests)\b|^test .* \.\.\. (ok|ignored\b.*)$|^running \d+ tests?$|^test result: ok|^warning: build failed, waiting|^For more information about this error|^[a-z0-9-]+: \d+ cases, \d+ of them throw$|^\s*$/;
// Two crates with an example of the same name. Cargo says it for each pair, in a block of its own.
const SAME_NAME = /^warning: output filename collision.*\r?\n([ \t]+[|=].*\r?\n?)*/gm;
// Vitest colours its output on GitHub, also when nobody watches.
const COLOURS = new RegExp(`${String.fromCharCode(27)}\\[[0-9;]*m`, 'g');
// Where a step failed: the place of a compiler error, or the name of a test.
const PLACE = /^\s*--> (.+)$|^---- (.+) stdout ----$/;

/** The lines that say why a step failed, each cut to a readable width. */
export function reasonLines(text) {
  return text.replace(COLOURS, '').replace(SAME_NAME, '').split(/\r?\n/).filter((line) => !NOISE.test(line)).map((line) => (line.length > 400 ? `${line.slice(0, 400)} [${line.length - 400} more characters]` : line));
}

/** The places the lines name. Clippy, the tests and the type check all stop at the same compiler error. */
export function placesOf(lines) {
  return lines.flatMap((line) => {
    const place = PLACE.exec(line);
    return place ? [place[1] ?? place[2]] : [];
  });
}

/** `, 812 tests passed, 3 ignored`, or nothing for a step without Rust tests. */
export function testCount(text) {
  const results = [...text.matchAll(/^test result: \w+\. (\d+) passed; \d+ failed; (\d+) ignored/gm)];
  if (results.length === 0) return '';
  const sum = (group) => results.reduce((total, result) => total + Number(result[group]), 0);
  return `, ${sum(1)} tests passed, ${sum(2)} ignored`;
}

/** Why each step failed, to print at the very end. `failures` is a list of `{ label, text }`. */
export function whyItFailed(failures, { most = 80, log }) {
  const seen = new Set();
  return failures.flatMap(({ label, text }) => {
    const lines = reasonLines(text);
    const places = placesOf(lines);
    const isKnown = places.length > 0 && places.every((place) => seen.has(place));
    for (const place of places) seen.add(place);
    if (isKnown) return ['', `== why it failed: ${label}`, 'The same as above.'];
    // A compiler names the first error first. Vitest and a recorder say what was wrong at the end.
    const half = Math.ceil(most / 2);
    const shown = lines.length <= most ? lines : [...lines.slice(0, half), `[${lines.length - most} more lines in ${log}]`, ...lines.slice(half - most)];
    return ['', `== why it failed: ${label}`, ...shown];
  });
}
