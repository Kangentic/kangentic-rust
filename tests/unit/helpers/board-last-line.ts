/**
 * What the tests of this repo's own board ask of the last line of an agent's answer. The app is more forgiving, with capitals
 * and Markdown, and its own tests show that (`crates/shared/domain/tests/`). A script and a skill have to print the exact line.
 */

export function lastLineOf(message: string): string {
  return message.trimEnd().split('\n').at(-1) ?? '';
}

/** Whether a row of `kangentic.json` with this pattern runs. The board has a whole line, or `!` with a start and `*`. */
export function lastLineMeets(pattern: string, message: string): boolean {
  const lastLine = lastLineOf(message);
  if (!/[!*\n]/.test(pattern)) return lastLine === pattern;
  const refusedStart = /^!([^!*\n]+)\*$/.exec(pattern)?.[1];
  if (refusedStart === undefined) throw new Error(`lastLineMeets does not know a pattern like "${pattern}"`);
  return !lastLine.startsWith(refusedStart);
}

/** What an agent asks the owner of the board, when its message ends on that line. */
export function questionForOwner(message: string): string | null {
  return /^Needs owner: (.+)$/.exec(lastLineOf(message))?.[1] ?? null;
}
