// How the developer tools come up, follow the settings and end. The parts they start are stand-ins that note it.
import { installDevtools, notifyDevtoolsRefresh } from '../../../../../src/devtools/index';
import { PATHS } from '../../../../../src/main/config/paths';

interface World { devtoolsCalls: unknown[]; devtoolsRunning: Set<string>; devtoolsPort: number | null }
const world = globalThis as unknown as World;
Object.defineProperty(PATHS, 'configDir', { value: '/config' });

interface App {
  projectRoot: string | null;
  projectId: string | null;
  worktreePath: string | null;
  window: boolean;
  server: boolean;
  profiler: boolean;
  port: number | null;
}
/** What is done, after the app changed. */
type Step = { do: 'refresh' | 'refresh-twice' | 'install' | 'turn' | 'quit'; app?: Partial<App> };

const turn = () => new Promise((resolve) => setImmediate(resolve));

// The recorder refuses every use of Electron. `app.on` is the one the original needs, and the proxy that refuses it
// is made as it is asked for, so this one answers for that name.
function withQuitListener(onQuit: (listener: () => void) => void, work: () => void): void {
  const RealProxy = Proxy;
  const on = (event: string, listener: () => void) => {
    if (event !== 'before-quit') throw new Error(`the original listens to ${event}`);
    onQuit(listener);
  };
  const Answering = function (target: object, handler: ProxyHandler<object>) {
    return new RealProxy(target, { ...handler, get: (inner, key, receiver) => (key === 'on' ? on : handler.get?.(inner, key, receiver)) });
  };
  globalThis.Proxy = Answering as unknown as ProxyConstructor;
  try {
    work();
  } finally {
    globalThis.Proxy = RealProxy;
  }
}

// The original is installed once for as long as the app runs, so this is one long run.
async function play(steps: Step[]): Promise<unknown[]> {
  const app: App = { projectRoot: null, projectId: null, worktreePath: null, window: false, server: false, profiler: false, port: null };
  world.devtoolsRunning = new Set();
  let quit: () => void = () => undefined;
  const context = {
    app: { getVersion: () => '0.74.0', getPath: (name: string) => `/${name}` },
    getMainWindow: () => (app.window ? {} : null),
    getProjectRoot: () => app.projectRoot,
    getProjectId: () => app.projectId,
    getWorktreePath: () => app.worktreePath,
    getSessionManager: () => null,
    getIpcContext: () => null,
    getInspectionServerEnabled: () => app.server,
    getEvalEnabled: () => false,
    getStallProfilerEnabled: () => app.profiler,
    isEphemeralPreview: () => true,
    getDeveloperFlags: () => ({ stallProfiler: app.profiler, inspectionServer: app.server }),
  } as never;
  const said: unknown[] = [];
  for (const { do: what, app: change } of steps) {
    world.devtoolsCalls = [];
    Object.assign(app, change);
    world.devtoolsPort = app.port;
    if (what === 'install') withQuitListener((listener) => { quit = listener; }, () => installDevtools(context));
    if (what === 'refresh' || what === 'refresh-twice') notifyDevtoolsRefresh();
    if (what === 'refresh-twice') notifyDevtoolsRefresh();
    if (what === 'quit') quit();
    // A start of the server goes on after its first answer. What waits for the next turn of the loop does not.
    if (what === 'turn') await turn();
    else for (let round = 0; round < 10; round += 1) await Promise.resolve();
    said.push(world.devtoolsCalls);
  }
  return said;
}

const open = { projectRoot: '/repo', projectId: 'p1', worktreePath: '/repo/.kangentic/worktrees/7' };

const steps: Step[] = [
  { do: 'refresh', app: { ...open, server: true, profiler: true, port: 4100 } },
  { do: 'refresh', app: { projectRoot: null, projectId: null, worktreePath: null, server: false, profiler: true } },
  { do: 'install' },
  { do: 'install' },
  // A project that opens before the journal has started.
  { do: 'refresh', app: { ...open, server: true, profiler: false, port: 4100 } },
  { do: 'turn', app: { profiler: true } },
  { do: 'refresh', app: { projectRoot: null, projectId: null, worktreePath: null, server: false } },
  { do: 'turn' },
  { do: 'refresh' },
  { do: 'refresh', app: { profiler: false } },
  { do: 'refresh' },
  { do: 'refresh', app: { profiler: true } },
  // Nothing to say where the server is without a project and a worktree.
  { do: 'refresh', app: { server: true } },
  { do: 'refresh', app: { ...open, projectRoot: null } },
  { do: 'refresh', app: { ...open, projectId: null } },
  { do: 'refresh', app: { ...open, worktreePath: null } },
  { do: 'refresh', app: { ...open, worktreePath: '' } },
  // A server that finds no port is asked again the next time.
  { do: 'refresh', app: { ...open, port: null, window: true } },
  { do: 'refresh', app: { port: 4100, window: false } },
  { do: 'refresh' },
  { do: 'refresh', app: { server: false } },
  { do: 'refresh' },
  { do: 'refresh-twice', app: { server: true, window: true, port: 4200 } },
  // The file is removed where it was written, whatever is open since.
  { do: 'refresh', app: { projectRoot: '/other', projectId: 'p2' } },
  { do: 'refresh', app: { server: false } },
  { do: 'refresh', app: { server: true } },
  { do: 'quit' },
  { do: 'quit', app: { window: false, profiler: false } },
  // The original has no memory of an end.
  { do: 'refresh', app: { window: true, profiler: true } },
  { do: 'refresh', app: { server: false } },
  { do: 'quit' },
];

export default { 'install-and-refresh': { call: play, inputs: [[steps]] } };
