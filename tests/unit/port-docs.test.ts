/**
 * The pages of docs/ name files, commands, settings and messages of the Rust app. Without this check a branch that renames
 * one of them leaves the pages wrong, and a page can go on speaking of the Electron app. Each rule gets a page that breaks it,
 * so a rule that stops matching fails here and does not pass on every page.
 */
import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { PROJECT_ROOT, headingsOf } from '../../scripts/docs-bundle.mjs';
import {
  LEFT_SECTIONS, RULES, code, emptyLists, keysBelow, linesOf, nameIn, structsOf, tablesOf, withoutLeftSections,
} from '../../scripts/port-docs.mjs';

const files = [
  'crates/main/git/src/lib.rs', 'crates/main/git/src/diff.rs', 'src/main/git/diff.ts', 'src/locales/en/board.po', 'scripts/port-check.mjs',
  'tests/unit/diff.test.ts', 'tests/unit/port-check.test.ts', 'tests/app/screens/board.spec.ts', 'docs/settings/app-config.md',
];
const foldersOf = (file: string) => file.split('/').slice(0, -1).map((_, index, parts) => parts.slice(0, index + 1).join('/'));
const repo = {
  files: new Set(files),
  folders: new Set(files.flatMap(foldersOf)),
  names: new Map(files.map((file) => [file.split('/').at(-1), [file]])),
  words: new Set(['read_diff', 'MAX_LINES', 'DiffReader', 'spawn']),
  electronNames: new Set(['readDiff', 'makeDiff', 'MAX_LINES', 'MAX_FILES', 'DiffReader']),
  labels: new Set(['pty:drain']),
  npmScripts: new Set(['build']),
  appCommands: new Set(['live']),
  appFlags: new Set(['--unfocused']),
  settings: { keys: new Set(['theme', 'agent', 'agent.cliPaths', 'agent.idle', 'windowBounds', 'windowBounds.x']), open: new Set(['agent.cliPaths']) },
  boardKeys: new Set(['columns', 'stopScript']),
  settingRows: new Set(['agent.login']),
  tabs: new Set(['General', 'Knowledge Graph']),
  messages: new Set(['task:move', 'pty:data']),
  tools: new Set(['kangentic_find_task', 'kangentic_browser_click', 'kangentic_browser_eval', 'kangentic_browser_wait']),
  devTools: new Set(['kangentic_devtools_click']),
  locks: new Set(['kangentic_browser_click', 'kangentic_browser_eval']),
  leaves: new Set(['kangentic_browser_wait']),
  variables: new Set(['title', 'port']),
  tables: new Map([['tasks', new Set(['id', 'title'])], ['row_a', new Set(['id'])], ['row_b', new Set(['at'])]]),
};
const found = (rule: keyof typeof RULES, text: string, page = 'docs/architecture/page.md'): string[] => RULES[rule]([{ path: page, text }], repo);

