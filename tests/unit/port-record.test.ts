import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

// scripts/port-record.mjs runs the Electron app's own code to record what it answers, on this
// computer, unattended. These tests hold the two things that makes safe: the original cannot touch
// anything outside itself, and a run that tried to is never written down as an answer.

const SCRIPT = path.resolve(__dirname, '../../scripts/port-record.mjs');
let folder: string;

beforeEach(() => {
  folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-record-test-'));
});

afterEach(() => {
  fs.rmSync(folder, { recursive: true, force: true });
});

function record(source: string, ...flags: string[]): { status: number | null; errors: string } {
  fs.writeFileSync(path.join(folder, 'record.ts'), source);
  const result = spawnSync(process.execPath, [SCRIPT, path.join(folder, 'record.ts'), ...flags], { encoding: 'utf8' });
  return { status: result.status, errors: result.stderr };
}

function recording(name = 'sample'): { cases: Record<string, unknown>[] } | null {
  const file = path.join(folder, `${name}.json`);
  return fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : null;
}

describe('port-record', () => {
  it('records answers, thrown errors and undefined, and notices when they go stale', () => {
    const source = (suffix: string): string => `export default { sample: {
      call: (text: string) => { if (!text) throw new Error('empty'); return { text: text + '${suffix}', missing: undefined }; },
      inputs: [['a'], ['']],
    } };`;
    expect(record(source('!')).status).toBe(0);
    expect(recording()?.cases).toEqual([
      { input: ['a'], output: { text: 'a!', missing: { $js: 'undefined' } } },
      { input: [''], threw: 'empty' },
    ]);
    expect(record(source('!'), '--check').status).toBe(0);
    expect(record(source('?'), '--check').status).toBe(1);
  }, 120_000);

  it.each([
    ['a disk read whose error the original swallows', "import fs from 'node:fs';", "try { return fs.readFileSync('x', 'utf8'); } catch { return 'fallback'; }", 'fs.readFileSync()'],
    ['a disk write through a named import', "import { writeFileSync } from 'node:fs';", "writeFileSync('x', 'y');", 'fs.writeFileSync()'],
    ['a promise from a nested module object', "import { promises } from 'fs';", "return promises.readFile('x').catch(() => null);", 'fs.promises.readFile'],
    ['a namespace import', "import * as childProcess from 'child_process';", "return childProcess.spawnSync('whoami');", 'child_process.spawnSync()'],
    ['a program started behind the bundler', '', "return process.getBuiltinModule('node:child_process').execSync('whoami').toString();", 'process.getBuiltinModule()'],
    ['a web request whose error the original swallows', '', "return fetch('http://127.0.0.1:9').catch(() => null);", 'fetch()'],
    ['a socket', '', "try { new WebSocket('ws://127.0.0.1:9'); } catch { return 'fallback'; }", 'WebSocket'],
    ['a web request through a module', "import https from 'node:https';", "return https.get('https://127.0.0.1:9');", 'https.get()'],
    ['a signal sent to a process', '', 'return process.kill(1);', 'process.kill()'],
    ['a call that never ends', '', 'return new Promise(() => {});', 'sample case 0 never ended'],
    ['a call to Electron', "import { app } from 'electron';", "return app.getPath('userData');", 'electron.app.getPath'],
  ])('refuses %s, and writes nothing', (_label, imports, body, reason) => {
    const result = record(`${imports}\nexport default { sample: { call: () => { ${body} }, inputs: [[]] } };`);
    expect(result.status).toBe(1);
    expect(result.errors).toContain(reason);
    expect(recording()).toBeNull();
  });

  it('reaches a name the original keeps to itself', () => {
    const original = path.resolve(__dirname, '../../src/main/boards/adapters/azure-devops/client').replaceAll('\\', '/');
    const windows = "call: () => [IS_WINDOWS, path.join('a', 'b')], inputs: [[]]";
    expect(record(`import path from 'node:path'; import { IS_WINDOWS } from '${original}';
      export default { sample: { platform: 'win32', ${windows} }, mac: { platform: 'darwin', ${windows} } };`).status).toBe(0);
    expect(recording()?.cases).toEqual([{ input: [], output: [true, 'a\\b'] }]);
    expect(recording('mac')?.cases).toEqual([{ input: [], output: [false, 'a/b'] }]);
  });

  it('gives the original files in memory, and records them before and after', () => {
    expect(record(`import fs from 'node:fs';
      export default { sample: { files: { '/p/a.json': '1' }, inputs: [['/p/a.json'], ['/p/b.json']],
        call: (file: string) => { const text = fs.readFileSync(file, 'utf8'); const copy = '/p/c.json'; fs.writeFileSync(copy, text + '2'); fs.unlinkSync(file); } } };`).status).toBe(0);
    expect(recording()?.cases).toEqual([
      { input: ['/p/a.json'], files: { '/p/a.json': '1' }, output: { $js: 'undefined' }, filesAfter: { '/p/c.json': '12' } },
      { input: ['/p/b.json'], files: { '/p/a.json': '1' }, threw: "ENOENT: no such file or directory, open '/p/b.json'", filesAfter: { '/p/a.json': '1' } },
    ]);
  });

  it('holds the clock, the ids and the time zone', () => {
    expect(record(`import { randomUUID } from 'node:crypto';
      export default { sample: { now: '2026-01-01T00:00:00.000Z', timeZone: 'America/New_York', inputs: [[], []],
        call: () => [new Date().toISOString(), new Date().getHours(), randomUUID(), randomUUID()] } };`).status).toBe(0);
    const output = ['2026-01-01T00:00:00.000Z', 19, '00000000-0000-4000-8000-000000000001', '00000000-0000-4000-8000-000000000002'];
    expect(recording()?.cases).toEqual([{ input: [], output }, { input: [], output }]);
  });

  it('runs a database in memory, and refuses one in a file', () => {
    const source = (name: string): string => `import Database from 'better-sqlite3';
      export default { sample: { inputs: [[]], call: () => {
        const db = new Database('${name}');
        db.exec('CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT UNIQUE)');
        const insert = db.prepare('INSERT INTO t (name) VALUES (@name)');
        const added = db.transaction((names: string[]) => names.map((name) => insert.run({ name, unused: 1 }).lastInsertRowid))(['a', 'b']);
        let code; try { db.transaction(() => { insert.run({ name: 'c' }); insert.run({ name: 'a' }); })(); } catch (error) { code = (error as { code: string }).code; }
        return { added, code, names: db.prepare('SELECT name FROM t ORDER BY id').pluck().all(), version: db.pragma('user_version', { simple: true }) };
      } } };`;
    expect(record(source(':memory:')).status).toBe(0);
    expect(recording()?.cases).toEqual([{ input: [], output: { added: [1, 2], code: 'SQLITE_CONSTRAINT_UNIQUE', names: ['a', 'b'], version: 0 } }]);
    const refused = record(source('/data/index.db'));
    expect(refused.status).toBe(1);
    expect(refused.errors).toContain('the database file /data/index.db');
  });

  it('draws a component as a page does, with a stand-in for a part another crate has', () => {
    const root = path.resolve(__dirname, '../..').replaceAll('\\', '/');
    const standIns = path.join(folder, 'stand-ins/renderer/components/dialogs');
    fs.mkdirSync(standIns, { recursive: true });
    fs.writeFileSync(path.join(standIns, 'ConfirmDialog.tsx'), `import { createPortal } from '${root}/node_modules/react-dom/index.js';
      export const ConfirmDialog = ({ title, message }) => createPortal([title, message], document.body);`);
    const source = (body: string): string => `import { drawn } from '${root}/scripts/port-record-page';
      import { createElement } from '${root}/node_modules/react/index.js';
      import { ProjectPathMissingDialog } from '${root}/src/renderer/components/dialogs/ProjectPathMissingDialog';
      import { useProjectStore } from '${root}/src/renderer/stores/project-store';
      export default { sample: { inputs: [['Sample']], call: (name) => {
        useProjectStore.setState({ missingPathProject: { id: 'p', name, path: '/work/gone' } });
        ${body}
        return drawn(createElement(ProjectPathMissingDialog));
      } } };`;
    expect(record(source('')).errors).toBe('');
    const { cases, sources } = recording() as unknown as { cases: { output: string }[]; sources: string[] };
    expect(cases[0].output).toContain('Project Folder Not Found<div class="space-y-2"');
    expect(cases[0].output).toContain('The folder for <strong>&quot;Sample&quot;</strong> no longer exists:');
    expect(sources).toContain('src/renderer/components/dialogs/ProjectPathMissingDialog.tsx');
    expect(sources).not.toContain('src/renderer/components/dialogs/ConfirmDialog.tsx');
    const asked = record(source('window.electronAPI.dialog.selectFolder();'));
    expect(asked.status).toBe(1);
    expect(asked.errors).toContain('window.electronAPI.dialog.selectFolder()');
  }, 120_000);

  it('reads what an original imports as text', () => {
    const root = path.resolve(__dirname, '../..').replaceAll('\\', '/');
    const result = record(`import { drawn } from '${root}/scripts/port-record-page';
      import { createElement } from '${root}/node_modules/react/index.js';
      import { ActivityMark } from '${root}/src/renderer/components/ActivityMark';
      import { computePixelDiff } from '${root}/src/renderer/components/dialogs/task-detail/changes/pixel-diff-client';
      export default { sample: { call: (mark) => drawn(createElement(ActivityMark, { mark })) + typeof computePixelDiff, inputs: [['agent-working']] } };`);
    expect(result.errors).toBe('');
    const shapes = fs.readFileSync(path.join(root, 'node_modules/@kangentic/branding/assets/activity/agent-working.svg'), 'utf8').match(/<(path|circle|rect|g)\b/g);
    const { cases } = recording() as unknown as { cases: { output: string }[] };
    expect(shapes?.length).toBeGreaterThan(0);
    expect(cases[0].output.match(/<(path|circle|rect|g)\b/g)?.length).toBeGreaterThanOrEqual(shapes?.length ?? 0);
  }, 120_000);

  it('refuses an original whose answer changes between runs', () => {
    const result = record('export default { sample: { call: () => Math.random(), inputs: [[]] } };');
    expect(result.status).toBe(1);
    expect(recording()).toBeNull();
  });
});
