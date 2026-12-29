/**
 * The data both programs start from: the bench's own project of 100 tasks with its large change, two more
 * projects, a finished task with a long conversation, and finished tasks that get theirs only in the starts that
 * watch the search index. Electron 0.74.0 writes all of it, and no session in it can start an agent: each one
 * has ended, and its task is in Done.
 */
import { execFileSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { sleep } from '../port-bench/cdp.mjs';
import { buildEnvironment, homeFolders, startProgram } from '../port-bench/programs.mjs';
import { cardsPerLane, seedHome } from '../port-bench/seed.mjs';

export const LONG_LANE = 'Executing';
const LONG_COLUMN_CARDS = 500;
const CONVERSATION_TURNS = 600;
/** As many as 0.74.0 reads in one go when a project opens (MAX_SESSIONS_PER_SWEEP), and long, so that takes a while. */
const UNREAD_CONVERSATIONS = 25;
const UNREAD_TURNS = 5000;
/** Only the long conversation's last message holds this word. */
export const LAST_WORDS = 'quokkaharbor';
const CONVERSATION_TITLE = 'A finished task with a long conversation';
/** After the board shows, the first-run work and the search index still have to finish. */
const FINISH_WORK_MS = 20_000;

/** The folder Claude keeps the conversations of a project in. The seeded paths are far below its length limit. */
export const conversationFolder = (project) => project.replace(/[^a-zA-Z0-9]/g, '-');

/** A conversation as Claude Code writes it, one line for each message. */
export function conversationLines({ sessionId, project, turns, topic, lastWords = null, startedAt }) {
  const lines = [];
  let parentUuid = null;
  const add = (index, type, message) => {
    const uuid = randomUUID();
    lines.push(JSON.stringify({
      parentUuid, isSidechain: false, userType: 'external', cwd: project, sessionId, version: '2.1.300', type, message, uuid,
      timestamp: new Date(startedAt + index * 2000).toISOString(),
    }));
    parentUuid = uuid;
  };
  for (let turn = 0; turn < turns; turn += 1) {
    const isLast = turn === turns - 1;
    add(turn * 2, 'user', { role: 'user', content: `Question ${turn} about ${topic}: what does part ${turn % 150} do?` });
    const answer = [
      `Part ${turn % 150} of ${topic} computes a value from its index. These are the points that matter for answer ${turn}:`,
      '', '- It reads the index once.', '- It returns the same result for the same index.', `- Nothing else depends on it, apart from part ${(turn + 7) % 150}.`,
      '', '```ts', `export const value${turn} = compute(${turn}, 'after');`, '```',
      ...(isLast && lastWords ? ['', `The last word is ${lastWords}.`] : []),
    ].join('\n');
    add(turn * 2 + 1, 'assistant', {
      id: `msg_${randomUUID().replaceAll('-', '')}`, type: 'message', role: 'assistant', model: 'claude-sonnet-4-6',
      content: [{ type: 'text', text: answer }], stop_reason: 'end_turn',
      usage: { input_tokens: 900, output_tokens: 120, cache_creation_input_tokens: 0, cache_read_input_tokens: 0 },
    });
  }
  return `${lines.join('\n')}\n`;
}

/** Write conversations and the ended sessions that name them. Nothing may run on the home. */
export function addConversations(home, projectId, conversations) {
  const { data, project, user } = homeFolders(home);
  // Outside the test container the port shows its agents' code no real home, only this folder of its own.
  const folders = [user, path.join(data, 'home')].map((seenAsHome) => path.join(seenAsHome, '.claude', 'projects', conversationFolder(project)));
  for (const folder of folders) fs.mkdirSync(folder, { recursive: true });
  const database = new DatabaseSync(path.join(data, 'projects', `${projectId}.db`));
  try {
    const insert = database.prepare(`
      INSERT INTO sessions (id, task_id, session_type, agent_session_id, command, cwd, permission_mode, prompt, status, exit_code, started_at, exited_at)
      VALUES (?, ?, 'claude_agent', ?, 'claude', ?, 'acceptEdits', NULL, 'exited', 0, ?, ?)
    `);
    for (const { taskId, turns, topic, lastWords } of conversations) {
      const sessionId = randomUUID();
      const startedAt = Date.parse('2026-12-01T09:00:00.000Z');
      const [file, inOtherHome] = folders.map((folder) => path.join(folder, `${sessionId}.jsonl`));
      fs.writeFileSync(file, conversationLines({ sessionId, project, turns, topic, lastWords, startedAt }));
      fs.linkSync(file, inOtherHome);
      insert.run(randomUUID(), taskId, sessionId, project, new Date(startedAt).toISOString(), new Date(startedAt + turns * 4000).toISOString());
    }
  } finally {
    database.close();
  }
}

function makeRepository(home, name) {
  const folder = path.join(homeFolders(home).data, 'test-projects', name);
  fs.mkdirSync(folder, { recursive: true });
  fs.writeFileSync(path.join(folder, 'readme.md'), `# ${name}\n`);
  const git = (...gitArguments) => execFileSync('git', gitArguments, { cwd: folder, env: buildEnvironment(home), stdio: 'ignore' });
  git('init', '-b', 'main');
  git('config', 'user.name', 'port-bench');
  git('config', 'user.email', 'port-bench@example.invalid');
  git('add', '.');
  git('commit', '-m', 'start');
  return folder;
}

/** Runs in Electron's page: open a project and fill its columns. Ends with the project's id and its cards. */
async function fillProject({ project, lanes, done }) {
  const bridge = window.electronAPI;
  const opened = await bridge.projects.openByPath(project);
  const laneIds = Object.fromEntries((await bridge.swimlanes.list()).map((lane) => [lane.name, lane.id]));
  const cards = {};
  for (const [name, count] of lanes) {
    if (name !== 'To Do') await bridge.swimlanes.update({ id: laneIds[name], auto_spawn: false });
    cards[name] = [];
    for (let index = 1; index <= count; index += 1) {
      const task = await bridge.tasks.create({
        title: `${name} card ${index}: check how the board behaves`,
        description: 'A description of a few lines, as a real card has.\nNothing special.',
        swimlane_id: laneIds['To Do'],
        useWorktree: false,
      });
      if (name !== 'To Do') await bridge.tasks.move({ taskId: task.id, targetSwimlaneId: laneIds[name], targetPosition: 0 });
      cards[name].push(task.id);
    }
  }
  const finished = [];
  for (const title of done) {
    const task = await bridge.tasks.create({ title, description: 'What it was about.', swimlane_id: laneIds['To Do'], useWorktree: false });
    await bridge.tasks.move({ taskId: task.id, targetSwimlaneId: laneIds.Done, targetPosition: 0 });
    finished.push(task.id);
  }
  return { id: opened.id, cards, finished };
}

async function withProgram(program, home, logFile, use) {
  const running = await startProgram(program, home, { logFile });
  try {
    await running.page.waitFor(() => typeof window.electronAPI?.projects?.openByPath === 'function', undefined, { what: 'the app' });
    await sleep(3000);
    running.sendToBack();
    return await use(running.page);
  } finally {
    await running.stop();
  }
}

/**
 * Make `home`, and `template` as a copy of it. Each start gets the copy back at the path `home` has now, because the
 * databases name the projects by their whole path. `unread` says what `addUnreadConversations` puts into it.
 */
export async function seedActions(electron, home, template, logFile) {
  const bench = await seedHome(electron, home, logFile, 100);
  const other = makeRepository(home, 'bench-500');
  const column = makeRepository(home, 'bench-column');
  const { project, settings } = homeFolders(home);
  const unread = Array.from({ length: UNREAD_CONVERSATIONS }, (_unused, index) => `A finished task ${index + 1}`);

  const seeded = await withProgram(electron, home, logFile, async (page) => {
    const large = await page.evaluate(fillProject, { project: other, lanes: cardsPerLane(500), done: [] });
    const long = await page.evaluate(fillProject, { project: column, lanes: [[LONG_LANE, LONG_COLUMN_CARDS]], done: [] });
    // Last, so this is the project both programs open at their start. Its last finished task is the first card of Done.
    const first = await page.evaluate(fillProject, { project, lanes: [], done: [...unread, CONVERSATION_TITLE] });
    return { large, long, first };
  });
  const unreadTasks = seeded.first.finished.slice(0, -1);
  const conversationTask = seeded.first.finished.at(-1);
  addConversations(home, seeded.first.id, [{ taskId: conversationTask, turns: CONVERSATION_TURNS, topic: 'the large file', lastWords: LAST_WORDS }]);

  // No agent program is named from here on, so neither program finds the mock one and starts it to ask its version.
  const saved = JSON.parse(fs.readFileSync(settings, 'utf8'));
  delete saved.agent.cliPaths.claude;
  fs.writeFileSync(settings, JSON.stringify(saved));

  // Once more, so the index holds the long conversation and no measured start pays for it.
  await withProgram(electron, home, logFile, () => sleep(FINISH_WORK_MS));
  fs.cpSync(home, template, { recursive: true });
  return {
    projects: {
      bench: { id: seeded.first.id, path: project, count: 100, cards: bench.cards },
      large: { id: seeded.large.id, path: other, count: 500, cards: seeded.large.cards },
      column: { id: seeded.long.id, path: column, count: LONG_COLUMN_CARDS, cards: seeded.long.cards },
    },
    conversationTask,
    unread: unreadTasks.map((taskId, index) => ({ taskId, turns: UNREAD_TURNS, topic: `module ${index}` })),
  };
}

/** How many conversations the search index has read whole. The program can run meanwhile. */
export function conversationsIndexed(home, seeded) {
  const database = new DatabaseSync(path.join(homeFolders(home).data, 'projects', `${seeded.projects.bench.id}.db`), { readOnly: true });
  try {
    return database.prepare(`SELECT COUNT(*) AS count FROM memory_index_state WHERE corpus = 'conversation' AND status = 'ok' AND chunk_count > 0`).get().count;
  } finally {
    database.close();
  }
}

/** Put the conversations nobody has read into a home that is in place. */
export function addUnreadConversations(home, seeded) {
  addConversations(home, seeded.projects.bench.id, seeded.unread);
}
