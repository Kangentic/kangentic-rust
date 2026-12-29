// Checks that the pages of docs/ speak of the Rust app: what a page names has to be there.
//
//   node scripts/port-docs.mjs [folder or page]...     without one, all pages
//   node scripts/port-docs.mjs --count [folder]...     only how many findings each page has
//
// `node scripts/port-check.mjs` runs it on every branch, because a branch that renames a file or a setting has to mend the page
// that names it. The tests of the original that read the pages know only `src/`. This has what they check, for `crates/`:
//
//   paths      a file or folder a page names is there, and is not one of the Electron app
//   names      a function, constant or type a page names is not one that only the Electron app has, nor its Rust spelling when no crate has it
//   commands   `npm run`, `node scripts/`, and the commands and flags of the app
//   settings   each key of the settings and of the board file is on its page, and a key a page names is a key
//   tabs       `Settings > X` names a tab
//   messages   each message between a window and the core is on a page of architecture/ipc/, and a message a page names is one
//   tools      each MCP tool has its heading, and the two lists of what locks the pane are right
//   variables  each template variable is on the two pages that list them
//   tables     each table and column of the databases is on a page of database/, and a column of a page is in its table
//   code       a page of docs/ that a Rust file names is there, and links to the website are written in one file
//
// Links between pages, headings and `sources:` are checked by tests/unit/okf-docs-conformance.test.ts.
//
// A page may name files and names of the Electron app where it speaks of 0.74.0, in a paragraph with that number in it. What is
// nowhere is refused there too.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { isEntrypoint } from './lib/is-entrypoint.mjs';
import { runsInPortCheck } from './port-check-scope.mjs';
import { PROJECT_ROOT, headingsOf, listDocsMarkdown, parseFrontmatter, sourcePathOf, stripFrontmatter } from './docs-bundle.mjs';

/** Pages nobody keeps true, each with its reason. */
export const LEFT_ALONE = {
  'docs/audits/': 'history: what an audit found on its day',
  'docs/research/': 'history: what was compared before a decision',
  'docs/telemetry/': 'the task error-reports writes it',
  'docs/log.md': 'history of the pages',
};

/** Parts of a page that are not about the Rust app, by the page and its headings, each with its reason. */
export const LEFT_SECTIONS = {
  'docs/contributing/developer-guide.md': { 'The tests of the original': 'it is about the tests of 0.74.0, which are frozen with it' },
};

/** Files of the Electron folders a page may name, each with its reason. */
const ELECTRON_FILES = {
  'src/locales/': 'the texts of 0.74.0, which the copy the app is built from is compared with',
  'src/main/agent/adapters/opencode/plugin/': 'OpenCode loads these plugins as JavaScript, so the Rust app ships them as they are',
  'demo/README.md': 'the web demo has a page of its own',
  'tests/unit/cursor-rules.test.ts': 'it tests a script that has nothing to do with the app',
};

/** `sources:` entries that tests/unit/docs-bundle.test.ts holds in their place. */
const HELD_SOURCES = {
  'docs/integrations/agents/claude-code.md': 'src/main/agent/adapters/claude/claude-adapter.ts',
  'docs/settings/app-config.md': 'src/shared/types.ts',
  'docs/architecture/embedded-browser/browser-pane.md': 'src/shared/browser/external-url.ts',
  'docs/architecture/sessions/terminal-ownership.md': 'src/shared/browser/external-url.ts',
};

/** Names, files and commands of others that look like ours, each with its reason. */
export const NOT_OURS = {
  'scripts/list-changes.js': 'a script of the reader, in an example',
  'scripts/archive.sh': 'a script of the reader, in an example',
  'npm run stop': 'a command of the reader, in an example',
  'reply.ts': 'a file an agent edits, in an example',
  'hook_names.rs': 'of Codex',
  'exec_events.rs': 'of Codex',
  'wire-manifest.d.ts': 'of Kimi Code',
  'session-event.ts': 'of OpenCode',
  'token-usage.ts': 'of OpenCode',
  'instance-store.ts': 'of OpenCode',
  'tool-names.ts': 'of Qwen Code',
  'useAttentionNotifications.ts': 'of Qwen Code',
  'edit.ts': 'of Qwen Code',
  'write-file.ts': 'of Qwen Code',
  'pasted-image-paths.ts': 'of Qwen Code',
  'localNotifier.ts': 'of the phone app',
  list_agents: 'a tool of Codex',
  parent_session_id: 'a column of Goose',
};
/** Paths in the source of other programs. Our own `packages/` has two folders. */
const OTHER_PROJECTS = /^(crates\/(goose|oi-kit)[\w-]*|packages\/(?!launcher\b|protocol\b)[\w-]+)\//;
/** Words after `Settings >` that are the settings of something else. */
const OTHER_SETTINGS = { Environments: 'of a GitHub repository', 'Member privileges': 'of a GitHub organization', Account: 'of a board service', Apps: 'of Windows', 'Devices screen': 'of the phone app' };
/** Tools that were thought of and never made. */
const NEVER_MADE = { kangentic_sign_in: 'a page says why there is none', kangentic_search_everything: 'a page says why there is none' };

