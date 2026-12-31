/**
 * The terminal of the scripted phone. As the app on a phone does, it shows the screen it is answered with, writes what follows
 * into the same terminal, and begins anew when the size has changed. How the output is cut into pieces depends on the load of
 * the computer, so only what is on the screen in the end can be compared.
 */
import unicode11 from '@xterm/addon-unicode11';
import headless from '@xterm/headless';

const { Terminal } = headless;
const { Unicode11Addon } = unicode11;
/** Rows above the screen that the app on a phone keeps. */
const SCROLLBACK = 2000;

/** Asks for the terminal of a session and shows it. Nothing if the session has none. */
export async function openTerminal(phone, sessionId) {
  const { payload } = await phone.ask('read-stream', { sessionId, action: 'subscribe' });
  if (!payload?.ptyDimensions) return undefined;
  let next = phone.eventsAtAnswer;
  const { cols, rows } = payload.ptyDimensions;
  const terminal = new Terminal({ cols, rows, scrollback: SCROLLBACK, allowProposedApi: true });
  terminal.loadAddon(new Unicode11Addon());
  terminal.unicode.activeVersion = '11';
  const write = (text) => new Promise((resolve) => { terminal.write(text, resolve); });
  await write(payload.scrollback);
  return {
    cols,
    rows,
    /** The lines on the screen, with all that came until now. */
    async lines() {
      for (; next < phone.events.length; next += 1) {
        const event = phone.events[next];
        if (event.kind === 'terminal' && event.sessionId === sessionId) await write(event.payload.data);
      }
      const { active } = terminal.buffer;
      return Array.from({ length: rows }, (_, row) => active.getLine(active.baseY + row)?.translateToString(true) ?? '');
    },
  };
}
