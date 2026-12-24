// The page the originals find when they load. It has no element in it and no main process behind it.
import { i18n } from '@lingui/core';
import { compileMessage } from '@lingui/message-utils/compileMessage';

const nothing = () => {};
const media = { matches: false, addEventListener: nothing, removeEventListener: nothing };
const electronAPI = new Proxy({ platform: 'win32', popOut: { getDescriptor: () => null } } as Record<string, unknown>, {
  get: (known, name) => known[String(name)] ?? new Proxy({}, {
    get: (_, method) => () => { throw new Error(`the first drawing asked for ${String(name)}.${String(method)}`); },
  }),
});
const page = {
  electronAPI,
  matchMedia: () => media,
  addEventListener: nothing,
  removeEventListener: nothing,
  devicePixelRatio: 1,
  innerWidth: 1280,
  innerHeight: 800,
  location: { search: '', hash: '', href: 'http://localhost/' },
  localStorage: { getItem: () => null, setItem: nothing, removeItem: nothing },
};
const element = { style: { setProperty: nothing }, classList: { add: nothing, remove: nothing, toggle: nothing }, setAttribute: nothing };
Object.assign(globalThis, {
  window: page,
  localStorage: page.localStorage,
  document: { ...page, documentElement: element, body: element, hasFocus: () => true },
});

// English, read from the code as the app does when a catalog has no entry.
i18n.setMessagesCompiler(compileMessage);
i18n.loadAndActivate({ locale: 'en', messages: {} });
