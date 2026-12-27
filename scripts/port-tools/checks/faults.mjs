/**
 * What goes wrong around the app: two programs at once, a full disk, a locked and a broken database, a project folder that
 * is gone, and a clock that jumps. Both programs live through the same, and have to say and keep the same.
 */
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { sleep } from '../../port-bench/cdp.mjs';
import { watchOutside } from '../outside.mjs';
import { foldersOf, makeHome, makeProject, openOnce, openProject, startProgram } from '../program.mjs';
import { until } from '../relay.mjs';
import { calm, report, reportEnds, rowsOf, stored } from '../stored.mjs';

/** A disk in memory, which every container has. Only this one is ever filled. */
const SMALL_DISK = '/dev/shm';
const DAY = 24 * 60 * 60;

const asker = (program) => (group, method, ...given) => program.page.evaluate(
  ([name, call, values]) => Promise.resolve(window.electronAPI[name][call](...values)).then((value) => ({ value }), (error) => ({ refused: error.message })),
  [group, method, given],
);
/** What a person sees of an answer: that it worked, or the words of the refusal. */
const outcome = ({ refused }) => (refused === undefined ? 'worked' : refused);

async function createTask(ask, projectId, title) {
  const { value: lanes, refused } = await ask('swimlanes', 'list', projectId);
  if (refused) return { refused };
  return ask('tasks', 'create', { title, description: '', swimlane_id: lanes[0].id }, projectId);
}
const titles = async (ask) => {
  const { value, refused } = await ask('tasks', 'list');
  return refused ?? value.map(({ title }) => title);
};
const databaseOf = (home, projectId) => path.join(foldersOf(home).data, 'projects', `${projectId}.db`);

/** Opens, or says that it does not. */
async function tryStart(kind, home, options) {
  try {
    return { program: await startProgram(kind, home, options) };
  } catch (error) {
    return { refused: error.message.split('\n')[0] };
  }
}

/** Differences with a reason, by what a line names. */
const KNOWN = [
  [/^two programs at once: the second/, "the window's program looks for a first window, and not on a data folder given by name, as here"],
];

