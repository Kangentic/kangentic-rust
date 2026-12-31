/**
 * Each question of the inspection server that needs the app's page, and those that need nothing else. It starts no agent
 * and no shell. The original's `devtools-inspection.spec.ts` leaves them out.
 *
 * `node scripts/port-box.mjs specs devtools-page --devtools` plays it against the port, and with `--original` against the
 * original. There a stand-in for the port's window gives the server its page, and has no menu of the system.
 */
import { expect, test } from '@playwright/test';
import { writeFileSync } from 'node:fs';
import path from 'node:path';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeApp,
  createProject,
  createTempProject,
  launchApp,
} from './helpers';
import { Asked, dataWithTools, hasNoTools, readLockfile } from './devtools-asks';

const SUITE = 'devtools-page';
const CARD = 'Looked at by a tool';
const isOriginal = process.env.PORT_SPEC_PROGRAM === 'original';

test('each question about the page has an answer', async () => {
  test.skip(hasNoTools(), 'the tools for developers are in no other build. Give --devtools');
  const dataDir = dataWithTools(SUITE);
  const board = createTempProject(SUITE);
  let app: Awaited<ReturnType<typeof launchApp>>['app'] | undefined;
  try {
    const launched = await launchApp({ dataDir });
    app = launched.app;
    const { page } = launched;
    await createProject(page, path.basename(board), board);
    await expect.poll(() => readLockfile(board), { timeout: 10_000 }).not.toBeNull();
    const asked = new Asked(readLockfile(board)?.port ?? 0);
    await expect.poll(async () => (
      (await new Asked(readLockfile(board)?.port ?? 0).ask('/info')).body as { mainWindowAttached: boolean }
    ).mainWindowAttached, { timeout: 10_000 }).toBe(true);

    const bodyOf = async (route: string, body?: unknown) => (await asked.ask(route, body)).body;
    const picture = { mode: 'inline', base64: expect.stringMatching(/^iVBORw0KGgo/) };

    expect(await bodyOf('/info')).toMatchObject({ sessionIds: [], evalEnabled: true, worktreePath: board });
    expect(await bodyOf('/command', { command: 'create_task', params: { title: CARD, description: 'x', column: 'To Do' } }))
      .toMatchObject({ success: true, data: { title: CARD, column: 'To Do' } });
    await expect(page.getByText(CARD).first()).toBeVisible();
    expect(await bodyOf('/command', { command: 'list_tasks', params: {} })).toMatchObject({ success: true, data: [{ title: CARD }] });
    const lane = '[data-swimlane-name="To Do"]';
    const inLane = encodeURIComponent(lane);
    expect(await bodyOf('/eval', { expression: '[1 + 1, document.visibilityState, location.protocol.length > 0]' })).toEqual({ value: [2, 'visible', true] });
    expect(await bodyOf('/screenshot?format=png')).toMatchObject(picture);
    expect(await bodyOf(`/screenshot-element?selector=${inLane}`)).toMatchObject(picture);
    expect(await bodyOf(`/dom?selector=${inLane}`)).toMatchObject({ selector: lane, outerHTML: expect.stringContaining('Add task') });
    const lanes = await page.locator('[data-swimlane-name]').count();
    const found = await bodyOf(`/query-all?selector=${encodeURIComponent('[data-swimlane-name]')}`) as { elements: unknown[] };
    expect(found.elements).toHaveLength(lanes);
    expect(found.elements[0]).toMatchObject({ attributes: { 'data-swimlane-name': 'To Do' } });
    expect(await bodyOf(`/computed-style?selector=${inLane}`)).toMatchObject({ computedStyle: { display: 'flex' } });
    expect((await bodyOf(`/bounding-box?selector=${inLane}`) as { height: number }).height).toBeGreaterThan(0);
    expect((await bodyOf(`/bounding-box-all?selector=${encodeURIComponent('[data-swimlane-name]')}`) as { elements: unknown[] }).elements).toHaveLength(lanes);
    expect((await bodyOf('/accessibility-tree') as { nodes: unknown[] }).nodes).not.toEqual([]);
    await asked.ask('/mutations');
    await asked.ask('/react-tree?maxDepth=4');
    await asked.ask('/react-recent-renders');
    await asked.ask('/eval', { expression: "console.info('Logged for a tool')" });
    await expect.poll(async () => (await bodyOf('/console') as { text: string }[]).map((line) => line.text)).toContain('Logged for a tool');
    await asked.ask('/renderer-state');
    await asked.ask('/store-state?store=board&path=tasks');
    await asked.ask('/terminal-state');
    expect(await bodyOf('/event-loop-lag')).toMatchObject({ main: { monitoring: true }, diagnostics: { byDiagnostic: expect.any(Array) } });
    await asked.ask('/pty-pipeline');
    await asked.ask('/memory-census');
    await asked.ask('/engine-state');
    await asked.ask('/wait', { selector: lane, timeoutMs: 2000 });

    // Real input: the button opens the dialog, the field takes the text, and the key asks to close it.
    await asked.ask('/eval', { expression: `[...document.querySelectorAll('${lane} button')].find((one) => one.textContent.includes('Add task')).setAttribute('data-asked', '1')` });
    await asked.ask('/click', { selector: '[data-asked]' });
    const title = page.locator('input[placeholder="Task title"]');
    await expect(title).toBeVisible();
    await asked.ask('/type', { selector: 'input[placeholder="Task title"]', text: 'Typed by a tool' });
    await expect(title).toHaveValue('Typed by a tool');
    await asked.ask('/script', { steps: [{ type: 'wait', selector: lane }] });
    await asked.ask('/keypress', { keys: 'Escape' });
    await expect(page.getByText('Discard unsaved changes?')).toBeVisible();
    await asked.ask('/drag', { fromSelector: lane, toSelector: lane, steps: 3 });
    const dropped = path.join(board, 'dropped.txt');
    writeFileSync(dropped, 'dropped');
    expect(await bodyOf('/drop-files', { selector: lane, paths: [dropped] })).toMatchObject({ dropped: 1 });
    // It opens a menu of the system, names it and closes it again.
    const menu = await asked.ask('/click', { selector: lane, button: 'right' });
    expect(menu.body).toMatchObject({ nativeMenu: isOriginal ? { opened: true, kind: 'edit', closed: true } : { opened: false } });

    // `ok` is said before it ends, so what counts is that nobody answers afterwards and that no other app came up instead.
    const closed = page.waitForEvent('close', { timeout: 15_000 });
    await asked.ask('/quit', {});
    asked.keep(SUITE);
    await closed;
    await expect.poll(() => readLockfile(board), { timeout: 15_000 }).toBeNull();
    await new Promise((resolve) => { setTimeout(resolve, 3000); });
    expect(readLockfile(board)).toBeNull();

    const refused = Object.entries(asked.statuses()).filter(([, status]) => status !== 200).map(([route]) => route);
    // The original's page has its stores for the tools under its dev server only, and the port has sessions only where
    // it may start agents.
    const known = isOriginal
      ? ['/renderer-state', '/store-state']
      : ['/terminal-state', '/pty-pipeline', '/memory-census', '/engine-state'];
    expect(refused).toEqual(known);
  } finally {
    await closeApp(app);
    cleanupTempProject(SUITE);
    cleanupTestDataDir(SUITE);
  }
});
