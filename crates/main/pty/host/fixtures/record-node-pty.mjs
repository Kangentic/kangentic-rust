// Records what node-pty itself does on Linux: which program it starts, what that finds around it, what it prints and
// how it ends. `tests/node_pty.rs` starts the same with ours, in the container.
//
//   node record-node-pty.mjs <folder of node-pty>
//
// It needs a Linux whose programs answer as those of the test container do, so it runs in that image, with this folder
// and node-pty's mounted into it. scripts/port-check.mjs does not check that the recording is up to date. It goes stale
// only when node-pty or the image changes.
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = '/tmp/kangentic-terminal-cases';
const SAMPLES = 160;
const SEED = 142;
const AT_ONCE = 8;

const { spawn } = createRequire(import.meta.url)(path.resolve(process.argv[2]));

// ---- What lies on the disk. Each folder of `ways` has one `tool`, or none. ----

const SCRIPT = 'echo "$0 has $#: $*"\n';
/** What `tool` is in a folder. */
const WAYS = {
  program: { text: `#!/bin/sh\n${SCRIPT}`, mode: 0o755 },
  'no-first-line': { text: SCRIPT, mode: 0o755 },
  empty: { text: '', mode: 0o755 },
  denied: { text: `#!/bin/sh\n${SCRIPT}`, mode: 0o644 },
  'lost-shell': { text: `#!/no/such/shell\n${SCRIPT}`, mode: 0o755 },
  folder: { folder: true },
  loop: { link: 'tool' },
  'link-to-program': { link: '../program/tool' },
  'link-to-nothing': { link: '../nothing/tool' },
  nothing: null,
};

const files = [
  { path: 'a folder/größe', folder: true },
  { path: 'plain', text: 'no folder', mode: 0o644 },
  ...Object.keys(WAYS).flatMap((way) => [{ path: `ways/${way}`, folder: true }, ...(WAYS[way] ? [{ path: `ways/${way}/tool`, ...WAYS[way] }] : [])]),
];

function layOut() {
  fs.rmSync(ROOT, { recursive: true, force: true });
  fs.mkdirSync(ROOT);
  for (const file of files) {
    const place = path.join(ROOT, file.path);
    if (file.folder) fs.mkdirSync(place, { recursive: true });
    else if (file.link) fs.symlinkSync(file.link, place);
    else {
      fs.writeFileSync(place, file.text);
      fs.chmodSync(place, file.mode);
    }
  }
}

// ---- What is started. ----

const PATH = '/usr/bin:/bin';
const make = (what, file, args, more = {}) => ({
  what, file, args, env: { PATH }, cwd: ROOT, columns: 100, rows: 30, term: 'xterm-256color', input: '', ...more,
});
const sh = (what, line, more) => make(what, 'sh', ['-c', line], more);
const way = (name) => `${ROOT}/ways/${name}`;

