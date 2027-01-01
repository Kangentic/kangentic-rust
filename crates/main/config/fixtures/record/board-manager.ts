// The manager of a board's files, over files in memory and a real database. The file watcher, the timers and the
// host are stand-ins, so a list of steps says when each of them does something.
import nodeFs from 'node:fs';
import { BoardConfigManager, boardConfigReporter } from '../../../../../src/main/config/board-config-manager';
import { setBoardPriorityLevelLookup } from '../../../../../src/main/config/board-config/priority-levels';
import { PATHS } from '../../../../../src/main/config/paths';
import { closeProjectDb, getProjectDb } from '../../../../../src/main/db/database';
import { FileWatcher } from '../../../../../src/main/pty/readers/file-watcher';
import { setRemoteProjectLookup } from '../../../../../src/main/remote/host-paths';
import { HOST_TEAM_FILE_MAX_BYTES, setRemoteTeamFileHost } from '../../../../../src/main/remote/remote-board-config';
import { englishText } from '../../../../../src/shared/i18n/english';
import { changes, snapshot } from './board-database';

type Json = unknown;
type Row = Record<string, Json>;
type Name = 'team' | 'local';
/**
 * What a list does before the steps that are recorded. `remote` puts the project on a host, and `ephemeral` makes
 * the manager of a throwaway window. `sql` changes the database, `file` is an edit by somebody else (null takes the
 * file away), `crlf` gives the team's file the line ends of Windows, `busy` is a file that another program holds, and `full` a disk that takes no more. `host` is the team's file there, `answers` what the host
 * does with a request, `hold` keeps its next answer back, and `release` lets the held ones go.
 */
type Quiet =
  | ['remote'] | ['ephemeral'] | ['attach'] | ['sql', ...string[]] | ['file', Name, string | null] | ['crlf'] | ['busy', Name, string | null]
  | ['full', boolean] | ['host', string | null] | ['answers', 'yes' | 'nothing' | 'no reads' | 'no writes' | 'too much'] | ['hold', 'read' | 'write'];
/** `changed` is the watcher seeing an edit, and `wait` lets time pass. Each of these takes a millisecond more. */
export type Step = Quiet | ['release'] | ['changed', Name] | ['wait', number] | ['call', string, ...Json[]];

const NOW = '2026-12-23T09:08:07.654Z';
const PROJECT = 'p';
const FOLDER = '/data/test-projects/one';
const FILES = { team: `${FOLDER}/kangentic.json`, local: `${FOLDER}/kangentic.local.json` };

const bytesOf = () => (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles.files;
/** Past the stand-in for the disk, so that a busy file can be read here. */
const read = (name: Name): string | null => Map.prototype.get.call(bytesOf(), FILES[name])?.toString('utf8') ?? null;
const readBoth = () => ({ team: read('team'), local: read('local') });

/** The parser's words for a file that is no JSON are its own. */
function withoutParserText(value: Json, messages: Set<string>): Json {
  if (typeof value === 'string') return [...messages].reduce((text, message) => text.replaceAll(message, 'NOT JSON'), value);
  if (Array.isArray(value)) return value.map((item) => withoutParserText(item, messages));
  if (value && typeof value === 'object') return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, withoutParserText(item, messages)]));
  return value;
}

/** Everything that is waiting for an answer that is there gets it. */
const settled = async () => {
  for (let round = 0; round < 3; round += 1) await new Promise((resolve) => { setImmediate(resolve); });
};

