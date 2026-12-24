const state = globalThis as unknown as { Proxy: ProxyConstructor; realProxy?: ProxyConstructor };
if (state.realProxy) state.Proxy = state.realProxy;
delete state.realProxy;

export {};
