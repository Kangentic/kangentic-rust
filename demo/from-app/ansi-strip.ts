/**
 * A terminal's output as plain text: the escape sequences and control bytes taken out. A copy of
 * the app's own.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to the original.
 */

export function stripAnsiEscapes(text: string): string {
  return text
    // Sequences that end in ST or BEL: OSC, DCS, APC, PM, SOS.
    .replace(/(?:\x1b[P\]X^_]|\x90|\x9d|\x9e|\x9f|\x98)[\s\S]*?(?:\x1b\\|\x07|\x9c)/g, '')
    // CSI: colors, cursor moves, erase, modes.
    .replace(/(?:\x1b\[|\x9b)[\x30-\x3f]*[\x20-\x2f]*[\x40-\x7e]/g, '')
    // Two characters after ESC.
    .replace(/\x1b[\x20-\x7e]/g, '')
    // Single bytes of C1, then of C0 but tab and the two line ends.
    .replace(/[\x80-\x9f]/g, '')
    .replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/g, '')
    .replace(/\r\n/g, '\n')
    .replace(/\r/g, '\n')
    .replace(/\n{3,}/g, '\n\n')
    .replace(/(?<![ \t])[ \t]+$/gm, '');
}
