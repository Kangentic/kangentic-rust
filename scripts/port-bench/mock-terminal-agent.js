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
 *
 * With PORT_BENCH_RUN_HOOKS it leaves both files to the commands in `--settings` instead, and runs those as Claude Code
 * does: one tool call every few seconds, with its two hooks and the status line. Beside them it notes the last redraw.
 */
const { spawn } = require('node:child_process');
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
const sessionIndex = args.indexOf('--session-id');
const sessionId = sessionIndex === -1 ? '' : args[sessionIndex + 1] ?? '';
const modeFile = process.env.PORT_BENCH_MODE_FILE;
const runsHooks = Boolean(process.env.PORT_BENCH_RUN_HOOKS);
const answerDelayMs = Number(process.env.PORT_BENCH_ANSWER_DELAY_MS ?? 0);
const floodBytes = Number(process.env.PORT_BENCH_FLOOD_BYTES ?? 20 * 1024 * 1024);

/** The same two colors as BLOCK_COLORS in page-probes.mjs. */
const BLOCK_COLORS = ['255;0;200', '0;255;120'];
const BLOCK_ROWS = 2;
const BLOCK_COLUMNS = 8;
const REDRAW_MS = 100;
const STATUS_MS = 1000;
/** Between two tool calls of an agent that works. */
const TOOL_CALL_MS = 5000;
const TOOL_RUNS_MS = 500;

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

function statusNow() {
  const usedTokens = 64_000 + step * 40;
  return {
    model: { id: 'claude-haiku-4-5-20251001', display_name: 'Haiku 4.5' },
    context_window: {
      used_percentage: Math.min(95, usedTokens / 2000),
      context_window_size: 200_000,
      current_usage: { input_tokens: usedTokens, output_tokens: 800, cache_creation_input_tokens: 500, cache_read_input_tokens: 60_000 },
    },
    cost: { total_cost_usd: step * 0.0007, total_duration_ms: step * REDRAW_MS },
  };
}

function writeStatus() {
  if (sessionFolder === null) return;
  const status = statusNow();
  const event = { ts: Date.now(), type: step % 2 === 0 ? 'tool_start' : 'tool_end', tool: 'Read' };
  try {
    fs.writeFileSync(path.join(sessionFolder, 'status.json'), JSON.stringify(status));
    fs.appendFileSync(path.join(sessionFolder, 'events.jsonl'), `${JSON.stringify(event)}\n`);
  } catch {
    // The session folder can be gone while the app shuts down.
  }
}

/** Runs one command of the settings the way Claude Code does: in a shell, with what happened as JSON on its input. */
function runCommand(command, input) {
  const child = spawn(command, { shell: true, stdio: ['pipe', 'ignore', 'ignore'], windowsHide: true });
  // It can end before it has read everything.
  child.on('error', () => {});
  child.stdin.on('error', () => {});
  child.stdin.end(JSON.stringify(input));
}

function runHooks(settings, event, about = {}) {
  const tool = about.tool_name ?? '';
  for (const { matcher, hooks } of settings.hooks?.[event] ?? []) {
    if (matcher && matcher !== '*' && !new RegExp(`^(?:${matcher})$`).test(tool)) continue;
    for (const { command } of hooks) runCommand(command, { session_id: sessionId, cwd: process.cwd(), hook_event_name: event, ...about });
  }
}

/** One tool call: the hook before it, the hook after it, and the status line. */
function callTool(settings) {
  const about = { tool_name: 'Read', tool_input: { file_path: `src/renderer/file-${step}.ts` }, tool_use_id: `toolu_${step}` };
  runHooks(settings, 'PreToolUse', about);
  setTimeout(() => {
    runHooks(settings, 'PostToolUse', { ...about, tool_response: { type: 'text' } });
    if (settings.statusLine) runCommand(settings.statusLine.command, { session_id: sessionId, cwd: process.cwd(), ...statusNow() });
  }, TOOL_RUNS_MS);
}

function startHooks() {
  const settings = JSON.parse(fs.readFileSync(args[settingsIndex + 1], 'utf8'));
  runHooks(settings, 'SessionStart', { source: 'startup' });
  runHooks(settings, 'UserPromptSubmit', { prompt: 'go' });
  // Not all agents at the same moment.
  setTimeout(() => setInterval(() => { if (busy) callTool(settings); }, TOOL_CALL_MS), Math.random() * TOOL_CALL_MS);
}

/** For the ladder, which compares it with what the terminal shows in the end. */
function writeNote() {
  const note = path.join(sessionFolder, 'bench-note.json');
  try {
    fs.writeFileSync(`${note}.new`, JSON.stringify({ step, rows: process.stdout.rows || 40, at: Date.now() }));
    fs.renameSync(`${note}.new`, note);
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
  if (runsHooks && sessionFolder !== null) writeNote();
  else if (busy) writeStatus();
}, STATUS_MS);
if (runsHooks && sessionFolder !== null) startHooks();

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
