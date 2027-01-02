/**
 * Which method of `window.electronAPI` stands behind each message the port sends, and in which order it takes the
 * message's members. It comes from the recordings of `src/preload/preload.ts`, which
 * `crates/shared/window-api` holds the port's own messages to. Those in `newer/` are the messages that only a later
 * version of the original has.
 */
import fs from 'node:fs';
import path from 'node:path';

const FIXTURES = path.join('crates', 'shared', 'window-api', 'fixtures');

function recorded(root, name) {
  return JSON.parse(fs.readFileSync(path.join(root, FIXTURES, `${name}.json`), 'utf8')).cases;
}

function cases(root, name) {
  return [...recorded(root, name), ...recorded(root, `newer/${name}`)];
}

/** One descriptor in the port's message is the `kind` and the `params` of the original's method. */
const FROM_DESCRIPTOR = new Set(['popOut.open', 'popOut.close', 'popOut.focus', 'popOut.isOpen']);

/**
 * @returns {{
 *   calls: Record<string, { method: string, waits: boolean, takes: Array<{ name: string, optional: boolean, bytes: boolean }>, descriptor: boolean }>,
 *   pushes: Record<string, string[]>,
 *   channels: Record<string, string>,
 *   newer: string[],
 * }} `newer` are the methods that the types in `src/` do not have.
 */
export function readTable(root) {
  const signatures = new Map(cases(root, 'preload-signatures').map((one) => [one.input[0], one.output]));
  const signatureOf = (method) => {
    const signature = signatures.get(method);
    if (!signature) throw new Error(`No recorded signature for ${method}`);
    return signature;
  };
  const calls = {};
  for (const { input: [method], output } of cases(root, 'preload-calls')) {
    if (calls[output.channel]) throw new Error(`Two methods share ${output.channel}`);
    calls[output.channel] = {
      method,
      // What is sent and not waited for has no answer, whatever the mock gives back.
      waits: output.kind !== 'Send',
      takes: signatureOf(method).takes.map(({ name, optional, type }) => ({
        name,
        optional,
        bytes: type === 'Uint8Array',
      })),
      descriptor: FROM_DESCRIPTOR.has(method),
    };
  }
  const pushes = {};
  // On which channel each push comes, by its method.
  const channels = {};
  for (const { input: [method], output } of cases(root, 'preload-pushes')) {
    pushes[method] = signatureOf(method).takes.map(({ name }) => name);
    channels[method] = output.channel;
  }
  const newer = recorded(root, 'newer/preload-signatures').map((one) => one.input[0]);
  return { calls, pushes, channels, newer };
}
