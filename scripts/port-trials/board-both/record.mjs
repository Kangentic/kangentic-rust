/**
 * What board-both.mjs writes down after a step: what the page shows, every row of both databases, the settings, the
 * project's own files and its branches. Ids, times and the folder of the run are written so that two runs can be compared:
 *
 * - an id is `id1`, `id2`, by the order in which the rows name them, also where only its first eight letters stand
 * - a time is the number of the step in which it was written. Its form stays: one that is not `2026-12-25T01:02:03.456Z` is
 *   shown as it is
 *
 * The search index is written some seconds after what it holds, so its tables are one list of what can be found, in no
 * order, and without the project's own commits: either program has read them by then, or has not. The day's log is a name only, and the address and the key of the MCP server stand as such.
 */
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { lookOf } from './agent.mjs';

const ID = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g;
const TIME = /\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g;

/** Runs in the page: what a person sees, and what has the keyboard. */
export function readScreen() {
  const drawn = (element) => element.getClientRects().length > 0 && getComputedStyle(element).visibility !== 'hidden';
  const flat = (element) => element.innerText.split('\n').map((line) => line.trim()).filter(Boolean);
  const texts = (selector) => [...document.querySelectorAll(selector)].filter(drawn).map(flat);
  const active = document.activeElement;
  // A notice stands for some seconds, so the notes have it and the page's text does not.
  const withoutNotices = () => {
    const notices = [...document.querySelectorAll('[data-testid="toast"]')];
    const shown = notices.map((notice) => notice.style.display);
    for (const notice of notices) notice.style.display = 'none';
    const lines = flat(document.body);
    notices.forEach((notice, at) => { notice.style.display = shown[at]; });
    return lines;
  };
  // A drag at the edge scrolls by the clock, so two runs of one program end some pixels apart. The first column says how far.
  const firstColumn = document.querySelector('[data-swimlane-name]')?.getBoundingClientRect().x ?? 0;
  return {
    board: [...document.querySelectorAll('[data-swimlane-name]')].filter(drawn).map((lane) => ({
      column: lane.dataset.swimlaneName,
      cards: [...lane.querySelectorAll('[data-task-id]')].map(flat),
    })),
    toolbar: texts('[data-testid="view-toggle"]'),
    backlog: texts('[data-testid="backlog-view"]'),
    dialogs: texts('[data-base-dialog], [data-testid="task-detail-dialog"], [role="dialog"]'),
    menus: texts('[data-dismissable-layer], [role="listbox"], [role="menu"], [data-testid="task-priority-menu"], [data-testid="branch-picker-dropdown"], [data-testid="label-suggestions"]'),
    pictures: texts('[data-testid="attachment-preview-overlay"]').length,
    fields: [...document.querySelectorAll('input, textarea')].filter(drawn).map((field) => (
      [field.dataset.testid ?? field.placeholder, field.type === 'checkbox' ? field.checked : field.value])),
    page: withoutNotices(),
    boxes: [...document.querySelectorAll('[data-base-dialog] > *, [data-testid="task-detail-dialog"], [data-swimlane-name]')].filter(drawn).map((element) => {
      const { x, y, width, height } = element.getBoundingClientRect();
      return [element.dataset.testid ?? '', element.dataset.swimlaneName ?? '', Math.round(element.dataset.swimlaneName ? x - firstColumn : x), Math.round(y), Math.round(width), Math.round(height)].join(' ');
    }),
    keyboard: active === document.body ? 'body' : [active.tagName.toLowerCase(), active.dataset.testid ?? active.getAttribute('aria-label') ?? active.getAttribute('placeholder') ?? (active.dataset.taskId ? 'a card' : '')].join(' '),
  };
}

/** Runs in the page from its first moment: notes each notice when it comes, and keeps copied text away from the clipboard. */
export function watchPage() {
  if (window.__both) return;
  const both = window.__both = { toasts: [], copied: [], thrown: [] };
  const seen = new WeakSet();
  const look = () => {
    for (const toast of document.querySelectorAll('[data-testid="toast"]')) {
      if (seen.has(toast)) continue;
      const line = (name) => toast.querySelector(`[data-testid="${name}"]`)?.innerText.replace(/\s+/g, ' ').trim() ?? null;
      if (!line('toast-title')) continue;
      seen.add(toast);
      both.toasts.push([line('toast-title'), line('toast-body'), line('toast-action')]);
    }
  };
  new MutationObserver(look).observe(document, { subtree: true, childList: true });
  const keep = async (text) => { both.copied.push(text); };
  const guard = () => {
    if (navigator.clipboard) Object.defineProperty(navigator.clipboard, 'writeText', { value: keep, configurable: true });
  };
  guard();
  addEventListener('error', (event) => both.thrown.push(event.message));
}

