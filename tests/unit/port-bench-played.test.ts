/**
 * scripts/port-bench can measure both apps beside terminals that are no programs, on a computer where no agent may start. This
 * holds that the stand-ins take the places of the terminal host, of `node-pty` however it is loaded, and of the
 * agent's program. It also holds that the played terminals of Electron's host do what the port's do, because a load that is lighter
 * on one side would look like a difference between the apps. No test here starts a program or opens a window.
 */
import fs from 'node:fs';
import Module, { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { allowAgents, withPlayedTerminals } from '../../scripts/port-bench/played-electron.mjs';
import { asUsersHaveIt, describeProgram, DRAWS_COVERED, homeFolders, KEEP_DRAWING } from '../../scripts/port-bench/programs.mjs';
import { ClaudeStatusParser } from '../../src/main/agent/adapters/claude/status-parser';

const REPOSITORY = path.resolve(__dirname, '..', '..');
const PARTS = path.join(REPOSITORY, 'scripts', 'port-bench');
const HOST_HOOK = path.join(PARTS, 'electron-played-host.cjs');
const TERMINALS = path.join(PARTS, 'electron-played-terminals.cjs');
/** What the loader is asked for by `import('node-pty')`: the file that the name leads to, not the name. */
const IMPORTED_PTY = path.join('any', 'node_modules', 'node-pty', 'lib', 'index.js');

type Load = (request: string, ...rest: unknown[]) => unknown;
const loader = Module as unknown as { _load: Load };
const realLoad = loader._load;
const requireHere = createRequire(__filename);

interface PlayedTerminal {
  onData: (reader: (text: string) => void) => void;
  onExit: (reader: (end: { exitCode: number }) => void) => void;
  write: (text: string) => void;
  kill: () => void;
}
interface Pty {
  spawn: (file: string, words: string[], options: { cols: number; rows: number; env: Record<string, string> }) => PlayedTerminal;
}

let folder: string;
let realPty: { spawn: ReturnType<typeof vi.fn> };
let loaded: string[];

/** Loads a script of the app's process again, as a new process would. */
function loadScript(file: string): unknown {
  delete requireHere.cache[file];
  loaded.push(file);
  return requireHere(file);
}

beforeEach(() => {
  folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port bench played '));
  loaded = [];
  // In place of `node-pty`, so that a script that stops swapping it reaches this and never the real one.
  realPty = { spawn: vi.fn() };
});

afterEach(() => {
  vi.useRealTimers();
  loader._load = realLoad;
  for (const file of loaded) delete requireHere.cache[file];
  vi.unstubAllEnvs();
  vi.restoreAllMocks();
  fs.rmSync(folder, { recursive: true, force: true });
});

/** What `require` gives inside the script, with Electron and `node-pty` that are not the installed ones. */
function standInFor(modules: Record<string, unknown>): void {
  loader._load = function loadStandIn(this: unknown, request: string, ...rest: unknown[]) {
    return request in modules ? modules[request] : realLoad.call(this, request, ...rest);
  };
}

describe('the played terminal host of Electron', () => {
  it('stands in for the terminal host alone, and gives main no real terminal, by either way of loading node-pty', () => {
    vi.stubEnv('PORT_BENCH_TERMINAL_HOST', undefined);
    const fork = vi.fn();
    const utilityProcess = { fork };
    standInFor({ electron: { utilityProcess }, 'node-pty': realPty, [IMPORTED_PTY]: realPty });
    loadScript(HOST_HOOK);

    const asked = { serviceName: 'kangentic-pty-host' };
    const built = path.join('build', 'pty-host.js');
    utilityProcess.fork(built, [], asked);
    utilityProcess.fork(path.join('build', 'retrieval-worker.js'), [], asked);

    expect(fork.mock.calls).toEqual([[TERMINALS, [], asked], [path.join('build', 'retrieval-worker.js'), [], asked]]);
    expect(process.env.PORT_BENCH_TERMINAL_HOST).toBe(built);
    for (const request of ['node-pty', IMPORTED_PTY]) {
      const inMain = loader._load(request) as Pty;
      expect(() => inMain.spawn('powershell.exe', [], { cols: 120, rows: 30, env: {} })).toThrow(/no real terminal/);
    }
    expect(realPty.spawn).not.toHaveBeenCalled();
  });
});

describe('the played terminals of Electron', () => {
  /** The host that `electron-played-terminals.cjs` starts is one line here: it gives back the `node-pty` it was handed. */
  function startHost(mode: 'busy' | 'quiet'): Pty {
    const host = path.join(folder, 'pty-host.cjs');
    const modeFile = path.join(folder, 'agent-mode.txt');
    fs.writeFileSync(host, "module.exports = require('node-pty');\n");
    fs.writeFileSync(modeFile, mode);
    vi.stubEnv('PORT_BENCH_TERMINAL_HOST', host);
    vi.stubEnv('PORT_BENCH_MODE_FILE', modeFile);
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'setImmediate'] });
    standInFor({ 'node-pty': realPty, [IMPORTED_PTY]: realPty });
    loadScript(TERMINALS);
    return loadScript(host) as Pty;
  }

  const ofTask = { cols: 120, rows: 30, env: { KANGENTIC_TASK_ID: 'task-1' } };

  function watch(terminal: PlayedTerminal) {
    const printed: string[] = [];
    const exits: number[] = [];
    terminal.onData((text) => printed.push(text));
    terminal.onExit(({ exitCode }) => exits.push(exitCode));
    return { printed, exits };
  }

  it('gives the host a terminal that is no program, and ends at once the one of no task', () => {
    const pty = startHost('quiet');
    expect((loader._load(IMPORTED_PTY) as Pty).spawn).toBe(pty.spawn);
    const probe = watch(pty.spawn('claude.exe', [], { cols: 120, rows: 30, env: {} }));
    const terminal = pty.spawn('powershell.exe', [], ofTask);
    const agent = watch(terminal);

    vi.advanceTimersByTime(1);
    expect(probe).toEqual({ printed: [], exits: [1] });
    expect(agent.exits).toEqual([]);
    expect(agent.printed).toHaveLength(1);

    terminal.kill();
    terminal.kill();
    vi.advanceTimersByTime(1);
    expect(agent.exits).toEqual([0]);
    expect(realPty.spawn).not.toHaveBeenCalled();
  });

  it('redraws ten times a second and leaves its tool calls for the app to read while it is busy, and neither when it is quiet', () => {
    const appended = vi.spyOn(fs, 'appendFile').mockImplementation(() => {});
    const written = vi.spyOn(fs, 'writeFile').mockImplementation(() => {});
    vi.spyOn(Math, 'random').mockReturnValue(0);
    const pty = startHost('busy');
    const terminal = pty.spawn('powershell.exe', [], ofTask);
    const { printed } = watch(terminal);
    const session = path.join(folder, 'sessions', 'one');

    // The command that Kangentic types into the shell names the settings in the folder of the session.
    terminal.write(`claude --settings '${path.join(session, 'settings.json')}' --session-id 1\r`);
    vi.advanceTimersByTime(600);

    expect(appended.mock.calls.map(([file]) => file)).toEqual([path.join(session, 'events.jsonl'), path.join(session, 'events.jsonl')]);
    expect(appended.mock.calls.map(([, line]) => ClaudeStatusParser.parseEvent(String(line))?.type)).toEqual(['tool_start', 'tool_end']);
    const [file, status] = written.mock.calls[0];
    expect(file).toBe(path.join(session, 'status.json'));
    const usage = ClaudeStatusParser.parseStatus(String(status));
    expect(usage?.contextWindow.contextWindowSize).toBe(200_000);
    expect(usage?.contextWindow.usedTokens).toBeGreaterThan(0);

    printed.length = 0;
    vi.advanceTimersByTime(1000);
    expect(printed).toHaveLength(10);

    fs.writeFileSync(path.join(folder, 'agent-mode.txt'), 'quiet');
    vi.advanceTimersByTime(1000);
    printed.length = 0;
    appended.mockClear();
    vi.advanceTimersByTime(10_000);
    expect(printed).toEqual([]);
    expect(appended).not.toHaveBeenCalled();
  });

  it('prints for each F what the port\'s played agent prints, and swaps its color when the last flood is over', () => {
    const sourceOf = (...parts: string[]) => fs.readFileSync(path.join(REPOSITORY, ...parts), 'utf8');
    const agent = sourceOf('crates', 'main', 'pty', 'host', 'examples', 'replay', 'agent.rs');
    const megabytes = Number(/const FLOOD: usize = (\d+) \* 1024 \* 1024;/.exec(agent)?.[1]);
    const pieceKilobytes = Number(/const PIECE: usize = (\d+) \* 1024;/.exec(agent)?.[1]);
    // The script divides this by the time a flood took, so more or less output would be a wrong speed.
    expect(Number(/const FLOOD_MB = (\d+);/.exec(sourceOf('scripts', 'port-bench', 'played-output.mjs'))?.[1])).toBe(megabytes);

    const pty = startHost('quiet');
    const terminal = pty.spawn('powershell.exe', [], ofTask);
    vi.advanceTimersByTime(1);
    let flooded = 0;
    const pictures: string[] = [];
    terminal.onData((text) => {
      if (text.startsWith('\x1b[2J')) pictures.push(text);
      else flooded += text.length;
    });

    terminal.write('F');
    terminal.write('F');
    // The fake clock runs only a few of the pieces in each of its milliseconds.
    vi.advanceTimersByTime(5000);

    // Whole pieces are printed, so each flood ends less than two pieces past its size.
    expect(flooded).toBeGreaterThanOrEqual(2 * megabytes * 1024 * 1024);
    expect(flooded).toBeLessThan(2 * (megabytes * 1024 + 2 * pieceKilobytes) * 1024);
    expect(pictures).toHaveLength(1);
    expect(pictures[0]).toContain('48;2;0;255;120m');
  });
});

