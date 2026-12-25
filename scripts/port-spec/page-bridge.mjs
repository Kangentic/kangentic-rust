/**
 * `window.electronAPI` for a page of the port's real window, for the end to end specs that call it. It is
 * `page-core.mjs` turned round: the original's method names in front, and the port's own core behind them.
 *
 * It adds nothing the port does not answer. A method that is no message of `preload.ts` is not there.
 */

/** The text of the script the page runs. */
export function bridgeScript(table) {
  return `(${installBridge.toString()})(${JSON.stringify(table)});`;
}

/* global window, btoa, atob */
function installBridge(table) {
  const core = window.__TAURI__?.core;
  if (!core || window.electronAPI) return;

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
      const value = values[place];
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
  // The port closes its own window this way, and its core has no message for it.
  put('window.close', () => { core.invoke('window_close'); });
  window.electronAPI = api;
}
