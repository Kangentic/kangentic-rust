/**
 * The core of a page the original's screen specs play in: `tests/ui/mock-electron-api.js`, behind the two things
 * the port's page knows of its window (`invoke` and `Channel` of `window.__TAURI__.core`, which
 * `crates/renderer/kit/src/link/window.rs` calls).
 *
 * JavaScript, because the mock it answers from is, and because it stands where Tauri's own script stands.
 * The page loads it as text, so `installCore` uses nothing from outside itself. The web demo has the same core
 * (`demo/core.mts`), over the same mock. What only the tests need is `installRig`.
 */

import { makeFill } from './page-fill.mjs';

/**
 * The text of the script that puts the core in a page, ahead of the page's own.
 *
 * @param {object} table `readTable`
 * @param {object} shapes `readShapes`
 * @param {(kind: string, about: string) => void} note Hears what the mock lacks. The page runs its text.
 * @param {string} [after] Statements that run behind it, and see `shapes` and `filled`.
 */
export function installScript(table, shapes, note, after = '') {
  return `(() => {
  // A spec that needs no core, or a page that is not the app's.
  if (window.__TAURI__) return;
  const shapes = ${JSON.stringify(shapes)};
  const note = ${note.toString()};
  const filled = (${makeFill.toString()})(shapes, note);
  (${installCore.toString()})(${JSON.stringify(table)}, shapes, filled, note);
  ${after}
})();`;
}

/** The text of the script a page of the tests runs before its own. */
export function coreScript(table, shapes) {
  return installScript(table, shapes, noteToConsole, `(${installRig.toString()})(shapes, filled);`);
}

/** Heard by `playwright-shim.ts`, which puts it with the test that runs. */
function noteToConsole(kind, about) {
  console.debug(`[port-rig] ${JSON.stringify({ kind, about: String(about).slice(0, 400) })}`);
}