export async function run(steps: Step[]): Promise<Json> {
  Object.assign(PATHS, { configDir: '/data', projectDb: () => ':memory:' });
  closeProjectDb(PROJECT);
  setBoardPriorityLevelLookup(null);
  nodeFs.mkdirSync(FOLDER, { recursive: true });
  const db = getProjectDb(PROJECT);
  const events: Json[] = [];
  const manager = Object.assign(new BoardConfigManager({ ephemeral: steps.some(([step]) => step === 'ephemeral') }), { fingerprint: 'me' });
  // A later version has a list of listeners, and its recorder uses this one.
  const { onApplied } = manager as unknown as { onApplied?: (listener: () => void) => void };
  if (onApplied) onApplied.call(manager, () => events.push(['applied']));
  else manager.setOnConfigApplied(() => events.push(['applied']));
  Object.assign(boardConfigReporter, { report: (_error: Json, { tags }: { tags: { stage: string } }) => { events.push(['report', tags.stage]); return true; } });
  const window = { isDestroyed: () => false, webContents: { send: (channel: string, ...values: Json[]) => events.push([channel.replace('boardConfig:', ''), ...values]) } };

  const started = Date.now();
  let now = 0;
  let timers: { id: number; at: number; every: number | null; work: () => void }[] = [];
  let lastTimer = 0;
  const later = (work: () => void, delay: number, every: number | null) => { timers.push({ id: ++lastTimer, at: now + delay, every, work }); return lastTimer; };
  const cancel = (id: number) => { timers = timers.filter((timer) => timer.id !== id); };
  const { setTimeout, clearTimeout, setInterval, clearInterval } = globalThis;
  const real = { setTimeout, clearTimeout, setInterval, clearInterval };
  Object.assign(globalThis, {
    setTimeout: (work: () => void, delay: number) => later(work, delay, null),
    setInterval: (work: () => void, delay: number) => later(work, delay, delay),
    clearTimeout: cancel,
    clearInterval: cancel,
  });
  Date.now = () => started + now;
  const wait = async (time: number) => {
    await settled();
    const until = now + time;
    for (;;) {
      const [next] = timers.filter((timer) => timer.at <= until).sort((left, right) => left.at - right.at || left.id - right.id);
      if (!next) break;
      now = next.at;
      if (next.every === null) cancel(next.id);
      else next.at += next.every;
      next.work();
      await settled();
    }
    now = until;
  };

  const watchers: { filePath: string; closed: boolean; onChange: () => void }[] = [];
  Object.assign(FileWatcher.prototype, { setupWatcher() { watchers.push(this as never); }, startPolling() {} });
  const busy = new Map<string, string>();
  bytesOf().get = function (this: Map<string, Buffer>, file: string) {
    const code = busy.get(file);
    if (code) throw Object.assign(new Error(code), { code });
    return Map.prototype.get.call(this, file);
  };
  let isFull = false;
  bytesOf().set = function (this: Map<string, Buffer>, file: string, bytes: Buffer) {
    if (isFull) throw Object.assign(new Error('NOT WRITTEN'), { code: 'ENOSPC' });
    return Map.prototype.set.call(this, file, bytes);
  };

  let hostText: string | null = null;
  let answers = 'yes';
  let asked: Json[] = [];
  const held: Record<'read' | 'write', number> = { read: 0, write: 0 };
  let releases: (() => void)[] = [];
  const passed = async (kind: 'read' | 'write') => {
    if (held[kind] === 0) return;
    held[kind] -= 1;
    await new Promise<void>((resolve) => { releases.push(resolve); });
  };
  const isRemote = steps.some(([step]) => step === 'remote');
  setRemoteProjectLookup((folder) => (isRemote && folder === FOLDER ? { hostId: 'host', path: '/home/dev/app/' } as never : null));
  setRemoteTeamFileHost({
    readFile: async (hostId, file) => {
      asked.push(['read', now, hostId, file]);
      if (answers === 'nothing' || answers === 'no reads') throw new Error('link is down');
      const content = answers === 'too much' ? 'x'.repeat(HOST_TEAM_FILE_MAX_BYTES) : hostText;
      await passed('read');
      return { exists: content !== null, content };
    },
    writeFiles: async (_hostId, [{ path: file, content, expect }]) => {
      asked.push(['write', now, expect ?? null, content]);
      if (answers === 'nothing' || answers === 'no writes') throw new Error('link is down');
      await passed('write');
      if (answers === 'no writes') throw new Error('link dropped on the way');
      if (hostText !== expect) return { written: 0, conflicts: [file] };
      hostText = content;
      return { written: 1 };
    },
  });

  const parserMessages = new Set<string>();
  const notice = (text: string | null) => {
    try {
      JSON.parse(text ?? '{}');
    } catch (error) {
      parserMessages.add((error as Error).message);
    }
  };
  const call = (method: string, values: Json[]): Json => {
    const target = manager as unknown as Record<string, (...values: Json[]) => Json>;
    const reason = () => { const blocked = manager.teamReconcileBlockedReason(); return blocked && englishText(blocked); };
    const calls: Record<string, () => Json> = {
      applyConfig: () => { const { warnings, applied } = manager.applyConfig(PROJECT, FOLDER); return { warnings, applied }; },
      applyConfigFromContent: () => { notice(values[0] as string | null); return manager.applyConfigFromContent(PROJECT, values[0] as string | null); },
      applyFileChange: () => manager.applyFileChange(PROJECT, FOLDER).warnings,
      readyForReconcile: () => manager.readyForReconcile() !== undefined,
      rememberHostTeamFile: () => manager.rememberHostTeamFile(FOLDER, values[0] as string | null),
      writeBackForProject: () => manager.writeBackForProject(PROJECT, FOLDER),
      removeLocalColumn: () => manager.removeLocalColumn(PROJECT, FOLDER, values[0] as string),
      // These came later.
      removeLocalColumns: () => target.removeLocalColumns(PROJECT, FOLDER, values[0]),
      assertTeamFileReadable: () => target.assertTeamFileReadable(FOLDER),
      assertLocalColumnsCopyable: () => target.assertLocalColumnsCopyable(PROJECT, FOLDER),
      teamColumnsOfBoard: () => target.teamColumnsOfBoard(PROJECT, FOLDER, values[0]),
      // Whoever makes the board calls it in the same transaction.
      copyLocalColumns: () => db.transaction(() => target.copyLocalColumns(PROJECT, FOLDER, values[0], values[1]))(),
      setStopScript: () => manager.setStopScript(FOLDER, values[0] as string | null),
      setBoardProfiles: () => target.setBoardProfiles(values[0], FOLDER),
      setPrompts: () => target.setPrompts(values[0], values[1], FOLDER),
      getLastWarnings: () => manager.getLastWarnings(PROJECT),
      getStopScript: () => manager.getStopScriptForPath(FOLDER),
      // Every reader at once.
      read: () => [
        manager.existsForPath(FOLDER),
        manager.getDefaultBaseBranchForPath(FOLDER) ?? null,
        manager.getStopScriptForPath(FOLDER),
        manager.getServeForPath(FOLDER),
        manager.getBoardProfiles(FOLDER),
        manager.getShortcutsForPath(FOLDER),
        [manager.getPromptEntriesForPath(FOLDER).team, manager.getPromptEntriesForPath(FOLDER).local ?? null],
      ],
      readActive: () => [manager.exists(), reason(), manager.getDefaultBaseBranch() ?? null, manager.getBoardProfiles(), manager.getShortcuts(), manager.loadTeamConfig(), manager.loadLocalOverrides(), manager.getEffectiveConfig()],
    };
    const answer = calls[method] ? calls[method]() : target[method](...values);
    return answer ?? null;
  };

  const quiet: Record<string, (...values: never[]) => void> = {
    remote: () => {},
    ephemeral: () => {},
    attach: () => manager.attach(PROJECT, FOLDER, window as never),
    sql: (...statements: string[]) => { for (const statement of statements) db.exec(statement); },
    file: (name: Name, text: string | null) => {
      if (text === null) nodeFs.unlinkSync(FILES[name]);
      else nodeFs.writeFileSync(FILES[name], text);
      notice(text);
    },
    crlf: () => nodeFs.writeFileSync(FILES.team, (read('team') ?? '').replaceAll('\n', '\r\n')),
    busy: (name: Name, code: string | null) => { if (code === null) busy.delete(FILES[name]); else busy.set(FILES[name], code); },
    full: (value: boolean) => { isFull = value; },
    host: (text: string | null) => { hostText = text; notice(text); },
    answers: (kind: string) => { answers = kind; },
    hold: (kind: 'read' | 'write') => { held[kind] += 1; },
  };

  const recorded: Json[] = [];
  try {
    for (const [step, ...values] of structuredClone(steps) as [string, ...Json[]][]) {
      if (quiet[step]) {
        quiet[step](...values as never[]);
        continue;
      }
      const [files, rows] = [readBoth(), snapshot(db)];
      let answer: Json = null;
      if (step === 'wait') await wait(values[0] as number);
      else if (step === 'release') releases.splice(0).forEach((release) => release());
      else if (step === 'changed') {
        for (const watcher of watchers.filter(({ closed, filePath }) => !closed && filePath.replaceAll('\\', '/') === FILES[values[0] as Name])) watcher.onChange();
      } else {
        try {
          answer = call(String(values[0]), values.slice(1));
        } catch (error) {
          answer = ['threw', (error as Error).message];
        }
      }
      await wait(1);
      const written = Object.entries(readBoth()).filter(([name, text]) => files[name as Name] !== text);
      const result = [withoutParserText(answer, parserMessages), withoutParserText(events.splice(0), parserMessages), Object.fromEntries(written), changes(rows, snapshot(db))];
      recorded.push(isRemote ? [...result, asked] : result);
      asked = [];
    }
  } finally {
    Object.assign(globalThis, real);
    closeProjectDb(PROJECT);
  }
  return recorded;
}