describe('paths', () => {
  it.each([
    ['a Rust file', 'See `crates/main/git/src/diff.rs`.'],
    ['a line of it', 'See `crates/main/git/src/diff.rs:12`.'],
    ['a folder', 'See `crates/main/git/`.'],
    ['two files at once', 'See `crates/main/git/src/{lib,diff}.rs`.'],
    ['a pattern', 'See `crates/main/*/src/lib.rs`.'],
    ['a file by its name', 'See `diff.rs`.'],
    ['the texts the Rust app is built from', 'See `src/locales/en/board.po`.'],
    ['a test that runs here', 'See `tests/unit/port-check.test.ts`.'],
    ['a test that drives the Rust app', 'See `tests/app/screens/board.spec.ts` in `tests/app/screens/`.'],
    ['a file of the reader', 'Write `src/app.ts` in your project.'],
    ['a file of another program', 'Goose has it in `crates/goose/src/cli.rs`.'],
    ['a sentence about 0.74.0', 'In 0.74.0 this was\n`src/main/git/diff.ts`.'],
  ])('allows %s', (_name, text) => {
    expect(found('paths', text)).toEqual([]);
  });

  it.each([
    ['a Rust file that is gone', 'See `crates/main/git/src/gone.rs`.', 'is not there'],
    ['one of two files', 'See `crates/main/git/src/{lib,gone}.rs`.', 'gone.rs is not there'],
    ['a folder that is gone', 'See `crates/main/hg/*.rs`.', 'is not there'],
    ['a file nobody has', 'See `gone.rs`.', 'no file is called gone.rs'],
    ['a file of the Electron app', 'See `src/main/git/diff.ts`.', 'is of the Electron app'],
    ['that file by its name', 'See `diff.ts`.', 'is of the Electron app'],
    ['a test of the Electron app', 'See `tests/unit/diff.test.ts`.', 'is of the Electron app'],
    ['a link to it', 'See [the diff](../../src/main/git/diff.ts).', 'is of the Electron app'],
    ['a path in a code block', '```\nsrc/main/git/diff.ts\n```', 'is of the Electron app'],
    ['one beside a paragraph about 0.74.0', 'So did 0.74.0.\n\nSee `src/main/git/diff.ts`.', 'is of the Electron app'],
    ['one in the row below such a row', '| 0.74.0 |\n| `src/main/git/diff.ts` |', 'is of the Electron app'],
    ['a path that is nowhere in a sentence about 0.74.0', 'Unlike 0.74.0, see `crates/main/git/src/gone.rs`.', 'is not there'],
    ['a file nobody has in one', 'Unlike 0.74.0, see `gone.rs`.', 'no file is called gone.rs'],
  ])('refuses %s', (_name, text, why) => {
    expect(found('paths', text)).toEqual([expect.stringContaining(why)]);
  });

  it('reads the sources of a page, and holds the one that a test of the original pins', () => {
    const page = (source: string) => `---\ntype: Guide\nsources:\n  - resource: ${source}\n---\n# Page\n`;
    expect(found('paths', page('crates/main/git/src/diff.rs'))).toEqual([]);
    expect(found('paths', page('src/main/git/diff.ts'))).toEqual([expect.stringContaining('sources: src/main/git/diff.ts is of the Electron app')]);
    expect(found('paths', page('src/shared/types.ts'), 'docs/settings/app-config.md')).toEqual([]);
  });

  it('says in which line it is, the frontmatter counted', () => {
    expect(found('paths', '---\ntype: Guide\n---\n# Page\n\nSee `gone.rs`.')).toEqual(['docs/architecture/page.md:6: no file is called gone.rs']);
  });
});

it('ends a paragraph where the next item, row or heading begins', () => {
  expect(linesOf('- 0.74.0 did\n  this\n- it does').map((line: { original: boolean }) => line.original)).toEqual([true, true, false]);
});

describe('sections that wait for another task', () => {
  const page = 'docs/contributing/developer-guide.md';
  const text = ['# Guide', '## Testing', 'one', '### Unit Tests', 'two', '## Adding', 'three', '### New Test', 'four', '## Last', 'five'].join('\n');

  it('takes out a section with all below it, and keeps the number of each line', () => {
    expect(withoutLeftSections(page, text).split('\n')).toEqual(['# Guide', '## Testing', '', '', '', '## Adding', 'three', '### New Test', '', '## Last', 'five']);
  });

  it('takes nothing out of another page', () => {
    expect(withoutLeftSections('docs/contributing/index.md', text)).toBe(text);
  });

  it('names only sections that are there', () => {
    for (const [file, sections] of Object.entries(LEFT_SECTIONS)) {
      const headings = headingsOf(fs.readFileSync(path.join(PROJECT_ROOT, file), 'utf8')).map((heading) => heading.text);
      expect(headings).toEqual(expect.arrayContaining(Object.keys(sections)));
    }
  });
});

describe('names', () => {
  it('refuses a name that only the Electron app has', () => {
    expect(found('names', 'It calls `makeDiff()`.')).toEqual([expect.stringContaining('makeDiff is a name of the Electron app')]);
    expect(found('names', 'At most `MAX_FILES`.')).toHaveLength(1);
  });

  it('refuses such a name in Rust spelling, beside 0.74.0 too', () => {
    expect(found('names', 'It calls `make_diff`.')).toEqual([expect.stringContaining('make_diff is makeDiff of the Electron app in Rust spelling')]);
    expect(found('names', 'As in 0.74.0 it calls `make_diff()`.')).toHaveLength(1);
    expect(found('names', 'Codex sends `exec_begin`.')).toEqual([]);
  });

  it('allows a name of the Rust code in either spelling, and one of another program', () => {
    expect(found('names', 'It calls `readDiff()`, `read_diff()`, `DiffReader` and `CreateProcessW`, at most `MAX_LINES`. 0.74.0 had `makeDiff()`.')).toHaveLength(0);
  });

  it('knows a name from a sentence, a word and a value', () => {
    expect(['a.readDiff(one)', 'Diff::read_diff()', 'MAX_LINES', 'DiffReader', 'readDiff'].map(nameIn)).toEqual(['readDiff', 'read_diff', 'MAX_LINES', 'DiffReader', 'readDiff']);
    expect(['true', 'read diff', '"readDiff"', 'Diff', '12px', '--read-diff'].map(nameIn)).toEqual(Array.from({ length: 6 }));
  });
});

