/**
 * Imported before the originals. The recorder refuses `node:http`, so this gives them a server that listens to
 * nothing: a recording hands it each request itself.
 */
type Listener = (request: unknown, response: unknown) => void;
const scope = globalThis as { Proxy: ProxyConstructor };
const NodeProxy = scope.Proxy;

let listener: Listener | undefined;
export function answer(request: unknown, response: unknown): void {
  listener!(request, response);
}

function createServer(heard: Listener): unknown {
  listener = heard;
  return {
    on: () => undefined, once: () => undefined, removeListener: () => undefined,
    listen: (_port: number, _address: string, listening: () => void) => { queueMicrotask(listening); },
    address: () => ({ port: 4000 }),
    closeAllConnections: () => undefined, close: () => { listener = undefined; },
  };
}

scope.Proxy = new NodeProxy(NodeProxy, {
  construct: (target, [stand, handler]: [object, ProxyHandler<object>]) => {
    if (!/outside:(node:)?http\b(?!2)/.test(new Error().stack!)) return new target(stand, handler);
    const get: ProxyHandler<object>['get'] = (from, key, receiver) => (key === 'createServer' ? createServer : handler.get!(from, key, receiver));
    return new target(stand, { ...handler, get });
  },
});