const text = (value: Json) => `${JSON.stringify(value, null, 2)}\n`;
const toDo = { id: 'todo', name: 'To Do', role: 'todo' };
const done = { id: 'done', name: 'Done', role: 'done' };
const build = { id: 'build', name: 'Build', color: '#ff0000' };
const review = { id: 'review', name: 'Review', color: '#00ff00' };
const say = { name: 'Say', type: 'send_message', message: '/go' };
const team = (rest: Row = {}, ...columns: Json[]) => text({ version: 1, columns: [toDo, ...columns, done], ...rest });
const local = (rest: Row, ...columns: Json[]) => text({ ...(columns.length > 0 ? { columns } : {}), ...rest });
const small = team({}, build, review);

const edit = "UPDATE swimlanes SET description = 'edited' WHERE id = 'build'";
const unreadable = ['{ "columns": [', '[1]', 'null', '"text"', '<<<<<<< HEAD\n{}\n'];
const settings = {
  version: 1,
  columns: [toDo, build, done],
  defaultBaseBranch: 'main',
  stopScript: '  npm stop ',
  serve: { command: 'npm start', url: 'http://localhost:1' },
  profiles: [{ id: 'fast', name: 'Fast', columns: { build: { later: 1 } }, later: true }, null, 'text', { name: 'No id' }],
  shortcuts: [{ id: 'a', label: 'A', command: 'a' }, { id: 'b', label: 'B', command: 'b' }, { label: 'none', command: 'c' }],
  prompts: [{ id: 'one', name: 'One', message: 'Hi' }, 5, { ref: 'later' }],
  later: { kept: true },
};
const own = {
  defaultBaseBranch: 'mine',
  stopScript: '',
  serve: { command: 'mine', url: 'http://localhost:2' },
  profiles: [{ id: 'fast', name: 'Mine' }, { id: 'own', name: 'Own' }],
  shortcuts: [{ id: 'b', label: 'My B', command: 'mb' }, { id: 'c', label: 'C', command: 'c' }, { label: 'mine', command: 'm' }],
  prompts: [],
};

/** The same steps on the open project, and on one that is not. */
const both = (...steps: Step[]): Step[][] => [steps, [['attach'], ...steps]];