it('commands: refuses what neither package.json, scripts/ nor the app has', () => {
  expect(found('commands', '`npm run build`, `node scripts/port-check.mjs main`, `cargo run -p kangentic-app -- live --unfocused # a note`')).toEqual([]);
  expect(found('commands', '`cargo run -p kangentic-app --features devtools -- live`')).toEqual([]);
  expect(found('commands', '```\nnpm run gone\nnode scripts/gone.mjs\ncargo run -p kangentic-app -- gone --loud\n```')).toEqual([
    expect.stringContaining('npm run gone'), expect.stringContaining('node scripts/gone.mjs'), expect.stringContaining('no command gone'), expect.stringContaining('no flag --loud'),
  ]);
});

describe('settings', () => {
  const page = 'docs/settings/app-config.md';
  const rows = '| `theme` | x |\n| `agent.cliPaths` | x |\n| `agent.idle` | x |\n| `windowBounds` | x and y |\n';

  it('wants a row for each, but not for the parts of an object that has one', () => {
    expect(found('settings', rows, page)).toEqual([]);
    expect(found('settings', rows.replace('| `agent.idle` | x |\n', ''), page)).toEqual([`${page}: agent.idle is missing`]);
    expect(found('settings', rows.replace('| `windowBounds` | x and y |\n', ''), page)).toHaveLength(2);
  });

  it('refuses a key that is none', () => {
    expect(found('settings', `${rows}| \`agent.gone\` | x |\n`, page)).toEqual([expect.stringContaining('there is no setting agent.gone')]);
    expect(found('settings', 'Set `agent.gone`.')).toHaveLength(1);
    expect(found('settings', 'Set `agent.idle`, `agent.cliPaths.claude`, or press `agent.login`. It calls `agent.spawn`.')).toEqual([]);
  });

  it('wants each key of the board file on its page', () => {
    expect(found('settings', 'It has `columns` only.', 'docs/settings/board-config.md')).toEqual(['docs/settings/board-config.md: stopScript is missing']);
  });

  it('refuses a tab that is none', () => {
    expect(found('tabs', 'Open Settings > General, or Settings > Knowledge\nGraph.')).toEqual([]);
    expect(found('tabs', 'Open Settings > Gone.')).toEqual([expect.stringContaining('no tab "Gone"')]);
  });
});

it('messages: wants each on a page of its folder, and refuses one that is none', () => {
  const page = 'docs/architecture/ipc/board-channels.md';
  expect(found('messages', '`task:move` and `pty:data`', page)).toEqual([]);
  expect(found('messages', '`task:move`', page)).toEqual(['docs/architecture/ipc/: pty:data is on no page']);
  expect(found('messages', 'It sends `task:gone`, and logs `pty:drain` and `http:x`.')).toEqual([expect.stringContaining('no message task:gone')]);
});

describe('tools', () => {
  const page = 'docs/integrations/mcp-server/browser-panes.md';
  const headings = [...repo.tools].map((tool) => `### ${tool}\n`).join('\n');
  const lists = '- **Lock the pane.** `click`, `eval`.\n- **Leave the pane to the user.** `wait`.\n';

  it('wants a heading for each, and the two lists right', () => {
    expect(found('tools', `${headings}\n${lists}`, page)).toEqual([]);
    expect(found('tools', `${headings.replace('### kangentic_find_task', '')}\n${lists}`, page)).toEqual([expect.stringContaining('kangentic_find_task has no heading')]);
    expect(found('tools', `${headings}\n${lists.replace(', `eval`', '')}`, page)).toEqual([expect.stringContaining('lacks kangentic_browser_eval')]);
    expect(found('tools', `${headings}\n${lists.replace('`click`', '`click`, `wait`')}`, page)).toEqual([expect.stringContaining('names kangentic_browser_wait')]);
  });

  it('refuses a tool that is none', () => {
    expect(found('tools', 'Call `kangentic_find_task`, `kangentic_devtools_click` or `kangentic_browser_*`.')).toEqual([]);
    expect(found('tools', 'Call `kangentic_find_gone`.')).toEqual([expect.stringContaining('no tool kangentic_find_gone')]);
  });
});

