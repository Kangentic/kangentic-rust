(call) => {
  let hear = () => {};
  // `calls.js` takes it away again, before any script of the page runs.
  Object.defineProperty(window, '__KANGENTIC_CALL__', {
    configurable: true,
    value: { call, hears: (hearer) => { hear = hearer; } },
  });
  // The first word of each page, so what the last one asked for is forgotten before this one asks.
  call('begins');
  window.addEventListener('load', () => call('loaded'));
  return (kind, number, index, value) => hear(kind, number, index, value);
}
