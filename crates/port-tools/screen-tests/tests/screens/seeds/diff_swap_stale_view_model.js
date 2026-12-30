(isOriginal) => {
  // While `__gate.holding` is true, holds what brings a comparison its answer. What it holds it keeps until `release`.
  const held = [];
  const gate = {
    holding: false,
    count: () => held.length,
    release: () => {
      gate.holding = false;
      held.splice(0).forEach((deliver) => deliver());
    },
  };
  const pass = (deliver) => (gate.holding ? held.push(deliver) : deliver());
  window.__gate = gate;
  window.__rejections = [];
  window.addEventListener('unhandledrejection', (event) => {
    window.__rejections.push(String(event.reason?.message || event.reason));
  });

  if (isOriginal) {
    // 0.74.0 compares in a worker, which answers { type: 1, seq } to a request { type: 0, req, method }.
    const comparisons = new Set();
    window.Worker = class extends window.Worker {
      postMessage(message, ...rest) {
        if (message?.type === 0 && message.method === '$computeDiff') comparisons.add(String(message.req));
        return super.postMessage(message, ...rest);
      }
      get onmessage() { return super.onmessage; }
      set onmessage(handler) {
        super.onmessage = typeof handler !== 'function' ? handler : (event) => {
          const deliver = () => { handler.call(this, event); };
          if (event.data?.type === 1 && comparisons.has(String(event.data.seq))) pass(deliver);
          else deliver();
        };
      }
    };
    return;
  }
  // The port compares in the page, and begins after a message that the page sends itself.
  const onmessage = Object.getOwnPropertyDescriptor(MessagePort.prototype, 'onmessage');
  Object.defineProperty(MessagePort.prototype, 'onmessage', {
    configurable: true,
    get: onmessage.get,
    set(handler) {
      onmessage.set.call(this, typeof handler !== 'function' ? handler : (event) => {
        pass(() => { handler.call(this, event); });
      });
    },
  });
}
