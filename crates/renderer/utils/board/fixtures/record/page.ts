/**
 * The page the originals run in. Import this before any original: some of them read `window` while they
 * load, such as `IS_MAC` in keybindings.ts.
 */
import { i18n } from '@lingui/core';
import { compileMessage } from '@lingui/message-utils/compileMessage';

type Calls = Record<string, Record<string, (...values: never[]) => unknown>>;

const electronAPI: Record<string, unknown> = { platform: process.platform };
Object.assign(globalThis, { window: globalThis, electronAPI });

// English, read from the code as the app does when a catalog has no entry.
i18n.setMessagesCompiler(compileMessage);
i18n.loadAndActivate({ locale: 'en', messages: {} });

/** Runs `body` with these answers from the main process, and gives back what `body` returns. */
export async function withMain<Result>(calls: Calls, body: () => Result | Promise<Result>): Promise<Result> {
  const before = { ...electronAPI };
  Object.assign(electronAPI, calls);
  try {
    return await body();
  } finally {
    for (const key of Object.keys(electronAPI)) delete electronAPI[key];
    Object.assign(electronAPI, before);
  }
}
