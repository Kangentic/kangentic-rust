// Tauri's `invoke`, over the messages of the browser. Tauri puts the key in, which no script of the page can read.
(() => {
  const key = __INVOKE_KEY__;
  const { call, hears } = window.__KANGENTIC_CALL__;
  delete window.__KANGENTIC_CALL__;

  const run = (number, value) => window.__TAURI_INTERNALS__.runCallback(number, value);
  hears((kind, number, index, value) => {
    // Tauri's numbers have 32 bits, and Chromium's messages carry them with a sign.
    const callback = number >>> 0;
    if (kind === 0) run(callback, JSON.parse(value));
    else if (kind === 1) run(callback, value);
    else if (kind === 2) run(callback, { message: JSON.parse(value), index });
    else if (kind === 3) run(callback, { message: value, index });
    else (0, eval)(value);
  });

  const inBytes = (payload) => {
    if (payload instanceof ArrayBuffer) return new Uint8Array(payload);
    if (ArrayBuffer.isView(payload)) {
      return new Uint8Array(payload.buffer, payload.byteOffset, payload.byteLength);
    }
    return Array.isArray(payload) ? payload : null;
  };
  // As Tauri writes what a command gets. A channel says there what it is.
  const written = (payload) => JSON.stringify(payload, (_, value) => {
    if (value instanceof Map) return Object.fromEntries(value.entries());
    if (value instanceof Uint8Array) return Array.from(value);
    if (value instanceof ArrayBuffer) return Array.from(new Uint8Array(value));
    if (typeof value === 'object' && value !== null && '__TAURI_TO_IPC_KEY__' in value) {
      return value.__TAURI_TO_IPC_KEY__();
    }
    return value;
  });

  const postMessage = ({ cmd, callback, error, payload, options }) => {
    const bytes = inBytes(payload);
    const headers = [...new Headers(options?.headers ?? {})];
    const head = { cmd, callback, error, key, headers, isBytes: bytes !== null };
    const body = bytes === null ? written(payload) : JSON.stringify(Array.from(bytes));
    call(`${JSON.stringify(head)}\n${body}`);
  };
  Object.defineProperty(window.__TAURI_INTERNALS__, 'postMessage', { value: postMessage });
})();