const setters: Step[][] = [
  [['call', 'setDefaultBaseBranch', 'next'], ['call', 'setDefaultBaseBranch', 'next']],
  [['call', 'setStopScript', ' stop now '], ['call', 'setStopScript', 'stop now'], ['call', 'setStopScript', null], ['call', 'setStopScript', '  ']],
  [['call', 'setBoardProfiles', [{ name: 'New', columns: {}, later: 1 }, { id: '', name: 'Empty' }, { id: 'x', name: 'X' }]], ['call', 'setBoardProfiles', [{ id: 'x', name: 'X' }]], ['call', 'setBoardProfiles', []], ['call', 'setBoardProfiles', []]],
  ...(['team', 'local'] as const).flatMap((name): Step[][] => [
    [['call', 'setShortcuts', [{ id: 's', label: 'S', command: 's', icon: 'x' }, { label: 'T', command: 't' }], name], ['call', 'setShortcuts', [{ id: 's', label: 'S', command: 's' }], name], ['call', 'setShortcuts', [], name], ['call', 'setShortcuts', [], name]],
    [['call', 'setPrompts', [{ id: 'one', name: 'One', message: 'Hi' }], name], ['call', 'setPrompts', [{ id: 'one', name: 'One', message: 'Hi' }], name], ['call', 'setPrompts', [], name], ['call', 'setPrompts', [], name]],
  ]),
];

/** A shortcut that somebody wrote by hand. The window hands back all of it, and a save keeps four members in one order. */
const byHand: Step[][] = (['team', 'local'] as const).map((name): Step[] => {
  const written = { command: 's', later: { deep: [1] }, id: 's', label: 'S' };
  const shortcuts = [written, { label: 'T', id: 't', command: 't' }];
  return [
    ['attach'], ['file', name, name === 'team' ? team({ shortcuts }, build) : text({ version: 1, shortcuts })],
    ['call', 'setShortcuts', [{ label: 'T', id: 't', command: 't' }, { ...written, label: 'Changed', icon: 'x' }], name],
  ];
});

/** What a later version answers otherwise. `fixtures/newer/record.ts` plays these. */
export const laterLists: Step[][] = [
  [['file', 'team', text({ version: 7, prompts: [] })], ['call', 'setPrompts', [{ id: 'one', name: 'One', message: 'Hi' }], 'team']],
  ...both(['file', 'team', team({ version: 99 }, { ...build, later: 1 })], ['call', 'applyConfig'], ['sql', edit], ['call', 'writeBackForProject']),
  [['file', 'team', team({ version: 99 }, build)], ['file', 'local', '['], ['call', 'applyConfig']],
];

