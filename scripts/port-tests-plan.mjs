// Holds the plan of the tests of the Rust app together: tests/app/tests-plan.json has one row for each behavior,
// tests/app/tests-plan-old-tests.json one note for each test file of 0.74.0.
//
//   node scripts/port-tests-plan.mjs check [base]      fail on a gap, on a row that lacks a field, on two that say the same, and on
//                                                      a row without a test. A row that is not in base (main) yet cannot wait
//   node scripts/port-tests-plan.mjs counts            rows for each part and level, and what the old tests added
//   node scripts/port-tests-plan.mjs find <words>      the rows that hold all of the words, one line each
//   node scripts/port-tests-plan.mjs lists [kind]      the names in the code that need a row, and the ones that have none
//   node scripts/port-tests-plan.mjs titles <folder>   the titles of the old tests, in files small enough to read whole
//   node scripts/port-tests-plan.mjs merge <file>...   put in rows and notes of these files, one JSON object for each line
//   node scripts/port-tests-plan.mjs open <folder>     the rows without a test, by crate, with tests that may prove them
//   node scripts/port-tests-plan.mjs mend              give each test that moved to another file its new place
//   node scripts/port-tests-plan.mjs waits             mark each row that lacks a test, and take the mark from the others
//
// A row:
//   id         words that stay the same, because other cards name them
//   part       one of PARTS
//   behavior   what the app does, in one sentence
//   loses      what a user loses when it breaks
//   failures   [{ kind, how }]: how it can fail, each under one of the questions in FAILURES
//   level      the lowest of LEVELS that shows it
//   system     windows, macos or linux, only when one system alone shows it
//   harm       one of HARMS, only when a failure does harm. rank 1 to 50 for the worst
//   originals  files of 0.74.0 it comes from. What only the Rust app does, or does in another way on
//              purpose, says "rust-app", and its behavior says what that is
//   covers     names from the lists in the code, such as "tool:kangentic_move_task"
//   found      one of FOUND: what told us of it
//   tests      the tests that prove it: crates/<place>/<file>.rs#<name>, tests/app/<file>.spec.ts#<title>,
//              crates/libraries/<part>/tests/page/<file>.spec.ts#<title> for the page of one of our own parts, or
//              <file>#<sentence> for what a program that checks the real window or browser says
//   open       [{ kind, why }]: failures none of its tests shows, and what is missing. Never on a row that does harm
//   untested   why no test can show it at all. Never on a row that does harm
//
// A note: file, verdict (one of VERDICTS), rows, reason. A test of a screen or of the whole app also has
// screen (one of SCREEN_VERDICTS) and why.
//
// Everything of 0.74.0 is read from its commit, so the plan still holds when files move or go.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import ts from 'typescript';
import { readCrates } from './port-safety.mjs';
import { candidates, HELD_LEVELS, LATER, markedLater, mended, problemsOfTests, testsOf } from './port-tests-rows.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const ORIGINAL = 'ce556826c';
const ROWS_FILE = 'tests/app/tests-plan.json';
const NOTES_FILE = 'tests/app/tests-plan-old-tests.json';

export const PARTS = ['board', 'task-window', 'changes', 'conversation', 'terminal', 'command-terminal', 'monitor', 'columns', 'automations',
  'prompts', 'backlog', 'imports', 'projects', 'settings', 'accounts', 'agents', 'agent-start', 'sessions', 'activity', 'worktrees', 'git',
  'pull-requests', 'processes', 'held-messages', 'workflows', 'search', 'knowledge-graph', 'usage', 'browser', 'artifacts', 'dictation',
  'notifications', 'tools', 'phone', 'hosts', 'data', 'start-and-end', 'updates', 'first-steps', 'languages', 'controls', 'windows',
  'errors', 'developer-tools'];
