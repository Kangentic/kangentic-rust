/** Whether agents can reach the app's server, over a server and distros that answer what a scenario says. */
import { checkMcpConnection, wslDistrosOfCliPaths, type McpConnectionCheckDeps } from '../../../../../../src/main/agent/mcp-connection-check';
import type { WslDistroFacts } from '../../../../../../src/main/agent/shared/wsl-distro';

/** What a run of `wsl.exe` does: its output, or how it failed. */
interface Run {
  stdout?: string;
  stderr?: string;
  killed?: boolean;
  failed?: boolean;
}

interface Scenario {
  /** The server's status, or how the call failed. No server when it is missing. */
  answers?: number | { message: string; cause?: string };
  startFailure?: string;
  projectId?: string;
  distros?: string[];
  startStopped?: boolean;
  running?: string[];
  /** How a distro reaches the network, or why it cannot be read. */
  facts?: 'nat' | 'mirrored' | 'unknown' | { failure: string };
  run?: Run;
  inheritedWslEnv?: string;
  /** A file that stands where the script needs a folder. */
  inTheWay?: string;
}

const INITIALIZED = '{"jsonrpc":"2.0","id":1,"result":{}}';
const FOLDER = 'C:\\temp\\kangentic-mcp-check-000001';

async function check(scenario: Scenario): Promise<unknown> {
  const asked: unknown[] = [];
  const { answers, facts = 'nat', run = { stdout: `${INITIALIZED}\n` } } = scenario;
  const deps: McpConnectionCheckDeps = {
    fetchImplementation: (async (url: string, init: RequestInit) => {
      const headers = init.headers as Record<string, string>;
      asked.push(['post', url, headers['X-Kangentic-Token'], init.body]);
      if (typeof answers === 'number') return new Response(answers === 204 ? null : 'a body', { status: answers });
      throw new TypeError(answers?.message, answers?.cause === undefined ? undefined : { cause: new Error(answers.cause) });
    }) as unknown as typeof fetch,
    runWsl: async (args, env, timeoutMs) => {
      asked.push(['wsl', [...args], env, timeoutMs]);
      if (run.failed) throw Object.assign(new Error('Command failed: wsl.exe\nand more'), run);
      return { stdout: run.stdout ?? '', stderr: run.stderr ?? '' };
    },
    isDistroRunning: async (distro) => (scenario.running ?? []).includes(distro),
    resolveFacts: async (distro) => {
      asked.push(['facts', distro]);
      if (typeof facts === 'object') throw new Error(facts.failure, { cause: new Error('Command failed: wsl.exe') });
      return { distro, networkingMode: facts } as WslDistroFacts;
    },
    makeTemporaryDirectory: async () => FOLDER,
    startRelay: (directory) => {
      asked.push(['relay', directory]);
      return { close: () => asked.push(['close']) };
    },
  };
  if (scenario.inheritedWslEnv === undefined) delete process.env.WSLENV;
  else process.env.WSLENV = scenario.inheritedWslEnv;
  const handle = answers === undefined ? null : {
    baseUrl: 'http://127.0.0.1:4100/mcp',
    token: 'the-token',
    urlForProject: (projectId: string) => `http://127.0.0.1:4100/mcp/${projectId}`,
    close: () => undefined,
  };
  const answer = await checkMcpConnection({
    handle,
    startFailure: scenario.startFailure ?? null,
    projectId: scenario.projectId ?? null,
    distros: scenario.distros ?? [],
    startStoppedDistros: scenario.startStopped ?? false,
  }, deps);
  return { answer, asked };
}

const here = { answers: 200, projectId: 'p1' };
const there = { ...here, distros: ['Ubuntu'], startStopped: true };
const printed = (stdout: string, stderr = ''): Scenario => ({ ...there, run: { stdout, stderr } });

const CAPABLE = ['claude', 'codex', 'gemini'];