const lists: Step[][] = [
  // What is read.
  ...[[null, null], [text(settings), null], [text(settings), text(own)], [null, text({ ...own, stopScript: ' mine ' })], ['', ''], [`\uFEFF${text(settings)}`, `\uFEFF${text(own)}`], [text({ version: 1, defaultBaseBranch: 'x', stopScript: 5, profiles: 'x', shortcuts: {}, prompts: null, serve: 'x' }), text({ prompts: null, shortcuts: null })], [text({ version: 1, profiles: { fast: { id: 'fast', name: 'Fast' } } }), text({ profiles: { own: { id: 'own' } } })], ...unreadable.map((broken) => [broken, text(own)]), [text(settings), '[1]']]
    .flatMap(([teamText, localText]): Step[][] => {
      const files = [['team', teamText], ['local', localText]].filter(([, content]) => content !== null).map(([name, content]): Step => ['file', name as Name, content as string]);
      return [[...files, ['call', 'read']], [['attach'], ...files, ['call', 'readActive'], ['call', 'read']]];
    }),
  // What was read is kept until something says that it changed.
  [['attach'], ['file', 'team', text(settings)], ['call', 'getDefaultBaseBranch'], ['file', 'team', team({ defaultBaseBranch: 'other' })], ['call', 'getDefaultBaseBranch'], ['changed', 'team'], ['call', 'getDefaultBaseBranch']],

  // The settings, on every kind of file.
  ...setters.flatMap((steps) => [null, '', text(settings), text({ version: 9, later: 1 })].flatMap((teamText) => both(...(teamText === null ? [] : [['file', 'team', teamText] as Step]), ...steps))),
  ...setters.flatMap((steps) => [text(own), '{ "stopScript": '].map((localText): Step[] => [['attach'], ['file', 'team', text(settings)], ['file', 'local', localText], ...steps])),
  ...setters.map(([step]): Step[] => [['attach'], ['file', 'team', '[1]'], step]),
  ...byHand,
  [['file', 'team', text({ version: 'x' })], ['call', 'setPrompts', [{ id: 'one', name: 'One', message: 'Hi' }], 'team']],

  // A file that says so already is left alone, and not when it starts with a byte order mark.
  ...both(...['', '\uFEFF'].flatMap((mark): Step[] => [['file', 'team', mark + text({ version: 1, stopScript: 'stop' })], ['call', 'setStopScript', 'stop']])),
  // The prompts are saved with their keys as they come, and so is a starter that was removed.
  ...(['team', 'local'] as const).map((name): Step[] => [['call', 'setPrompts', [{ id: 'one', name: 'One', icon: 'star', message: 'Hi' }, { id: 'starter', removed: true }, { message: 'Hi', later: 1, name: 'Two', id: 'two' }], name], ['call', 'read']]),

  // Applied, edited in the app, and written back.
  ...both(['file', 'team', small], ['call', 'applyConfig'], ['call', 'writeBackForProject'], ['sql', edit], ['call', 'writeBackForProject'], ['call', 'writeBackForProject'], ['call', 'exportFromDb']),
  [['call', 'writeBackForProject']],
  [['file', 'team', ''], ['call', 'applyConfig'], ['call', 'writeBackForProject']],
  [['call', 'exportFromDb'], ['call', 'writeBack'], ['wait', 600], ['call', 'applyConfigOnOpen']],

  // The local file's own fields, and what is left once they are gone.
  ...both(
    ['file', 'team', small],
    ['file', 'local', local({ later: 1 }, { id: 'build', color: '#0000ff', maxAgents: 3, description: 'mine', automations: { onEnter: [say] }, later: 1 }, { id: 'gone', color: 'x' })],
    ['call', 'applyConfig'],
    ['sql', "UPDATE swimlanes SET color = '#123456', max_agents = 4 WHERE id = 'build'"],
    ['call', 'writeBackForProject'],
    ['file', 'local', local({}, { id: 'build', description: null, color: null })],
    ['call', 'writeBackForProject'],
    ['call', 'applyConfig'],
    ['call', 'writeBackForProject'],
    ['file', 'local', null],
    ['call', 'applyConfig'],
  ),
  // The team's file sets one of them too, by its old key.
  [['file', 'team', team({}, { ...build, autoCommand: '/old', maxAgents: 2 })], ['file', 'local', local({}, { id: 'build', automations: { onEnter: [say] }, maxAgents: 3, planExitTarget: 'Done' })], ['call', 'applyConfig'], ['file', 'local', '{}'], ['call', 'applyConfig']],
  // A local file that breaks leaves what it set.
  [['file', 'team', small], ['file', 'local', local({}, { id: 'build', maxAgents: 3 })], ['call', 'applyConfig'], ['file', 'local', '{'], ['call', 'applyConfig'], ['call', 'writeBackForProject'], ['call', 'removeLocalColumn', 'build'], ['file', 'local', '{}'], ['call', 'applyConfig']],
  // A deleted column.
  ...both(['file', 'team', small], ['file', 'local', local({ later: 1 }, { id: 'build', maxAgents: 3 }, null, 'text', { name: 'No id' })], ['call', 'applyConfig'], ['call', 'removeLocalColumn', 'gone'], ['call', 'removeLocalColumn', 'build'], ['wait', 1100], ['call', 'writeBackForProject']),
  // The team's file is opened again after a column was deleted: with what the user's own file said of it, and without.
  ...both(['file', 'team', small], ['file', 'local', local({}, { id: 'build', name: 'Build', maxAgents: 3 })], ['call', 'applyConfig'], ['sql', "DELETE FROM swimlanes WHERE id = 'build'"], ['call', 'removeLocalColumn', 'build'], ['call', 'writeBackForProject'], ['call', 'applyConfig']),
  ...[null, '{}', '{ "columns": "text" }'].map((content): Step[] => [...(content === null ? [] : [['file', 'local', content] as Step]), ['call', 'removeLocalColumn', 'build']]),

  // Files that are applied and not written, or neither.
  ...[...unreadable, team({}, { id: 'build' }), team({}, build, build), text({ version: 1, columns: 'text' }), text({ version: 1, columns: null }), text({ version: 1 }), text({ version: 5, columns: [toDo, { ...build, automations: { onEnter: [{ ...say, condition: 5, filter: 'x' }] } }, done] })]
    .flatMap((content) => both(['file', 'team', content], ['call', 'applyConfig'], ['sql', edit], ['call', 'writeBackForProject'])),
  [['file', 'team', '['], ['file', 'local', '['], ['call', 'applyConfig'], ['call', 'writeBackForProject']],

  // The text of a file that is not in a folder yet.
  ...[null, ' \n', '[1]', '{', small, team({ defaultBaseBranch: 'dev' }, { ...build, permissionStrategy: 'plan' }), team({ defaultBaseBranch: ' ' }), team({ defaultBaseBranch: 5 }), team({}, { id: 'build' })].map((content): Step[] => [['call', 'applyConfigFromContent', content]]),

  // The watcher and the timers.
  [
    ['attach'],
    ['file', 'team', small],
    ['call', 'applyConfigOnOpen'],
    ['changed', 'team'],
    ['changed', 'local'],
    ['file', 'team', team({}, build)],
    ['changed', 'team'],
    ['changed', 'team'],
    ['call', 'applyFileChange'],
    ['call', 'getLastWarnings'],
    ['changed', 'team'],
    ['file', 'team', null],
    ['changed', 'team'],
    ['call', 'exportFromDb'],
    ['changed', 'team'],
  ],
  // The user's own file applies at once, and the team's follows half a second later.
  [
    ['attach'],
    ['file', 'team', small],
    ['call', 'applyConfigOnOpen'],
    ['file', 'local', local({}, { id: 'build', maxAgents: 3 })],
    ['changed', 'local'],
    ['call', 'getLastWarnings'],
    ['wait', 490],
    ['call', 'writeBack'],
    ['wait', 490],
    ['wait', 20],
    ['file', 'local', '['],
    ['changed', 'local'],
    ['file', 'local', null],
    ['changed', 'local'],
    ['wait', 600],
  ],
  // The app's own write of the user's file is no change to apply.
  [['attach'], ['file', 'team', small], ['file', 'local', local({}, { id: 'build', maxAgents: 3 })], ['call', 'applyConfigOnOpen'], ['sql', "UPDATE swimlanes SET max_agents = 4 WHERE id = 'build'"], ['call', 'exportFromDb'], ['changed', 'local'], ['wait', 1100], ['changed', 'local']],
  // With no team's file there is nothing to write back to.
  [['attach'], ['file', 'local', local({}, { id: 'build', maxAgents: 3 })], ['changed', 'local'], ['wait', 600]],
  // For a second after a write, a change of the team's file counts as that write.
  [
    ['attach'],
    ['file', 'team', small],
    ['call', 'applyConfigOnOpen'],
    ['call', 'exportFromDb'],
    ['wait', 1100],
    ['call', 'setDefaultBaseBranch', 'next'],
    ['file', 'team', small],
    ['changed', 'team'],
    ['wait', 900],
    ['changed', 'team'],
    ['wait', 200],
    ['changed', 'team'],
  ],
  [['attach'], ['file', 'team', small], ['call', 'applyConfigOnOpen'], ['call', 'writeBack'], ['call', 'detach'], ['wait', 600], ['call', 'readActive'], ['call', 'writeBack'], ['call', 'setDefaultBaseBranch', 'x'], ['wait', 600]],

  // A file whose columns are refused is still written by a save of a setting, and keeps those columns.
  ...setters.map(([step]): Step[] => [['attach'], ['file', 'team', team({}, { id: 'build' })], ['call', 'applyConfig'], step, ['call', 'read']]),
  // A checkout takes the file away for a moment.
  [['attach'], ['file', 'team', small], ['call', 'applyConfigOnOpen'], ['wait', 1100], ['file', 'team', null], ['changed', 'team'], ['file', 'team', team({}, { ...build, description: 'theirs' }, review)], ['changed', 'team'], ['call', 'applyFileChange'], ['call', 'read']],
  // A rebase writes it twenty times. Each text is told once, the last one is applied, and nothing is written back.
  [
    ['attach'], ['file', 'team', small], ['call', 'applyConfigOnOpen'], ['wait', 1100],
    ...Array.from({ length: 20 }, (_, index): Step[] => [['file', 'team', team({}, { ...build, description: `commit ${index}` }, review)], ['changed', 'team']]).flat(),
    ['changed', 'team'], ['call', 'applyFileChange'], ['wait', 1100],
  ],
  // The line ends of Windows are no change of the board.
  [['attach'], ['file', 'team', small], ['call', 'applyConfigOnOpen'], ['call', 'exportFromDb'], ['wait', 1100], ['crlf'], ['changed', 'team'], ['call', 'exportFromDb'], ['call', 'setDefaultBaseBranch', 'next']],
  // A base branch that is an empty text.
  [['attach'], ['file', 'team', small], ['call', 'setDefaultBaseBranch', ''], ['call', 'readActive'], ['call', 'read']],
  [['attach'], ['file', 'team', text({ ...settings, defaultBaseBranch: '' })], ['call', 'readActive'], ['call', 'read']],
  [['attach'], ['file', 'team', text(settings)], ['file', 'local', text({ defaultBaseBranch: '' })], ['call', 'readActive'], ['call', 'read']],
  // The user's own value was taken out of the local file while the app was closed. The database still has it.
  ...both(['file', 'team', small], ['call', 'applyConfig'], ['sql', "UPDATE swimlanes SET max_agents = 3, description = 'mine' WHERE id = 'build'"], ['file', 'local', local({}, { id: 'build' })], ['call', 'applyConfig'], ['call', 'writeBackForProject']),
];

