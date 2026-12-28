import {
  accountsRootOf,
  isInsideOrSame,
  provisionAccountFolder,
  withoutLongPathPrefix,
  type AccountFolderReport,
} from '../../../../../src/main/accounts/account-folder';
import type { SharedEntry } from '../../../../../src/main/accounts/account-support';
import {
  accountOwnParts,
  countReplaced,
  fileParts,
  hashParts,
  isWholeFileRecord,
  loadHomeRecord,
  wholeFileJsonHash,
  type EntryParts,
  type EntryRecord,
} from '../../../../../src/main/accounts/home-record';
import {
  adoptShellHomeVariables,
  defaultHomeOrigin,
  dropInheritedAccountHomes,
  folderHomeVariableNames,
  resetInheritedAccountHomes,
  type HomeVariableSource,
} from '../../../../../src/main/accounts/inherited-home-env';
import { scripts, type Choices } from './script';

type Json = Record<string, unknown>;

/** An entry as plain data. The functions it names are made again in `tests/recordings/folder.rs`. */
interface Entry {
  name: string;
  how: 'copy' | 'text' | 'own' | 'derive';
  required?: boolean;
  reportReplaced?: boolean;
  shout?: boolean;
  text?: 'import' | 'fixed' | 'none';
  derive?: 'merge' | 'kept' | 'servers' | 'discard' | 'told';
  parts?: 'all' | 'servers';
  keep?: boolean;
  lines?: boolean;
  beside?: boolean;
  lock?: 'pass' | 'fail';
}

type Step =
  | { write: string; text: string }
  | { remove: string }
  | { refresh: Entry[]; home?: string; subfolder?: string };

const HOME = '/home/dev/.agent';
const ACCOUNT = '/config/accounts/agent/2';
const NOW = '2026-01-02T03:04:05.678Z';

const serversOf = (state: Json): Json => (state.servers ?? {}) as Json;
const sorted = (parts: ReadonlySet<string> | undefined): string[] => [...(parts ?? [])].sort();

const DERIVES: Record<NonNullable<Entry['derive']>, Extract<SharedEntry, { how: 'derive-json' }>['derive']> = {
  merge: (source, current) => ({ ...current, ...source }),
  kept: (source, current, context) => {
    const next = { ...source };
    for (const part of context.accountOwnParts ?? []) {
      if (Object.hasOwn(current, part)) next[part] = current[part];
      else delete next[part];
    }
    return next;
  },
  servers: (source, current, context) => {
    const servers = { ...serversOf(current), ...serversOf(source) };
    for (const part of context.removedFromHome) delete servers[part.slice('servers/'.length)];
    return { ...current, ...source, servers };
  },
  discard: (source, _current, context) => {
    context.discardedParts.add('theme');
    return { ...source };
  },
  told: (source, current, context) => ({
    ...current, ...source, told: [sorted(context.removedFromHome), sorted(context.accountOwnParts)],
  }),
};

function parseLines(text: string): Json | null {
  try {
    const parsed: unknown = JSON.parse(text.split('\n').filter((line) => !line.startsWith('//')).join('\n'));
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? (parsed as Json) : null;
  } catch {
    return null;
  }
}

function sharedEntry(entry: Entry): SharedEntry {
  const { name, required } = entry;
  switch (entry.how) {
    case 'copy':
      return { name, how: 'copy-file', required, reportReplaced: entry.reportReplaced, ...(entry.shout ? { transform: (text: string) => text.toUpperCase() } : {}) };
    case 'text':
      return { name, how: 'text', text: (home) => ({ import: `@${home}/${name}\n`, fixed: 'fixed text\r\n', none: null })[entry.text ?? 'import'] };
    case 'own':
      return { name, how: 'own-dir' };
    case 'derive':
      return {
        name,
        how: 'derive-json',
        required,
        derive: DERIVES[entry.derive ?? 'merge'],
        keepAccountParts: entry.keep,
        ...(entry.parts === 'all' ? { userParts: (state: Json) => ({ ...state }) } : {}),
        ...(entry.parts === 'servers' ? { userParts: (state: Json) => Object.fromEntries(Object.entries(serversOf(state)).map(([key, server]) => [`servers/${key}`, server])) } : {}),
        ...(entry.lines ? { parse: parseLines } : {}),
        ...(entry.beside ? { sourcePath: (home: string) => `${home}.json`, targetPath: (folder: string) => `${folder}/beside.json` } : {}),
        ...(entry.lock === 'pass' ? { lock: async (_target: string, work: () => Promise<void> | void) => { await work(); } } : {}),
        ...(entry.lock === 'fail' ? { lock: async () => { throw new Error('lock failed'); } } : {}),
      };
  }
}