export const LEVELS = ['logic', 'crate', 'markup', 'screen', 'container', 'whole-program'];
export const FAILURES = ['nothing-there', 'too-much', 'wrong-form', 'slow', 'gone-in-the-middle', 'twice-at-once', 'no-right', 'another-system'];
export const HARMS = ['ends-processes', 'removes-files', 'moves-running-task', 'writes-data', 'sends-text', 'secrets', 'reachable'];
export const FOUND = ['check', 'code-list', 'rule', 'old-test', 'fix', 'port'];
export const VERDICTS = ['covered', 'new-row', 'not-needed'];
export const SCREEN_VERDICTS = ['proves-it', 'lower-level', 'write-again'];
/** Among the `originals` of a row: the Rust app alone does this. */
export const RUST_APP = 'rust-app';
const SYSTEMS = ['windows', 'macos', 'linux'];
const ROW_FIELDS = ['id', 'part', 'behavior', 'loses', 'failures', 'level', 'system', 'harm', 'rank', 'originals', 'covers', 'found', 'tests', 'open', 'untested', 'waits'];
const NOTE_FIELDS = ['file', 'verdict', 'rows', 'reason', 'screen', 'why'];
/** One sentence in this many rows says nothing about any of them. */
const MOST_REPEATS = 5;

const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 });

// ---- The lists in the code -------------------------------------------------------------------------------------

const parse = (text) => ts.createSourceFile('file.tsx', text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);

/** The value a file gives to a name, without `as const`, `satisfies` and the like around it. */
function valueOf(source, name) {
  for (const statement of source.statements) {
    if (!ts.isVariableStatement(statement)) continue;
    for (const declaration of statement.declarationList.declarations) {
      if (declaration.name.getText() !== name) continue;
      let value = declaration.initializer;
      while (value && (ts.isAsExpression(value) || ts.isSatisfiesExpression(value) || ts.isParenthesizedExpression(value))) value = value.expression;
      return value;
    }
  }
  throw new Error(`port-tests-plan: ${name} is not where it was`);
}
const textOf = (node) => (node && ts.isStringLiteralLike(node) ? node.text : undefined);
const nameOf = (property) => textOf(property.name) ?? property.name?.getText();
const propertyOf = (object, name) => object.properties.find((property) => ts.isPropertyAssignment(property) && nameOf(property) === name)?.initializer;

/** The objects of a list, those of a list spread into it under a condition too: `...(DEV ? [{ id: 'b' }] : [])`. */
function objectsOf(node) {
  if (ts.isObjectLiteralExpression(node)) return [node];
  if (ts.isArrayLiteralExpression(node)) return node.elements.flatMap(objectsOf);
  if (ts.isConditionalExpression(node)) return [...objectsOf(node.whenTrue), ...objectsOf(node.whenFalse)];
  if (ts.isSpreadElement(node) || ts.isAsExpression(node) || ts.isSatisfiesExpression(node) || ts.isParenthesizedExpression(node)) return objectsOf(node.expression);
  throw new Error(`port-tests-plan: cannot read ${node.getText().slice(0, 60)} in a list`);
}
/** `field` of each object in a list such as `export const LIST = [{ id: 'a' }]`. */
export function fieldInList(text, list, field) {
  return objectsOf(valueOf(parse(text), list)).map((object) => textOf(propertyOf(object, field))).filter(Boolean);
}
/** The keys of `export const NAME = { ... }`. */
export function keysOfObject(text, name) {
  return valueOf(parse(text), name).properties.filter(ts.isPropertyAssignment).map(nameOf);
}
/** `[key, text]` of `export const NAME = { KEY: 'text' }`. */
export function textsOfObject(text, name) {
  return valueOf(parse(text), name).properties.filter(ts.isPropertyAssignment).map((property) => [nameOf(property), textOf(property.initializer)]);
}
/** The keys of an interface, those of the types it holds under their own name: `git.autoFetch`. `readImport` answers the text of a file that `text` imports from. */
export function keysOfInterface(text, name, readImport = () => undefined) {
  const types = new Map();
  const imported = new Map();
  const learn = (source) => {
    for (const statement of source.statements) {
      if (ts.isInterfaceDeclaration(statement)) types.set(statement.name.text, statement);
      else if (ts.isTypeAliasDeclaration(statement) && ts.isTypeLiteralNode(statement.type)) types.set(statement.name.text, statement.type);
    }
  };
  const own = parse(text);
  learn(own);
  for (const statement of own.statements) {
    const bindings = ts.isImportDeclaration(statement) ? statement.importClause?.namedBindings : undefined;
    if (bindings && ts.isNamedImports(bindings)) for (const element of bindings.elements) imported.set(element.name.text, statement.moduleSpecifier.text);
  }
  if (!types.has(name)) throw new Error(`port-tests-plan: the interface ${name} is not where it was`);
  const keys = [];
  const inside = (type) => {
    if (!type) return undefined;
    if (ts.isTypeLiteralNode(type)) return type;
    if (!ts.isTypeReferenceNode(type)) return undefined;
    const held = type.typeName.getText();
    if (!types.has(held) && imported.has(held)) learn(parse(readImport(imported.get(held)) ?? ''));
    return types.get(held);
  };
  const walk = (holder, before) => {
    for (const member of holder.members) {
      if (!ts.isPropertySignature(member)) continue;
      const key = `${before}${nameOf(member)}`;
      const held = inside(member.type);
      // A map from any name to a value has no keys of its own.
      if (held?.members.some(ts.isPropertySignature)) walk(held, `${key}.`);
      else keys.push(key);
    }
  };
  walk(types.get(name), '');
  return keys;
}

