// The modules scripts/port-record.mjs puts in place of the real ones, as source text for the bundler.
// Each runs inside the recording process, which can read nothing but its own bundle.

// Refuses every use, and notes it, so a recording stops even when the original swallows the error.
// The bundler resolves `import { readFile } from 'fs'` through an object made from the module's
// prototype, so getPrototypeOf has to answer with the stand-in as well.
const refusing = (name, known) => `
const refuse = (what) => {
  globalThis.portRecordRefused ??= what;
  throw new Error('port-record: the original used ' + what);
};
const known = ${known};
const plain = (key) => typeof key === 'symbol' || ['prototype', 'name', 'length', 'then', '__esModule'].includes(key);
const member = (path) => new Proxy(function () {}, {
  get: (target, key) => plain(key) ? Reflect.get(target, key) : refuse(path + '.' + key),
  set: (_, key) => refuse(path + '.' + String(key)),
  apply: () => refuse(path + '()'),
  construct: () => refuse('new ' + path + '()'),
});
const stand = new Proxy(function () {}, {
  getPrototypeOf: () => stand,
  get: (target, key) => key === 'default' ? stand : plain(key) ? Reflect.get(target, key) : known(key) ?? member(${JSON.stringify(name)} + '.' + key),
  apply: () => refuse(${JSON.stringify(name)} + '()'),
  construct: () => refuse('new ' + ${JSON.stringify(name)} + '()'),
});
module.exports = stand;
`;

// Files in memory, for a recording that names `files`. A backslash in a path counts as a slash.
const MEMORY_FILES = `
const memory = () => globalThis.portRecordFiles;
const key = (file) => String(file).replaceAll('\\\\', '/').replace(/(?<=.)\\/+$/, '');
const fail = (code, text, call, file) => { throw Object.assign(new Error(code + ': ' + text + ', ' + call + " '" + file + "'"), { code, syscall: call, path: String(file) }); };
const missing = (call, file) => fail('ENOENT', 'no such file or directory', call, file);
const under = (folder) => { const start = folder.endsWith('/') ? folder : folder + '/'; return [...memory().files.keys(), ...memory().folders].filter((entry) => entry.startsWith(start)).map((entry) => entry.slice(start.length)); };
const isFile = (file) => memory().files.has(key(file));
const isFolder = (file) => memory().folders.has(key(file)) || under(key(file)).length > 0;
const encodingOf = (options) => typeof options === 'string' ? options : options?.encoding;
const stats = (file) => { const file_ = isFile(file); const bytes = file_ ? memory().files.get(key(file)) : Buffer.alloc(0); const time = Date.UTC(2026, 0, 1); return {
  size: bytes.length, mtimeMs: time, ctimeMs: time, birthtimeMs: time, atimeMs: time, mtime: new Date(time), ctime: new Date(time), birthtime: new Date(time),
  isFile: () => file_, isDirectory: () => !file_, isSymbolicLink: () => false }; };
const calls = {
  exists: (file) => isFile(file) || isFolder(file),
  readFile: (file, options) => { if (!isFile(file)) { if (isFolder(file)) throw Object.assign(new Error('EISDIR: illegal operation on a directory, read'), { code: 'EISDIR' }); missing('open', file); } const bytes = memory().files.get(key(file)); return encodingOf(options) ? bytes.toString(encodingOf(options)) : Buffer.from(bytes); },
  writeFile: (file, data, options) => { const parent = key(file).replace(/\\/[^/]*$/, ''); if (parent !== key(file) && parent && !isFolder(parent)) missing('open', file); if (options?.flag === 'wx' && isFile(file)) fail('EEXIST', 'file already exists', 'open', file); memory().files.set(key(file), typeof data === 'string' ? Buffer.from(data, encodingOf(options)) : Buffer.from(data)); },
  appendFile: (file, data) => calls.writeFile(file, Buffer.concat([isFile(file) ? memory().files.get(key(file)) : Buffer.alloc(0), Buffer.from(data)])),
  mkdir: (file, options) => { if (isFile(file) || (!options?.recursive && isFolder(file))) fail('EEXIST', 'file already exists', 'mkdir', file); memory().folders.add(key(file)); },
  readdir: (file, options) => { if (!isFolder(file)) missing('scandir', file); const names = [...new Set(under(key(file)).map((entry) => entry.split('/')[0]))].sort(); return options?.withFileTypes ? names.map((name) => ({ name, parentPath: String(file), ...stats(key(file) + '/' + name) })) : names; },
  stat: (file, options) => { if (calls.exists(file)) return stats(file); if (options?.throwIfNoEntry === false) return undefined; missing('stat', file); },
  lstat: (file, options) => { if (calls.exists(file)) return stats(file); if (options?.throwIfNoEntry === false) return undefined; missing('lstat', file); },
  access: (file) => { if (!calls.exists(file)) missing('access', file); },
  realpath: (file) => { if (!calls.exists(file)) missing('realpath', file); return String(file); },
  unlink: (file) => { if (!memory().files.delete(key(file))) missing('unlink', file); },
  rm: (file, options) => { if (!calls.exists(file)) { if (options?.force) return; missing('rm', file); } if (isFolder(file) && !options?.recursive) fail('ERR_FS_EISDIR', 'Path is a directory', 'rm', file); const start = key(file); for (const entry of [...memory().files.keys()]) if (entry === start || entry.startsWith(start + '/')) memory().files.delete(entry); for (const entry of [...memory().folders]) if (entry === start || entry.startsWith(start + '/')) memory().folders.delete(entry); },
  rmdir: (file) => { if (!isFolder(file)) missing('rmdir', file); if (under(key(file)).length > 0) fail('ENOTEMPTY', 'directory not empty', 'rmdir', file); memory().folders.delete(key(file)); },
  rename: (from, to) => { if (!isFile(from)) missing('rename', from); memory().files.set(key(to), memory().files.get(key(from))); memory().files.delete(key(from)); },
  copyFile: (from, to) => { if (!isFile(from)) missing('copyfile', from); memory().files.set(key(to), Buffer.from(memory().files.get(key(from)))); },
};
const promised = Object.fromEntries(Object.entries(calls).map(([name, call]) => [name, async (...values) => call(...values)]));
const constants = { F_OK: 0, R_OK: 4, W_OK: 2, X_OK: 1 };
`;