// The team's file on a host.
const theirs = team({ stopScript: 'theirs' }, build);
const editTo = (value: string): Step => ['sql', `UPDATE swimlanes SET description = '${value}' WHERE id = 'build'`];
const save: Step = ['call', 'exportFromDb'];
const saveAny: Step = ['call', 'writeBackForProject'];
const show: Step = ['call', 'readActive'];
const poll: Step = ['wait', 2000];
/** An open project whose file was applied and written back once. */
const open: Step[] = [['remote'], ['host', small], ['attach'], ['call', 'readyForReconcile'], ['call', 'applyConfigOnOpen'], save];

const hostLists: Step[][] = [
  // An open, and changes made there.
  [['remote'], ['host', small], ['attach'], show, ['call', 'readyForReconcile'], show, ['call', 'applyConfigOnOpen'], save, poll, ['host', theirs], poll, poll, ['call', 'applyFileChange'], show, ['host', null], poll, show, ['host', theirs], poll],
  [['remote'], ['attach'], ['call', 'readyForReconcile'], ['call', 'applyConfigOnOpen'], save, poll],
  [['remote'], ['host', '\n'], ['call', 'rememberHostTeamFile', '\n'], ['call', 'read'], saveAny],
  [['remote'], ['host', '[1,'], ['call', 'rememberHostTeamFile', '[1,'], saveAny, ['call', 'rememberHostTeamFile', null], saveAny],
  // A change of the user's own file, and the settings, which keep to their own files.
  [...open, ['file', 'local', local({}, { id: 'build', maxAgents: 3 })], ['changed', 'local'], ['changed', 'team'], ['wait', 600]],
  ...setters.map((steps): Step[] => [...open, ...steps]),
  [['remote'], ['host', small], ['attach'], ['call', 'setDefaultBaseBranch', 'next'], ['call', 'setDefaultBaseBranch', 'next']],

  // A host that is away when the project is opened. The file is applied once it answers.
  [['remote'], ['host', small], ['answers', 'nothing'], ['attach'], ['call', 'readyForReconcile'], show, ['call', 'applyConfigOnOpen'], save, saveAny, poll],
  [['remote'], ['host', small], ['answers', 'nothing'], ['attach'], ['call', 'readyForReconcile'], show, ['answers', 'yes'], poll, show, poll, poll],
  [['remote'], ['answers', 'nothing'], ['attach'], ['call', 'readyForReconcile'], ['answers', 'yes'], poll, poll],
  [['remote'], ['file', 'local', '{'], ['answers', 'nothing'], ['attach'], ['call', 'readyForReconcile'], ['answers', 'yes'], poll, poll],
  [['remote'], ['host', team({ actions: [{ name: 'X', config: {} }] }, build)], ['answers', 'nothing'], ['attach'], ['answers', 'yes'], poll, poll],
  [...open, ['call', 'detach'], ['host', theirs], ['hold', 'read'], ['attach'], poll, ['release'], poll],
  [...open, ['call', 'detach'], ['host', theirs], ['answers', 'nothing'], ['attach'], ['call', 'readyForReconcile'], ['answers', 'yes'], poll],

  // Writes go one after the other, and each expects the text of the one before.
  [...open, ['hold', 'write'], editTo('first'), save, editTo('second'), save, poll, ['release'], poll],
  // Somebody else's text wins, the write behind it is dropped, and so is a change made while that text is read.
  [...open, ['hold', 'write'], editTo('first'), save, editTo('second'), save, ['host', theirs], ['release'], show, editTo('third'), save],
  [...open, ['hold', 'write'], editTo('first'), save, ['host', theirs], ['hold', 'read'], ['release'], editTo('second'), save, ['release'], show],
  [...open, ['hold', 'write'], editTo('first'), save, ['host', null], ['release'], show, save],
  [...open, ['call', 'detach'], ['call', 'read'], ['hold', 'write'], ['wait', 100], editTo('first'), saveAny, ['host', theirs], ['release'], ['call', 'read']],
  // The host is gone after a conflict, or the file has grown too large.
  [...open, ['hold', 'write'], editTo('first'), save, ['host', 'x'], ['release'], save, show],
  ...(['no reads', 'too much'] as const).map((kind): Step[] => [...open, editTo('first'), ['host', theirs], ['answers', kind], save, show, save, ['answers', 'yes'], poll, show]),

  // A read that began before a write, or during one, says nothing new.
  [...open, ['hold', 'read'], poll, editTo('first'), save, ['release'], ['call', 'read'], poll],
  [['remote'], ['host', small], ['call', 'rememberHostTeamFile', small], ['hold', 'write'], saveAny, ['wait', 2100], ['host', theirs], saveAny, ['call', 'read'], ['host', small], ['release'], ['wait', 100]],
  [...open, ['host', theirs], ['hold', 'read'], poll, poll, ['call', 'detach'], ['release'], poll, poll],

  // A write that fails is sent again, unless somebody else changed the file.
  [...open, editTo('first'), ['answers', 'no writes'], save, show, save, saveAny, ['answers', 'yes'], poll, show, poll],
  [...open, editTo('first'), ['answers', 'no writes'], save, ['answers', 'yes'], ['host', theirs], poll, show],
  [...open, ['hold', 'write'], editTo('first'), save, editTo('second'), save, ['answers', 'no writes'], ['release'], show, ['answers', 'yes'], poll, poll],
  [...open, editTo('first'), ['answers', 'nothing'], poll, show, save, saveAny, ['answers', 'yes'], poll, poll],
  [...open, editTo('first'), ['answers', 'nothing'], poll, save, ['host', theirs], ['answers', 'yes'], poll],
  [...open, editTo('first'), ['answers', 'no writes'], save, ['answers', 'yes'], ['call', 'readyForReconcile'], ['call', 'applyConfigOnOpen'], ['sql', "UPDATE swimlanes SET description = NULL WHERE id = 'build'"], save, ['call', 'applyConfigOnOpen']],
  [...open, editTo('first'), ['answers', 'no writes'], save, ['answers', 'yes'], ['call', 'readyForReconcile'], ['hold', 'write'], ['hold', 'write'], editTo('second'), save, editTo('third'), save, ['release'], ['call', 'applyConfigOnOpen'], ['release'], ['call', 'applyConfigOnOpen']],
  [...open, editTo('first'), ['answers', 'no writes'], save, ['call', 'detach'], ['answers', 'yes'], ['attach'], ['call', 'readyForReconcile'], ['call', 'applyConfigOnOpen'], save],
  // A setting is only in the file, so the resend has to carry it.
  ...[null, '{'].map((broken): Step[] => [...open, ['answers', 'no writes'], ['call', 'setStopScript', 'mine'], ...(broken === null ? [] : [['file', 'local', broken] as Step]), ['answers', 'yes'], poll, poll]),
  // The waits between resends grow to a minute.
  [...open, editTo('first'), ['answers', 'no writes'], save, ['wait', 250_000], ['answers', 'yes'], ['wait', 62_000]],

  // Too large to read.
  [['remote'], ['host', small], ['answers', 'too much'], ['attach'], ['call', 'readyForReconcile'], show, ['call', 'read'], ['call', 'applyConfigOnOpen'], saveAny, ['call', 'setStopScript', 'x'], ['answers', 'yes'], ['wait', 27_000], ['wait', 4000], show],

  // A project that is not open is read first.
  [['remote'], ['host', small], ['call', 'applyConfig'], ['call', 'applyConfig'], editTo('first'), saveAny, ['wait', 2100], ['host', theirs], saveAny],
  [['remote'], ['host', small], ['answers', 'nothing'], saveAny, ['answers', 'yes'], saveAny, ['wait', 100]],
  [['remote'], ['host', theirs], ['hold', 'read'], ['call', 'getStopScript'], ['call', 'getStopScript'], ['call', 'setStopScript', 'x'], ['release'], ['call', 'getStopScript'], ['call', 'setStopScript', 'x']],
  [['remote'], ['answers', 'nothing'], ['call', 'getStopScript'], ['call', 'getStopScript'], ['wait', 1900], ['call', 'getStopScript'], ['wait', 200], ['call', 'getStopScript'], ['call', 'setStopScript', 'x']],

  // A throwaway window leaves the host alone, and writes no board.
  [['remote'], ['ephemeral'], ['host', theirs], ['file', 'team', small], ['attach'], ['call', 'readyForReconcile'], ['call', 'rememberHostTeamFile', theirs], show, ['call', 'applyConfigOnOpen'], ['call', 'setStopScript', 'mine'], editTo('first'), save, saveAny, ['call', 'writeBack'], ['call', 'removeLocalColumn', 'build'], ['wait', 5000]],
  [['host', theirs], ['file', 'team', small], ['attach'], ['call', 'readyForReconcile'], show, ['call', 'applyConfigOnOpen'], ['wait', 5000]],
];