describe('an Electron start with played terminals', () => {
  it('loads the stand-in host before the app\'s own entry, and keeps all else of the start', () => {
    const program = { label: 'Electron build', argumentsFor: (home: string, port: number) => ['--keep', `--port=${port}`, '-r', 'quiet.cjs', 'index.js', home] };
    const played = withPlayedTerminals(program);

    expect(played.argumentsFor('home', 5)).toEqual(['--keep', '--port=5', '-r', HOST_HOOK, '-r', 'quiet.cjs', 'index.js', 'home']);
    expect(fs.existsSync(HOST_HOOK)).toBe(true);
    expect(played.label).toBe('Electron build, played');
  });

  it('puts a program that can only say its version in the place of the agent\'s', () => {
    const { data, settings } = homeFolders(folder);
    fs.mkdirSync(data, { recursive: true });
    fs.writeFileSync(settings, JSON.stringify({ autoUpdate: false, agent: { permissionMode: 'acceptEdits', maxConcurrentSessions: 20, cliPaths: { claude: 'seeded-agent.cmd' } } }));
    const read = () => JSON.parse(fs.readFileSync(settings, 'utf8'));

    allowAgents(folder, 0, { isPlayed: false });
    expect(read().agent).toEqual({ permissionMode: 'acceptEdits', maxConcurrentSessions: 1, cliPaths: { claude: 'seeded-agent.cmd' } });

    allowAgents(folder, 60, { isPlayed: true });
    const standIn = path.join(PARTS, 'no-agent.cmd');
    expect(read()).toEqual({ autoUpdate: false, agent: { permissionMode: 'acceptEdits', maxConcurrentSessions: 60, cliPaths: { claude: standIn } } });
    expect(fs.readFileSync(standIn, 'utf8')).toMatch(/^@echo [^&|<>%\r\n]*\r?\n?$/);
  });
});

describe('a program as users have it', () => {
  it('lets a covered window of both apps rest, and changes nothing else of the start', () => {
    const port = describeProgram(`port:${process.execPath}`);
    expect(asUsersHaveIt(port).environmentFor('home', 5)).toEqual({ ...port.environmentFor('home', 5), [DRAWS_COVERED]: '0' });
    expect(asUsersHaveIt(port).argumentsFor('home', 5)).toEqual(port.argumentsFor('home', 5));

    const electron = describeProgram(`electron-packaged:${process.execPath}`);
    const words: string[] = electron.argumentsFor('home', 5);
    expect(words).toEqual(expect.arrayContaining(KEEP_DRAWING));
    expect(asUsersHaveIt(electron).argumentsFor('home', 5)).toEqual(words.filter((word) => !KEEP_DRAWING.includes(word)));
  });
});