it('variables: wants each on both pages that list them', () => {
  expect(found('variables', '{{title}}', 'docs/architecture/system-overview.md')).toEqual(['docs/architecture/system-overview.md: {{port}} is missing']);
  expect(found('variables', '{{title}} {{port}}', 'docs/architecture/automations/transition-engine.md')).toEqual([]);
});

describe('tables', () => {
  const page = 'docs/database/board-tables.md';
  const tasks = '# Board tables\n\n## tasks table\n\n| Column | Type |\n|---|---|\n| id | TEXT |\n| title | TEXT |\n';
  const rows = '\n## row_a and row_b tables\n\n| Column | Type |\n|---|---|\n| id | TEXT |\n| at | TEXT |\n';

  it('wants each table and column', () => {
    expect(found('tables', tasks + rows, page)).toEqual([]);
    expect(found('tables', tasks, page)).toHaveLength(2);
    expect(found('tables', tasks.replace('| title | TEXT |\n', '') + rows, page)).toEqual([expect.stringContaining('tasks.title is missing')]);
  });

  it('refuses a column and a table that are none', () => {
    expect(found('tables', `${tasks}| gone | TEXT |\n${rows}`, page)).toEqual([expect.stringContaining('tasks has no column gone')]);
    expect(found('tables', `${tasks}${rows}\n## gone table\n`, page)).toEqual([expect.stringContaining('there is no table gone')]);
  });
});

it('code: refuses a page that is gone and an address of the website, but not in a test', () => {
  const rust = (text: string, path = 'crates/main/git/src/lib.rs') => code([{ path, text }], repo);
  expect(rust('// docs/settings/app-config.md says why.')).toEqual([]);
  expect(rust('// docs/settings/gone.md says why.')).toEqual([expect.stringContaining('docs/settings/gone.md is not there')]);
  expect(rust('const HELP: &str = "https://kangentic.com/help/";')).toEqual([expect.stringContaining('docs_links.rs')]);
  expect(rust('let page = "docs/settings/gone.md";', 'crates/main/git/tests/pages.rs')).toEqual([]);
});

describe('what is read from the code', () => {
  it('takes the keys of a struct as JSON has them', () => {
    const structs = structsOf([
      '#[serde(rename_all = "camelCase")]', 'pub struct AppConfig {', '    /// The look.', '    pub color_theme: Option<OrUnknown<Theme>>,', '    #[serde(', '        default,',
      '        rename = "_by",', '    )]', '    pub by: String,', '    #[serde(skip)]', '    pub order: KeyOrder,', '    pub agent: Option<Agent>,', '}', '',
      'pub struct Agent {', '    pub cli_paths: IndexMap<String, Server>,', '    pub r#type: String,', '}', '',
    ].join('\n'));
    const { keys, open } = keysBelow('AppConfig', structs);
    expect([...keys]).toEqual(['colorTheme', '_by', 'agent', 'agent.cli_paths', 'agent.type']);
    expect([...open]).toEqual(['agent.cli_paths']);
  });

  it('takes the columns of a table, the ones that were added later and no constraint', () => {
    const tables = tablesOf([
      'CREATE TABLE tasks (', "      id TEXT PRIMARY KEY, -- a, b", "      kind TEXT NOT NULL CHECK (kind IN ('a', 'b'))", '    , later TEXT DEFAULT NULL, UNIQUE (id, kind));', '',
      'CREATE TABLE "sent" (id TEXT);', 'CREATE INDEX idx ON tasks(id);', "CREATE VIRTUAL TABLE words USING fts5(", "      text,", "      content='chunks'", '    );',
    ].join('\n'));
    expect(Object.fromEntries([...tables].map(([name, columns]) => [name, [...columns]]))).toEqual({ tasks: ['id', 'kind', 'later'], sent: ['id'], words: ['text'] });
  });

  it('says which list came out empty', () => {
    expect(emptyLists(repo)).toEqual([]);
    expect(emptyLists({ ...repo, messages: new Set() })).toEqual(['messages']);
    expect(emptyLists({ ...repo, settings: { keys: new Set(), open: new Set() } })).toEqual(['settings']);
  });
});