const CASES = {
  async 'two programs at once'({ kind, home, folder, said }) {
    // As two starts of the app by hand. The original lets its test programs share a folder, so these are none.
    const byHand = { environment: { NODE_ENV: 'production' } };
    const first = await startProgram(kind, home, byHand);
    let second;
    try {
      const project = await openProject(first, folder);
      second = await tryStart(kind, home, byHand);
      const ask = asker(first);
      said['the first still works'] = [outcome(await createTask(ask, project.id, 'After the second start')), await titles(ask)];
      if (second.program) said['the second sees the same'] = await asker(second.program)('projects', 'list').then(({ value }) => value?.map(({ name }) => name));
      else said['the second'] = 'has no window of its own';
    } finally {
      await second?.program?.close();
      await first.close();
    }
  },

  async 'a full disk'({ kind, home, folder, said }) {
    const small = path.join(SMALL_DISK, 'port-tools-home');
    fs.rmSync(small, { recursive: true, force: true });
    fs.cpSync(home, small, { recursive: true });
    const filler = path.join(SMALL_DISK, 'port-tools-filler');
    const { config } = foldersOf(small);
    fs.writeFileSync(config, fs.readFileSync(config, 'utf8').replaceAll(home, small));
    const project = path.join(foldersOf(small).projects, path.basename(folder));
    const program = await startProgram(kind, small);
    try {
      const { id } = await openProject(program, project);
      const ask = asker(program);
      said['before'] = outcome(await createTask(ask, id, 'Before'));
      await sleep(2_000);
      const file = fs.openSync(filler, 'w');
      try {
        for (const size of [1 << 20, 4096]) {
          const piece = Buffer.alloc(size, 1);
          try {
            for (;;) fs.writeSync(file, piece);
          } catch (error) {
            if (error.code !== 'ENOSPC') throw error;
          }
        }
        said['a task'] = outcome(await createTask(ask, id, 'While it is full'));
        // More than the room that is left in what a database has taken already.
        said['a long task'] = outcome(await ask('tasks', 'create', { title: 'Long', description: 'x'.repeat(400_000), swimlane_id: (await ask('swimlanes', 'list', id)).value[0].id }, id));
        said['a setting'] = outcome(await ask('config', 'set', { theme: 'light' }));
        said['the settings file is whole'] = (() => { try { JSON.parse(fs.readFileSync(config, 'utf8')); return true; } catch { return false; } })();
        said['still answers'] = await titles(ask);
      } finally {
        fs.closeSync(file);
        fs.rmSync(filler, { force: true });
      }
      said['with room again'] = [outcome(await createTask(ask, id, 'With room again')), outcome(await ask('config', 'set', { theme: 'night' })), await titles(ask)];
      said['the end'] = await program.close();
      const again = await startProgram(kind, small);
      try {
        await openProject(again, project);
        said['after a new start'] = [await titles(asker(again)), (await asker(again)('config', 'getGlobal')).value.theme];
      } finally {
        await again.close();
      }
    } finally {
      await program.close().catch(() => undefined);
      fs.rmSync(filler, { force: true });
      fs.rmSync(small, { recursive: true, force: true });
    }
  },

  async 'a locked database'({ kind, home, folder, said }) {
    const program = await startProgram(kind, home);
    try {
      const { id } = await openProject(program, folder);
      const ask = asker(program);
      for (const [what, wait] of [['for a second', 1_000], ['for twelve seconds', 12_000]]) {
        const other = new DatabaseSync(databaseOf(home, id));
        other.exec('BEGIN IMMEDIATE');
        const started = Date.now();
        const asked = createTask(ask, id, `Locked ${what}`).then((answer) => ({ answer: outcome(answer), waitedForIt: Date.now() - started >= wait - 200 }));
        await sleep(wait);
        other.exec('ROLLBACK');
        other.close();
        said[`locked ${what}`] = await asked;
      }
      said['afterwards'] = [outcome(await createTask(ask, id, 'Afterwards')), await titles(ask)];
      // The search goes on once the lock is gone.
      const marked = () => rowsOf(databaseOf(home, id)).memory_meta.length > 0;
      said['the search has marked its index'] = await until('its mark', marked, 60_000).then(Boolean, (error) => error.message);
    } finally {
      await program.close();
    }
  },

  async 'a broken database'({ kind, home, folder, said }) {
    const first = await startProgram(kind, home);
    const { id } = await openProject(first, folder);
    await createTask(asker(first), id, 'In a database that breaks');
    await first.close();
    const files = [['the one of a project', databaseOf(home, id)], ['the one of all projects', path.join(foldersOf(home).data, 'index.db')]];
    for (const [what, file] of files) {
      const good = fs.readFileSync(file);
      for (const [how, bytes] of [['not a database', Buffer.from('this is no database. '.repeat(500))], ['cut in half', good.subarray(0, Math.floor(good.length / 2))]]) {
        for (const more of ['-wal', '-shm']) fs.rmSync(`${file}${more}`, { force: true });
        fs.writeFileSync(file, bytes);
        const { program, refused } = await tryStart(kind, home);
        const key = `${what}, ${how}`;
        if (program) {
          const ask = asker(program);
          said[key] = { projects: (await ask('projects', 'list')).value?.map(({ name }) => name), opens: outcome(await ask('projects', 'open', id)), tasks: await titles(ask) };
          await program.close();
        } else said[key] = refused ? 'does not open' : 'nothing';
        // A program that repairs a file by an empty one loses what a person could still have saved.
        said[`${key}: the file is as it was`] = fs.existsSync(file) && fs.readFileSync(file).subarray(0, 4096).equals(bytes.subarray(0, 4096));
        for (const more of ['-wal', '-shm']) fs.rmSync(`${file}${more}`, { force: true });
        fs.writeFileSync(file, good);
      }
    }
    const last = await startProgram(kind, home);
    said['with the good files again'] = [outcome(await asker(last)('projects', 'open', id)), await titles(asker(last))];
    await last.close();
  },

  async 'a project folder that is gone'({ kind, home, folder, said }) {
    const program = await startProgram(kind, home);
    const { id } = await openProject(program, folder);
    const ask = asker(program);
    await createTask(ask, id, 'Its folder goes');
    const aside = `${folder}-aside`;
    try {
      fs.renameSync(folder, aside);
      const { value: [task] } = await ask('tasks', 'list');
      const lanes = (await ask('swimlanes', 'list', id)).value;
      said['gone while it is open'] = {
        task: outcome(await createTask(ask, id, 'Without a folder')),
        start: outcome(await ask('tasks', 'move', { taskId: task.id, targetSwimlaneId: lanes.find(({ name }) => name === 'Executing').id }, id)),
        branches: outcome(await ask('git', 'listBranches', id)),
        sessions: (await ask('sessions', 'list')).value?.map(({ status, startBlockedReason }) => ({ status, startBlockedReason })),
        folderMadeAgain: fs.existsSync(folder),
      };
    } finally {
      await program.close();
    }
    fs.rmSync(folder, { recursive: true, force: true });
    const again = await startProgram(kind, home);
    try {
      const askAgain = asker(again);
      said['gone at the start'] = { projects: (await askAgain('projects', 'list')).value?.map(({ name }) => name), opens: outcome(await askAgain('projects', 'open', id)), folderMadeAgain: fs.existsSync(folder) };
      fs.renameSync(aside, folder);
      said['back again'] = { opens: outcome(await askAgain('projects', 'open', id)), tasks: await titles(askAgain) };
    } finally {
      await again.close();
    }
  },

  async 'a clock that jumps'({ kind, home, folder, said, work }) {
    const outside = watchOutside(work, `clock-${kind}`);
    const program = await startProgram(kind, home, { environment: outside.environment });
    try {
      const { id } = await openProject(program, folder);
      const ask = asker(program);
      const { value: task } = await createTask(ask, id, 'Runs all the time');
      const lanes = (await ask('swimlanes', 'list', id)).value;
      await ask('tasks', 'move', { taskId: task.id, targetSwimlaneId: lanes.find(({ name }) => name === 'Executing').id }, id);
      const session = async () => (await ask('sessions', 'list')).value.find(({ taskId }) => taskId === task.id);
      await until('a running session', async () => (await session())?.status === 'running');
      for (const [what, seconds] of [['three days on', 3 * DAY], ['a day back', -DAY], ['right again', 0]]) {
        outside.moveClock(seconds);
        await sleep(3_000);
        const { value: made } = await createTask(ask, id, `Made ${what}`);
        const { id: sessionId, status } = await session();
        await ask('sessions', 'write', sessionId, `${what}\r`);
        await sleep(3_000);
        said[what] = {
          status,
          hears: (await ask('sessions', 'getScrollback', sessionId)).value.includes(what),
          daysOff: Math.round((Date.parse(made.created_at) - Date.now()) / 1000 / DAY),
          order: await titles(ask),
        };
      }
      const kept = () => rowsOf(databaseOf(home, id)).transcript_archive_state.length > 0;
      said['the conversation is kept'] = await until('the kept conversation', kept, 60_000).then(Boolean, (error) => error.message);
      const rows = rowsOf(databaseOf(home, id));
      said['no time of its own is negative'] = Object.entries(rows).flatMap(([table, all]) => all.flatMap((row) => Object.entries(row).filter(([name, value]) => /(_ms|duration|seconds)$/.test(name) && value < 0).map(([name]) => `${table}.${name}`)));
    } finally {
      await program.close();
    }
  },
};