// `tests/app/` drives the Rust app.
const ELECTRON_FOLDER = /^(src|tests(?!\/app\/)|packages|demo|config)\//;
const SPEAKS_OF_THE_ORIGINAL = /0\.74\.0/;

/** A page with empty lines in place of the sections of LEFT_SECTIONS, so the numbers of the other lines stay. */
export function withoutLeftSections(page, text) {
  const left = LEFT_SECTIONS[page];
  if (!left) return text;
  const lines = text.split('\n');
  const headings = headingsOf(text);
  headings.forEach((heading, index) => {
    if (!left[heading.text]) return;
    const next = headings.slice(index + 1).find((one) => one.level <= heading.level);
    for (let line = heading.line; line < (next ? next.line - 1 : lines.length); line += 1) lines[line] = '';
  });
  return lines.join('\n');
}

/** The lines of a page with what is around them: `{ line, text, fenced, original }`. */
export function linesOf(text) {
  const all = text.split(/\r?\n/);
  const start = text.length === stripFrontmatter(text).length ? 0 : all.indexOf('---', 1) + 1;
  const lines = [];
  let fenced = false;
  let paragraph = [];
  const close = () => {
    const original = paragraph.some(({ text: line }) => SPEAKS_OF_THE_ORIGINAL.test(line));
    for (const line of paragraph) line.original = original;
    paragraph = [];
  };
  for (let index = start; index < all.length; index += 1) {
    if (/^\s*(```|~~~)/.test(all[index])) {
      fenced = !fenced;
      continue;
    }
    // A row of a table and an item of a list each speak for themselves.
    if (all[index].trim() === '' || /^\s*(\||[-*] |\d+\. |#)/.test(all[index])) close();
    const line = { line: index + 1, text: all[index], fenced, original: false };
    lines.push(line);
    paragraph.push(line);
  }
  close();
  return lines;
}

/** The code in a line: all of it inside a fence, and what stands in backticks outside one. */
function codeOf({ text, fenced }) {
  return fenced ? [text] : [...text.matchAll(/(`+)(.+?)\1/g)].map((match) => match[2].trim());
}

