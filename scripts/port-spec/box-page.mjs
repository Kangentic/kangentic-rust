/**
 * What the port's page knows of its window (`invoke` and `Channel` of `window.__TAURI__.core`, which
 * `crates/renderer/kit/src/link/window.rs` calls), for a page in Chromium in the test container. Behind it is the port's
 * real core, through the WebSocket of `crates/port-tools/box-window`.
 *
 * JavaScript, because it stands where Tauri's own script stands. The page loads it as text, so `installWindow` uses
 * nothing from outside itself.
 */

/** The text of the script a page runs before its own. */
export function boxPageScript(port) {
  return `(${installWindow.toString()})(${JSON.stringify(port)});`;
}

/** Where the page of a further window is, from what `crates/port-tools/box-window` says of it. */
export function pageAddress(server, { page, arguments: given }) {
  return `http://localhost:${server}/?${new URLSearchParams({ page: String(page), arguments: JSON.stringify(given) })}`;
}

/* global window, WebSocket, DataView, URLSearchParams */
export function installWindow(port) {
  // A frame inside the page has no window of its own, and a page is given one once. The empty one a page starts as is
  // no load of the app.
  if (window.top !== window || window.__TAURI__ || window.location.protocol === 'about:') return;

  // The address of a window beside the main one says which it is, and what it was opened with. See `pageAddress`.
  const opened = new URLSearchParams(window.location.search);
  if (opened.has('arguments')) window.__kangenticWindowArguments = JSON.parse(opened.get('arguments'));

  const socket = new WebSocket(`ws://127.0.0.1:${port}/`);
  socket.binaryType = 'arraybuffer';
  const answers = new Map();
  const channels = new Map();
  /** What the page sent before the connection was open. */
  let early = [];
  let lastCall = 0;
  let lastChannel = 0;

  function lose() {
    early = null;
    const lost = JSON.stringify({ name: 'LinkError', message: 'the connection to the core was lost' });
    for (const { reject } of answers.values()) reject(lost);
    answers.clear();
  }

  socket.onopen = () => {
    for (const text of early) socket.send(text);
    early = null;
  };
  socket.onclose = lose;
  socket.onmessage = ({ data }) => {
    if (typeof data !== 'string') {
      const channel = channels.get(new DataView(data).getUint32(0, true));
      // The page waits for a buffer of its own, not for a view of a larger one.
      channel?.onmessage?.(data.slice(4));
      return;
    }
    const heard = JSON.parse(data);
    if (heard.channel !== undefined) {
      channels.get(heard.channel)?.onmessage?.(heard.message);
      return;
    }
    const waiting = answers.get(heard.call);
    answers.delete(heard.call);
    if (heard.refused !== undefined) waiting?.reject(heard.refused);
    else waiting?.resolve(heard.ok);
  };

  class Channel {
    onmessage = null;

    constructor() {
      lastChannel += 1;
      this.number = lastChannel;
      channels.set(this.number, this);
    }

    /** In the message, a channel is its number. */
    toJSON() {
      return this.number;
    }
  }

  function invoke(command, members) {
    if (command === 'window_close') return window.__portBoxClose();
    return new Promise((resolve, reject) => {
      lastCall += 1;
      answers.set(lastCall, { resolve, reject });
      const text = JSON.stringify({ call: lastCall, command, members: members ?? {} });
      if (early) early.push(text);
      else if (socket.readyState === WebSocket.OPEN) socket.send(text);
      else lose();
    });
  }

  window.__TAURI__ = { core: { invoke, Channel } };
  // Before anything the page asks.
  invoke('window_page', { page: Number(opened.get('page') ?? 0) }).catch(() => undefined);
}
