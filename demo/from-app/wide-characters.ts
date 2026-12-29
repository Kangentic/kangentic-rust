/**
 * The width of each character in a terminal, by Unicode 11, as every terminal of the app has it.
 * xterm's own table is older and counts an emoji as one column, which shifts each row after it.
 * A copy of the app's own functions.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to the original.
 */

import { Unicode11Addon } from '@xterm/addon-unicode11';
import type { IUnicodeVersionProvider, Terminal as XtermTerminal } from '@xterm/xterm';

/**
 * What `activateUnicode11` needs of a terminal, of `@xterm/xterm` and of `@xterm/headless` alike.
 * `loadAddon` stays a method: written as a property, TypeScript refuses one of the two packages.
 */
interface Unicode11HostTerminal {
  loadAddon(addon: { activate(terminal: never): void; dispose(): void }): void;
  unicode: { activeVersion: string };
}

/**
 * Switch a terminal to the Unicode 11 widths. Call it right after `new Terminal(...)`, before any
 * write. `loadAddon` alone only registers the table.
 */
export function activateUnicode11(terminal: Unicode11HostTerminal): void {
  terminal.loadAddon(new Unicode11Addon());
  terminal.unicode.activeVersion = '11';
}

/** The addon hands its table out only through `activate`, so a stand-in terminal takes it. */
function captureUnicode11Provider(): IUnicodeVersionProvider {
  let captured: IUnicodeVersionProvider | undefined;
  const stub = {
    unicode: {
      register(provider: IUnicodeVersionProvider): void {
        captured = provider;
      },
    },
  };
  new Unicode11Addon().activate(stub as unknown as XtermTerminal);
  if (!captured) {
    throw new Error(
      'Unicode11Addon.activate registered no width provider; @xterm/addon-unicode11 changed shape',
    );
  }
  return captured;
}

const unicode11Provider = captureUnicode11Provider();

/** Columns one code point takes: 0 for controls and combining marks, 2 for wide glyphs. */
export function wcwidthV11(codepoint: number): 0 | 1 | 2 {
  return unicode11Provider.wcwidth(codepoint);
}