export const recordings = {
  'connection-check': {
    platform: 'win32',
    files: (scenario: Scenario) => ({ 'C:\\temp\\other.txt': 'stays', ...(scenario.inTheWay ? { [scenario.inTheWay]: '' } : {}) }),
    call: check,
    inputs: ([
      here,
      { ...here, answers: 204 },
      {},
      { startFailure: 'listen EADDRNOTAVAIL: address not available 10.0.0.5' },
      { startFailure: '' },
      { answers: 404 },
      { ...here, answers: 404 },
      { answers: 401 },
      { ...here, answers: 401, distros: ['Ubuntu'], startStopped: true },
      { ...here, answers: 500 },
      { ...here, answers: { message: 'fetch failed', cause: 'connect ECONNREFUSED 127.0.0.1:4100' } },
      { ...here, answers: { message: 'fetch failed', cause: '' } },
      { ...here, answers: { message: 'fetch failed', cause: 'fetch failed' } },
      { ...here, answers: { message: '' } },
      { ...here, answers: { message: 'The operation was aborted due to timeout' } },
      there,
      { ...there, facts: 'unknown', inheritedWslEnv: 'OUTER/p:KANGENTIC_MCP_TOKEN' },
      { ...there, inheritedWslEnv: 'OUTER/p' },
      { ...there, facts: 'mirrored' },
      { ...there, facts: { failure: 'There is no distribution with the supplied name.' } },
      { ...there, facts: 'mirrored', distros: ['Ubuntu', 'Debian'] },
      { ...there, facts: 'mirrored', distros: ['Ubuntu', 'Debian'], run: { failed: true, stderr: 'bash: connect: Connection refused\r\nbash: more\r\n' } },
      { ...there, facts: 'mirrored', run: { failed: true, killed: true } },
      { ...there, run: { failed: true, killed: true, stderr: 'cut off' } },
      { ...there, run: { failed: true, stderr: '\r\nThere is no distribution.\r\n' } },
      { ...there, run: { failed: true, stdout: 'only here\n' } },
      { ...there, run: { failed: true } },
      { ...here, distros: ['Ubuntu'] },
      { ...here, distros: ['Ubuntu', 'Debian'], running: ['Debian'] },
      printed('{"jsonrpc":"2.0","id":1,"error":{"code":-32603,"message":"HTTP 401"}}\n'),
      printed('{"error":{"message":5}}'),
      printed('{"error":"text"}'),
      printed('{"error":{"message":""}}'),
      printed('{"result":null}'),
      printed('{"result":0,"error":{"message":"both"}}'),
      printed('null'),
      printed('5'),
      printed('[{"result":{}}]'),
      printed('garbage\n'),
      printed(`\r\n\n  ${INITIALIZED}\nmore\n`, 'a warning'),
      printed('', '\nsh: not found\r\nsecond line\n'),
      printed('\r\n  \n\t\n', ' \n'),
      { ...there, inTheWay: `${FOLDER}\\wsl-hooks\\inbox` },
      { ...there, inTheWay: `${FOLDER}\\wsl-hooks\\responses` },
    ] satisfies Scenario[]).map((scenario): [Scenario] => [scenario]),
  },
  'connection-check-distros': {
    platform: 'win32',
    call: (paths: Record<string, string | null>) => wslDistrosOfCliPaths(paths, (agent) => CAPABLE.includes(agent)),
    inputs: [
      [{}],
      [{
        claude: '\\\\wsl.localhost\\Ubuntu\\home\\dev\\.local\\bin\\claude',
        codex: '\\\\wsl$\\ubuntu\\home\\dev\\bin\\codex',
        gemini: 'C:\\Users\\dev\\AppData\\Roaming\\npm\\gemini.cmd',
        aider: '\\\\wsl.localhost\\Debian\\usr\\bin\\aider',
        qwen: null,
      }],
      [{ claude: '\\\\wsl$\\debian\\usr\\bin\\claude', codex: '\\\\wsl.localhost\\Ubuntu\\usr\\bin\\codex', gemini: '' }],
    ] as Array<[Record<string, string | null>]>,
  },
};
