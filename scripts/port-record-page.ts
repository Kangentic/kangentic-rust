// The page a component of the original finds when scripts/port-record.mjs draws it: 1280 by 800, on Windows, in
// English, with nothing in it. Import it first, because some originals read the page while they load.
//
// A first drawing never asks the main process anything, so a call to it stops the recording. To give a component
// something else, set it on `window` after this import.
import { i18n } from '@lingui/core';
import { compileMessage } from '@lingui/message-utils/compileMessage';
import { I18nProvider } from '@lingui/react';
import { createElement } from 'react';
import type { ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

const nothing = () => {};
const media = { matches: false, addEventListener: nothing, removeEventListener: nothing };
const electronAPI = new Proxy({ platform: 'win32', popOut: { getDescriptor: () => null } } as Record<string, unknown>, {
  get: (known, name) => known[String(name)] ?? new Proxy({}, {
    get: (_, method) => () => {
      const call = `window.electronAPI.${String(name)}.${String(method)}()`;
      (globalThis as { portRecordRefused?: string }).portRecordRefused ??= call;
      throw new Error(`port-record: the original used ${call}`);
    },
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

// The English texts are the ones in the code, as in the app when a catalog has no entry.
i18n.setMessagesCompiler(compileMessage);
i18n.loadAndActivate({ locale: 'en', messages: {} });

/** The markup of a component's first drawing. */
export const drawn = (element: ReactElement): string => renderToStaticMarkup(createElement(I18nProvider, { i18n }, element));
