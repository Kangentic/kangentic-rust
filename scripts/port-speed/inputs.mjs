// What both halves of a part read. Everything is made here, the same on every run, or comes from a recording.
import fs from 'node:fs';
import path from 'node:path';

/** Numbers that look random and are the same every time (mulberry32). */
export function randomly(seed) {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
}

const WORDS = 'board column task agent session branch commit window terminal output reads writes the a of when it opens and closes with every change so that nothing is lost while other work goes on'.split(' ');
export const sentence = (random, words) => Array.from({ length: words }, () => WORDS[Math.floor(random() * WORDS.length)]).join(' ');

const cut = (text, size) => {
  const pieces = [];
  for (let at = 0; at < text.length; at += size) pieces.push(text.slice(at, at + size));
  return pieces;
};

/** A real session of an agent that draws the whole screen, and a build log with colors. As the terminal gave them. */
function terminalOutput(root) {
  const { stream } = JSON.parse(fs.readFileSync(path.join(root, 'tests/captures/fixtures/demo/contoso-web-claude-terminal.json'), 'utf8'));
  const agent = [];
  for (let units = 0; units < 1_000_000;) for (const { data } of stream) { agent.push(data); units += data.length; }
  const random = randomly(1);
  let log = '';
  for (let line = 0; log.length < 1_000_000; line += 1) {
    log += line % 7 === 3
      ? `\x1b[33mwarning\x1b[0m: ${sentence(random, 9)}\r\n`
      : `\x1b[1m\x1b[32m   Compiling\x1b[0m ${sentence(random, 3)} v0.${line % 90}.0 (${sentence(random, 5)})\r\n`;
  }
  return { agent, log: cut(log, 4096) };
}

const MAKERS = {
  'pty-output': ({ write }, { root }) => write('output.json', terminalOutput(root)),
};

export function makeInput(part, folder, tools) {
  const write = (name, value) => {
    const file = path.join(folder, name);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, typeof value === 'string' ? value : JSON.stringify(value));
  };
  MAKERS[part]?.({ write, folder }, tools);
}