/* global window, document, console, CanvasRenderingContext2D, setTimeout, btoa, atob, Element, EventTarget, MessageEvent, MouseEvent, MutationObserver, TextEncoder */
function installCore(table, shapes, filled, note) {
  /** A spec replaces methods while it runs, so each is looked up when it is called. */
  function groupAndMethod(method) {
    const path = method.split('.');
    const name = path.pop();
    const api = path.reduce((group, part) => group && group[part], window.electronAPI);
    return { api, name, there: Boolean(api) && typeof api[name] === 'function' };
  }

  function failureText(error) {
    const isError = error !== null && typeof error === 'object';
    const failure = {
      name: isError && typeof error.name === 'string' ? error.name : 'Error',
      message: isError && 'message' in error ? String(error.message) : String(error),
    };
    if (isError && typeof error.code === 'string') failure.code = error.code;
    return JSON.stringify(failure);
  }

  function toBase64(bytes) {
    let text = '';
    for (const byte of new Uint8Array(bytes.buffer ?? bytes, bytes.byteOffset ?? 0, bytes.byteLength)) {
      text += String.fromCharCode(byte);
    }
    return btoa(text);
  }

  function fromBase64(text) {
    return Uint8Array.from(atob(text), (character) => character.charCodeAt(0));
  }

  /** The port's messages are JSON, with bytes as base64. A Map or a Set would be empty there, and none is sent. */
  function answerText(answer) {
    const written = (name, value) => (value instanceof ArrayBuffer || ArrayBuffer.isView(value) ? toBase64(value) : value);
    return JSON.stringify(answer === undefined ? null : answer, written);
  }

  function argumentsOf(call, params) {
    const given = call.descriptor ? { ...params, ...params.descriptor } : params;
    const values = call.takes.map(({ name, optional, bytes }) => {
      const value = given[name];
      // The port writes a missing value as null.
      if (value === null && optional) return undefined;
      return bytes && typeof value === 'string' ? fromBase64(value) : value;
    });
    // A caller of the original leaves them out, and a spec can compare the list it was given.
    while (values.length > 0 && values[values.length - 1] === undefined) values.pop();
    return values;
  }

  async function answer(name, params) {
    if (OWN_REQUESTS[name]) return JSON.stringify(await OWN_REQUESTS[name](params));
    const call = table.calls[name];
    if (!call) {
      note('no-message', name);
      throw new Error(`rig: the original has no message ${name}`);
    }
    const { api, name: method, there } = groupAndMethod(call.method);
    if (!there) {
      note('no-mock', call.method);
      throw new Error(`rig: the mock has no ${call.method}`);
    }
    const answered = api[method](...argumentsOf(call, params ?? {}));
    if (!call.waits) return 'null';
    return answerText(filled(await answered, shapes.answers[call.method]));
  }

  // The terminals. The core of the port numbers them, and the mock knows them by their session.

  const terminalSessions = [];

  function terminalOf(sessionId) {
    const known = terminalSessions.indexOf(sessionId);
    return known >= 0 ? known : terminalSessions.push(sessionId) - 1;
  }

  /** What only the port asks for. `crates/shared/app-link/src/messages.rs` and `crates/shared/core-link/src/snapshot.rs` have them. */
  const OWN_REQUESTS = {
    'firstApp.build': () => 'spec-page',
    'firstApp.stop': () => null,
    // Nothing is read ahead, so the page asks the mock for each part itself, as it is when the spec has changed it.
    'firstApp.firstBoard': () => ({ pushes: 0, answers: [] }),
    'firstApp.boardCanBeUsed': () => null,
    // The window makes a browser ready for a pane that may open soon. The page's own element needs none.
    'pane.expect': () => null,
    // The core makes ready for a Command Terminal that is asked for next. The mock starts one at once.
    'session:readyTransient': () => null,
    // The core fetches what a task will start from. The mock has no git, and a test reads what was asked.
    'git:readyBaseBranch': (asked) => {
      (window.__mockReadyBaseBranchCalls ??= []).push(asked);
      return null;
    },
    // What a session printed, and where its terminal goes on. The mock has no offsets, so every place is 0.
    'pty-host:snapshot': async ({ sessionId }) => {
      const reply = await window.electronAPI.sessions.getScrollback(sessionId);
      const data = typeof reply === 'string' ? reply : '';
      hearData();
      // One that nobody joined. The mock sends no more before it hears that the last was taken.
      const forgotten = waiting.get(sessionId) ?? '';
      if (forgotten !== '') window.electronAPI.sessions.ackData?.(sessionId, forgotten.length);
      waiting.set(sessionId, '');
      return { data, place: { terminal: terminalOf(sessionId), offset: 0 } };
    },
    // The app's window sends the second question when the first is answered.
    'pty-host:snapshotAfter': async ({ name, params, snapshot }) => {
      const first = JSON.parse(await answer(name, params));
      // What the core said holds also when there is no snapshot.
      const second = await OWN_REQUESTS['pty-host:snapshot'](snapshot).catch((error) => ({ failure: JSON.parse(failureText(error)) }));
      return [first, second];
    },
  };

  let lastNumber = 0;
  const followers = new Map();
  const joined = new Map();
  /** What a session printed after its snapshot and before a terminal joined. The real core goes on from the snapshot's place. */
  const waiting = new Map();
  const encoder = new TextEncoder();
  const hears = { pushes: false, data: false };

  function sendTo(channel, message) {
    if (typeof channel.onmessage === 'function') channel.onmessage(message);
  }

  /**
   * A spec that writes the state of an activity as its reason too, which the original's page never reads. The main
   * process sends `turn-active` for a turn that runs, and the port's type has no other word for it. It always sends a
   * reason too, so one that a spec leaves out is the plainest one, `idle`.
   */
  function asSent(method, parameter, value) {
    if (method !== 'sessions.onActivity' || parameter !== 'reason') return value;
    if (!value) return { kind: 'idle', since: Date.now() };
    return value.kind === 'thinking' ? { ...value, kind: 'turn-active' } : value;
  }

  /**
   * A session that a spec removes. `remove` of `src/main/pty/session-manager.ts` and the mock's own removal send it as
   * ended. Anywhere else the original reads a session without a status as one that runs, so nothing is put in there.
   */
  function asRemoved(method, value) {
    const isSession = method === 'sessions.onRemoved' && value !== null && typeof value === 'object';
    return isSession && value.status === undefined ? { ...value, status: 'exited' } : value;
  }

  function hearPush(method, names) {
    const { api, name, there } = groupAndMethod(method);
    if (!there) return;
    api[name]((...values) => {
      const params = {};
      names.forEach((parameter, index) => {
        let value = filled(asRemoved(method, values[index]), shapes.pushes[method]?.[index]);
        if (value === undefined) {
          // The original's own type says that it is there, and the port reads it so.
          const missing = shapes.missing[method]?.[index];
          if (missing !== undefined) note('filled', `${method} ${parameter}`);
          value = JSON.parse(missing ?? 'null');
        }
        params[parameter] = asSent(method, parameter, value);
      });
      for (const follower of [...followers.values()]) {
        follower.revision += 1;
        sendTo(follower.channel, JSON.stringify({
          // `SentPush` of `crates/shared/app-link/src/messages.rs`. The page listens on the channel. It names this page (0), or a
          // window of its own would leave out what its kind does not list, and the original's mock leaves out nothing.
          change: { revision: follower.revision, change: { channel: table.channels[method], method, params, to: 0 } },
        }));
      }
    });
  }

  /** The original's window subscribes to each push once, and so does this. */
  function hearPushes() {
    if (hears.pushes) return;
    hears.pushes = true;
    // Before a terminal joins, as the original's window does. A spec looks whether anybody hears the output.
    if (window.electronAPI.sessions?.onData) hearData();
    for (const [method, names] of Object.entries(table.pushes)) {
      if (method !== 'sessions.onData') hearPush(method, names);
    }
    // The mock's reset forgets who hears the zoom, because each pane of the original asks for it anew.
    const zoom = 'browser.onZoomChanged';
    const browser = window.__mockBrowser;
    if (!browser?.reset || !table.pushes[zoom]) return;
    const reset = browser.reset;
    browser.reset = () => {
      reset();
      hearPush(zoom, table.pushes[zoom]);
    };
  }

  function follow(topic, channel) {
    if (topic !== 'app.push') {
      note('no-topic', topic);
      throw new Error(`rig: the core has no topic ${topic}`);
    }
    hearPushes();
    lastNumber += 1;
    const number = lastNumber;
    followers.set(number, { channel, revision: 0 });
    setTimeout(() => {
      if (followers.has(number)) {
        sendTo(channel, JSON.stringify({ whole: { revision: 0, state: { trouble: null } } }));
      }
    }, 0);
    return number;
  }

  function sendOutput(terminal, text) {
    if (text === '') return;
    terminal.undrawn += text.length;
    // The page waits for a buffer of its own, not for a view of a larger one.
    sendTo(terminal.channel, encoder.encode(text).buffer);
  }

  function hearData() {
    if (hears.data) return;
    hears.data = true;
    window.electronAPI.sessions.onData((sessionId, data) => {
      const drawing = [...joined.values()].filter((terminal) => terminal.sessionId === sessionId);
      for (const terminal of drawing) sendOutput(terminal, data);
      if (waiting.has(sessionId)) {
        waiting.set(sessionId, waiting.get(sessionId) + data);
        return;
      }
      // The port's core sends output only to a page that draws it, and waits for no other. So it counts as taken.
      if (drawing.length === 0) window.electronAPI.sessions.ackData?.(sessionId, data.length);
    });
  }

  function join(terminal, channel) {
    const sessionId = terminalSessions[terminal];
    if (sessionId === undefined) throw new Error('No such terminal');
    hearData();
    lastNumber += 1;
    const number = lastNumber;
    const joining = { sessionId, channel, undrawn: 0 };
    joined.set(number, joining);
    sendOutput(joining, waiting.get(sessionId) ?? '');
    waiting.delete(sessionId);
    return number;
  }

  let copied = '';
  const COMMANDS = {
    core_request: ({ name, params }) => answer(name, JSON.parse(params)),
    core_follow: ({ topic, updates }) => follow(topic, updates),
    core_unfollow: ({ number }) => {
      followers.delete(number);
      return null;
    },
    terminal_join: ({ terminal, updates }) => join(terminal, updates),
    // The port's core counts what it sent, and the original's page tells the number.
    terminal_drawn: ({ number }) => {
      const terminal = joined.get(number);
      if (!terminal) return null;
      window.electronAPI.sessions.ackData?.(terminal.sessionId, terminal.undrawn);
      terminal.undrawn = 0;
      return null;
    },
    terminal_type: async ({ number, text }) => {
      const terminal = joined.get(number);
      if (terminal) await window.electronAPI.sessions.write(terminal.sessionId, text);
      return null;
    },
    terminal_leave: ({ number }) => {
      joined.delete(number);
      return null;
    },
    // WebKit alone asks the window for these. One page is all that copies and pastes here.
    clipboard_read: () => copied,
    clipboard_write: ({ text }) => {
      copied = text;
      return null;
    },
    // Where a dropped file is: `window/files.rs` of `crates/app`. The original asks its preload.
    file_path: ({ name, modified }) => window.electronAPI.webUtils.getPathForFile(new File([], name, { lastModified: modified })),
    // A plain browser shows no menu of the system, and has no title bar that moves the window.
    system_menu: () => null,
    window_drag: () => null,
    window_close: () => {
      window.electronAPI.window.close();
      return null;
    },
  };

  class Channel {
    onmessage = null;
  }

  async function invoke(command, members) {
    const run = COMMANDS[command];
    if (!run) {
      note('no-command', command);
      throw failureText(new Error(`rig: the window has no command ${command}`));
    }
    try {
      return await run(members ?? {});
    } catch (error) {
      throw failureText(error);
    }
  }

  window.__TAURI__ = { core: { invoke, Channel } };
}