// The code has no list of screens. A screen is a file that draws a part a user would give a name to: a page, a dialog, a
// panel, a menu, a bar, a strip, a card, a tab of the settings, or what a window of its own shows.
const SCREEN_NAME = /(Dialogs?|Page|PageBody|View|Panel|Pane|Popover|Menu|MenuItems|Screen|Layer|Bar|Strip|Banner|Chip|Surface|Composer|Timeline|Tab|Palette|Toolbar|Rail|Card|Board|Swimlane|Dashboard|Canvas|Inspector|Header|Picker|Overlay|State|Root|Sidebar|Table|Form)$/;
const SCREEN_FOLDER = /^src\/renderer\/(components|pop-out|window-manager)\//;
export const isScreen = (file) => SCREEN_FOLDER.test(file) && file.endsWith('.tsx') && SCREEN_NAME.test(path.basename(file, '.tsx'));

/** Every name that needs a row, as `kind:name`, with the file that draws it for a screen. */
export function codeLists(read, files) {
  const types = read('src/shared/types.ts');
  const below = (folder) => [...new Set(files.filter((file) => file.startsWith(folder)).map((file) => file.slice(folder.length)).filter((rest) => rest.includes('/')).map((rest) => rest.split('/')[0]))];
  const readImport = (from) => { const file = `${path.posix.join('src/shared', from)}.ts`; return files.includes(file) ? read(file) : undefined; };
  const settings = new Set([...keysOfInterface(types, 'AppConfig', readImport), ...fieldInList(read('src/renderer/components/settings/settings-registry.ts'), 'SETTINGS_REGISTRY', 'id')]);
  const kinds = {
    message: textsOfObject(read('src/shared/ipc-channels.ts'), 'IPC').map(([, text]) => text),
    tool: fieldInList(read('src/renderer/components/settings/mcp-tool-manifest.ts'), 'MCP_TOOL_MANIFEST', 'name'),
    setting: [...settings],
    automation: keysOfObject(read('src/shared/automations/automation-manifest.ts'), 'AUTOMATION_MANIFEST'),
    agent: below('src/main/agent/adapters/'),
    tracker: below('src/main/boards/adapters/').filter((name) => name !== 'github-common'),
    shortcut: fieldInList(read('src/shared/keybindings/keybindings.ts'), 'KEYBINDINGS', 'id'),
    'settings-tab': fieldInList(read('src/renderer/components/settings/settings-tabs.ts'), 'SETTINGS_TABS', 'id'),
    window: keysOfObject(read('src/shared/pop-out/pop-out.ts'), 'POP_OUT_SURFACES'),
    column: keysOfInterface(types, 'Swimlane', readImport),
    variable: fieldInList(read('src/shared/templates/task-template-vars.ts'), 'TASK_TEMPLATE_VARS', 'name'),
  };
  const names = new Map(Object.entries(kinds).flatMap(([kind, list]) => list.map((name) => [`${kind}:${name}`, undefined])));
  for (const file of files.filter(isScreen)) names.set(`screen:${file.slice('src/renderer/'.length, -'.tsx'.length)}`, file);
  return names;
}

// ---- The check -------------------------------------------------------------------------------------------------

