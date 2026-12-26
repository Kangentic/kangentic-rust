/**
 * What a program left in a home, read without it, and the comparison of two such. `crates/app/compare-columns.mjs` has
 * the same idea for a computer with one window at a time.
 */
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { foldersOf } from './program.mjs';

const ID = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi;
/** Filled in the background, when the computer has time for it. */
const SEARCH_TABLES = /_fts|knowledge|chunk|vector|embedding|memory_index|retrieval/i;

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
      const order = /\bposition\b/.test(sql) ? 'position, rowid' : 'rowid';
      return [name, database.prepare(`SELECT * FROM "${name}" ORDER BY ${order}`).all().map((row) => readObjects({ ...row }))];
    }));
  });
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
      } else if (entry.isFile() && !/\.(db|db-wal|db-shm|log)$|^core\.|^Local State$/.test(entry.name)) {
        const bytes = fs.readFileSync(full);
        files[relative] = bytes.includes(0) ? `bytes ${createHash('sha1').update(bytes).digest('hex')}` : bytes.toString('utf8');
      }
    }
  };
  walk(home);
  return { index, projects, files };
}

/** Folders of Chromium inside the original's data folder, the logs, and the port's own running state. */
const LEFT_OUT = /^data\/(core|logs|crashes|Cache|Code Cache|GPUCache|DawnGraphiteCache|DawnWebGPUCache|blob_storage|Local Storage|Session Storage|Shared Dictionary|Network|Partitions|WebStorage|IndexedDB|databases|Crashpad|sentry|shared_proto_db|VideoDecodeStats)$|^user\/\.(cache|config|pki|local)$/;

/** Takes out what differs between two runs of one program: ids by their first place, times, ports and tokens. */
export function plain(value) {
  const ids = new Map();
  const text = JSON.stringify(value)
    .replace(/127\.0\.0\.1:\d+/g, '127.0.0.1:<port>')
    .replace(/\b[0-9a-f]{64}\b/g, '<token>')
    .replace(/\b20\d\d-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)/g, '<time>')
    .replace(ID, (id) => {
      if (!ids.has(id)) ids.set(id, `<id ${ids.size + 1}>`);
      return ids.get(id);
    });
  return JSON.parse(text);
}

/** Texts of answers, with what differs from one run to the next of the same program taken out. */
export const calm = (value) => JSON.parse(JSON.stringify(plain(value))
  .replace(/\bpid (\d+)/g, 'pid <pid>')
  .replace(/\b\d+(\.\d+)? ?(ms|seconds?|s)\b(?! ago)/g, '<duration>')
  .replace(/\b(\d+ (seconds?|minutes?) ago|just now)\b/g, '<ago>'));

/** Every place where the two differ, with both values. */
export function differences(one, other, place = '') {
  if (Object.is(one, other)) return [];
  const isGroup = (value) => value !== null && typeof value === 'object';
  if (!isGroup(one) || !isGroup(other) || Array.isArray(one) !== Array.isArray(other)) return [{ place, one, other }];
  const keys = new Set([...Object.keys(one), ...Object.keys(other)]);
  return [...keys].flatMap((key) => differences(one[key], other[key], `${place}/${key}`));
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