export async function checkFaults({ work, count }) {
  const base = path.join(work, 'faults-base');
  const home = path.join(work, 'faults-home');
  // At the path where it plays, because the settings name the agent by its path.
  makeHome(home);
  const folder = makeProject(home, 'Harbor');
  await openOnce(home, folder);
  fs.cpSync(home, base, { recursive: true });
  for (const [name, play] of Object.entries(CASES)) {
    const results = {};
    for (const kind of ['original', 'port']) {
      fs.rmSync(home, { recursive: true, force: true });
      fs.cpSync(base, home, { recursive: true });
      const said = {};
      try {
        await play({ kind, home, folder, said, work });
      } catch (error) {
        said['stopped at'] = error.message;
      }
      results[kind] = { said, left: stored(home) };
    }
    fs.writeFileSync(path.join(work, `fault ${name}.json`), JSON.stringify(results, null, 1));
    count(reportEnds(name, { original: results.original.said, port: results.port.said }));
    const { original, port } = results;
    for (const what of new Set([...Object.keys(original.said), ...Object.keys(port.said)])) {
      count(report(`${name}: ${what}`, calm(original.said[what] ?? null), calm(port.said[what] ?? null), KNOWN));
    }
    count(report(`${name}: rows left`, calm(original.left.projects), calm(port.left.projects)));
  }
}