const SMALL_WORDS = new Set(['a', 'an', 'the', 'of', 'in', 'on', 'to', 'is', 'are', 'and', 'or', 'it', 'its', 'for', 'with', 'by', 'that', 'as', 'at', 'be', 'from', 'one']);
/** What a sentence says: its words without the small ones, in no order. */
export const wordsOf = (sentence) => new Set(sentence.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim().split(' ').filter((word) => word && !SMALL_WORDS.has(word)));
const sameWords = (left, right) => {
  const both = [...left].filter((word) => right.has(word)).length;
  return both / (left.size + right.size - both);
};
const isText = (value) => typeof value === 'string' && value.trim().length > 0;
const RUST = /\bcrates\/|\.rs\b|\bkangentic-[a-z]+(-[a-z]+)*\b(?=.*crate)/;

function problemsOfRow(row, { originals, names }) {
  const problems = [];
  const say = (text) => problems.push(`${row.id ?? JSON.stringify(row).slice(0, 80)}: ${text}`);
  const oneOf = (field, words) => { if (!words.includes(row[field])) say(`${field} is ${JSON.stringify(row[field])}, not one of ${words.join(', ')}`); };
  for (const field of Object.keys(row)) if (!ROW_FIELDS.includes(field)) say(`unknown field ${field}`);
  if (!/^[a-z0-9]+(-[a-z0-9]+)+$/.test(row.id ?? '')) say('the id is not a few small words with - between them');
  for (const field of ['behavior', 'loses']) if (!isText(row[field])) say(`no ${field}`);
  oneOf('part', PARTS);
  oneOf('level', LEVELS);
  oneOf('found', FOUND);
  if (row.system !== undefined) oneOf('system', SYSTEMS);
  if (row.harm !== undefined) oneOf('harm', HARMS);
  if (row.rank !== undefined && !(Number.isInteger(row.rank) && row.rank >= 1 && row.rank <= 50 && row.harm)) say('a rank is a number from 1 to 50, on a row that does harm');
  if (!Array.isArray(row.failures) || row.failures.length === 0) say('no way to fail');
  for (const failure of Array.isArray(row.failures) ? row.failures : []) {
    if (!FAILURES.includes(failure.kind)) say(`unknown kind of failure ${JSON.stringify(failure.kind)}`);
    if (!isText(failure.how)) say(`does not say how it fails (${failure.kind})`);
  }
  if (!Array.isArray(row.originals) || row.originals.length === 0) say('no original');
  for (const file of row.originals ?? []) if (file !== RUST_APP && !originals.has(file)) say(`${file} is no file of 0.74.0, and not ${RUST_APP}`);
  for (const name of row.covers ?? []) if (!names.has(name)) say(`${name} is in no list of the code`);
  if (!Array.isArray(row.tests)) say('tests is no list');
  if (RUST.test([row.behavior, row.loses, ...(row.failures ?? []).map(({ how }) => how)].join(' '))) say('names a crate or a Rust file, and those move');
  return problems;
}

/** Rows that say the same: the same words anywhere, or nearly the same in one part. */
export function sameRows(rows) {
  const problems = [];
  const said = new Map();
  const words = new Map(rows.map((row) => [row, wordsOf(row.behavior ?? '')]));
  for (const row of rows) {
    const key = [...words.get(row)].sort().join(' ');
    if (said.has(key)) problems.push(`${row.id} says the same as ${said.get(key)}`);
    else said.set(key, row.id);
  }
  for (const part of PARTS) {
    const here = rows.filter((row) => row.part === part);
    here.forEach((row, index) => {
      for (const other of here.slice(index + 1)) {
        const alike = sameWords(words.get(row), words.get(other));
        // Two tools or two agents may do the same thing, each for itself.
        const eachItsOwn = row.covers?.length > 0 && other.covers?.length > 0 && !row.covers.some((name) => other.covers.includes(name));
        if (alike >= 0.8 && alike < 1 && !eachItsOwn) problems.push(`${other.id} says nearly the same as ${row.id}`);
      }
    });
  }
  return problems;
}

/** Sentences that stand in more rows than MOST_REPEATS, the most frequent first. */
export function repeats(rows, most = MOST_REPEATS) {
  const count = new Map();
  for (const row of rows) for (const text of new Set([row.loses, ...(row.failures ?? []).map(({ how }) => how)])) count.set(text, (count.get(text) ?? 0) + 1);
  return [...count].filter(([, times]) => times > most).sort(([, left], [, right]) => right - left);
}

