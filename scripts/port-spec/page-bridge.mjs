/**
 * `window.electronAPI` for a page of the port's real window, for the end to end specs that call it. It is
 * `page-core.mjs` turned round: the original's method names in front, and the port's own core behind them.
 *
 * It adds nothing the port does not answer. A method that is no message of `preload.ts` is not there.
 */
import fs from 'node:fs';
import { makeFill } from './page-fill.mjs';

/** What breaks a page of the port before `window.electronAPI` comes, for `same-tests.mjs`. It names a file. */
export const breakOf = ({ PORT_SPEC_BREAK: file }) => (file ? `${fs.readFileSync(file, 'utf8')}\n` : '');

/** The text of the script the page runs. */
export function bridgeScript(table, shapes) {
  return `(${installBridge.toString()})(${JSON.stringify(table)}, ${JSON.stringify(shapes)}, ${makeFill.toString()});`;
}

/* global window, btoa, atob, TextDecoder */
function installBridge(table, shapes, makeFill) {
  const core = window.__TAURI__?.core;
  if (!core || window.electronAPI) return;

  const filled = makeFill(shapes, () => {});

  function toBase64(bytes) {
    let text = '';
    for (const byte of bytes) text += String.fromCharCode(byte);
    return btoa(text);
  }

  function put(method, run) {
    const names = method.split('.');
    const last = names.pop();
    let group = api;
    for (const name of names) {
      group[name] = group[name] ?? {};
      group = group[name];
    }
    group[last] = run;
  }

  function paramsOf(call, values) {
    const params = {};
    call.takes.forEach(({ name, bytes }, place) => {
      const value = filled(values[place], shapes.takes[call.method]?.[place]);
      if (value === undefined) return;
      params[name] = bytes && ArrayBuffer.isView(value) ? toBase64(value) : value;
    });
    return call.descriptor ? { descriptor: params } : params;
  }

  /** Electron's own words for a handler that threw, with the port's name and message in them. */
  function refusal(channel, thrown) {
    let failure;
    try {
      failure = JSON.parse(String(thrown));
    } catch {
      failure = { name: 'Error', message: String(thrown) };
    }
    return new Error(`Error invoking remote method '${channel}': ${failure.name}: ${failure.message}`);
  }

  const listeners = new Map();
  let follows = false;

  function hearPushes() {
    if (follows) return;
    follows = true;
    const updates = new core.Channel();
    updates.onmessage = (text) => {
      const push = JSON.parse(text).change?.change;
      if (!push) return;
      for (const listener of [...(listeners.get(push.method) ?? [])]) {
        try {
          listener(...table.pushes[push.method].map((name) => push.params[name]));
        } catch (error) {
          // As in the original, the next listener still runs.
          console.error(error);
        }
      }
    };
    core.invoke('core_follow', { topic: 'app.push', updates }).catch((error) => {
      console.error(`rig: the core sends no pushes: ${error}`);
    });
  }

  // An answer of nothing is `null` in the port's JSON, also where the original gives `undefined`. The specs look for
  // `null` and never for `undefined`.
  const api = { platform: table.platform };
  for (const [channel, call] of Object.entries(table.calls)) {
    put(call.method, (...values) => {
      const asked = core.invoke('core_request', { name: channel, params: JSON.stringify(paramsOf(call, values)) });
      if (!call.waits) {
        asked.catch((error) => console.error(String(error)));
        return undefined;
      }
      return asked.then((text) => JSON.parse(text), (error) => {
        throw refusal(channel, error);
      });
    });
  }
  for (const method of Object.keys(table.pushes)) {
    put(method, (listener) => {
      hearPushes();
      const those = listeners.get(method) ?? new Set();
      listeners.set(method, those.add(listener));
      return () => those.delete(listener);
    });
  }
  // A terminal prints into the channel that the page joined it with, and never through a push. As in the original, a
  // window hears only the sessions it shows.
  const invoke = core.invoke.bind(core);
  const outputs = new Set();
  const sessionOf = new Map();
  core.invoke = (command, members) => {
    if (command === 'terminal_join' && sessionOf.has(members.terminal)) hearOutput(members);
    const asked = invoke(command, members);
    const isSnapshot = ['pty-host:snapshot', 'pty-host:snapshotAfter'].includes(members?.name);
    if (command === 'core_request' && isSnapshot) {
      asked.then((text) => {
        const [answer, params] = [JSON.parse(text), JSON.parse(members.params)];
        const { place } = Array.isArray(answer) ? answer[1] : answer;
        if (place) sessionOf.set(place.terminal, (params.snapshot ?? params).sessionId);
      }, () => undefined);
    }
    return asked;
  };
  function hearOutput({ terminal, updates }) {
    const [draw, decoder] = [updates.onmessage, new TextDecoder()];
    updates.onmessage = (update) => {
      draw(update);
      // What is no output is a word about it.
      if (typeof update === 'string') return;
      const text = decoder.decode(update, { stream: true });
      for (const listener of [...outputs]) listener(sessionOf.get(terminal), text);
    };
  }
  put('sessions.onData', (listener) => {
    outputs.add(listener);
    return () => outputs.delete(listener);
  });
  // The port's window types through the terminal it has joined, and its core has no message for it.
  let typing = Promise.resolve();
  async function type(sessionId, text) {
    const params = JSON.stringify({ sessionId, settle: false });
    const { place } = JSON.parse(await invoke('core_request', { name: 'pty-host:snapshot', params }));
    if (!place) return;
    const number = await invoke('terminal_join', { ...place, updates: new core.Channel() });
    await invoke('terminal_type', { number, text });
    await invoke('terminal_leave', { number });
  }
  put('sessions.write', (sessionId, text) => {
    typing = typing.then(() => type(sessionId, text)).catch((error) => console.error(String(error)));
  });
  // The port closes its own window this way, and its core has no message for it.
  put('window.close', () => { core.invoke('window_close'); });
  window.electronAPI = api;
}