/** What only the tests need besides. */
function installRig(shapes, filled) {
  // Every `data-testid` the page draws, told once each. `causes.mjs` tells by them whether a screen is in the app.
  const drawn = new Set();
  let untold = [];
  function look(element) {
    const id = element.getAttribute('data-testid');
    if (!id || drawn.has(id)) return;
    drawn.add(id);
    if (untold.length === 0) {
      setTimeout(() => {
        console.debug(`[port-rig-drawn] ${JSON.stringify(untold)}`);
        untold = [];
      }, 100);
    }
    untold.push(id);
  }
  new MutationObserver((changes) => {
    for (const { type, target, addedNodes } of changes) {
      if (type === 'attributes') look(target);
      for (const node of addedNodes) {
        if (node.nodeType !== 1) continue;
        look(node);
        for (const inner of node.querySelectorAll('[data-testid]')) look(inner);
      }
    }
  }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-testid'] });

  /** For what a spec writes into a store, or gives one of its actions. `crates/port-tools/spec-page` asks for it. */
  window.__portSpecFill = {
    field: (store, name, value) => filled(value, shapes.stores[store]?.fields[name]),
    argument: (store, action, place, value) => filled(value, shapes.stores[store]?.actions[action]?.[place]),
  };

  // A spec that starts its browser without WebGL does it to read a terminal's text from the page: the original then draws
  // each row as an element. The port draws on a canvas either way, so its own reader of the rows, which only a
  // development page has, says what stands in them. The elements are the rig's. A color of a cell is not in them.
  function hasNoWebgl() {
    try {
      const context = document.createElement('canvas').getContext('webgl2');
      context?.getExtension('WEBGL_lose_context')?.loseContext();
      return context === null;
    } catch {
      return false;
    }
  }
  if (hasNoWebgl()) {
    const showRows = () => {
      window.requestAnimationFrame(showRows);
      const sessions = new Set((window.__kangenticTerminalGrids?.() ?? []).map(({ sessionId }) => sessionId));
      for (const sessionId of sessions) {
        const at = sessionId && window.__kangenticScrollLatency?.terminalRect(sessionId);
        if (!at || at.width === 0) continue;
        const screen = [...document.querySelectorAll('.xterm .xterm-screen')].find((element) => {
          const box = element.getBoundingClientRect();
          return Math.abs(box.x - at.x) < 2 && Math.abs(box.y - at.y) < 2;
        });
        const [grid] = window.__kangenticTerminalGridRows(sessionId);
        if (!screen || !grid) continue;
        let rows = screen.querySelector('.xterm-rows');
        if (!rows) {
          rows = document.createElement('div');
          rows.className = 'xterm-rows';
          rows.style.cssText = 'position: absolute; inset: 0; overflow: hidden; opacity: 0; pointer-events: none; white-space: pre';
          screen.append(rows);
        }
        const words = grid.viewportRows.join('\n');
        if (rows.dataset.words === words) continue;
        rows.dataset.words = words;
        rows.replaceChildren(...grid.viewportRows.map((words) => {
          const row = document.createElement('div');
          row.textContent = words;
          return row;
        }));
      }
    };
    window.requestAnimationFrame(showRows);
  }

  // The page takes the names of the fonts from the mock, and then measures each one, because its list holds those with letters of one
  // width. All the mock names are such fonts. So they measure alike here, also on a computer that has none of them.
  const canvas = window.CanvasRenderingContext2D?.prototype;
  if (canvas) {
    const measureText = canvas.measureText;
    canvas.measureText = function measured(words) {
      // This is how `crates/shared/window-api/src/local_fonts.rs` measures, and nothing else does.
      return /^32px "?[^",]+"?, (?:sans-)?serif$/.test(this.font) ? { width: words.length * 16 } : measureText.call(this, words);
    };
  }

  // React makes `onMouseEnter` out of `mouseover`, and a spec sends that one. The port hears the browser's own
  // `mouseenter`, which the browser sends beside it for a real pointer.
  document.addEventListener('mouseover', (event) => {
    if (event.isTrusted || event.relatedTarget) return;
    for (let element = event.target; element instanceof Element; element = element.parentElement) {
      element.dispatchEvent(new MouseEvent('mouseenter'));
    }
  }, true);
}
