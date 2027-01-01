/**
 * Electron's own terminal host with another `node-pty` under it: a terminal draws what `mock-terminal-agent.js` draws, at the
 * same ten redraws a second, and answers each key at once. It is the twin of `crates/main/pty/host/examples/replay/agent.rs`.
 *
 * It starts no program, whatever it is asked for. A terminal without a task, such as the one that asks an agent for its models,
 * ends at once. Every five seconds it writes what a tool call leaves in the folder of its session: two events and a status line.
 */
const fs = require('node:fs');
const Module = require('node:module');
const path = require('node:path');

const COLORS = ['255;0;200', '0;255;120'];
const REDRAW_MS = 100;
const LOOK_MS = 1000;
const TOOL_CALL_MS = 5000;
const TOOL_RUNS_MS = 500;
const FLOOD_BYTES = 20 * 1024 * 1024;
const PIECE_BYTES = 64 * 1024;
/** Nobody's: Windows gives out multiples of four, and these are none. */
const FIRST_PID = 4_242_421;

function readBusy() {
  try {
    return fs.readFileSync(process.env.PORT_BENCH_MODE_FILE, 'utf8').trim() === 'busy';
  } catch {
    return false;
  }
}
let isBusy = readBusy();
setInterval(() => { isBusy = readBusy(); }, LOOK_MS);

let started = 0;

class PlayedTerminal {
  constructor(options) {
    started += 1;
    this.pid = FIRST_PID + started * 4;
    this.cols = options.cols;
    this.rows = options.rows;
    this.process = 'played';
    this.handleFlowControl = false;
    this.readers = new Set();
    this.exitReaders = new Set();
    this.waiting = [];
    this.isPaused = false;
    this.hasEnded = false;
    this.afterPause = null;
    this.typed = '';
    this.color = 0;
    this.step = 0;
    /** How many are still to print, one after the other, and what is left of the one that prints. */
    this.floods = 0;
    this.floodLeft = 0;
    this.onData = (reader) => this.hear(this.readers, reader);
    this.onExit = (reader) => this.hear(this.exitReaders, reader);
    if (!options.env?.KANGENTIC_TASK_ID) {
      setImmediate(() => this.end(1));
      return;
    }
    setImmediate(() => this.print(`\x1b[?1049h\x1b[?25l${this.whole()}`));
    // Not all agents at the same moment.
    setTimeout(() => {
      if (this.hasEnded) return;
      this.timer = setInterval(() => {
        if (!isBusy || this.floods > 0) return;
        this.step += 1;
        this.print(this.lines());
      }, REDRAW_MS);
    }, (started * 37) % REDRAW_MS);
  }

  hear(readers, reader) {
    readers.add(reader);
    return { dispose: () => readers.delete(reader) };
  }

  print(text) {
    if (this.hasEnded) return;
    if (this.isPaused) this.waiting.push(text);
    else for (const reader of this.readers) reader(text);
  }

  block() {
    const row = (number) => `\x1b[${number};1H\x1b[48;2;${COLORS[this.color]}m${' '.repeat(8)}\x1b[0m`;
    return `${row(1)}${row(2)}\x1b[1;11H> ${this.typed.slice(-20).padEnd(20)}`;
  }

  lines() {
    let text = '';
    for (let row = 4; row < this.rows; row += 1) {
      const number = this.step + row;
      const line = `${number} reading src/renderer/file-${number % 97}.ts and checking ${number * 7} lines of it`;
      text += `\x1b[${row};1H\x1b[3${1 + (number % 6)}m${line.slice(0, this.cols - 1)}\x1b[0m\x1b[K`;
    }
    return text;
  }

  whole() {
    return `\x1b[2J${this.block()}${this.lines()}`;
  }

