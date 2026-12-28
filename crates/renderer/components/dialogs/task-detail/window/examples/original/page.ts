/**
 * In place of the recorder's page: calls to the main process wait here too, and everything else is the browser's.
 */
import { i18n } from '@lingui/core';
import { compileMessage } from '@lingui/message-utils/compileMessage';

type Waits = { name: string; resolve: (value: unknown) => void; reject: (error: unknown) => void };
let waiting: Waits[] = [];
/** What was asked, and what the stand-ins say. */
export const heard: unknown[][] = [];

const group = (groupName: string): object => new Proxy({}, {
  // The calls to Linear are a level deeper than all others.
  get: (_target, method): unknown => (`${groupName}.${String(method)}` === 'backlog.linear' ? group('backlog.linear') : (...values: unknown[]) => {
    if (method === 'getDescriptor') return null;
    if (/^on[A-Z]/.test(String(method))) return () => undefined;
    heard.push(['call', `${groupName}.${String(method)}`, ...values]);
    return new Promise((resolve, reject) => { waiting.push({ name: `${groupName}.${String(method)}`, resolve, reject }); });
  }),
});
const computer: Record<string, string> = { platform: 'win32', arch: 'x64' };
Object.assign(window, { electronAPI: new Proxy({}, { get: (_target, name) => computer[String(name)] ?? group(String(name)) }) });

/** Ends the oldest call of this name. */
export function settle(name: string, end: (waits: Waits) => void): void {
  const index = waiting.findIndex((waits) => waits.name === name);
  if (index < 0) throw new Error(`nothing waits for ${name}`);
  end(waiting.splice(index, 1)[0]);
}
export const forgetCalls = (): void => { waiting = []; };

i18n.setMessagesCompiler(compileMessage);
i18n.loadAndActivate({ locale: 'en', messages: {} });

// The scenes' hooks have no use here.
export const page = {};
export const endings: Array<() => void> = [];
export const replaceGlobals = (): void => undefined;
export const play = (): never => { throw new Error('a hook is played by the recorder'); };
