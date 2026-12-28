/**
 * Each question of the inspection server about sessions and terminals, with one agent that runs. The original's
 * `devtools-inspection.spec.ts` leaves them out.
 *
 * `node scripts/port-box.mjs specs devtools-sessions --devtools` plays it against the port, and with `--original` against
 * the original. It starts an agent, so it plays in the test container only.
 */
import { expect, test } from '@playwright/test';
import { existsSync, readdirSync, statSync } from 'node:fs';
import path from 'node:path';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeApp,
  createProject,
  createTask,
  createTempProject,
  getSwimlaneIds,
  getTaskIdByTitle,
  launchApp,
  markAgentStarted,
  mockAgentPath,
  moveTaskIpc,
  setProjectDefaultAgent,
  waitForTaskSession,
} from './helpers';
import { Asked, dataWithTools, hasNoTools, readLockfile } from './devtools-asks';

const SUITE = 'devtools-sessions';
const TITLE = 'Watched by a tool';

test('each question about a running session has an answer', async () => {
  test.skip(hasNoTools(), 'the tools for developers are in no other build. Give --devtools');
  const dataDir = dataWithTools(SUITE, { agent: { cliPaths: { claude: mockAgentPath('claude') } } });
  const board = createTempProject(SUITE);
  let app: Awaited<ReturnType<typeof launchApp>>['app'] | undefined;
  try {
    const launched = await launchApp({ dataDir });
    app = launched.app;
    const { page } = launched;
    await createProject(page, path.basename(board), board);
    await setProjectDefaultAgent(page, 'claude');
    await createTask(page, TITLE);
    const taskId = await getTaskIdByTitle(page, TITLE);
    await moveTaskIpc(page, taskId, (await getSwimlaneIds(page)).planning);
    const { sessionId } = await waitForTaskSession(page, taskId);
    await markAgentStarted(page, board, taskId);
    await expect.poll(() => readLockfile(board), { timeout: 10_000 }).not.toBeNull();

    const asked = new Asked(readLockfile(board)?.port ?? 0);
    const info = await asked.ask('/info');
    expect((info.body as { sessionIds: string[] }).sessionIds).toEqual([sessionId]);
    const engine = await asked.ask(`/engine-state?sessionId=${sessionId}`);
    await asked.ask(`/terminal-forensics?sessionId=${sessionId}&rawTailBytes=2000`);
    await asked.ask('/pty-pipeline');
    await asked.ask('/memory-census');
    await asked.ask('/event-loop-lag');
    await asked.ask('/pty-input', { sessionId, keys: 'typed by a tool' });
    // The terminal writes back what is typed into it.
    await expect.poll(async () => (
      (await asked.ask(`/terminal-forensics?sessionId=${sessionId}&rawTailBytes=2000`)).body as { raw: { tail: string } }
    ).raw.tail, { timeout: 10_000 }).toContain('typed by a tool');
    await asked.ask('/inject-session-event', { sessionId, event: { ts: Date.now(), type: 'prompt' } });
    await asked.ask('/inject-session-event', { sessionId, event: { ts: Date.now(), type: 'interrupted' } });
    const ended = await asked.ask(`/engine-state?sessionId=${sessionId}`);
    const traced = await asked.ask('/capture-trace', { sessionId });
    const traces = path.join(board, '.kangentic', 'traces');
    const files = existsSync(traces) ? readdirSync(traces).flatMap((name) => readdirSync(path.join(traces, name)).sort().map((file) => path.join(traces, name, file))) : [];
    asked.answers.push({
      route: '/capture-trace (files)', status: 200, milliseconds: 0, body: files.map((file) => path.basename(file)),
    });
    await asked.ask('/terminal-state');
    await asked.ask('/scroll-latency', { sessionId, durationMs: 1000 });
    asked.keep(SUITE);

    expect(traced.status).toBe(200);
    expect(files.map((file) => path.basename(file))).toEqual(expect.arrayContaining(['events.jsonl', 'meta.json', 'transitions.json']));
    expect(files.filter((file) => statSync(file).size === 0)).toEqual([]);
    expect(engine.body).toMatchObject({ activity: 'thinking' });
    expect(ended.body).toMatchObject({ activity: 'idle', turnActive: false });
    // Only a build for developers counts what a terminal wrote.
    expect((engine.body as { recentPtyChunks: unknown[] }).recentPtyChunks).not.toEqual([]);
    const statuses = asked.statuses();
    // It is read on Windows only.
    const ofWindows = ['/memory-census'];
    // A built page of the original has no probe. Only the one of its Vite server does.
    const ofVite = process.env.PORT_SPEC_PROGRAM === 'original' ? ['/scroll-latency'] : [];
    const refused = Object.entries(statuses).filter(([, status]) => status !== 200);
    expect(refused.filter(([route]) => ![...ofWindows, ...ofVite].includes(route))).toEqual([]);
  } finally {
    await closeApp(app);
    cleanupTempProject(SUITE);
    cleanupTestDataDir(SUITE);
  }
});