  flood() {
    const line = `${'the quick brown fox jumps over the lazy dog '.repeat(2)}\x1b[32m0123456789\x1b[0m\r\n`;
    const piece = line.repeat(Math.ceil(PIECE_BYTES / line.length));
    this.floodLeft = FLOOD_BYTES;
    const next = () => {
      if (this.hasEnded) return;
      if (this.isPaused) {
        this.afterPause = next;
        return;
      }
      this.print(piece);
      this.floodLeft -= piece.length;
      if (this.floodLeft > 0) {
        setImmediate(next);
        return;
      }
      this.floods -= 1;
      if (this.floods > 0) {
        this.floodLeft = FLOOD_BYTES;
        setImmediate(next);
        return;
      }
      this.color = 1 - this.color;
      this.print(this.whole());
    };
    next();
  }

  /** The command that would start the agent names its settings, which lie in the folder of the session. */
  lookForFolder(command) {
    const file = /--settings[\s"']+([^"']+?settings\.json)/.exec(command)?.[1];
    if (!file || this.folder) return;
    this.folder = path.dirname(file);
    setTimeout(() => {
      this.callTool();
      this.toolTimer = setInterval(() => this.callTool(), TOOL_CALL_MS);
    }, Math.random() * TOOL_CALL_MS);
  }

  callTool() {
    if (!isBusy || this.hasEnded) return;
    // The folder can be gone while the app shuts down.
    const note = (type) => fs.appendFile(path.join(this.folder, 'events.jsonl'), `${JSON.stringify({ ts: Date.now(), type, tool: 'Read' })}\n`, () => {});
    note('tool_start');
    setTimeout(() => {
      note('tool_end');
      fs.writeFile(path.join(this.folder, 'status.json'), JSON.stringify(this.status()), () => {});
    }, TOOL_RUNS_MS);
  }

  status() {
    const usedTokens = 64_000 + this.step * 40;
    return {
      model: { id: 'claude-haiku-4-5-20251001', display_name: 'Haiku 4.5' },
      context_window: {
        used_percentage: Math.min(95, usedTokens / 2000),
        context_window_size: 200_000,
        current_usage: { input_tokens: usedTokens, output_tokens: 800, cache_creation_input_tokens: 500, cache_read_input_tokens: 60_000 },
      },
      cost: { total_cost_usd: this.step * 0.0007, total_duration_ms: this.step * REDRAW_MS },
    };
  }

  write(data) {
    const text = String(data);
    this.lookForFolder(text);
    if (this.hasEnded) return;
    if (/^F+$/.test(text)) {
      const isFirst = this.floods === 0;
      this.floods += text.length;
      if (isFirst) this.flood();
      return;
    }
    if (this.floods > 0) return;
    if (text === '\x7f' || text === '\b') this.typed = this.typed.slice(0, -1);
    else if (/^[a-z]+$/.test(text)) this.typed += text;
    else return;
    this.color = 1 - this.color;
    this.print(this.block());
  }

  resize(columns, rows) {
    this.cols = columns;
    this.rows = rows;
    setImmediate(() => this.print(this.whole()));
  }

  clear() {}

  pause() {
    this.isPaused = true;
  }

  resume() {
    this.isPaused = false;
    for (const text of this.waiting.splice(0)) this.print(text);
    const next = this.afterPause;
    this.afterPause = null;
    next?.();
  }

  kill() {
    setImmediate(() => this.end(0));
  }

  end(exitCode) {
    if (this.hasEnded) return;
    this.hasEnded = true;
    clearInterval(this.timer);
    clearInterval(this.toolTimer);
    for (const reader of this.exitReaders) reader({ exitCode, signal: undefined });
  }
}

const played = {
  spawn: (_file, words, options) => {
    const terminal = new PlayedTerminal(options);
    terminal.lookForFolder(Array.isArray(words) ? words.join(' ') : String(words));
    return terminal;
  },
};
/** `require` asks for the name, and `import()` for the file that the name leads to. */
const isNodePty = (request) => request === 'node-pty' || /[\\/]node-pty[\\/]lib[\\/]index\.js$/.test(request);
const load = Module._load;
Module._load = function loadPlayed(request, ...rest) {
  return isNodePty(request) ? played : load.call(this, request, ...rest);
};

require(process.env.PORT_BENCH_TERMINAL_HOST);