// better-sqlite3 over Node's own SQLite. In memory only: a database file is outside.
const MEMORY_DATABASE = `
const { DatabaseSync } = require('node:sqlite');
const CODES = { 1: 'SQLITE_ERROR', 5: 'SQLITE_BUSY', 275: 'SQLITE_CONSTRAINT_CHECK', 787: 'SQLITE_CONSTRAINT_FOREIGNKEY', 1299: 'SQLITE_CONSTRAINT_NOTNULL', 1555: 'SQLITE_CONSTRAINT_PRIMARYKEY', 1811: 'SQLITE_CONSTRAINT_TRIGGER', 2067: 'SQLITE_CONSTRAINT_UNIQUE' };
const refuse = (what) => { globalThis.portRecordRefused ??= what; throw new Error('port-record: the original used ' + what); };
class SqliteError extends Error { constructor(message, code) { super(message); this.name = 'SqliteError'; this.code = code; } }
const attempt = (work) => { try { return work(); } catch (error) { if (error?.code !== 'ERR_SQLITE_ERROR') throw error; throw new SqliteError(error.message, CODES[error.errcode] ?? 'SQLITE_' + error.errcode); } };
const tidy = (value) => value instanceof Uint8Array ? Buffer.from(value) : value;
class Statement {
  constructor(database, source) { this.database = database; this.source = source; this.reader = false; this.statement = attempt(() => database.handle.prepare(source)); this.statement.setAllowUnknownNamedParameters(true); this.reader = this.statement.columns().length > 0; }
  values(values) { return [...(this.bound ?? []), ...values].flatMap((value) => Array.isArray(value) ? value : [value]); }
  shape(row) { if (row === undefined) return undefined; const members = Object.entries(row).map(([name, value]) => [name, tidy(value)]); return this.plucked ? members[0][1] : this.listed ? members.map(([, value]) => value) : Object.fromEntries(members); }
  run(...values) { return attempt(() => { const { changes, lastInsertRowid } = this.statement.run(...this.values(values)); return { changes: Number(changes), lastInsertRowid: Number(lastInsertRowid) }; }); }
  get(...values) { return attempt(() => this.shape(this.statement.get(...this.values(values)))); }
  all(...values) { return attempt(() => this.statement.all(...this.values(values)).map((row) => this.shape(row))); }
  *iterate(...values) { for (const row of this.statement.iterate(...this.values(values))) yield this.shape(row); }
  pluck(on = true) { this.plucked = on; return this; }
  raw(on = true) { this.listed = on; return this; }
  bind(...values) { this.bound = values; return this; }
  columns() { return this.statement.columns(); }
}
class Database {
  constructor(name = ':memory:') { if (name !== ':memory:' && name !== '') refuse('the database file ' + name); this.name = name; this.memory = true; this.readonly = false; this.handle = new DatabaseSync(':memory:'); }
  get open() { return this.handle.isOpen; }
  get inTransaction() { return this.handle.isTransaction; }
  prepare(source) { return new Statement(this, source); }
  exec(source) { attempt(() => this.handle.exec(source)); return this; }
  pragma(source, options) { const rows = this.prepare('PRAGMA ' + source).all(); return options?.simple ? Object.values(rows[0] ?? {})[0] : rows; }
  function(name, options, call) { this.handle.function(name, call ? options : {}, call ?? options); return this; }
  aggregate(name, options) { this.handle.aggregate(name, options); return this; }
  transaction(work) {
    const start = (kind) => (...values) => {
      const nested = this.inTransaction;
      this.exec(nested ? 'SAVEPOINT port_record' : 'BEGIN' + kind);
      try { const result = work(...values); this.exec(nested ? 'RELEASE port_record' : 'COMMIT'); return result; } catch (error) { if (this.inTransaction) this.exec(nested ? 'ROLLBACK TO port_record; RELEASE port_record' : 'ROLLBACK'); throw error; }
    };
    return Object.assign(start(''), { default: start(''), deferred: start(' DEFERRED'), immediate: start(' IMMEDIATE'), exclusive: start(' EXCLUSIVE') });
  }
  loadExtension(file) { refuse('the SQLite extension ' + file); }
  backup() { refuse('a database backup'); }
  close() { if (this.open) this.handle.close(); return this; }
}
Database.SqliteError = SqliteError;
module.exports = Database;
`;

// The path module of the platform being recorded, not of this computer.
const PATH = `
const real = require('node:path');
module.exports = process.env.PORT_RECORD_PLATFORM ? (process.platform === 'win32' ? real.win32 : real.posix) : real;
`;

export function standIn(name) {
  if (name === 'better-sqlite3') return MEMORY_DATABASE;
  if (name === 'path') return PATH;
  const inMemory = {
    fs: "(key) => { if (!memory()) return undefined; if (key === 'constants') return constants; if (key === 'promises') return new Proxy(promised, { get: (target, name) => target[name] ?? refuse('fs.promises.' + String(name)) }); if (key.endsWith('Sync')) return calls[key.slice(0, -4)]; return calls[key] && ((...values) => { const done = values.pop(); promised[key](...values).then((value) => done(null, value), done); }); }",
    'fs/promises': "(key) => memory() ? (key === 'constants' ? constants : promised[key]) : undefined",
  }[name];
  return (inMemory ? MEMORY_FILES : '') + refusing(name, inMemory ?? '() => undefined');
}
