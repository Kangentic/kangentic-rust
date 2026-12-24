#!/usr/bin/env node
/**
 * The mock agent of scripts/port-bench.mjs. It stands in for Claude Code and never starts it.
 *
 * It draws a full screen with a block of one solid color. Every key swaps the block to the other
 * color in the same write that shows the letter, so a probe that reads one pixel knows when the
 * letter is on screen, whatever draws the terminal:
 *
 *   any letter, Backspace   show it and swap the block (after PORT_BENCH_ANSWER_DELAY_MS)
 *   F                       print PORT_BENCH_FLOOD_BYTES of lines, then swap the block
 *   Ctrl+C, Ctrl+D          exit
 *
 * While the file PORT_BENCH_MODE_FILE holds "busy" it redraws its lines ten times a second, as an
 * agent that streams an answer does. It writes status.json and events.jsonl beside `--settings`, as
 * tests/fixtures/mock-claude-perf.js does, so the app's own status pipeline runs too.
 */
const fs = require('node:fs');
const path = require('node:path');

const args = process.argv.slice(2);
if (args.includes('--version')) {
  console.log('mock-claude 0.0.0-bench');
  process.exit(0);
}
if (args.includes('--help') || args.includes('-h')) {
  console.log([
    'Usage: claude [options] [prompt]',
    '',
    'Options:',
    '  --version            Print version and exit',
    '  --help               Show this help',
    '  --print              Non-interactive mode',
    '  --session-id <uuid>  Create a new session with this id',
    '  --resume <uuid>      Resume an existing session',
    '  --model <name>       Override the model for this session',
    '  --permission-mode <mode>  Permission mode',
  ].join('\n'));
  process.exit(0);
}

const settingsIndex = args.indexOf('--settings');
const sessionFolder = settingsIndex === -1 ? null : path.dirname(args[settingsIndex + 1]);
const modeFile = process.env.PORT_BENCH_MODE_FILE;
const answerDelayMs = Number(process.env.PORT_BENCH_ANSWER_DELAY_MS ?? 0);
const floodBytes = Number(process.env.PORT_BENCH_FLOOD_BYTES ?? 20 * 1024 * 1024);

/** The same two colors as BLOCK_COLORS in page-probes.mjs. */
const BLOCK_COLORS = ['255;0;200', '0;255;120'];
const BLOCK_ROWS = 2;
const BLOCK_COLUMNS = 8;
const REDRAW_MS = 100;
const STATUS_MS = 1000;

let color = 0;
let typed = '';
let step = 0;
let flooding = false;

function drawBlock() {
  let output = '';
  for (let row = 0; row < BLOCK_ROWS; row += 1) {
    output += `\x1b[${row + 1};1H\x1b[48;2;${BLOCK_COLORS[color]}m${' '.repeat(BLOCK_COLUMNS)}\x1b[0m`;
  }
  return output;
}

function drawInput() {
  return `\x1b[1;${BLOCK_COLUMNS + 3}H> ${typed.slice(-20).padEnd(20)}`;
}

function drawLines() {
  const columns = process.stdout.columns || 120;
  const rows = process.stdout.rows || 40;
  let output = '';
  for (let row = BLOCK_ROWS + 2; row < rows; row += 1) {
    const number = step + row;
    const line = `${number} reading src/renderer/file-${number % 97}.ts and checking ${number * 7} lines of it`;
    output += `\x1b[${row};1H\x1b[3${1 + (number % 6)}m${line.slice(0, columns - 1)}\x1b[0m\x1b[K`;
  }
  return output;
}

function redraw() {
  process.stdout.write(`\x1b[2J${drawBlock()}${drawInput()}${drawLines()}`);
}

function swap(after) {
  color = 1 - color;
  process.stdout.write(drawBlock() + drawInput() + (after ?? ''));
}

function waitForDrain() {
  return new Promise((resolve) => process.stdout.once('drain', resolve));
}

async function flood() {
  flooding = true;
  const line = `${'the quick brown fox jumps over the lazy dog '.repeat(2)}\x1b[32m0123456789\x1b[0m\r\n`;
  const piece = line.repeat(Math.ceil((64 * 1024) / line.length));
  for (let written = 0; written < floodBytes; written += piece.length) {
    if (!process.stdout.write(piece)) await waitForDrain();
  }
  process.stdout.write('\x1b[2J');
  flooding = false;
  swap(drawLines());
}

function isBusy() {
  try {
    return fs.readFileSync(modeFile, 'utf8').trim() === 'busy';
  } catch {
    return false;
  }
}

function writeStatus() {
  if (sessionFolder === null) return;
  const usedTokens = 64_000 + step * 40;
  const status = {
    model: { id: 'claude-haiku-4-5-20251001', display_name: 'Haiku 4.5' },
    context_window: {
      used_percentage: Math.min(95, usedTokens / 2000),
      context_window_size: 200_000,
      current_usage: { input_tokens: usedTokens, output_tokens: 800, cache_creation_input_tokens: 500, cache_read_input_tokens: 60_000 },
    },
    cost: { total_cost_usd: step * 0.0007, total_duration_ms: step * REDRAW_MS },
  };
  const event = { ts: Date.now(), type: step % 2 === 0 ? 'tool_start' : 'tool_end', tool: 'Read' };
  try {
    fs.writeFileSync(path.join(sessionFolder, 'status.json'), JSON.stringify(status));
    fs.appendFileSync(path.join(sessionFolder, 'events.jsonl'), `${JSON.stringify(event)}\n`);
  } catch {
    // The session folder can be gone while the app shuts down.
  }
}

function leave() {
  process.stdout.write('\x1b[?25h\x1b[?1049l');
  process.exit(0);
}

let busy = false;
setInterval(() => {
  if (!busy || flooding) return;
  step += 1;
  process.stdout.write(drawLines());
}, REDRAW_MS);
setInterval(() => {
  busy = isBusy();
  if (busy) writeStatus();
}, STATUS_MS);

if (process.stdin.isTTY) process.stdin.setRawMode(true);
process.stdin.on('data', (chunk) => {
  const text = chunk.toString('utf8');
  if (text.includes('\x03') || text.includes('\x04')) leave();
  if (flooding) return;
  if (text === 'F') {
    void flood();
    return;
  }
  const isErase = text === '\x7f' || text === '\b';
  // Everything else a terminal sends here answers a question or reports focus.
  if (!isErase && !/^[a-z]$/.test(text)) return;
  typed = isErase ? typed.slice(0, -1) : typed + text;
  if (answerDelayMs > 0) setTimeout(() => swap(), answerDelayMs);
  else swap();
});
process.stdin.on('end', leave);
process.stdout.on('resize', redraw);

process.stdout.write('\x1b[?1049h\x1b[?25l');
redraw();