const PATH = /(?<![\w./@:~-])((?:src|crates|scripts|tests|packages|build|config|demo|docs|port(?=\/(?:tasks|results|trials|inventory|experiments|index))|\.github|\.claude\/(?:rules|agents|skills))\/[\w.@/*{},<>$-]*)/g;

/** `a/{b,c}.rs` as two paths. */
function spread(written) {
  const match = /^(.*?)\{([^{}]*,[^{}]*)\}(.*)$/.exec(written);
  return match ? match[2].split(',').flatMap((part) => spread(match[1] + part.trim() + match[3])) : [written];
}

/** What is wrong with a path a page names, or undefined. `original` allows files of the Electron app. */
function wrongPath(written, repo, original = false) {
  if (NOT_OURS[written] || OTHER_PROJECTS.test(written)) return undefined;
  for (const one of spread(written.replace(/[.,]+$/, ''))) {
    const open = one.search(/[*<{$[]|\.\.\./);
    const known = (open === -1 ? one : one.slice(0, one.lastIndexOf('/', open) + 1)).replace(/\/$/, '');
    // A path like `src/app.ts` is of somebody's own project.
    if (/^(src|tests|build|config|docs)\//.test(`${known}/`) && !repo.folders.has(known.split('/').slice(0, 2).join('/')) && !repo.files.has(known)) continue;
    if (!repo.files.has(known) && !repo.folders.has(known)) return `${one} is not there`;
    if (!original && ELECTRON_FOLDER.test(`${known}/`) && !Object.keys(ELECTRON_FILES).some((allowed) => `${known}/`.startsWith(allowed)) && !runsInPortCheck(known)) return `${one} is of the Electron app`;
  }
  return undefined;
}

export function paths(pages, repo) {
  const found = [];
  for (const page of pages) {
    for (const entry of parseFrontmatter(page.text)?.sources ?? []) {
      const source = sourcePathOf(entry);
      const wrong = HELD_SOURCES[page.path] === source ? undefined : wrongPath(source, repo);
      if (wrong) found.push(`${page.path}: sources: ${wrong}`);
    }
    for (const line of linesOf(page.text)) {
      const targets = [...line.text.matchAll(/\]\((?:\.\.\/)+([^)\s#]+)/g)].map((match) => match[1]).filter((target) => /^(src|crates|scripts|tests|packages|port)\//.test(target));
      const written = [...line.text.matchAll(PATH)].map((match) => match[1]).filter((one) => one.length > 0);
      for (const one of new Set([...written, ...targets])) {
        const wrong = wrongPath(one, repo, line.original);
        if (wrong) found.push(`${page.path}:${line.line}: ${wrong}`);
      }
      if (line.fenced) continue;
      for (const code of codeOf(line)) {
        const name = /^([\w-][\w.-]*\.(?:rs|tsx?|mjs|cjs|sql))(?::\d+)?$/.exec(code)?.[1];
        if (!name || NOT_OURS[name]) continue;
        const places = repo.names.get(name);
        if (!places) found.push(`${page.path}:${line.line}: no file is called ${name}`);
        else if (!line.original && places.every((place) => ELECTRON_FOLDER.test(place) && !runsInPortCheck(place))) found.push(`${page.path}:${line.line}: ${name} is of the Electron app`);
      }
    }
  }
  return found;
}

const snake = (name) => name.replace(/[A-Z]+(?![a-z])|[A-Z]/g, (letters, at) => (at > 0 ? '_' : '') + letters.toLowerCase());
const camel = (name) => name.replace(/_([a-z0-9])/g, (_, letter) => letter.toUpperCase());

/** The name in a piece of code that stands for something in ours, or undefined: `a.b()` is `b`, `A_B` and `AbCd` are themselves. */
export function nameIn(code) {
  const call = /^(?:[\w<>]+(?:\.|::))*([A-Za-z_]\w*)\((?:[^()]*)\)$/.exec(code);
  if (call) return call[1];
  return /^(?:[A-Za-z]\w*(?:\.|::))*([A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+|[A-Z][a-z0-9]+(?:[A-Z][a-z0-9]*)+|[a-z][a-z0-9]*(?:[A-Z][a-z0-9]*)+|[a-z]+(?:_[a-z0-9]+)+)$/.exec(code)?.[1];
}

export function names(pages, repo) {
  const found = [];
  for (const page of pages) {
    for (const line of linesOf(page.text)) {
      if (line.fenced) continue;
      for (const code of codeOf(line)) {
        const name = nameIn(code);
        if (!name || NOT_OURS[name] || repo.words.has(name) || repo.words.has(snake(name))) continue;
        if (repo.electronNames.has(name)) {
          if (!line.original) found.push(`${page.path}:${line.line}: ${name} is a name of the Electron app, and nothing in crates/ has it`);
        } else if (repo.electronNames.has(camel(name))) found.push(`${page.path}:${line.line}: ${name} is ${camel(name)} of the Electron app in Rust spelling, and nothing in crates/ is called so`);
      }
    }
  }
  return found;
}

export function commands(pages, repo) {
  const found = [];
  for (const page of pages) {
    for (const line of linesOf(page.text)) {
      const say = (what) => found.push(`${page.path}:${line.line}: ${what}`);
      for (const code of codeOf(line)) {
        for (const [, script] of code.matchAll(/\bnpm run ([\w:-]+)/g)) if (!repo.npmScripts.has(script) && !NOT_OURS[`npm run ${script}`]) say(`npm run ${script} is not in package.json`);
        for (const [, script] of code.matchAll(/\bnode (scripts\/[\w./-]+)/g)) if (!repo.files.has(script) && !NOT_OURS[script]) say(`node ${script}: there is no such script`);
        const call = /\bcargo run\b.*?-p kangentic-app\b(?:(?! -- ).)*(?: -- (.*))?$/.exec(code)?.[1];
        const [first, ...rest] = (call ?? '').replace(/\s#.*$/, '').split(/\s+/).filter(Boolean);
        if (first && !first.startsWith('-') && !first.startsWith('<') && !repo.appCommands.has(first)) say(`the app has no command ${first}`);
        for (const flag of [first ?? '', ...rest]) if (flag.startsWith('--') && !repo.appFlags.has(flag.split('=')[0])) say(`the app has no flag ${flag}`);
      }
    }
  }
  return found;
}

const APP_CONFIG = 'docs/settings/app-config.md';
const BOARD_CONFIG = 'docs/settings/board-config.md';

/** Whether `key` is one of the settings, or lies in one whose keys are the user's own names. */
function isSetting(key, settings) {
  if (settings.keys.has(key)) return true;
  const parts = key.split('.');
  while (parts.length > 1) {
    parts.pop();
    if (settings.open.has(parts.join('.'))) return true;
  }
  return false;
}

export function settings(pages, repo) {
  const found = [];
  const page = (name) => pages.find((one) => one.path === name);
  const appConfig = page(APP_CONFIG);
  if (appConfig) {
    const rows = new Set([...appConfig.text.matchAll(/^\| `([\w.<>]+)`/gm)].map((match) => match[1]));
    const above = (key) => key.split('.').map((_, index, parts) => parts.slice(0, index + 1).join('.'));
    const headings = new Set(headingsOf(appConfig.text).map((heading) => heading.text));
    const sections = new Set([...rows].flatMap((row) => above(row).slice(0, -1)));
    // An object whose row says what is in it needs no row for each part, unless it has some.
    const isSaid = (key) => rows.has(key) || sections.has(key) || headings.has(key)
      || above(key).slice(0, -1).some((part) => (rows.has(part) || headings.has(part)) && !sections.has(part));
    for (const key of repo.settings.keys) if (!isSaid(key)) found.push(`${APP_CONFIG}: ${key} is missing`);
  }
  const boardConfig = page(BOARD_CONFIG);
  if (boardConfig) for (const key of repo.boardKeys) if (!new RegExp(`\\b${key}\\b`).test(boardConfig.text)) found.push(`${BOARD_CONFIG}: ${key} is missing`);
  const sections = [...repo.settings.keys].filter((key) => [...repo.settings.keys].some((other) => other.startsWith(`${key}.`)));
  const inSection = new RegExp(`^(${sections.filter((key) => !key.includes('.')).join('|')})\\.[a-z]\\w*(\\.\\w+)*$`);
  for (const one of pages) {
    for (const line of linesOf(one.text)) {
      if (line.fenced || line.original) continue;
      for (const code of codeOf(line)) {
        if (!inSection.test(code) || isSetting(code, repo.settings) || repo.settingRows.has(code)) continue;
        // `agent.spawn` can be a call as well as a setting. It is one when the code has the name.
        const last = code.split('.').at(-1);
        const row = one.path === APP_CONFIG && line.text.startsWith(`| \`${code}\``);
        if (row || !(repo.words.has(last) || repo.words.has(snake(last)))) found.push(`${one.path}:${line.line}: there is no setting ${code}`);
      }
    }
  }
  return found;
}

export function tabs(pages, repo) {
  const found = [];
  for (const page of pages) {
    for (const line of linesOf(page.text)) {
      if (line.fenced || line.original) continue;
      for (const [, written] of line.text.matchAll(/\bSettings (?:>|->) \**([A-Z][\w& ]*)/g)) {
        // The name can go on in the next line.
        const wraps = line.text.endsWith(written);
        const isOther = Object.keys(OTHER_SETTINGS).some((name) => written.startsWith(name));
        if (!isOther && ![...repo.tabs].some((tab) => written === tab || written.startsWith(`${tab} `) || (wraps && tab.startsWith(`${written.trim()} `)))) found.push(`${page.path}:${line.line}: the settings have no tab "${written.trim()}"`);
      }
    }
  }
  return found;
}

const IPC_PAGES = 'docs/architecture/ipc/';

export function messages(pages, repo) {
  const found = [];
  const areas = new Set([...repo.messages].map((message) => message.split(':')[0]));
  const ipc = pages.filter((page) => page.path.startsWith(IPC_PAGES));
  if (ipc.length > 0) {
    const text = ipc.map((page) => page.text).join('\n');
    for (const message of repo.messages) if (!text.includes(`\`${message}\``)) found.push(`${IPC_PAGES}: ${message} is on no page`);
  }
  for (const page of pages) {
    for (const line of linesOf(page.text)) {
      if (line.original) continue;
      for (const code of codeOf(line)) {
        const message = /^([a-zA-Z]+):[a-z][A-Za-z]*(?::[A-Za-z]+)*$/.exec(code);
        if (message && areas.has(message[1]) && !repo.messages.has(code) && !repo.labels.has(code)) found.push(`${page.path}:${line.line}: there is no message ${code}`);
      }
    }
  }
  return found;
}

const MCP_PAGES = 'docs/integrations/mcp-server/';
const PANE_PAGE = `${MCP_PAGES}browser-panes.md`;

export function tools(pages, repo) {
  const found = [];
  const reference = pages.filter((page) => page.path.startsWith(MCP_PAGES) && !page.path.endsWith('/index.md'));
  const headings = new Set(reference.flatMap((page) => headingsOf(page.text).map((heading) => heading.text.replaceAll('`', '').trim())));
  if (reference.length > 0) for (const tool of repo.tools) if (!headings.has(tool)) found.push(`${MCP_PAGES}: ${tool} has no heading`);
  for (const page of pages) {
    for (const line of linesOf(page.text)) {
      if (line.original) continue;
      for (const [tool] of line.text.matchAll(/\bkangentic_[a-z]+(?:_[a-z]+)+\b(?![*_<{])/g)) {
        if (!repo.tools.has(tool) && !repo.devTools.has(tool) && !NEVER_MADE[tool]) found.push(`${page.path}:${line.line}: there is no tool ${tool}`);
      }
    }
  }
  const panes = pages.find((page) => page.path === PANE_PAGE);
  if (panes) {
    for (const [start, listed] of [['- **Lock the pane.**', repo.locks], ['- **Leave the pane to the user.**', repo.leaves]]) {
      const at = panes.text.indexOf(start);
      const item = at === -1 ? '' : panes.text.slice(at).split(/\n(?=- |\n)/)[0];
      const written = new Set([...item.matchAll(/`(?:kangentic_browser)?_?([a-z_]+)`/g)].map((match) => `kangentic_browser_${match[1].replace(/^_/, '')}`));
      for (const tool of listed) if (!written.has(tool)) found.push(`${PANE_PAGE}: "${start}" lacks ${tool}`);
      for (const tool of written) if (repo.tools.has(tool) && !listed.has(tool)) found.push(`${PANE_PAGE}: "${start}" names ${tool}, which does the other`);
    }
  }
  return found;
}

const VARIABLE_PAGES = ['docs/architecture/automations/transition-engine.md', 'docs/architecture/system-overview.md'];

export function variables(pages, repo) {
  return pages.filter((page) => VARIABLE_PAGES.includes(page.path)).flatMap((page) => [...repo.variables]
    .filter((variable) => !page.text.includes(`{{${variable}}}`)).map((variable) => `${page.path}: {{${variable}}} is missing`));
}

const DATABASE_PAGES = 'docs/database/';

export function tables(pages, repo) {
  const database = pages.filter((page) => page.path.startsWith(DATABASE_PAGES));
  if (database.length === 0) return [];
  const found = [];
  const written = new Map();
  for (const page of database) {
    const lines = page.text.split(/\r?\n/);
    const headings = headingsOf(page.text);
    headings.forEach((heading, index) => {
      const table = /^`?(\w+)`? (?:table\b|\(FTS5\))/.exec(heading.text)?.[1];
      const both = / tables$/.test(heading.text) ? heading.text.match(/\w+/g).filter((name) => repo.tables.has(name)) : [];
      const body = lines.slice(heading.line, headings[index + 1]?.line ? headings[index + 1].line - 1 : undefined);
      for (const name of table ? [table] : both) written.set(name, { page: page.path, line: heading.line, body, both });
    });
  }
  for (const [table, columns] of repo.tables) {
    const place = written.get(table);
    if (!place) {
      if (!database.some((page) => page.text.includes(`\`${table}\``))) found.push(`${DATABASE_PAGES}: the table ${table} is on no page`);
      continue;
    }
    const text = place.body.join('\n');
    for (const column of columns) if (!new RegExp(`\\b${column}\\b`).test(text)) found.push(`${place.page}:${place.line}: ${table}.${column} is missing`);
  }
  for (const [table, { page, line, body, both }] of written) {
    const columns = both.length > 0 ? new Set(both.flatMap((name) => [...repo.tables.get(name)])) : repo.tables.get(table);
    if (!columns) {
      if (!/retired|legacy|vec0/i.test(body.join(' '))) found.push(`${page}:${line}: there is no table ${table}`);
      continue;
    }
    const start = body.findIndex((row) => /^\| Column \|/.test(row));
    for (let index = start + 2; start !== -1 && body[index]?.startsWith('|'); index += 1) {
      const column = body[index].split('|')[1].replaceAll('`', '').trim();
      if (!columns.has(column)) found.push(`${page}:${line + index + 1}: ${table} has no column ${column}`);
    }
  }
  return found;
}

const WEBSITE = /https?:\/\/(?:www\.)?kangentic\.com/;
/** Rust files that write an address of the website themselves, each with its reason. */
const OWN_ADDRESS = {
  'crates/shared/types/src/docs_links.rs': 'the one file with the links',
  'crates/devtools/main/src/seed/git_changes.rs': 'made-up text of a preview',
  'crates/main/boards/adapters/bitbucket/src/accounts.rs': 'a sign-in address, not a page',
  'crates/main/boards/adapters/jira/src/accounts.rs': 'a sign-in address, not a page',
  'crates/main/boards/adapters/jira/src/oauth.rs': 'a sign-in address, not a page',
  'crates/renderer/components/settings/tabs/src/mobile_devices_tab.rs': 'written out by its task, and its test holds it to the same addresses',
};

/** What the Rust files say of the pages. `rust` is a list of `{ path, text }`. */
export function code(rust, repo) {
  const found = [];
  for (const file of rust) {
    const isTest = /(^|\/)(tests?|examples|testing)(\/|\.rs$)|_tests?\.rs$/.test(file.path);
    if (isTest) continue;
    file.text.split(/\r?\n/).forEach((line, index) => {
      for (const [page] of line.matchAll(/(?<![\w/])docs\/[\w./-]+\.md\b/g)) {
        if (!repo.files.has(page) && /^docs\/(architecture|audits|contributing|database|integrations|platforms|releases|research|settings|telemetry|user-guide)\//.test(page)) found.push(`${file.path}:${index + 1}: ${page} is not there`);
      }
      if (WEBSITE.test(line) && !OWN_ADDRESS[file.path]) found.push(`${file.path}:${index + 1}: take the address from docs_links.rs`);
    });
  }
  return found;
}

/** The fields of each struct in a Rust file: `Name -> [{ key, type }]`, with the names JSON has. */
export function structsOf(text) {
  const structs = new Map();
  for (const match of text.matchAll(/((?:^[ \t]*#\[[^\n]*\]\n|^[ \t]*\/\/\/[^\n]*\n)*)^pub struct (\w+) \{\n([\s\S]*?)^\}/gm)) {
    const [, head, name, body] = match;
    const camel = /rename_all = "camelCase"/.test(head);
    const fields = [];
    let above = '';
    for (const line of body.split('\n')) {
      const field = /^ {4}pub (?:\w#)?(\w+): (.+),$/.exec(line);
      if (!field) {
        above += line;
        continue;
      }
      const renamed = /\brename = "([^"]+)"/.exec(above)?.[1];
      if (!/serde\((?:skip|flatten)\)/.test(above)) fields.push({ key: renamed ?? (camel ? field[1].replace(/_(\w)/g, (_, letter) => letter.toUpperCase()) : field[1]), type: field[2] });
      above = '';
    }
    structs.set(name, fields);
  }
  return structs;
}

/** Every key below a struct as a path, and those whose own keys are the user's names. */
export function keysBelow(root, structs) {
  const keys = new Set();
  const open = new Set();
  const walk = (name, before) => {
    for (const { key, type } of structs.get(name) ?? []) {
      const here = before ? `${before}.${key}` : key;
      keys.add(here);
      const inner = type.replace(/^(?:(?:Option|OrUnknown|OrValue)<)+/, '').replace(/>+$/, '');
      if (/^(IndexMap|Map|Vec)\b/.test(inner)) open.add(here);
      else if (structs.has(inner)) walk(inner, here);
    }
  };
  walk(root, '');
  return { keys, open };
}

/** The tables of a schema with their columns. */
export function tablesOf(sql) {
  const found = new Map();
  for (const match of sql.matchAll(/^CREATE (?:VIRTUAL )?TABLE "?(\w+)"?\s*(?:USING \w+)?\s*\(/gm)) {
    let depth = 1;
    let at = match.index + match[0].length;
    let part = '';
    const parts = [];
    for (; at < sql.length && depth > 0; at += 1) {
      const letter = sql[at];
      if (letter === '-' && sql[at + 1] === '-') {
        at = sql.indexOf('\n', at);
        continue;
      }
      if (letter === '(') depth += 1;
      if (letter === ')') depth -= 1;
      if ((letter === ',' && depth === 1) || depth === 0) {
        parts.push(part.trim());
        part = '';
      } else part += letter;
    }
    found.set(match[1], new Set(parts.map((one) => /^"?(\w+)"?/.exec(one)?.[1]).filter((name) => name && !/^(PRIMARY|FOREIGN|UNIQUE|CHECK|CONSTRAINT|tokenize|content|content_rowid)$/i.test(name))));
  }
  return found;
}

/** The browser tools whose description ends on `note`. */
function toolsWith(note, definitions) {
  const found = new Set();
  let tool;
  for (const line of definitions.split('\n')) {
    tool = /"(kangentic_browser_\w+)"/.exec(line)?.[1] ?? tool;
    if (line.includes(`{${note}}`) && tool) found.add(tool);
  }
  return found;
}

/** Everything the rules compare the pages with. */
function readRepo(root) {
  const read = (file) => fs.readFileSync(path.join(root, file), 'utf8');
  const listed = execFileSync('git', ['-C', root, 'ls-files', '--cached', '--others', '--exclude-standard', '-z'], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }).split('\0').filter(Boolean);
  const files = new Set(listed.filter((file) => fs.existsSync(path.join(root, file))));
  const folders = new Set();
  const namesOfFiles = new Map();
  for (const file of files) {
    for (let folder = path.posix.dirname(file); folder !== '.' && !folders.has(folder); folder = path.posix.dirname(folder)) folders.add(folder);
    const name = path.posix.basename(file);
    namesOfFiles.set(name, [...(namesOfFiles.get(name) ?? []), file]);
  }
  const rust = [...files].filter((file) => file.startsWith('crates/') && file.endsWith('.rs')).map((file) => ({ path: file, text: read(file) }));
  const words = new Set();
  const scripts = [...files].filter((file) => /^(scripts\/.*\.(mjs|js|ts)|crates\/.*\.(sql|toml|css|js|html|ps1|sh)|Cargo\.toml|package\.json|electron-builder\.yml)$/.test(file) && !/\/fixtures\//.test(file) && file !== 'scripts/port-docs.mjs');
  for (const text of [...rust.map((file) => file.text), ...scripts.map(read)]) for (const [word] of text.matchAll(/[A-Za-z_]\w+/g)) words.add(word);

  const electronNames = new Set();
  for (const file of files) {
    if (!/^(src|packages\/protocol\/src)\/.*\.tsx?$/.test(file)) continue;
    const text = read(file);
    for (const match of text.matchAll(/\b(?:function\*?|const|let|class|interface|type|enum) (\w+)|^\s+(?:(?:private|public|protected|async|static|readonly|override) )*(\w+)\??\s*[(<:=]/gm)) electronNames.add(match[1] ?? match[2]);
  }

  const types = rust.filter((file) => file.path.startsWith('crates/shared/types/src/')).map((file) => file.text).join('\n');
  const structs = structsOf(types);
  const command = read('crates/app/src/command.rs').split('#[cfg(test)]')[0] + rust.filter((file) => file.path.startsWith('crates/app/src/preview')).map((file) => file.text).join('\n');
  const ipc = read('crates/shared/types/src/ipc.rs').split('#[cfg(test)]')[0];
  const manifest = read('crates/renderer/components/settings/panel/src/settings/mcp_tool_manifest.rs');
  const browserTools = read('crates/main/agent/mcp-http/src/browser_tools/definitions.rs');
  const settingsFolder = 'crates/renderer/components/settings/panel/src/settings/';
  return {
    rust,
    repo: {
      files,
      folders,
      names: namesOfFiles,
      words,
      electronNames,
      labels: new Set(rust.flatMap((file) => [...file.text.matchAll(/"([a-zA-Z]+(?::[a-zA-Z]+)+)"/g)].map((match) => match[1]))),
      npmScripts: new Set(Object.keys(JSON.parse(read('package.json')).scripts)),
      appCommands: new Set([...command.matchAll(/"([a-z]+(?:-[a-z]+)*)"/g)].map((match) => match[1])),
      appFlags: new Set([...command.matchAll(/"(--[a-z-]+)=?"/g)].map((match) => match[1])),
      settings: keysBelow('AppConfig', structs),
      boardKeys: new Set(['BoardConfig', 'BoardColumnConfig', 'BoardColumnAutomations', 'BoardAutomationConfig'].flatMap((name) => structs.get(name).map(({ key }) => key))),
      settingRows: new Set([...read(`${settingsFolder}settings_registry.rs`).matchAll(/"([a-zA-Z]+(?:\.[a-zA-Z]+)+)"/g)].map((match) => match[1])),
      tabs: new Set([...read(`${settingsFolder}settings_tabs.rs`).matchAll(/^ {4}\w+ "\w+" "([^"]+)" (?:Project|System)/gm)].map((match) => match[1])),
      messages: new Set([...ipc.matchAll(/= "([a-zA-Z]+:[\w:-]+)";/g)].map((match) => match[1])),
      tools: new Set([...manifest.matchAll(/^ {4}\w+ "(kangentic_\w+)"/gm)].map((match) => match[1])),
      devTools: new Set(rust.filter((file) => file.path.startsWith('crates/devtools/')).flatMap((file) => [...file.text.matchAll(/kangentic_devtools_\w+/g)].map((match) => match[0]))),
      locks: toolsWith('PANE_LOCK_NOTE', browserTools),
      leaves: toolsWith('PANE_FREE_NOTE', browserTools),
      variables: new Set([...read('crates/shared/domain/src/templates/vars.rs').split('text_enum! {')[1].split('}')[0].matchAll(/= "(\w+)"/g)].map((match) => match[1])),
      tables: new Map(['global', 'project'].flatMap((name) => [...tablesOf(read(`crates/main/db/database/src/schema/${name}.sql`))])),
    },
  };
}

/** The lists the rules need. One that came out empty would let everything through. */
export function emptyLists(repo) {
  return ['files', 'words', 'electronNames', 'labels', 'npmScripts', 'appCommands', 'appFlags', 'boardKeys', 'settingRows', 'tabs', 'messages', 'tools', 'devTools', 'locks', 'leaves', 'variables', 'tables']
    .filter((name) => repo[name].size === 0).concat(repo.settings.keys.size === 0 ? ['settings'] : []);
}

export const RULES = { paths, names, commands, settings, tabs, messages, tools, variables, tables };

function main(argv) {
  const count = argv.includes('--count');
  const only = argv.filter((argument) => !argument.startsWith('--')).map((argument) => argument.replaceAll('\\', '/').replace(/\/$/, ''));
  const { repo, rust } = readRepo(PROJECT_ROOT);
  const empty = emptyLists(repo);
  if (empty.length > 0) {
    console.error(`Nothing was read for: ${empty.join(', ')}. The code has another form now. Mend readRepo in scripts/port-docs.mjs.`);
    return 1;
  }
  const pages = listDocsMarkdown().filter((page) => !Object.keys(LEFT_ALONE).some((left) => page.startsWith(left)))
    .map((page) => ({ path: page, text: withoutLeftSections(page, fs.readFileSync(path.join(PROJECT_ROOT, page), 'utf8')) }));
  const found = Object.entries(RULES).flatMap(([rule, check]) => check(pages, repo).map((text) => ({ rule, text })));
  found.push(...code(rust, repo).map((text) => ({ rule: 'code', text })));
  const shown = found.filter(({ text }) => only.length === 0 || only.some((place) => text === place || text.startsWith(`${place}/`) || text.startsWith(`${place}:`)));
  if (count) {
    const byPage = new Map();
    for (const { text } of shown) byPage.set(text.split(':')[0], (byPage.get(text.split(':')[0]) ?? 0) + 1);
    for (const [page, number] of [...byPage].sort((left, right) => right[1] - left[1])) console.log(`${String(number).padStart(5)}  ${page}`);
  } else for (const { rule, text } of shown) console.log(`${rule}: ${text}`);
  const perRule = Object.entries(Object.groupBy(shown, ({ rule }) => rule)).map(([rule, list]) => `${rule} ${list.length}`).join(', ');
  console.log(shown.length === 0 ? `${pages.length} pages: all they name is there` : `\n${shown.length} findings: ${perRule}`);
  return shown.length === 0 ? 0 : 1;
}

if (isEntrypoint(import.meta.url)) process.exitCode = main(process.argv.slice(2));
