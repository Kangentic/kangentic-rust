/**
 * The script each recorded Artifacts board carries: it tells the viewer page how high the board is and
 * which color fills it. Its text is the one the app's own server puts into a board, from
 * `crates/main/artifacts/src/scripts/`, put together as `board_script.rs` there does.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to what was recorded of the desktop app.
 *
 * It reads files, so only what runs in Node may import it.
 */

import fs from 'node:fs';
import path from 'node:path';

const SCRIPTS_FOLDER = path.resolve(__dirname, '..', '..', 'crates', 'main', 'artifacts', 'src', 'scripts');

/** A script file has a line break after each statement, and the page gets them as one line. */
function scriptText(file: string): string {
  return fs.readFileSync(path.join(SCRIPTS_FOLDER, file), 'utf8').split(/\r?\n/).join('');
}

/** The script element, posting to any origin: no build knows the address a visitor sees the demo at. */
export function boardHeightReporter(): string {
  const script = `${scriptText('board-height-reporter.js')}${scriptText('board-gestures.js')}`.replaceAll('__TARGET__', JSON.stringify('*'));
  return `<script>(()=>{${script}})();</script>`;
}

/** `html` with `addition` before its last `</body>`, or at its end when it has none. */
export function beforeBodyEnd(html: string, addition: string): string {
  // Matched on the text itself: toLowerCase() can change a string's length
  // (a dotted capital I becomes two code units), which moved the index.
  let bodyEnd = -1;
  for (const match of html.matchAll(/<\/body>/gi)) bodyEnd = match.index;
  return bodyEnd === -1 ? `${html}${addition}` : `${html.slice(0, bodyEnd)}${addition}${html.slice(bodyEnd)}`;
}
