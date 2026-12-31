/**
 * What a program left in a home, read without it, and the comparison of two such. `crates/app/drive/compare-columns.mjs` has
 * the same idea for a computer with one window at a time.
 */
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { foldersOf } from './program.mjs';

/** Ids of rows, and the short ones of artifacts and of who saved a board's file. */
const ID = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|\b(?=[a-z]*\d)(?=\d*[a-z])[0-9a-z]{12}\b/gi;
/** Filled in the background, when the computer has time for it. */
const SEARCH_TABLES = /_fts|knowledge|memory_chunk|vector|embedding|memory_index|retrieval/i;
/** The words of a terminal in pieces, one for each flush. How many there are depends on the load of the computer. */
const PIECES = 'session_transcript_chunks';

/** The same with the keys of each object in the order of the alphabet. */
function inOrder(value) {
  if (Array.isArray(value)) return value.map(inOrder);
  if (value === null || typeof value !== 'object') return value;
  return Object.fromEntries(Object.keys(value).sort().map((key) => [key, inOrder(value[key])]));
}

/** A column that holds an object is read by name, so the order of its keys says nothing. */
function readObjects(row) {
  for (const [name, value] of Object.entries(row)) {
    if (typeof value !== 'string' || !/^[[{]/.test(value)) continue;
    try {
      row[name] = inOrder(JSON.parse(value));
    } catch {
      // Text that only begins like one.
    }
  }
  return row;
}

export function readDatabase(file, work) {
  const database = new DatabaseSync(file, { readOnly: true });
  try {
    return work(database);
  } finally {
    database.close();
  }
}

export function rowsOf(file) {
  return readDatabase(file, (database) => {
    const tables = database.prepare("SELECT name, sql FROM sqlite_master WHERE type = 'table' ORDER BY name").all()
      .filter(({ name }) => !name.startsWith('sqlite_') && !SEARCH_TABLES.test(name));
    return Object.fromEntries(tables.map(({ name, sql }) => {
      if (name === PIECES) return [name, database.prepare(`SELECT session_id, sum(chars) > 0 AS has_words FROM ${PIECES} GROUP BY session_id ORDER BY min(rowid)`).all().map((row) => ({ ...row }))];
      const order = /\bposition\b/.test(sql) ? 'position, rowid' : 'rowid';
      return [name, database.prepare(`SELECT * FROM "${name}" ORDER BY ${order}`).all().map((row) => readObjects({ ...row }))];
    }));
  });
}

/** The starts of agents in their order. What an app asks an agent about itself goes on beside them, in any order. */
function agentStarts(text) {
  const starts = text.split('\n').filter(Boolean).map((line) => JSON.parse(line));
  const isAgent = (words) => words.includes('--settings');
  const questions = starts.filter((words) => !isAgent(words)).map((words) => words.join(' ')).sort();
  const times = new Map();
  for (const question of questions) times.set(question, (times.get(question) ?? 0) + 1);
  return { agents: starts.filter(isAgent), questions: Object.fromEntries(times) };
}

/** Settings and the like by their values. The board's file a team commits stays text, because the order of its keys shows. */
export function contentOf(name, bytes) {
  if (bytes.includes(0)) return `bytes ${createHash('sha1').update(bytes).digest('hex')}`;
  const text = bytes.toString('utf8');
  try {
    if (name === 'starts.jsonl') return agentStarts(text);
    if (name.endsWith('.jsonl')) return text.split('\n').filter(Boolean).map((line) => JSON.parse(line));
    if (name.endsWith('.json') && !name.startsWith('kangentic.')) return JSON.parse(text);
  } catch {
    // Not whole, so its text is what there is to compare.
  }
  return text;
}

/** Every table of every database, and every file but Git's own, the logs and what the browser keeps. */
export function stored(home) {
  const { data } = foldersOf(home);
  const index = rowsOf(path.join(data, 'index.db'));
  const projects = Object.fromEntries(index.projects.map(({ id, name }) => {
    const file = path.join(data, 'projects', `${id}.db`);
    return [name, fs.existsSync(file) ? rowsOf(file) : 'no database'];
  }));
  const files = {};
  const walk = (folder) => {
    for (const entry of fs.readdirSync(folder, { withFileTypes: true })) {
      const full = path.join(folder, entry.name);
      const relative = path.relative(home, full);
      if (entry.isSymbolicLink()) files[relative] = `link to ${fs.readlinkSync(full)}`;
      else if (entry.isDirectory()) {
        if (entry.name !== '.git' && !LEFT_OUT.test(relative)) walk(full);
      // The port has the socket of its terminals in the data folder.
      } else if (entry.isFile() && !/\.(db|db-wal|db-shm|log)$|^core\.|^terminals\.lock$|^Local State$/.test(entry.name)) {
        files[relative] = contentOf(entry.name, fs.readFileSync(full));
      }
    }
  };
  walk(home);
  return { index, projects, files };
}

/** Folders of Chromium inside the original's data folder, the logs, and the port's own running state. */
const LEFT_OUT = /^data\/(core|logs|crashes|Cache|Code Cache|GPUCache|DawnGraphiteCache|DawnWebGPUCache|blob_storage|Local Storage|Session Storage|Shared Dictionary|Network|Partitions|WebStorage|IndexedDB|databases|Crashpad|sentry|shared_proto_db|VideoDecodeStats)$|^user\/\.(cache|config|pki|local)$/;

/** Lengths of time that can be 0 in one run and a millisecond in the next, and those a clock that was set back made. */
const ANY_LENGTH = /^waitedMs$|^duration_ms$/;
/** Numbers that are a length of time or a moment, by the name of their field. */
const TIMED = /(?:^|_)(?:duration|started|ended|mtime)_ms$|(?:duration|total|active|waited|waiting|runtime|rangeStart|rangeEnd|generatedAt|started|ended|mtime)Ms$|^msSince|^uptimeSeconds$/;

/** What a hook is told is an object in base64, which would hide an id in it. Any other word stays as it is. */
function readBase64(word) {
  try {
    const told = JSON.parse(Buffer.from(word, 'base64').toString('utf8'));
    return told !== null && typeof told === 'object' ? JSON.stringify(told) : word;
  } catch {
    return word;
  }
}

/** Takes out what differs between two runs of one program: ids by their first place, times, ports and tokens. */
export function plain(value) {
  const ids = new Map();
  const inText = (text) => text
    .replace(/[A-Za-z0-9+/]{16,}={0,2}/g, readBase64)
    .replace(/127\.0\.0\.1:\d+/g, '127.0.0.1:<port>')
    .replace(/\b[0-9a-f]{64}\b/g, '<token>')
    // A script of the original, and the one program the port has for all of them. What each is given is compared.
    .replace(/node "[^"]*\/\.vite\/build\/([\w-]+)\.js"/g, '<hook> $1')
    .replace(/"[^"]*\/agent-hook" ([\w-]+)/g, '<hook> $1')
    // The first part of an id, as a message shows a session.
    .replace(/\bsession [0-9a-f]{8}\b(?!-)/g, 'session <id>')
    .replace(/("waitedMs\\?": )\d+/g, '$1"<ms>"')
    .replace(/("(?:active|waiting|total|duration)Ms\\?": ?)[1-9]\d*/g, '$1"<ms>"')
    // Moments since 1970, in milliseconds and in nanoseconds, and where a file is on the disk.
    .replace(/\b1[789]\d{11}(\d{6})?\b/g, '<ms>')
    .replace(/((?:device|inode)":")\d+/g, '$1<number>')
    // The form the app writes a time in. One in another form keeps that form, so a change of it shows.
    .replace(/\b20\d\d-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, '<time>')
    .replace(/\b20\d\d-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)/g, (_, fraction, zone) => `<time with ${(fraction ?? '.').length - 1} digits, ${zone}>`)
    .replace(ID, (id) => {
      if (!ids.has(id)) ids.set(id, `<id ${ids.size + 1}>`);
      return ids.get(id);
    });
  const walk = (one, name) => {
    if (typeof one === 'string') return /^(device|inode)$/.test(name) ? '<number>' : name === 'uploadId' ? '<id>' : inText(one);
    // The container has no graphics card. Without one the original draws cells of 8.43 pixels, and with one they are 8
    // wide, as the port's always are. So it has fewer columns there.
    if (name === 'last_pty_cols' && one > 0) return '<columns>';
    // A length of 0 stays: it says that nothing was counted.
    if (typeof one === 'number') return ANY_LENGTH.test(name) || (one > 0 && TIMED.test(name)) || (one > 1.7e12 && one < 2e12) ? '<ms>' : one;
    if (Array.isArray(one)) return one.map((item) => walk(item, name));
    if (one === null || typeof one !== 'object') return one;
    return Object.fromEntries(Object.entries(one).filter(([, item]) => item !== undefined).map(([key, item]) => [inText(key), walk(item, key)]));
  };
  return walk(value, '');
}

/** Texts of answers, with what differs from one run to the next of the same program taken out. */
export const calm = (value) => JSON.parse(JSON.stringify(plain(value))
  .replace(/\bpid (\d+)/g, 'pid <pid>')
  .replace(/\b\d+(\.\d+)? ?(ms|seconds?|s)\b(?! ago)/g, '<duration>')
  .replace(/\b(\d+ (seconds?|minutes?) ago|just now)\b/g, '<ago>'));

/** Differences in what is left behind that have a reason, by what a line names. */
const KNOWN_LEFT = [
  [/files.*analytics-(usage|client-id)\.json/, 'the port keeps no marks for the usage reports, because it sends none'],
  [/files.*questions\/--safe-mode$/, 'the list of models is read from the screen once the other way has had its 15 seconds, and not every run lasts that long'],
  [/files.*\/(data\/temp|tmp)\/kangentic-model-probe/, 'the port has its temporary files in its own data folder'],
  [/files.*config\.json\/(workspaceByProject|windowBounds)/, 'the window saves this as it closes, and a box has only its page: crates/app/drive/compare-columns.mjs compares it after a real window closed'],
];

/** Compares what two programs left in a home, part by part. The ids of all parts are counted together. */
export function reportLeft(what, one, other) {
  const [first, second] = [calm(one), calm(other)];
  return Object.keys(first).map((part) => report(`${what}: ${part}`, first[part], second[part], KNOWN_LEFT));
}

/** Every place where the two differ, with both values. */
export function differences(one, other, place = '') {
  if (Object.is(one, other)) return [];
  const isGroup = (value) => value !== null && typeof value === 'object';
  if (!isGroup(one) || !isGroup(other) || Array.isArray(one) !== Array.isArray(other)) return [{ place, one, other }];
  const keys = new Set([...Object.keys(one), ...Object.keys(other)]);
  return [...keys].flatMap((key) => differences(one[key], other[key], `${place}/${key}`));
}

/** Where a play gave up: it stopped, a question got no answer, or something it waited for never came. */
function gaveUp(value, place = '') {
  if (typeof value === 'string') return /(did not come|no answer) within \d+ ms/.test(value) ? [`${place}: ${value}`] : [];
  if (value === null || typeof value !== 'object') return [];
  return Object.entries(value).flatMap(([name, item]) => (/^(stopped at|failed)$/.test(name) ? [`${place}/${name}: ${JSON.stringify(item)}`] : gaveUp(item, `${place}/${name}`)));
}

/** Two programs that both give up at the same place are equal in all else, so that is a difference of its own. */
export function reportEnds(what, runs) {
  const ends = Object.entries(runs).map(([name, said]) => [name, gaveUp(said)]);
  return report(`${what}: every play went to its end`, Object.fromEntries(ends.map(([name]) => [name, []])), Object.fromEntries(ends));
}

/** The lines of a comparison, and how many differences no reason in `known` explains. */
export function report(what, one, other, known = []) {
  const all = differences(one, other);
  const isKnown = ({ place }) => known.some(([pattern]) => pattern.test(`${what}${place}`));
  const open = all.filter((difference) => !isKnown(difference));
  const reasons = [...new Set(all.filter(isKnown).map(({ place }) => known.find(([pattern]) => pattern.test(`${what}${place}`))[1]))];
  const lines = [`${open.length === 0 ? 'equal  ' : 'DIFFERS'} ${what}${reasons.length > 0 ? ` (known: ${reasons.join('; ')})` : ''}`];
  for (const { place, one: first, other: second } of open.slice(0, 25)) {
    // Of two long texts, the part where they begin to differ.
    let from = 0;
    if (typeof first === 'string' && typeof second === 'string') while (from < first.length && first[from] === second[from]) from += 1;
    const part = (value) => {
      const text = value === undefined ? 'nothing' : JSON.stringify(from > 150 ? `...${value.slice(from - 80)}` : value);
      return text.length > 500 ? `${text.slice(0, 500)}...` : text;
    };
    lines.push(`  ${place || '/'}`, `    original: ${part(first)}`, `    port:     ${part(second)}`);
  }
  if (open.length > 25) lines.push(`  and ${open.length - 25} more`);
  return { lines, open: open.length };
}