/** Runs in the page: what came since the last question. */
export function takeNotes() {
  const { toasts, copied, thrown } = window.__both;
  window.__both.toasts = [];
  window.__both.copied = [];
  window.__both.thrown = [];
  return { toasts, copied, thrown };
}

function rowsOf(file) {
  const database = new DatabaseSync(file, { readOnly: true });
  try {
    const tables = database.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name").all();
    const all = {};
    const found = tables.some(({ name }) => name === 'memory_chunks')
      ? database.prepare('SELECT corpus, doc_id, seq, role, text, content_hash FROM memory_chunks').all().map((row) => Object.values(row)) : [];
    for (const { name } of tables) {
      if (name.startsWith('memory_')) continue;
      const columns = database.prepare(`PRAGMA table_info("${name}")`).all().map((column) => column.name);
      const hasRowId = !database.prepare("SELECT sql FROM sqlite_master WHERE name = ?").get(name).sql.includes('WITHOUT ROWID');
      all[name] = {
        columns,
        rows: database.prepare(`SELECT * FROM "${name}"${hasRowId ? ' ORDER BY rowid' : ''}`).all().map((row) => Object.values(row).map(plain)),
      };
    }
    return { ...all, search: found };
  } finally {
    database.close();
  }
}

const plain = (value) => {
  if (value instanceof Uint8Array) return `${value.length} bytes ${createHash('sha256').update(value).digest('hex').slice(0, 12)}`;
  return typeof value === 'bigint' ? Number(value) : value;
};

/** Names, sizes and contents of what the project holds of the app's. A checkout is listed by its name, and Git's own file. */
function filesOf(root, { skip = () => false } = {}) {
  const found = [];
  const walk = (folder, name) => {
    for (const entry of fs.readdirSync(folder, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))) {
      const at = path.join(folder, entry.name);
      const shown = name ? `${name}/${entry.name}` : entry.name;
      if (skip(shown)) continue;
      if (entry.isDirectory()) {
        found.push(`${shown}/`);
        walk(at, shown);
      } else {
        if (shown.startsWith('logs/')) {
          found.push(shown);
          continue;
        }
        const bytes = fs.readFileSync(at);
        // What a page drew counts by its size and its colors, for two browsers draw it. Its name holds the time.
        if (shown.startsWith('captures/')) {
          const stem = entry.name.replace(/\d{4}-\d\d-\d\dT[\d-]+Z-[0-9a-f]+/, '<stamp>');
          found.push(`${name}/${stem}: ${entry.name.endsWith('.png') ? JSON.stringify(lookOf(bytes)) : `${bytes.length} bytes`}`);
          continue;
        }
        const isText = bytes.length < 200_000 && !bytes.includes(0);
        found.push(`${shown}: ${isText ? bytes.toString('utf8') : `${bytes.length} bytes ${createHash('sha256').update(bytes).digest('hex').slice(0, 12)}`}`);
      }
    }
  };
  if (fs.existsSync(root)) walk(root, '');
  return found;
}

export class Recorder {
  /** `folders` are those of the run: the data, and each project. */
  constructor({ data, projects, home }) {
    this.data = data;
    this.projects = projects;
    this.home = home;
    this.ids = new Map();
    this.starts = [];
  }

  /** The time from which what is written belongs to the next step. */
  begin() {
    this.starts.push(Date.now());
  }

