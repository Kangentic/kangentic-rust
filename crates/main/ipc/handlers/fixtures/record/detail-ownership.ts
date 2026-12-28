// In which window the detail of a task opens.
import { detailOwnerRegistry, registerTaskDetailOwnershipHandlers } from '../../../../../../src/main/ipc/handlers/task-detail-ownership';
import type { TaskDetailHost } from '../../../../../../src/shared/types';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { provideElectron } from './electron';

interface Page { id: number; minimized?: boolean; /** The page is there, and its window is not. */ bare?: boolean }
interface World { pages: Page[] }
type Detail = { projectId: string; taskId: string };
type Heard = (details?: object) => void;

function app(world: World, log: Log) {
  const heard = new Map<string, Array<{ once: boolean; listener: Heard }>>();
  const closed = new Set<number>();
  const contents = new Map(world.pages.map((page) => {
    const listen = (once: boolean) => (event: string, listener: Heard) => {
      const key = `${page.id} ${event}`;
      heard.set(key, [...(heard.get(key) ?? []), { once, listener }]);
    };
    return [page.id, {
      id: page.id, isDestroyed: () => closed.has(page.id), send: (channel: string, ...values: unknown[]) => { log(['send', page.id, channel, ...values]); }, on: listen(false), once: listen(true),
    }] as const;
  }));
  const windowOf = (page: Page) => ({
    webContents: contents.get(page.id), isDestroyed: () => closed.has(page.id), isMinimized: () => page.minimized ?? false, restore: () => { log(['restore', page.id]); page.minimized = false; }, focus: () => { log(['focus', page.id]); },
  });
  const windows = new Map(world.pages.filter((page) => !page.bare).map((page) => [page.id, windowOf(page)] as const));
  const handlers: Record<string, (event: object, ...values: unknown[]) => unknown> = {};
  const register = (channel: string, handler: (event: object, ...values: unknown[]) => unknown) => { handlers[channel] = handler; };
  provideElectron({
    ipcMain: { handle: register, on: register },
    webContents: { fromId: (id: number) => contents.get(id) },
    BrowserWindow: { getAllWindows: () => [...windows.values()], fromWebContents: (page: { id: number }) => windows.get(page.id) ?? null },
  });
  registerTaskDetailOwnershipHandlers();
  const emit = (id: number, event: string, details?: object) => {
    const key = `${id} ${event}`;
    const listeners = heard.get(key) ?? [];
    heard.set(key, listeners.filter(({ once }) => !once));
    for (const { listener } of listeners) listener(details);
  };
  return {
    end: () => { for (const { id } of world.pages) detailOwnerRegistry.releaseAllFor(id); },
    open: (page: number, taskId: string, host: TaskDetailHost, projectId = 'p') => handlers['detail:requestOpen']({ sender: contents.get(page) }, projectId, taskId, host),
    shows: (page: number, host: TaskDetailHost, entries: Detail[]) => { handlers['detail:syncOwned']({ sender: contents.get(page) }, host, entries); },
    navigates: (page: number, isMainFrame: boolean, isSameDocument: boolean) => { emit(page, 'did-start-navigation', { isMainFrame, isSameDocument }); },
    crashes: (page: number) => { emit(page, 'render-process-gone'); },
    closes: (page: number) => { closed.add(page); emit(page, 'destroyed'); },
    owner: (taskId: string, projectId = 'p') => detailOwnerRegistry.ownerOf(projectId, taskId),
  };
}

const d = (taskId: string, projectId = 'p'): Detail => ({ projectId, taskId });
const shows = (page: number, host: TaskDetailHost, ...entries: Detail[]): Call => ['shows', page, host, entries];
const three: World = { pages: [{ id: 1 }, { id: 2, minimized: true }, { id: 3 }] };
const OWNERS: Array<[World, Call[]]> = [
  // From the board to the monitor and back, and again where it is.
  [three, [
    ['open', 1, 't', 'board'], ['owner', 't'], shows(1, 'board', d('t')), ['owner', 't'], ['open', 1, 't', 'board'], ['open', 2, 't', 'monitor'], shows(2, 'monitor', d('t')), shows(1, 'board'), ['open', 2, 't', 'monitor'], ['open', 1, 't', 'board'], ['open', 1, 't', 'board', 'q'],
    ['open', 1, 't', 'workflows'],
  ]],
  // A window that has nothing but this task keeps it.
  [three, [shows(3, 'task-pop-out', d('t')), ['open', 1, 't', 'board'], ['open', 3, 't', 'task-pop-out'], ['closes', 3], ['open', 1, 't', 'board']]],
  // Nothing changed, so nobody is told.
  [three, [shows(1, 'board'), shows(1, 'board', d('t'), d('u')), shows(1, 'board', d('u'), d('t')), shows(1, 'monitor', d('v')), shows(1, 'board', d('u')), shows(2, 'board', d('u'), d('v')), shows(1, 'board', d('u'))]],
  // A page that loads again shows nothing, and a link in it changes nothing.
  [three, [
    shows(1, 'board', d('t')), shows(2, 'monitor', d('u')), ['navigates', 1, false, false], ['navigates', 1, true, true], ['navigates', 1, true, false], ['open', 2, 't', 'monitor'], ['navigates', 1, true, false], shows(1, 'board', d('t')), ['navigates', 1, true, false], ['navigates', 3, true, false],
  ]],
  // One whose process ended, and one that is gone.
  [three, [shows(1, 'board', d('t')), ['crashes', 1], ['open', 2, 't', 'monitor'], ['navigates', 1, true, false], ['closes', 1], ['closes', 2], ['crashes', 3], ['closes', 3]]],
  [three, [shows(1, 'board', d('t')), shows(2, 'monitor', d('u'), d('v')), ['closes', 2], ['closes', 1], ['owner', 't']]],
  [{ pages: [{ id: 1, bare: true }, { id: 2 }] }, [shows(1, 'board', d('t')), ['open', 1, 't', 'board'], ['open', 2, 't', 'board'], ['open', 1, 'u', 'board']]],
];

export default { 'detail-owners': scenarios(app, OWNERS) };