const memory = (): Map<string, Buffer> =>
  (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles.files;

const shown = (report: AccountFolderReport): unknown => ({
  problems: report.problems.map(({ entry, code, shape, linkTarget }) => [entry, code, shape ?? null, linkTarget ?? null]),
  conversationLinkFailed: report.conversationLinkFailed,
  historyPrivate: report.historyPrivate,
});

/** Runs the steps, and answers for each refresh what it reported and what the account's folder holds then. */
async function refreshes(steps: Step[]): Promise<unknown[]> {
  const answers: unknown[] = [];
  for (const step of steps) {
    if ('write' in step) memory().set(step.write, Buffer.from(step.text));
    else if ('remove' in step) memory().delete(step.remove);
    else {
      let answer: unknown;
      try {
        answer = shown(await provisionAccountFolder({
          accountFolder: ACCOUNT,
          defaultHome: step.home ?? HOME,
          entries: step.refresh.map(sharedEntry),
          accountDataSubfolder: step.subfolder,
        }));
      } catch (error) {
        answer = { failed: (error as Error).message };
      }
      const held = [...memory()].filter(([file]) => file.startsWith(ACCOUNT)).map(([file, bytes]) => [file.slice(ACCOUNT.length), bytes.toString('utf8')]);
      answers.push({ answer, held: Object.fromEntries(held.sort(([left], [right]) => (left < right ? -1 : 1))) });
    }
  }
  return answers;
}

const inHome = (name: string, text: string): Step => ({ write: `${HOME}/${name}`, text });
const inAccount = (name: string, text: string): Step => ({ write: `${ACCOUNT}/${name}`, text });
const RECORD = '.kangentic-home-record.json';
const SETTINGS: Entry = { name: 'settings.json', how: 'copy', reportReplaced: true };
const NOTES: Entry = { name: 'NOTES.md', how: 'text' };
const KEPT: Entry = { name: 'settings.json', how: 'derive', derive: 'kept', parts: 'all', keep: true };
const STATE: Entry = { name: 'state.json', how: 'derive', derive: 'servers', parts: 'servers' };
const go = (...refresh: Entry[]): Step => ({ refresh });
const mark = String.fromCharCode(0xfeff);

const byHand: Step[][] = [
  [go()],
  [go({ name: 'plans', how: 'own' }), go({ name: 'plans', how: 'own' })],
  [inAccount('plans', 'a file'), go({ name: 'plans', how: 'own' })],
  [{ refresh: [], home: `${ACCOUNT}/nested` }, { refresh: [], home: '/config' }, { refresh: [], home: ACCOUNT }, { refresh: [], home: '/config/accounts/agent/20' }],
  // Copies.
  [inHome('settings.json', '{"theme":"dark"}\n'), go(SETTINGS), inAccount('settings.json', '{"theme":"dark","model":"opus"}\n'), go(SETTINGS), go(SETTINGS)],
  [inHome('settings.json', '{"theme":"dark","model":"a"}\n'), go(SETTINGS), inAccount('settings.json', '{\r\n "model":"a",\r\n "theme":"dark"}\r\n'), go(SETTINGS)],
  [inHome('settings.json', `${mark}{"theme":"dark"}\n`), go(SETTINGS), inAccount('settings.json', '{"theme":"dark"}\n'), go(SETTINGS)],
  [inHome('settings.json', 'plain\ntext\n'), inAccount('settings.json', 'other'), go(SETTINGS), inAccount('settings.json', 'plain\r\ntext\r\n'), go(SETTINGS), inAccount('settings.json', 'mine'), go(SETTINGS)],
  [go(SETTINGS), inAccount('settings.json', '{"a":1}'), go(SETTINGS), inHome('settings.json', '{"a":2}'), go(SETTINGS)],
  [inHome('settings.json', '{"theme":"dark"}\n'), go(SETTINGS), { remove: `${HOME}/settings.json` }, go(SETTINGS), inHome('settings.json', '{"theme":"light"}\n'), go(SETTINGS)],
  [inHome('settings.json', 'quiet'), go({ name: 'settings.json', how: 'copy', shout: true }), inAccount('settings.json', 'mine'), go({ name: 'settings.json', how: 'copy' })],
  [inHome('deep/er/settings.json', '{}'), { refresh: [{ ...SETTINGS, name: 'deep/er/settings.json' }], subfolder: '.data' }, { refresh: [{ ...SETTINGS, name: '../beside.json' }], subfolder: '.data' }],
  // Records this version cannot use.
  ...[
    '{"version":2,"entries":{"settings.json":{"file":"00"}}}', '{"version":1,"entries":{"settings.json":{"file":123}}}', '{"version":1,"entries":[]}',
    '{"version":1,"entries":{"settings.json":[]},"linkedHome":"relative"}', '{"version":1,"entries":{"settings.json":null,"2":{},"1":{"b":"x","a":"y","0":"z"}},"linkedHome":"/other"}', 'not json', '[]',
  ].map((record): Step[] => [inAccount(RECORD, record), inHome('settings.json', '{"a":1}'), inAccount('settings.json', '{"a":2}'), go(SETTINGS)]),
  // Texts.
  [inAccount('NOTES.md', 'mine'), go(NOTES), inHome('NOTES.md', 'home'), go(NOTES), go(NOTES), inAccount('NOTES.md', '@/home/dev/.agent/NOTES.md\nadded\n'), go(NOTES)],
  [inHome('NOTES.md', 'home'), go({ ...NOTES, text: 'fixed' }), inAccount('NOTES.md', 'fixed text\n'), go({ ...NOTES, text: 'fixed' }), go({ ...NOTES, text: 'none' }), go(NOTES)],
  // Derived files.
  [inHome('settings.json', '{"model":"a","theme":"dark"}'), go(KEPT), inAccount('settings.json', '{"model":"b","theme":"dark","own":1}'), go(KEPT), inHome('settings.json', '{"model":"a","theme":"light"}'), go(KEPT), inHome('settings.json', '{"model":"c"}'), go(KEPT)],
  [inHome('settings.json', '{"model":"a","fast":true}'), go(KEPT), inAccount('settings.json', '{"model":"a"}'), go(KEPT), inHome('settings.json', '{"model": "op'), go(KEPT)],
  [inHome('settings.json', '{"model":"a","theme":"dark"}'), go(SETTINGS), inAccount('settings.json', '{"model":"b","theme":"dark"}'), go(KEPT)],
  [inHome('settings.json', '{"model":"a"}'), go(SETTINGS), inAccount('settings.json', '{"model":"b"}'), inHome('settings.json', '{"model":"c"}'), go(KEPT)],
  [go(KEPT), inAccount('settings.json', '{"model":"b","theme":"dark"}'), go(KEPT), inHome('settings.json', '{"model":"a"}'), go(KEPT)],
  ...['{"model": "op', '', '{}', '[]', 'null'].map((home): Step[] => [inHome('settings.json', home), go(KEPT, { ...STATE, name: 'settings.json', keep: false }), inAccount('settings.json', '{"model":"b"}'), inHome('settings.json', '{"model":"a"}'), go(KEPT)]),
  ...['{}', '{"model": "so', ' \n'].map((account): Step[] => [inHome('settings.json', '{"model":"a"}'), go(KEPT), inAccount('settings.json', account), go(KEPT)]),
  [inHome('state.json', '{"n":1,"servers":{"docs":{"c":"npx"},"search":{"c":"uvx"}}}'), go(STATE), inAccount('state.json', '{"n":1,"servers":{"docs":{"c":"node"},"search":{"c":"bun"}}}'), go(STATE), inHome('state.json', '{"n":1,"servers":{"docs":{"c":"npx"}}}'), go(STATE), go(STATE)],
  [inHome('state.json', '{ bad'), inAccount('state.json', '{"keep":"me"}'), go({ ...STATE, required: true }), go(STATE)],
  [inHome('state.json', '// a note\n{"theme":"dark","2":1,"1":2}'), go({ ...STATE, derive: 'merge', lines: true }), go({ ...STATE, derive: 'merge' })],
  [{ write: '/home/dev/.agent.json', text: '{"a":1}' }, go({ ...STATE, derive: 'merge', beside: true, lock: 'pass' })],
  [inHome('settings.json', '{"theme":"dark"}'), inHome('state.json', '{"a":1}'), go(SETTINGS, { ...STATE, lock: 'fail' }, NOTES), go(SETTINGS)],
  [inHome('state.json', '{"theme":"dark","a":1}'), go({ ...STATE, derive: 'discard', parts: 'all' }), inAccount('state.json', '{"theme":"light","a":1}'), go({ ...STATE, derive: 'discard', parts: 'all' }), inAccount('state.json', '{"theme":"light","a":2}'), go({ ...STATE, derive: 'discard', parts: 'all' })],
  // Half a pair, which a CLI writes when it cuts a text in the middle of a character. The file stays as it is.
  [inHome('state.json', '{"a":1}'), inAccount('state.json', '{"a":1,"login":"me","t":"\\ud83d"}'), go({ name: 'state.json', how: 'derive', derive: 'merge' })],
  [inHome('state.json', '{"t":"cut \\ud83d"}'), inAccount('state.json', '{"t":"cut \\ud83d"}'), go({ name: 'state.json', how: 'derive', derive: 'merge', required: true })],
];

/** The three files change by hand between the refreshes, which are of the same entries each time. */
function makeUp(choices: Choices): [Step[]] {
  const json = (): string => choices.one([
    () => JSON.stringify(Object.fromEntries(['model', 'theme', '7', 'list'].filter(() => choices.chance(60)).map((key) => [key, choices.one<unknown>(['a', 'b', 1.5, null, [1, { b: 1, a: 2 }]])]))),
    () => JSON.stringify({ servers: Object.fromEntries(['docs', 'search', 'mine'].filter(() => choices.chance(60)).map((key) => [key, { c: choices.one(['x', 'y']) }])) }),
    () => choices.one(['', '{}', '{ "half', 'text\n', 'text\r\n', '[1]']),
  ])();
  const entries: Entry[] = [
    { name: 'copied.json', how: 'copy', reportReplaced: choices.chance(80), required: choices.chance(30) },
    { name: 'text.md', how: 'text', text: choices.one(['import', 'fixed'] as const) },
    {
      name: 'derived.json',
      how: 'derive',
      derive: choices.one(['merge', 'kept', 'servers', 'discard', 'told'] as const),
      parts: choices.one([undefined, 'all', 'all', 'servers'] as const),
      keep: choices.chance(50),
      required: choices.chance(20),
      lock: choices.one([undefined, 'pass'] as const),
    },
  ];
  const place = (): string => `${choices.one([HOME, ACCOUNT])}/${choices.one(entries).name}`;
  return [Array.from({ length: 14 }, () => choices.weighted<Step>([
    [6, () => ({ write: place(), text: json() })],
    [1, () => ({ remove: place() })],
    [5, () => ({ refresh: entries })],
  ]))];
}

const PARTS: EntryParts[] = [
  {}, { a: 1 }, { a: 1, b: 2 }, { b: 2 }, { a: 9, b: 2 }, { b: 2, a: 1, extra: 7 }, { 2: 'x', 1: 'y', b: { z: [1, { d: null, c: 'q' }], a: '\u00e9"\n' } },
  { a: 1e21, b: 1.0, c: -0, d: 0.1, e: 1e-7 }, { '\u{1f600}': 1, '\uffee': 2 },
];
const records: Array<EntryRecord | undefined> = [undefined, null, ...PARTS.slice(0, 5).map(hashParts), { file: 'x' }];

type HomeStep =
  | { drop: true }
  | { adopt: Record<string, string> }
  | { set: string; to: string | null };

/** What the variables are after each step, and where each agent's home comes from. */
function inheritedHomes(accountsRoot: string, start: Record<string, string>, steps: HomeStep[]): unknown {
  const environment: NodeJS.ProcessEnv = { ...start };
  const agent = (name: string, homeEnvVars: string[]): HomeVariableSource => ({ name, accounts: { kind: 'folder', homeEnvVars } as unknown as HomeVariableSource['accounts'] });
  const sources = [agent('claude', ['HOME_VAR', 'OTHER_VAR']), agent('codex', ['OTHER_VAR', 'CODEX_VAR'])];
  resetInheritedAccountHomes();
  const answers = steps.map((step) => {
    let answer: string[] = [];
    if ('drop' in step) answer = dropInheritedAccountHomes(environment, accountsRoot, sources);
    else if ('adopt' in step) answer = adoptShellHomeVariables(environment, step.adopt, accountsRoot, sources);
    else if (step.to === null) delete environment[step.set];
    else environment[step.set] = step.to;
    return { answer, environment: Object.fromEntries(Object.entries(environment).sort(([left], [right]) => (left < right ? -1 : 1))), claude: defaultHomeOrigin('claude', ['HOME_VAR', 'OTHER_VAR'], environment), codex: defaultHomeOrigin('codex', ['OTHER_VAR', 'CODEX_VAR'], environment) };
  });
  return { names: folderHomeVariableNames(sources), answers };
}

function homes(root: string, own: string, inside: string): Array<[string, Record<string, string>, HomeStep[]]> {
  return [
    [root, {}, [{ drop: true }, { adopt: {} }]],
    [root, { HOME_VAR: inside }, [{ drop: true }, { drop: true }, { adopt: { HOME_VAR: own } }, { set: 'HOME_VAR', to: null }]],
    [root, { HOME_VAR: `  ${inside}  `, OTHER_VAR: root, CODEX_VAR: own }, [{ drop: true }]],
    [root, { HOME_VAR: own, OTHER_VAR: 'config/accounts/claude/2', CODEX_VAR: `${root}2` }, [{ drop: true }, { adopt: { HOME_VAR: `${own}2` } }]],
    [root, { HOME_VAR: ' ' }, [{ adopt: { HOME_VAR: ` ${own} `, OTHER_VAR: 'relative', CODEX_VAR: inside } }, { set: 'HOME_VAR', to: ' ' }, { set: 'CODEX_VAR', to: own }]],
    [root, { OTHER_VAR: inside }, [{ drop: true }, { adopt: { OTHER_VAR: own, CODEX_VAR: ' ' } }]],
  ];
}

const insides = (paths: string[]): Array<[string, string]> => paths.flatMap((child) => paths.map((parent): [string, string] => [child, parent]));

export default {
  'account-folder-refresh': { call: refreshes, inputs: [...byHand.map((steps): [Step[]] => [steps]), ...scripts(70, makeUp)], files: {}, now: NOW, platform: 'linux' as const },
  'home-record-parts': {
    call: (parts: EntryParts) => ({
      hashes: hashParts(parts),
      order: Object.keys(hashParts(parts)),
      whole: wholeFileJsonHash(parts),
      isWhole: records.map(isWholeFileRecord),
      replaced: records.map((recorded) => PARTS.map((next) => countReplaced(recorded, parts, next))),
      own: records.flatMap((recorded) => (recorded === undefined ? [] : [PARTS.map((home) => [...accountOwnParts(recorded, parts, home)])])),
    }),
    inputs: PARTS.map((parts): [EntryParts] => [parts]),
  },
  'home-record-file-parts': {
    call: (text: string) => { const parts = fileParts(text); return [parts, hashParts(parts)]; },
    inputs: ['', '{}', 'null', '[1, 2.50]', '# Notes\r\nline\r\n', '# Notes\nline\n', 'a\rb', `${mark}{"a":1}`, `${mark}text`, '{"b":1,"a":[]}', '{"a":1,"a":2}'].map((text): [string] => [text]),
  },
  'home-record-save': {
    call: (sets: Array<[string, EntryRecord]>, home: string | null) => {
      const record = loadHomeRecord(ACCOUNT);
      const before = [record.linkedHome(), ...sets.map(([entry]) => record.get(entry) ?? null)];
      for (const [entry, held] of sets) record.set(entry, held);
      if (home !== null) record.setLinkedHome(home);
      record.save();
      return before;
    },
    inputs: ([
      [[], null], [[], '/home/dev'], [[], ''], [[['a', null]], null], [[['a', { file: 'x' }]], '/linked'], [[['9', { 2: 'x', 1: 'y' }], ['a', {}]], '/linked'],
    ] as Array<[Array<[string, EntryRecord]>, string | null]>),
    files: { [`${ACCOUNT}/${RECORD}`]: '{"version":1.0,"entries":{"a":{"file":"x"}},"linkedHome":"/linked"}' },
    now: NOW,
    platform: 'linux' as const,
  },
  'inherited-homes-linux': { call: inheritedHomes, inputs: homes('/config/accounts', '/home/dev/my-agent', '/config/accounts/claude/2'), files: {}, platform: 'linux' as const },
  'inherited-homes-win32': { call: inheritedHomes, inputs: homes('C:\\config\\accounts', 'D:\\my-agent', 'c:/Config/Accounts/claude/2'), files: {}, platform: 'win32' as const },
  'folder-inside-linux': { call: (child: string, parent: string) => isInsideOrSame(child, parent), inputs: insides(['/a', '/a/', '/a/b', '/a/..b', '/a/../b', '/A', '/ab', '/']), files: {}, platform: 'linux' as const },
  'folder-inside-win32': { call: (child: string, parent: string) => isInsideOrSame(child, parent), inputs: insides(['C:\\a', 'c:/A/', 'C:\\a\\b', 'C:\\a\\..b', 'C:\\a\\..', 'D:\\a', '\\\\server\\share\\a']), files: {}, platform: 'win32' as const },
  'long-path-prefix': {
    call: withoutLongPathPrefix,
    inputs: ['\\\\?\\C:\\Users\\dev', '\\\\?\\UNC\\server\\share\\x', '\\\\?\\unc\\server', '\\\\?\\UNC', 'C:\\Users\\dev', '/home/dev', '\\\\server\\share', '\\\\?\\', '\\\\?\\\u00e9\u00e9\u00e9'].map((target): [string] => [target]),
  },
  'accounts-root': { call: accountsRootOf, inputs: [['/home/dev/.config/kangentic'], ['/config/']], platform: 'linux' as const },
};