function problemsOfNotes(notes, oldTests, ids) {
  const problems = [];
  const noted = new Set();
  for (const note of notes) {
    const say = (text) => problems.push(`${note.file}: ${text}`);
    for (const field of Object.keys(note)) if (!NOTE_FIELDS.includes(field)) say(`unknown field ${field}`);
    if (!oldTests.has(note.file)) say('is no test of 0.74.0');
    if (noted.has(note.file)) say('has two notes');
    noted.add(note.file);
    if (!VERDICTS.includes(note.verdict)) say(`verdict is ${JSON.stringify(note.verdict)}`);
    if (!isText(note.reason)) say('no reason');
    const rows = note.rows ?? [];
    if (note.verdict === 'not-needed' ? rows.length > 0 : rows.length === 0) say(note.verdict === 'not-needed' ? 'is not needed, and yet names a row' : 'names no row');
    for (const id of rows) if (!ids.has(id)) say(`there is no row ${id}`);
    if (/^tests\/(ui|e2e)\//.test(note.file) && note.verdict !== 'not-needed') {
      if (!SCREEN_VERDICTS.includes(note.screen)) say(`screen is ${JSON.stringify(note.screen)}`);
      if (!isText(note.why)) say('does not say why, for the screen');
    }
  }
  for (const file of oldTests) if (!noted.has(file)) problems.push(`${file}: no note`);
  return problems;
}

/** The names of the code that no row covers. A row that names the file of a screen covers the screen. */
export function withoutRow(rows, names) {
  const covered = new Set(rows.flatMap((row) => row.covers ?? []));
  const files = new Set(rows.flatMap((row) => row.originals ?? []));
  return [...names].filter(([name, file]) => !covered.has(name) && !(file && files.has(file))).map(([name]) => name);
}

export function problemsOfPlan({ rows, notes, names, originals, oldTests }) {
  const problems = rows.flatMap((row) => problemsOfRow(row, { originals, names }));
  const ids = new Set();
  const ranks = new Set();
  for (const { id, rank } of rows) {
    if (ids.has(id)) problems.push(`${id}: two rows have this id`);
    ids.add(id);
    if (rank !== undefined && ranks.has(rank)) problems.push(`${id}: two rows have the rank ${rank}`);
    if (rank !== undefined) ranks.add(rank);
  }
  problems.push(...sameRows(rows));
  problems.push(...repeats(rows).map(([text, times]) => `${times} rows say "${text}", which tells nothing about one of them`));
  problems.push(...withoutRow(rows, names).map((name) => `${name}: no row`));
  problems.push(...problemsOfNotes(notes, oldTests, ids));
  return problems;
}

// ---- The old tests ---------------------------------------------------------------------------------------------