// Another program holds a file.
const busyLists: Step[][] = (['EBUSY', 'EACCES', 'EPERM'] as const).flatMap((code) => (['team', 'local'] as const).flatMap((name): Step[][] => {
  const start: Step[] = [['file', 'team', small], ['file', 'local', local({}, { id: 'build', maxAgents: 3 })], ['call', 'applyConfig'], ['sql', edit], ['busy', name, code]];
  return [
    [...start, saveAny, ['wait', 600], ['busy', name, null], ['wait', 600]],
    [...start, saveAny, ['wait', 2100], ['busy', name, null], ['wait', 600]],
    [...start, saveAny, ['wait', 200], saveAny, ['wait', 1400], ['busy', name, null], ['wait', 1100]],
    [...start, ['call', 'removeLocalColumn', 'build'], ['wait', 600], ['busy', name, null], ['wait', 600]],
    [...start, ['call', 'applyConfig'], ['call', 'setStopScript', 'x'], ['call', 'read']],
    [['attach'], ...start, ['changed', name], save, ['wait', 2100]],
  ];
}));

// A disk that takes no more. Some of the settings say so, and others do not.
const prompt = { id: 'one', name: 'One', message: 'Hi' };
const fullLists: Step[][] = [
  ...both(
    ['file', 'team', small], ['file', 'local', local({}, { id: 'build', maxAgents: 3 })], ['call', 'applyConfig'], ['sql', "UPDATE swimlanes SET description = 'edited', max_agents = 4 WHERE id = 'build'"],
    ['full', true], saveAny, ['call', 'setStopScript', 'x'], ['call', 'setBoardProfiles', [{ id: 'x', name: 'X' }]], ['call', 'setPrompts', [prompt], 'team'], ['call', 'setPrompts', [prompt], 'local'], ['call', 'removeLocalColumn', 'build'],
    ['full', false], ['call', 'read'], ['wait', 1100], saveAny,
  ),
  ...both(['file', 'team', small], ['call', 'applyConfig'], ['sql', edit], ['full', true], saveAny, ['call', 'removeLocalColumn', 'build'], ['full', false], saveAny),
  [['attach'], ['file', 'team', small], ['call', 'applyConfigOnOpen'], ['full', true], ['call', 'setDefaultBaseBranch', 'x'], ['call', 'setShortcuts', [{ id: 's', label: 'S', command: 's' }], 'team'], ['call', 'setShortcuts', [{ id: 's', label: 'S', command: 's' }], 'local'], save, ['full', false], ['call', 'readActive'], ['file', 'team', team({}, build)], ['changed', 'team'], ['wait', 1100], ['changed', 'team']],
  [['remote'], ['host', small], ['attach'], ['file', 'local', local({}, { id: 'build', maxAgents: 3 })], ['call', 'readyForReconcile'], ['call', 'applyConfigOnOpen'], ['sql', "UPDATE swimlanes SET max_agents = 4 WHERE id = 'build'"], ['full', true], save, ['full', false], save],
  // A file that was broken and is whole again.
  [['attach'], ['file', 'team', small], ['call', 'applyConfigOnOpen'], ['file', 'local', '['], ['changed', 'local'], ['call', 'getLastWarnings'], ['file', 'local', local({}, { id: 'build', maxAgents: 3 })], ['changed', 'local'], ['call', 'getLastWarnings']],
];

export default {
  'board-manager': { call: run, inputs: [...lists, ...busyLists, ...fullLists].map((steps) => [steps]), now: NOW, files: {} },
  'board-manager-host': { call: run, inputs: hostLists.map((steps) => [steps]), now: NOW, files: {} },
};