  /** What is on the disk now, as it stands. */
  readDisk() {
    const index = rowsOf(path.join(this.data, 'index.db'));
    const at = index.projects.columns.indexOf('id');
    const stored = { index, projects: {} };
    for (const row of index.projects.rows) {
      const file = path.join(this.data, 'projects', `${row[at]}.db`);
      if (fs.existsSync(file)) stored.projects[row[at]] = rowsOf(file);
    }
    stored.settings = JSON.parse(fs.readFileSync(path.join(this.data, 'config.json'), 'utf8'));
    stored.files = Object.fromEntries(this.projects.map((project) => [path.basename(project), [
      ...filesOf(path.join(project, '.kangentic'), { skip: (name) => /^worktrees\/[^/]+\/./.test(name) }),
      ...['kangentic.json', 'kangentic.local.json'].filter((name) => fs.existsSync(path.join(project, name)))
        .map((name) => `${name}: ${fs.readFileSync(path.join(project, name), 'utf8')}`),
    ]]));
    const git = (project, ...words) => execFileSync('git', ['-C', project, ...words], { encoding: 'utf8', windowsHide: true }).trim().split('\n');
    stored.git = Object.fromEntries(this.projects.map((project) => [path.basename(project), {
      branches: git(project, 'for-each-ref', '--format=%(refname) %(objectname)', 'refs'),
      worktrees: git(project, 'worktree', 'list', '--porcelain'),
      status: git(project, 'status', '--porcelain', '--branch'),
    }]));
    return stored;
  }

  /** The same with ids, times and folders written so that two runs can be compared. */
  comparable(value) {
    const text = JSON.stringify(value);
    const found = [...text.matchAll(ID)].map(([id]) => id);
    // An artifact has a short id of its own.
    const artifacts = [...text.matchAll(/\bid\\*":\\*"([a-z0-9]{12})\\*"/g)].map(([, id]) => id);
    for (const id of [...found, ...artifacts]) if (!this.ids.has(id)) this.ids.set(id, `id${this.ids.size + 1}`);
    const folders = [this.home, this.home.replaceAll('\\', '/')].map((folder) => [folder, folder.toLowerCase()]).flat();
    const known = (words) => {
      let shown = words.replace(/\b\d+ (seconds?|minutes?) ago\b|\b(just now|now|\d+m ago)\b/g, '<ago>').replace(/^v\d+\.\d+\.\d+$/, '<version>');
      for (const folder of folders) shown = shown.replaceAll(folder, '<home>');
      shown = shown.replace(ID, (id) => this.ids.get(id) ?? '<new id>');
      for (const [id, name] of this.ids) shown = id.length === 12 ? shown.replaceAll(id, name) : shown.replaceAll(id.slice(0, 8), `${name}-short`);
      shown = shown.replace(/127\.0\.0\.1:\d+/g, '<address>').replace(/"X-Kangentic-Token\": \"[0-9a-f]+/g, '<key>');
      return shown.replace(TIME, (time) => {
        const written = Date.parse(time);
        const step = this.starts.findLastIndex((start) => start <= written);
        return step < 0 ? 'time of the seed' : `time of step ${step + 1}`;
      });
    };
    const over = (one) => {
      if (typeof one === 'string') return known(one);
      if (Array.isArray(one)) return one.map(over);
      if (one && typeof one === 'object') return Object.fromEntries(Object.entries(one).map(([key, inner]) => [known(key), over(inner)]));
      // A time as a number, as some rows and files have it.
      if (typeof one === 'number' && one > 1.6e12 && one < 2e12) return known(new Date(one).toISOString());
      return one;
    };
    const shown = over(value);
    for (const project of Object.values(shown.disk.projects)) project.search = project.search.filter(([corpus]) => corpus !== 'commit').sort((a, b) => (JSON.stringify(a) < JSON.stringify(b) ? -1 : 1));
    for (const files of Object.values(shown.disk.files)) files.sort();
    // Git lists them by name, and the name of some ends with a part of an id.
    for (const { branches } of Object.values(shown.disk.git)) branches.sort();
    delete shown.disk.settings.lastWhatsNewShownVersion;
    return shown;
  }
}

/** Where two recordings differ, one line each, with its place. */
export function differences(original, port, place = '') {
  if (Object.is(original, port)) return [];
  const isGroup = (value) => value !== null && typeof value === 'object';
  if (!isGroup(original) || !isGroup(port) || Array.isArray(original) !== Array.isArray(port)) {
    return [`${place}: ${JSON.stringify(original)} / ${JSON.stringify(port)}`];
  }
  const found = [];
  if (!Array.isArray(original) && Object.keys(original).join() !== Object.keys(port).join()
    && Object.keys(original).sort().join() === Object.keys(port).sort().join()) {
    found.push(`${place}: the keys stand in another order, ${Object.keys(original)} / ${Object.keys(port)}`);
  }
  for (const key of new Set([...Object.keys(original), ...Object.keys(port)])) {
    found.push(...differences(original[key], port[key], place ? `${place}.${key}` : key));
  }
  return found;
}