/** The titles of a test file, each indented as deep as it stands. */
export function titlesOf(text) {
  const titles = [];
  const visit = (node, depth) => {
    let deeper = depth;
    if (ts.isCallExpression(node)) {
      let called = node.expression;
      while (ts.isCallExpression(called) || ts.isPropertyAccessExpression(called) || ts.isTaggedTemplateExpression(called)) called = ts.isTaggedTemplateExpression(called) ? called.tag : called.expression;
      const title = node.arguments[0];
      const holdsBody = node.arguments.some((argument) => ts.isArrowFunction(argument) || ts.isFunctionExpression(argument));
      if (['describe', 'it', 'test'].includes(called.getText()) && holdsBody && title && (ts.isStringLiteralLike(title) || ts.isTemplateExpression(title))) {
        titles.push(`${'  '.repeat(depth)}${title.getText().slice(1, -1).replace(/\s+/g, ' ')}`);
        deeper += 1;
      }
    }
    ts.forEachChild(node, (child) => visit(child, deeper));
  };
  // `<Type>value` is right in a .ts file and opens a tag in a .tsx one, which then swallows the tests after it.
  const plain = ts.createSourceFile('file.ts', text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
  visit(plain.parseDiagnostics.length === 0 ? plain : parse(text), 0);
  return titles;
}
const importsOf = (text) => [...new Set([...text.matchAll(/['"](?:\.\.\/)+((?:src|packages|scripts|demo)\/[^'"]+)['"]/g)].map(([, file]) => file))];

/** The fix that brought each old test file in, by its subject. */
function fixesByFile() {
  const fixes = new Map();
  let subject = '';
  for (const line of git('log', '--no-renames', '--diff-filter=A', '--format=%x01%s', '--name-only', ORIGINAL, '--', 'tests/unit', 'tests/ui', 'tests/e2e').split('\n')) {
    if (line.startsWith('\x01')) subject = line.slice(1);
    else if (line && /^fix\b/i.test(subject)) fixes.set(line, subject);
  }
  return fixes;
}

function writeTitles(folder, plan) {
  const MOST = 60_000; // characters, some 18,000 tokens
  const MOST_OF_ONE = 5_000;
  fs.mkdirSync(folder, { recursive: true });
  const fixes = fixesByFile();
  // Files about the same originals come together, so that one reader knows one part of the app.
  const areaOf = (file, imports) => {
    if (!file.startsWith('tests/unit/')) return `${file.split('/')[1]} ${path.basename(file)}`;
    const sources = imports.filter((source) => source.startsWith('src/') || source.startsWith('packages/')).sort();
    return `unit ${sources.find((source) => !source.startsWith('src/shared/types')) ?? sources[0] ?? 'zz'} ${path.basename(file)}`;
  };
  const entries = [...plan.oldTests].map((file) => {
    const text = plan.read(file);
    const imports = importsOf(text);
    let titles = titlesOf(text).join('\n');
    if (titles.length > MOST_OF_ONE) titles = `${titles.slice(0, MOST_OF_ONE)}\n(${titles.slice(MOST_OF_ONE).split('\n').length} more titles, in the file)`;
    const head = [`## ${file}`, ...(fixes.has(file) ? [`fix: ${fixes.get(file)}`] : []), ...(imports.length > 0 ? [`of: ${imports.slice(0, 5).join(' ')}`] : [])];
    return { area: areaOf(file, imports), text: `${head.join('\n')}\n${titles}\n` };
  }).sort((left, right) => (left.area < right.area ? -1 : 1));
  const parts = [];
  for (const { area, text } of entries) {
    const tier = area.split(' ')[0];
    const last = parts.at(-1);
    if (last && last.tier === tier && last.text.length + text.length < MOST) { last.text += `\n${text}`; last.files += 1; }
    else parts.push({ tier, text, files: 1 });
  }
  parts.forEach(({ tier, text, files }, index) => {
    const name = `${String(index + 1).padStart(3, '0')}-${tier}.md`;
    fs.writeFileSync(path.join(folder, name), text);
    console.log(`${name}  ${files} files  ${Math.round(text.length / 1000)}k characters`);
  });
}

// ---- The plan on disk ------------------------------------------------------------------------------------------

/** Many files of 0.74.0 at once. One `git show` for each of 3,500 files takes minutes. */
function readAll(files) {
  const answer = execFileSync('git', ['-C', root, 'cat-file', '--batch'], { input: files.map((file) => `${ORIGINAL}:${file}\n`).join(''), maxBuffer: 1024 * 1024 * 1024 });
  const texts = new Map();
  let at = 0;
  for (const file of files) {
    const end = answer.indexOf(10, at);
    const size = Number(answer.subarray(at, end).toString().split(' ')[2]);
    texts.set(file, answer.subarray(end + 1, end + 1 + size).toString('utf8'));
    at = end + 1 + size + 1;
  }
  return texts;
}

const listOnDisk = (file) => (fs.existsSync(path.join(root, file)) ? JSON.parse(fs.readFileSync(path.join(root, file), 'utf8')) : []);
/** One row on each line, so that two cards that change two rows do not meet. */
export const asLines = (list) => `[\n${list.map((entry) => JSON.stringify(entry)).join(',\n')}\n]\n`;

export function loadPlan() {
  const files = git('ls-tree', '-r', '-z', '--name-only', ORIGINAL, 'src', 'packages', 'tests').split('\0').filter(Boolean);
  const oldTests = new Set(files.filter((file) => /^tests\/(unit|ui|e2e)\/.*\.(test|spec)\.tsx?$/.test(file)));
  let texts;
  const read = (file) => {
    if (!oldTests.has(file)) return git('show', `${ORIGINAL}:${file}`);
    texts ??= readAll([...oldTests]);
    return texts.get(file);
  };
  return {
    rows: listOnDisk(ROWS_FILE),
    notes: listOnDisk(NOTES_FILE),
    names: codeLists(read, files),
    originals: new Set(files.filter((file) => !file.startsWith('tests/'))),
    oldTests,
    read,
  };
}

/** The originals each crate says it ports, from its Cargo.toml. */
function sourcesOf(crates) {
  return new Map(crates.map(({ name, files }) => {
    const manifest = fs.readFileSync(path.join(root, files[0].file.replace(/\/(src|tests|benches|examples)\/.*$/, ''), 'Cargo.toml'), 'utf8');
    const list = /^\[package\.metadata\.port\](?:(?!^\[)[\s\S])*?^sources\s*=\s*\[([^\]]*)\]/m.exec(manifest)?.[1] ?? '';
    return [name, new Set([...list.matchAll(/"([^"]+)"/g)].map(([, file]) => file))];
  }));
}

function writeOpen(folder, rows) {
  const crates = readCrates(root);
  const open = candidates(rows.filter((row) => row.tests.length === 0 && !row.untested && HELD_LEVELS.includes(row.level)), testsOf(crates), sourcesOf(crates));
  fs.mkdirSync(folder, { recursive: true });
  for (const [crate, those] of Map.groupBy(open, (one) => one.crates[0] ?? 'no-crate')) {
    fs.writeFileSync(path.join(folder, `${crate}.jsonl`), those.map(({ row, crates: also, tests }) => JSON.stringify({ ...row, part: undefined, found: undefined, covers: undefined, tests: undefined, crates: also, maybe: tests })).join('\n'));
    console.log(`${crate}  ${those.length} rows`);
  }
}

export function mergeInto({ rows, notes }, entries) {
  const byId = new Map(rows.map((row) => [row.id, row]));
  const byFile = new Map(notes.map((note) => [note.file, note]));
  for (const entry of entries) {
    if (entry.file) byFile.set(entry.file, { ...byFile.get(entry.file), ...entry });
    else byId.set(entry.id, { covers: [], tests: [], ...byId.get(entry.id), ...entry });
  }
  const order = (fields, entry) => Object.fromEntries(fields.filter((field) => entry[field] !== undefined && entry[field] !== null).map((field) => [field, entry[field]]));
  return {
    rows: [...byId.values()].map((row) => order(ROW_FIELDS, row)).sort((left, right) => PARTS.indexOf(left.part) - PARTS.indexOf(right.part) || (left.id < right.id ? -1 : 1)),
    notes: [...byFile.values()].map((note) => order(NOTE_FIELDS, note)).sort((left, right) => (left.file < right.file ? -1 : 1)),
  };
}

const tally = (list, keyOf) => {
  const count = new Map();
  for (const entry of list) for (const key of [keyOf(entry)].flat()) count.set(key, (count.get(key) ?? 0) + 1);
  return count;
};

function printCounts({ rows, notes, names, oldTests }) {
  const levels = tally(rows, ({ level }) => level);
  console.log(`| Part | Rows | ${LEVELS.join(' | ')} |\n|---|${'---|'.repeat(LEVELS.length + 1)}`);
  for (const part of PARTS) {
    const here = rows.filter((row) => row.part === part);
    if (here.length > 0) console.log(`| ${part} | ${here.length} | ${LEVELS.map((level) => here.filter((row) => row.level === level).length || '').join(' | ')} |`);
  }
  console.log(`| all | ${rows.length} | ${LEVELS.map((level) => levels.get(level) ?? 0).join(' | ')} |`);
  const show = (title, count) => console.log(`${title}: ${[...count].sort(([, left], [, right]) => right - left).map(([key, times]) => `${key} ${times}`).join(', ')}`);
  show('\nharm', tally(rows.filter(({ harm }) => harm), ({ harm }) => harm));
  show('ways to fail', tally(rows, ({ failures }) => failures.map(({ kind }) => kind)));
  show('found by', tally(rows, ({ found }) => found));
  show('names of the code', tally([...names.keys()], (name) => name.split(':')[0]));
  show(`notes on ${notes.length} of ${oldTests.size} old tests`, tally(notes, ({ verdict }) => verdict));
  for (const tier of ['ui', 'e2e']) show(`tests/${tier}`, tally(notes.filter(({ file, screen }) => screen && file.startsWith(`tests/${tier}/`)), ({ screen }) => screen));
}

/** The text of a file, or nothing when it is not there. */
function textHere(file) {
  const full = path.join(root, file);
  return fs.existsSync(full) ? fs.readFileSync(full, 'utf8') : undefined;
}

/** The titles of a file that drives the app, or nothing when it is not there. */
function titlesOfApp(file) {
  const text = textHere(file);
  return text === undefined ? undefined : titlesOf(text).map((title) => title.trim());
}

/** The rows where this branch left another one, or nothing when the plan is not there. A branch that does not exist is an error. */
function rowsAtStartFrom(branch) {
  const start = git('merge-base', branch, 'HEAD').trim();
  return git('ls-tree', '--name-only', start, '--', ROWS_FILE).trim() === '' ? undefined : JSON.parse(git('show', `${start}:${ROWS_FILE}`));
}

function main([command, ...rest]) {
  const plan = loadPlan();
  if (command === 'check') {
    const problems = [...problemsOfPlan(plan), ...problemsOfTests(plan.rows, testsOf(readCrates(root)), { titles: titlesOfApp, textOf: textHere, before: rowsAtStartFrom(rest[0] ?? 'main') })];
    for (const problem of problems.slice(0, 200)) console.error(`port-tests-plan: ${problem}`);
    if (problems.length > 200) console.error(`port-tests-plan: and ${problems.length - 200} more`);
    const waiting = plan.rows.filter(({ waits }) => waits !== undefined);
    if (waiting.length > 0) console.log(`${waiting.length} rows wait for ${LATER} to give them a test, ${waiting.filter(({ harm }) => harm).length} of them do harm`);
    console.log(`${plan.rows.length} rows for ${plan.names.size} names of the code, ${plan.notes.length} notes on ${plan.oldTests.size} old tests, ${problems.length} problems`);
    process.exit(problems.length > 0 ? 1 : 0);
  } else if (command === 'counts') printCounts(plan);
  else if (command === 'open' && rest[0]) writeOpen(path.resolve(rest[0]), plan.rows);
  else if (command === 'mend') {
    const { changed, open } = mended(plan.rows, testsOf(readCrates(root)));
    fs.writeFileSync(path.join(root, ROWS_FILE), asLines(mergeInto(plan, changed).rows));
    for (const one of open) console.error(`port-tests-plan: nothing like it, or two: ${one}`);
    console.log(`${changed.length} rows have the new place of a test`);
    process.exit(open.length > 0 ? 1 : 0);
  }
  else if (command === 'waits') {
    const changed = markedLater(plan.rows);
    fs.writeFileSync(path.join(root, ROWS_FILE), asLines(mergeInto(plan, changed).rows));
    console.log(`${changed.filter(({ waits }) => waits).length} rows wait now, and ${changed.filter(({ waits }) => !waits).length} no longer do`);
  } else if (command === 'find') {
    const wanted = rest.map((word) => word.toLowerCase());
    for (const row of plan.rows) if (wanted.every((word) => JSON.stringify(row).toLowerCase().includes(word))) console.log(`${row.id}  [${row.part}, ${row.level}]  ${row.behavior}`);
  } else if (command === 'lists') {
    const open = new Set(withoutRow(plan.rows, plan.names));
    for (const [name, file] of plan.names) if (!rest[0] || name.startsWith(`${rest[0]}:`)) console.log(`${open.has(name) ? 'no row  ' : '        '}${name}${file ? `  ${file}` : ''}`);
  } else if (command === 'titles' && rest[0]) writeTitles(path.resolve(rest[0]), plan);
  else if (command === 'merge' && rest.length > 0) {
    const entries = rest.flatMap((file) => fs.readFileSync(file, 'utf8').split('\n').flatMap((line, index) => {
      if (!line.trim()) return [];
      try { return [JSON.parse(line)]; } catch (error) { throw new Error(`${file}, line ${index + 1}: ${error.message}`); }
    }));
    const merged = mergeInto(plan, entries);
    fs.writeFileSync(path.join(root, ROWS_FILE), asLines(merged.rows));
    fs.writeFileSync(path.join(root, NOTES_FILE), asLines(merged.notes));
    console.log(`${merged.rows.length} rows, ${merged.notes.length} notes`);
  } else {
    console.error('node scripts/port-tests-plan.mjs check | counts | find <words> | lists [kind] | titles <folder> | open <folder> | mend | waits | merge <file>...');
    process.exit(2);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main(process.argv.slice(2));