const cases = [
  // What it finds around it.
  make('the environment in its order', 'env', [], { env: { B: '2', PATH, A: '1', EMPTY: '', 'größe': '漢字' } }),
  make('PWD and TERM keep their place', 'env', [], { env: { PWD: '/old', TERM: 'old', PATH } }),
  make('a name that is not said leaves TERM', 'env', [], { env: { TERM: 'screen', PATH }, term: '' }),
  make('an empty TERM counts as none', 'env', [], { env: { TERM: '', PATH }, term: '' }),
  make('no TERM at all', 'env', [], { term: '' }),
  make('a value ends at a zero', 'env', [], { env: { A: 'x\0y', PATH } }),
  make('its folder', 'pwd', ['-P'], { cwd: `${ROOT}/a folder/größe` }),
  make('its folder through a link', 'pwd', ['-P'], { cwd: '/proc/self/root/tmp' }),
  make('arguments as they are', 'printf', ['<%s>', 'a', '', 'b  c', '"', "it's", '\\', '$HOME', 'größe', '漢字', 'a\nb', '-n']),
  make('an argument ends at a zero', 'printf', ['<%s>', 'a\0b', 'c']),
  // The C library ignores its own signal 32 in what it starts, and lets nobody change that. So whether that one is ignored
  // depends on who started the test, and it is left out.
  sh('no signal is ignored, held back or caught', "grep '^Sig[BIC]' /proc/self/status | sed -E '/^SigIgn/s/8(.{7})$/0\\1/'"),
  make('no other file is open', 'ls', ['/proc/self/fd']),
  sh('it leads a session of its own in this terminal', 'test -t 0 && test -t 1 && test -t 2 && set -- $(cat /proc/$$/stat) && test $5 = $$ && test $6 = $$ && test $8 = $$ && echo yes'),
  // The terminal.
  make('the settings', 'stty', ['-a']),
  make('the settings as numbers', 'stty', ['-g']),
  ...[[1, 1], [0, 0], [0, 7], [65_535, 65_535], [65_536 + 80, 65_536 + 24], [65_536, 65_536]].map(([columns, rows]) =>
    make(`a size of ${columns} by ${rows}`, 'stty', ['size'], { columns, rows })),
  // What is typed.
  sh('a line', 'read line; echo "got $line"', { input: 'hello\r' }),
  sh('letters of any alphabet are taken back whole', 'read line; echo "got $line"', { input: 'größ漢字\x7f\x7f!\r' }),
  sh('a word and a line are taken back', 'read line; echo "got $line"', { input: 'one two\x17three\x15four five\x17six\r' }),
  sh('a key is taken as it is', 'read line; printf %s "$line" | od -c', { input: 'a\x16\x03b\r' }),
  sh('a line is shown again', 'read line; echo "got $line"', { input: 'abc\x12\r' }),
  make('the end of the input', 'cat', [], { input: 'abc\r\x04' }),
  // Before a program has the terminal, these two reach nobody. The shell waits by itself, because it drops a Ctrl+C that
  // comes while it starts a program.
  sh('Ctrl+C', 'printf runs; read line', { after: 'runs', input: '\x03' }),
  sh('Ctrl+\\', 'ulimit -c 0; printf runs; read line', { after: 'runs', input: '\x1c' }),
  // How it ends.
  ...[0, 1, 3, 127, 255].map((code) => sh(`the code ${code}`, `exit ${code}`)),
  ...['HUP', 'INT', 'KILL', 'TERM', 'USR1'].map((signal) => sh(`the signal ${signal}`, `kill -${signal} $$`)),
  // No long output: on a busy computer node-pty loses its end. That ours does not is a test in real_terminals.rs.
  // What cannot start.
  make('no such folder', 'echo', ['no'], { cwd: `${ROOT}/none` }),
  make('a file for a folder', 'echo', ['no'], { cwd: `${ROOT}/plain` }),
  make('no such program', 'no-such-program', []),
  make('no such path', `${ROOT}/none/tool`, []),
  make('a path through a file', `${ROOT}/plain/tool`, []),
  make('a name that is too long', 'x'.repeat(300), []),
  make('a path that is too long', `/${'x/'.repeat(3000)}tool`, []),
  ...Object.keys(WAYS).map((name) => make(`by its path: ${name}`, `${way(name)}/tool`, ['a b', '', 'c'])),
  ...Object.keys(WAYS).map((name) => make(`by a path from its folder: ${name}`, `./${name}/tool`, ['a b'], { cwd: `${ROOT}/ways` })),
  // Where a program is looked for.
  make('no program named is a shell', '', ['-c', 'echo "$0"']),
  make('no PATH', 'env', [], { env: { A: '1' } }),
  make('an empty PATH is the folder it starts in', 'tool', ['a'], { env: { PATH: '' }, cwd: way('program') }),
];

/** Draws whole numbers below a limit, the same ones each time. */
function drawing(state) {
  return (limit) => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(state ^ (state >>> 15), state | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return ((mixed ^ (mixed >>> 14)) >>> 0) % limit;
  };
}

const below = drawing(SEED);
const PLACES = [...Object.keys(WAYS).map(way), `${ROOT}/none`, `${ROOT}/plain`, '', `${way('program')}/`, './no-first-line'];
for (let sample = 0; sample < SAMPLES; sample += 1) {
  const places = Array.from({ length: 1 + below(5) }, () => PLACES[below(PLACES.length)]);
  const args = Array.from({ length: below(3) }, () => ['a', 'b c', ''][below(3)]);
  cases.push(make(`looked for in ${places.length} places, ${sample}`, 'tool', args, { env: { PATH: places.join(':') }, cwd: `${ROOT}/ways` }));
}

// ---- What came of it. ----

/** `input` is typed once `after` was printed, or at once. */
const play = ({ file, args, env, cwd, columns, rows, term, input, after = '' }) => new Promise((resolve) => {
  const terminal = spawn(file, args, { env, cwd, cols: columns, rows, name: term });
  let output = '';
  let typed = input === '';
  const type = () => {
    if (typed || !output.includes(after)) return;
    typed = true;
    terminal.write(input);
  };
  terminal.onData((data) => { output += data; type(); });
  terminal.onExit(({ exitCode, signal }) => resolve({ output, code: exitCode, signal: signal ?? null }));
  type();
});

layOut();
const lines = [];
for (let start = 0; start < cases.length; start += AT_ONCE) {
  const some = cases.slice(start, start + AT_ONCE);
  const ended = await Promise.all(some.map(play));
  some.forEach((one, index) => lines.push(JSON.stringify({ ...one, ...ended[index] })));
}
fs.rmSync(ROOT, { recursive: true, force: true });
const recording = path.join(path.dirname(fileURLToPath(import.meta.url)), 'node-pty-linux.json');
fs.writeFileSync(recording, `{\n  "root": ${JSON.stringify(ROOT)},\n  "files": ${JSON.stringify(files)},\n  "cases": [\n    ${lines.join(',\n    ')}\n  ]\n}\n`);
console.log(`node-pty-linux: ${lines.length} cases`);
process.exit(0);
