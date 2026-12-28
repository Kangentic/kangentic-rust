/**
 * In place of the recorder's page: the main process says what a walk makes it say, what it is asked is written down, and
 * everything else is the browser's.
 */
import type { Answers } from '../../../../../scripts/port-walk';

/** What was asked, and what the stand-ins say. */
export const heard: unknown[][] = [];
let answers: Answers = {};
export const answerWith = (more: Answers, startsOver = false): void => { answers = startsOver ? more : { ...answers, ...more }; };

/** With sorted keys, as the port writes a value. */
function sorted(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(sorted);
  if (typeof value !== 'object' || value === null) return value;
  return Object.fromEntries(Object.entries(value).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, sorted(member)]));
}
export const write = (...line: unknown[]): void => { heard.push(sorted(line) as unknown[]); };

const ask = (name: string, values: unknown[]): unknown => {
  write('call', name, ...values);
  const answer = answers[name];
  if (!answer) return new Promise(() => {});
  const says = () => ('error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve(structuredClone(answer.ok)));
  return answer.after ? new Promise((resolve) => { setTimeout(resolve, answer.after); }).then(says) : says();
};
/** Main opens every task that is asked for on the board, and says so there first. */
let openHere: (projectId: string, taskId: string, host: 'board') => void = () => undefined;
const ownership = {
  onOpenHere: (listener: typeof openHere) => { openHere = listener; return () => { openHere = () => undefined; }; },
  requestOpen: (projectId: string, taskId: string, host: 'board') => {
    setTimeout(() => openHere(projectId, taskId, host));
    return Promise.resolve({ kind: 'open-here', owner: { webContentsId: 1, host }, closedElsewhere: null });
  },
};
const group = (area: string): object => new Proxy({}, {
  get: (_target, method): unknown => (`${area}.${String(method)}` === 'backlog.linear' ? group('backlog.linear') : (...values: unknown[]) => {
    if (method === 'getDescriptor') return null;
    if (area === 'taskDetailOwnership' && String(method) in ownership) return (ownership as unknown as Record<string, (...of: unknown[]) => unknown>)[String(method)](...values);
    if (/^on[A-Z]/.test(String(method))) return () => undefined;
    return ask(`${area}.${String(method)}`, values);
  }),
});
const computer: Record<string, string> = { platform: 'win32', arch: 'x64' };
Object.assign(window, { electronAPI: new Proxy({}, { get: (_target, name) => computer[String(name)] ?? group(String(name)) }) });

// The recorder's scenes have no use here.
export const page = {};
export const endings: Array<() => void> = [];
export const replaceGlobals = (): void => undefined;
export const play = (): never => { throw new Error('a hook is played by the recorder'); };
