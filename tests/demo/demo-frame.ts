/**
 * What several specs of the demo tier need: a server over the finished build, the way into a frame, and what a frame says about itself.
 * `npm run build:demo` writes dist/demo/, and demo/boot.js documents the URL contract these specs drive.
 *
 * The server is a worker fixture and not a file-level beforeAll, because Playwright cuts tests under a beforeAll into as many groups as
 * there are shards. With no hook each test is its own group.
 */
import { test as base, expect, type Frame, type Page, type Locator } from '@playwright/test';
import path from 'node:path';
import { demoDistDir } from '../../demo/dist-dir.mjs';
import { startDemoServer } from '../../demo/static-server.mjs';
import { PLANNED_BILLING_PAGE, SCENES, playsCycle, type SceneDefinition } from '../captures/scenes';
import { SEND_TURN_TIMEOUT_MS } from '../../demo/send-turn';
import INVOICE_PDF_PLAN from '../captures/fixtures/demo/workflow-plans/wf-cw-invoice-pdf.json';
import { NO_GPU_FALLBACKS } from '../captures/helpers/scene-page';
import { DEMO_ARCHIVED_SUMMARIES, DEMO_KNOWLEDGE_GRAPH, DEMO_LANES_BY_PROJECT, DEMO_PROJECTS, DEMO_SESSIONS, DEMO_TASKS, PROJECT_CONTOSO, SESSION_EMPTY_STATES, SESSION_MIDDLEWARE, SESSION_RATE_LIMIT, SESSION_VALIDATE, SESSION_WEBSOCKET, DEMO_SCENE_TASKS, TASK_API_ERRORS, TASK_AUTH, TASK_LOGGING, TASK_MIDDLEWARE, TASK_RATE_LIMIT, TASK_SCHEMA, TASK_VALIDATE, TASK_WEBSOCKET, DEMO_HOST_AGENT_VERSIONS, DEMO_SSH_HOSTS, SESSION_REDIS_EXPIRE, TASK_REDIS_EXPIRE, TASK_REDIS_SLOWLOG } from '../captures/helpers/demo-dataset';
import { DEMO_COMPLETED_TASK_REPORT, DEMO_COMPLETED_TASK_SUMMARY } from '../captures/helpers/demo-task-report';
import { readAppVersion } from '../captures/helpers/demo-scrollback';
import { DEMO_BROWSER_ANNOTATION_ELEMENTS } from '../captures/helpers/demo-browser-annotations';
import { isBenignRendererError } from '../../demo/from-app/benign-page-errors';
import { formatCost, formatSpan } from '../../demo/from-app/format-session';

export const DIST_DIR = demoDistDir(path.resolve(__dirname, '..', '..'));

/**
 * demo/boot.js gives itself 20s to reach the reveal; the cold module load rides on top of that.
 * site-embed.spec.ts keeps the same number, so change both together.
 */
export const READY_TIMEOUT_MS = 25_000;

/** The opening project's columns, in board order, straight from the sample install. */
export const SWIMLANE_NAMES = DEMO_LANES_BY_PROJECT[PROJECT_CONTOSO].map((lane) => lane.name);

/** Every session in the sample install is a Monitor row, whichever project it belongs to. */
export const MONITOR_ROW_COUNT = DEMO_SESSIONS.length;

/**
 * The stops a contoso step track draws when its route takes every column: To Do, each of
 * contoso's route columns (neither To Do nor Done, and not archived), and Done. A route read
 * across every project's columns drew about seventeen.
 */
export const CONTOSO_FULL_TRACK_STOPS = DEMO_LANES_BY_PROJECT[PROJECT_CONTOSO].filter((lane) => lane.role === null && !lane.is_archived).length + 2;

/**
 * How many stops each Harden the API card's step track draws (the workflows scenes' seed).
 * Refactor API error handling starts at Executing, so its track skips Planning. Extract auth
 * middleware's route ends at Executing, so its track skips Code Review, Testing and Merge.
 */
export const WORKFLOW_TRACK_STOPS: Record<string, number> = {
  [TASK_SCHEMA]: CONTOSO_FULL_TRACK_STOPS,
  [TASK_LOGGING]: CONTOSO_FULL_TRACK_STOPS,
  [TASK_MIDDLEWARE]: CONTOSO_FULL_TRACK_STOPS - 3,
  [TASK_RATE_LIMIT]: CONTOSO_FULL_TRACK_STOPS,
  [TASK_AUTH]: CONTOSO_FULL_TRACK_STOPS,
  [TASK_API_ERRORS]: CONTOSO_FULL_TRACK_STOPS - 1,
};

/** The stops each element's step track draws, keyed by the attribute that names its task. */
export async function trackStopCounts(elements: Locator, keyAttribute: string): Promise<Record<string, number>> {
  return elements.evaluateAll((nodes, attribute) => Object.fromEntries(nodes.map((node) => [
    node.getAttribute(attribute) ?? '',
    node.querySelectorAll('[data-testid="workflow-step-track"] > [data-step-state]').length,
  ])), keyAttribute);
}

export type DemoServer = Awaited<ReturnType<typeof startDemoServer>>;

export interface DemoBootGlobal {
  __demoBoot?: {
    sceneName: string | null;
    focusRectOf(selector: string): { x: number; y: number; w: number; h: number } | null;
  };
}

export let server: DemoServer;

// One static server per worker, started before the worker's first test and closed with the
// worker. `auto` runs it for every test without each one naming it, and it sets the module's
// `server`, which is per worker process, so demoUrl below reads it as it always has.
export const test = base.extend<object, { demoServer: DemoServer }>({
  // eslint-disable-next-line no-empty-pattern -- Playwright reads a fixture's dependencies from this destructuring.
  demoServer: [async ({}, use: (started: DemoServer) => Promise<void>) => {
    server = await startDemoServer({ distDir: DIST_DIR, port: 0 });
    await use(server);
    await server.close();
  }, { scope: 'worker', auto: true }],
});

export function demoUrl(params: Record<string, string>): string {
  const url = new URL(server.url);
  // Opened directly the page hands over to the stage host (its own case below); this tier drives
  // the frame itself, at the frame size the project's viewport pins.
  url.searchParams.set('stage', '0');
  for (const [key, value] of Object.entries(params)) url.searchParams.set(key, value);
  return url.toString();
}

/**
 * Attach console-error and pageerror collectors that drop the known-benign renderer errors.
 * Returns a getter for what remains. Attach BEFORE navigating so the whole boot is covered.
 */
export function collectUnexpectedErrors(page: Page): () => string[] {
  const unexpected: string[] = [];
  page.on('console', (message) => {
    if (message.type() !== 'error' || isBenignRendererError(message.text())) return;
    unexpected.push(`console.error: ${message.text()}`);
  });
  page.on('pageerror', (error) => {
    if (isBenignRendererError(error)) return;
    unexpected.push(`pageerror: ${error.message}`);
  });
  return () => unexpected.slice();
}

export async function waitForDemoReady(page: Page): Promise<void> {
  // Either outcome ends the wait, so a boot that failed fails here with the card's own reason.
  // Without it the log says only that ready never came.
  await expect(page.locator('html[data-demo-ready="1"], [data-testid="demo-error"]').first()).toBeAttached({ timeout: READY_TIMEOUT_MS });
  expect(await page.getByTestId('demo-error').allTextContents(), 'the frame booted without the error card').toEqual([]);
  await expect(page.locator('html')).toHaveAttribute('data-demo-ready', '1');
}

export async function gotoScene(page: Page, params: Record<string, string>): Promise<void> {
  await page.goto(demoUrl(params));
  await waitForDemoReady(page);
}

/**
 * What demo/boot.js's extension sweep hid, in every frame of the page (the Browser pane's guest is
 * one). Playwright runs no extension, so anything listed here is the sweep hiding part of the app.
 */
export async function sweptNodes(page: Page): Promise<string[]> {
  const swept: string[] = [];
  for (const frame of page.frames()) {
    swept.push(...await frame.evaluate(() => Array.from(document.querySelectorAll('[data-demo-foreign]')).map((element) => {
      const testId = element.getAttribute('data-testid');
      return `${element.localName}${element.id ? `#${element.id}` : ''}${testId ? `[data-testid="${testId}"]` : ''} under ${element.parentElement?.localName ?? 'nothing'}`;
    })));
  }
  return swept;
}

/**
 * The text of every element matching `selector` that a drawn frame has shown. The Knowledge Graph's
 * labels sit at zero inline opacity until a frame of the WebGL scene places them.
 */
export async function shownTexts(page: Page, selector: string): Promise<string[]> {
  return page.locator(selector).evaluateAll((elements) => elements
    .filter((element) => Number((element as HTMLElement).style.opacity) > 0)
    .map((element) => element.textContent?.trim() ?? ''));
}

/**
 * Deeper assertions for the scenes other tests in this file build on, beyond the `ready` selector
 * every entry carries: the element a visitor would recognize the scene by, with the counts the
 * sample install fixes. Every bootable scene is booted below whether or not it has one of these.
 */
export const SCENE_MARKERS: Record<string, (page: Page) => Promise<void>> = {
  board: async (page) => {
    const swimlanes = page.locator('[data-swimlane-name]');
    await expect(swimlanes).toHaveCount(SWIMLANE_NAMES.length);
    const names = await swimlanes.evaluateAll((elements) =>
      elements.map((element) => element.getAttribute('data-swimlane-name')),
    );
    expect(names).toEqual(SWIMLANE_NAMES);
  },
  task: async (page) => {
    await expect(page.locator('[data-testid="task-title-text"]')).toHaveText('Extract auth middleware');
  },
  'browser-annotations': async (page) => {
    // A row's on-page flag reads true before the layer has answered, so the badges are checked in
    // the guest itself: the layer installed, its host drawn and not swept as an extension's node,
    // and every seeded element still one element on the page (the layer finds it by selector).
    // The badges sit in a closed shadow root, which nothing outside the layer can count.
    await expect(page.locator('[data-testid^="annotation-row-"]')).toHaveCount(DEMO_BROWSER_ANNOTATION_ELEMENTS.length);
    const selectors = DEMO_BROWSER_ANNOTATION_ELEMENTS.map((element) => element.selector);
    await expect.poll(async () => {
      const guest = page.frames().find((frame) => frame.url().includes('contoso-web'));
      if (!guest) return 'no guest frame';
      return guest.evaluate((elementSelectors) => {
        const layerWindow = window as Window & { __kangenticAnnotations?: unknown };
        if (!layerWindow.__kangenticAnnotations) return 'layer not installed';
        const host = document.querySelector('[data-kangentic-annotations]');
        if (!host) return 'no layer host';
        if (host.hasAttribute('data-demo-foreign')) return 'layer host swept';
        if (getComputedStyle(host).display === 'none') return 'layer host hidden';
        const unmatched = elementSelectors.filter((selector) => document.querySelectorAll(selector).length !== 1);
        return unmatched.length === 0 ? 'drawn' : `not one element: ${unmatched.join(', ')}`;
      }, selectors);
    }).toBe('drawn');
    for (let number = 1; number <= DEMO_BROWSER_ANNOTATION_ELEMENTS.length; number++) {
      await expect(page.locator(`[data-testid="annotation-row-${number}"]`)).toHaveAttribute('data-on-page', 'true');
    }
    await expect(page.locator('[data-testid="annotation-row-3"]')).toHaveAttribute('data-active', 'true');
  },
  'terminal-find': async (page) => {
    await expect(page.locator('[data-testid="terminal-find-input"]')).toHaveValue('auth');
    // The opening frame holds three matches on screen, and the newest is the active one.
    await expect(page.locator('[data-testid="terminal-find-count"]')).toHaveText(/^1 of \d+/);
  },
  changes: async (page) => {
    const branchScope = page.locator('[data-testid="changes-scope-branch"]');
    await expect(branchScope).toBeVisible();
    await expect(branchScope).toHaveAttribute('aria-checked', 'true');
    await expect(page.locator('[data-testid="changes-file-tree"]')).toContainText('routes.ts');
  },
  monitor: async (page) => {
    await expect(page.locator('[data-testid="monitor-page"]')).toBeVisible();
    await expect(page.locator('[data-testid="monitor-card"]')).toHaveCount(MONITOR_ROW_COUNT);
  },
  'column-handoff': async (page) => {
    // The scene's __mockSwimlanePatches seed only takes effect if hydrateSeededSwimlanePatches
    // actually finds and patches the lanes; the `ready` selector alone (the tab having switched)
    // proves nothing about the patch landing. OverviewToggle renders the column page's own
    // read-only ToggleSwitch, so this is the same aria-checked a visitor would read.
    const row = (name: string): Locator => page.locator('[data-testid="board-manager-overview-row"]').filter({ hasText: name });
    const handoff = (name: string): Locator => row(name).getByRole('switch', { name: 'Hand off context when the agent changes' });
    // On exactly where the agent changes, as the alt says. The two off are the sibling negatives
    // that keep the switch from simply always reading on: the dataset leaves every lane off.
    for (const name of ['Code Review', 'Testing', 'Merge']) await expect(handoff(name)).toHaveAttribute('aria-checked', 'true');
    for (const name of ['Planning', 'Executing']) await expect(handoff(name)).toHaveAttribute('aria-checked', 'false');
    await expect(row('Code Review')).toContainText('Codex CLI');
    await expect(row('Merge')).toContainText('GitHub Copilot CLI');
    // A model reads the way its column's form reads it: the name Claude reports, Codex's raw id.
    await expect(row('Planning')).toContainText('Opus 5');
    await expect(row('Code Review')).toContainText('gpt-5.5');
    // Every value reads whole at the site's frame. Before DataTable's colgroup carried the widths,
    // every column was an equal tenth of the table and "Plan (Read-Only)" was cut mid-glyph. The 1px
    // allowance absorbs sub-pixel rounding between font stacks; a real clip loses whole glyphs.
    const clipped = await page.evaluate(() => Array.from(document.querySelectorAll(
      '[data-testid="board-manager-overview-row"] [data-state="changed"] > span, [data-testid="board-manager-overview-row"] [data-state="unchanged"]',
    )).filter((label) => label.scrollWidth - label.clientWidth > 1).map((label) => label.textContent));
    expect(clipped).toEqual([]);
  },
  'edit-columns': async (page) => {
    // The Code Review form on the shared ladder: Codex CLI reviews on the model it was recorded on,
    // and there is no Effort field because Codex takes none from Kangentic. Without the dataset's
    // Codex capabilities the Model field would be missing too.
    const dialog = page.locator('[data-testid="board-manager-dialog"]');
    await expect(dialog.locator('input[data-testid="column-agent-override"]')).toHaveValue('Codex CLI');
    await expect(dialog.locator('input[data-testid="column-model-override"]')).toHaveValue('gpt-5.5');
    await expect(dialog.locator('[data-testid="column-effort-override"]')).toHaveCount(0);
    // Automation-free on purpose: column-automation is the configured counterpart.
    await expect(dialog.locator('[data-testid="column-automation-row"]')).toHaveCount(0);
    // Codex reports a turn end through its Stop hook (its adapter, carried by
    // DEMO_AGENT_OVERRIDES), so On agent turn end offers Add automation here as on the desktop.
    const group = (trigger: string): Locator => dialog.locator(`[data-testid="column-automation-group"][data-trigger="${trigger}"]`);
    await expect(group('turn_end').locator('[data-testid="column-automation-group-blocked"]')).toHaveCount(0);
    await expect(group('turn_end').locator('[data-testid="column-automation-add"]')).toBeVisible();
    await expect(group('enter').locator('[data-testid="column-automation-add"]')).toBeVisible();
  },
  'column-automation': async (page) => {
    // The same column as edit-columns, plus the one row column-handoff counts in its On enter cell.
    const dialog = page.locator('[data-testid="board-manager-dialog"]');
    await expect(dialog.locator('input[data-testid="column-agent-override"]')).toHaveValue('Codex CLI');
    await expect(dialog.locator('[data-testid="column-automation-row"]')).toHaveCount(1);
    await expect(dialog.locator('[data-testid="column-automation-row"]')).toContainText('Ask for a review pass');
  },
  'column-automation-turn-end': async (page) => {
    // The review loop on Testing: two Move to column rows at the turn end, in the order the runner
    // reads them, runnable because Claude reports a turn end, each with the marks
    // describeAutomationMarks gives it. A Condition is one funnel mark whatever lines it holds,
    // so the Agent evaluation row and the Text match row carry the same mark.
    const dialog = page.locator('[data-testid="board-manager-dialog"]');
    const turnEnd = dialog.locator('[data-testid="column-automation-group"][data-trigger="turn_end"]');
    const rows = turnEnd.locator('[data-testid="column-automation-row"]');
    expect(await rows.evaluateAll((nodes) => nodes.map((node) => node.getAttribute('data-name')))).toEqual(['Send findings back', 'On to Merge']);
    await expect(turnEnd.locator('[data-testid="column-automation-row"][data-can-run="false"]')).toHaveCount(0);
    await expect(turnEnd.locator('[data-testid="column-automation-group-blocked"]')).toHaveCount(0);
    const expected = [
      { marks: ['column-automation-condition-mark', 'column-automation-frequency-mark', 'column-automation-message-mark'], count: '3', sentence: 'Moves the task to Executing' },
      { marks: ['column-automation-condition-mark', 'column-automation-frequency-mark'], count: '1', sentence: 'Moves the task to Merge' },
    ];
    for (const [index, row] of expected.entries()) {
      const target = rows.nth(index);
      const marks = await target.locator('[data-testid="column-automation-row-title"]').evaluate((line) =>
        Array.from(line.querySelectorAll('[data-testid$="-mark"]')).map((mark) => mark.getAttribute('data-testid')));
      expect(marks).toEqual(row.marks);
      await expect(target.locator('[data-testid="column-automation-frequency-count"]')).toHaveText(row.count);
      await expect(target.locator('[data-testid="column-automation-row-sentence"]')).toHaveText(row.sentence);
    }
    // Sibling negative: the Testing form's enter group holds none of the board's other rows.
    await expect(dialog.locator('[data-testid="column-automation-group"][data-trigger="enter"] [data-testid="column-automation-row"]')).toHaveCount(0);
  },
  'column-automation-edit': async (page) => {
    // Send findings back opened in its editor on the Condition card, the closed cards naming the
    // row's own values. The Evaluation line shows its field, not the setup notice, which is what the
    // scene's Automation agent seed buys: the sample install chooses none.
    const editor = page.locator('[data-testid="edit-automation-dialog"]');
    await expect(editor.locator('[data-testid="edit-automation-name"]')).toHaveValue('Send findings back');
    await expect(editor.locator('[data-testid="edit-automation-card-condition"]')).toHaveAttribute('data-open', 'true');
    await expect(editor.locator('[data-testid="edit-automation-card-trigger-description"]')).toHaveText('On agent turn end');
    await expect(editor.locator('[data-testid="edit-automation-condition-setup"]')).toHaveCount(0);
    await expect(editor.locator('[data-testid="edit-automation-condition-line-evaluation"]')).toBeVisible();
    await expect(editor.locator('[data-testid="edit-automation-condition-line-reply"]')).toHaveCount(0);
    await expect(editor.locator('[data-testid="edit-automation-condition"]')).toHaveValue('The review found work the implementer can do');
    // A dialog, not a menu: no menu or popover is left open over it. The open card's own header is
    // a disclosure (`aria-expanded` on `edit-automation-card-<section>-header`), not a menu.
    await expect(page.locator('[aria-expanded="true"]:not([data-testid^="edit-automation-card-"])')).toHaveCount(0);
  },
  'task-mcp': async (page) => {
    // The scene-only task's window, maximized, over a board that now carries its card in Code
    // Review. As a still, the terminal paints the session's opening moment: the first three
    // kangentic_* calls with their results, the first naming the card by the number it carries, and
    // not yet the move, which the live frame plays from there.
    const sceneTask = DEMO_SCENE_TASKS.find((task) => task.id === TASK_VALIDATE);
    await expect(page.locator('[data-testid="task-title-text"]')).toHaveText(sceneTask?.title ?? '');
    await expect(page.locator(`[data-task-id="${TASK_VALIDATE}"]`).first()).toBeAttached();
    const painted = stripAnsi(await page.evaluate((sessionId) => (window as unknown as DemoElectronWindow).electronAPI.sessions.getScrollback(sessionId), SESSION_VALIDATE));
    for (const tool of ['kangentic_get_current_task', 'kangentic_list_columns', 'kangentic_list_automations']) {
      expect(painted, `the still shows ${tool}`).toContain(`${tool} (MCP)`);
    }
    expect(painted).toContain(`#${sceneTask?.display_id}`);
    expect(painted, 'the still is the opening moment, before the move').not.toContain('kangentic_move_task (MCP)');
    // The context bar names the Claude Code the recording ran on, which its header prints too.
    expect(painted).toContain('Claude Code v2.1.302');
    await expect(page.locator('[data-testid="task-detail-dialog"]')).toContainText('v2.1.302');
  },
  'ssh-remote-project': async (page) => {
    // The frame opens on redis, a project on a host: one host chip, connected, on its sidebar row,
    // and its own board, the plan waiting in Planning and the window's card in Executing.
    await expect(page.locator('[data-testid="project-host-chip"]')).toHaveCount(1);
    await expect(page.locator('[data-testid="project-host-chip"]')).toHaveAttribute('data-host-state', 'connected');
    await expect(page.locator(`[data-swimlane-name="Planning"] [data-task-id="${TASK_REDIS_SLOWLOG}"]`)).toBeAttached();
    await expect(page.locator(`[data-swimlane-name="Executing"] [data-task-id="${TASK_REDIS_EXPIRE}"]`)).toBeAttached();
    await expect(page.locator('[data-testid="task-title-text"]')).toHaveText('Pin EXPIRE with a negative TTL');
    // The window keeps the frame's right edge (fitAnchor), so the plan waiting in Planning, half of
    // what the scene shows, is not under it. Read from live layout, with a pixel of rounding.
    const planningCard = await page.locator(`[data-swimlane-name="Planning"] [data-task-id="${TASK_REDIS_SLOWLOG}"]`).first().boundingBox();
    const windowFrame = await page.locator('[data-testid^="window-frame-"]').first().boundingBox();
    expect(planningCard, 'the Planning card has a box').not.toBeNull();
    expect(windowFrame, 'the task window has a box').not.toBeNull();
    expect((planningCard?.x ?? 0) + (planningCard?.width ?? 0), 'the Planning card ends left of the window').toBeLessThanOrEqual((windowFrame?.x ?? 0) + 1);
    // The terminal is the host session's: Claude Code on Linux in the task's worktree under the
    // host folder, with nothing of the recording machine's Windows in it.
    const painted = stripAnsi(await page.evaluate((sessionId) => (window as unknown as DemoElectronWindow).electronAPI.sessions.getScrollback(sessionId), SESSION_REDIS_EXPIRE));
    expect(painted).toContain('~/redis/.kangentic/worktrees/pin-expire-negative-ttl');
    expect(painted).not.toMatch(/C:\\|\/mnt\/[a-z]\//);
    // The context bar names the host's shell and the version its recording ran on.
    const contextBar = page.locator('[data-testid="task-detail-dialog"] [data-testid="usage-bar"]');
    await expect(contextBar.locator('[data-fold-id="shell"]')).toHaveText('bash');
    await expect(contextBar).toContainText(`v${DEMO_HOST_AGENT_VERSIONS.claude}`);
  },
  'ssh-remote-host': async (page) => {
    // The host row as the scene seeds it: Build server at dev@build-box, connected, one project,
    // and the program at the app's own version with the two terminals redis runs there.
    const host = DEMO_SSH_HOSTS[0];
    await expect(page.locator('[data-testid="ssh-host-row"]')).toHaveCount(1);
    await expect(page.locator('[data-testid="ssh-host-name"]')).toHaveText(host.name);
    await expect(page.locator('[data-testid="ssh-host-destination"]')).toHaveText(host.destination);
    await expect(page.locator('[data-testid="ssh-host-connection"]')).toContainText('Connected');
    await expect(page.locator('[data-testid="ssh-host-project-count"]')).toContainText('1 project');
    await expect(page.locator('[data-testid="ssh-host-program-sessions"]')).toContainText('2 terminals running');
    // The version the build stamps into the frame, so the row reads no older program.
    await expect(page.locator('[data-testid="ssh-host-program-version"]')).toContainText(readAppVersion());
  },
  workflows: async (page) => {
    const view = page.locator('[data-testid="workflows-view"]');
    const cards = view.locator('[data-testid="workflow-canvas-card"]');
    await expect(cards).toHaveCount(Object.keys(WORKFLOW_TRACK_STOPS).length);
    // Nothing selected, so every link shows its own state: met where its blocker is done, open
    // where it is not. A selection would restyle the links around it and fade the rest.
    await expect(view.locator('[data-testid="workflow-canvas-card"][data-selected="true"]')).toHaveCount(0);
    await expect(view.locator('path.react-flow__edge-path[data-link-state="satisfied"]')).toHaveCount(2);
    await expect(view.locator('path.react-flow__edge-path[data-link-state="pending"]')).toHaveCount(3);
    // Each track runs over contoso's own columns: the mock reads a route on the task's own board.
    expect(await trackStopCounts(cards, 'data-workflow-task-key')).toEqual(WORKFLOW_TRACK_STOPS);
    await expect(view.locator('[data-testid="workflow-run-order-row"]')).toHaveCount(Object.keys(WORKFLOW_TRACK_STOPS).length);
    await expect(view.locator('[data-testid="workflow-agent-pane"]')).toHaveAttribute('data-collapsed', 'true');
  },
  'workflow-draft': async (page) => {
    // A plan before Start: the tasks the recorded workflow agent saved (no board task behind any),
    // the billing page selected, and its one link lit as what it waits for.
    const view = page.locator('[data-testid="workflows-view"]');
    const cards = view.locator('[data-testid="workflow-canvas-card"]');
    await expect(cards).toHaveCount(INVOICE_PDF_PLAN.tasks.length);
    await expect(view.locator('[data-testid="workflow-canvas-card"][data-selected="true"]')).toHaveAttribute('data-workflow-task-key', PLANNED_BILLING_PAGE);
    await expect(view.locator('[data-testid="workflow-inspector-title"]')).toContainText('Billing page invoice downloads');
    await expect(view.locator('[data-testid="workflow-start"]')).toBeVisible();
    await expect(view.locator('path.react-flow__edge-path[data-link-relation="blocker"]')).toHaveCount(1);
    // Planned tracks run over contoso's own columns too, every column of it on this plan.
    expect(await trackStopCounts(cards, 'data-workflow-task-key')).toEqual(
      Object.fromEntries(INVOICE_PDF_PLAN.tasks.map((task) => [task.key, CONTOSO_FULL_TRACK_STOPS])),
    );
    // The agent pane is open on the recording's end: the agent idle after the save the canvas
    // draws, which its terminal shows, the first save of one task above it.
    await expect(view.locator('[data-testid="workflow-agent-pane"]')).not.toHaveAttribute('data-collapsed', 'true');
    const agentSessionId = await page.evaluate(async () => {
      const sessions = await (window as unknown as DemoElectronWindow).electronAPI.sessions.list();
      return sessions.find((session) => session.workflowId)?.id ?? null;
    });
    expect(agentSessionId, 'the pane opened the workflow agent').not.toBeNull();
    const painted = stripAnsi(await page.evaluate((sessionId) => (window as unknown as DemoElectronWindow).electronAPI.sessions.getScrollback(sessionId), agentSessionId as string));
    expect(painted).toContain('kangentic_save_workflow (MCP)');
    expect(painted).toContain(`Saved: ${INVOICE_PDF_PLAN.tasks.length} tasks, ${INVOICE_PDF_PLAN.links.length} link`);
  },
  'board-workflow': async (page) => {
    // The four members still on the board carry the strip; the two done ones are archived.
    const live = [TASK_AUTH, TASK_API_ERRORS, TASK_MIDDLEWARE, TASK_RATE_LIMIT];
    const cards = page.locator(live.map((id) => `[data-task-id="${id}"]`).join(', '));
    await expect(page.locator('[data-testid="workflow-card-strip"]')).toHaveCount(live.length);
    expect(await trackStopCounts(cards, 'data-task-id')).toEqual(Object.fromEntries(live.map((id) => [id, WORKFLOW_TRACK_STOPS[id]])));
    // One blocker is named; two are counted (boardWaiting).
    await expect(page.locator(`[data-task-id="${TASK_AUTH}"] [data-testid="workflow-status-bar"]`)).toContainText('Blocked by #4');
    await expect(page.locator(`[data-task-id="${TASK_API_ERRORS}"] [data-testid="workflow-status-bar"]`)).toContainText('Blocked by 2 tasks');
    // The running workflow lights the app rail's Workflows mark green.
    await expect(page.locator('[data-testid="app-rail-workflows-mark"]')).toHaveAttribute('data-tone', 'working');
  },
  'session-states': async (page) => {
    // The scene's `ready` selector (the Onboarding empty states card existing at all) resolves
    // whether or not demo/boot.js's new session.status patch actually landed: that card is in the
    // sample install either way. CardStatusBar's own testid is what a visitor reads the state from.
    const pausedCard = page.locator('[data-task-id="task-cw-empty-states"]');
    await expect(pausedCard.locator('[data-testid="status-bar"]')).toContainText('Paused');
    const queuedCard = page.locator('[data-task-id="task-cw-rate-limit"]');
    await expect(queuedCard.locator('[data-testid="status-bar"]')).toContainText('Queued');
    // Sibling negative, in the SAME boot rather than a second one: the scene's own click step
    // targets the middleware session, which the patch does not name and which stays 'running' in
    // the dataset, so its card keeps the running footer instead of picking up Paused or Queued
    // from a patch that landed on the wrong row.
    const middlewareCard = page.locator(`[data-task-id="${TASK_MIDDLEWARE}"]`);
    await expect(middlewareCard.locator('[data-testid="usage-bar"]')).toBeVisible();
    await expect(middlewareCard.locator('[data-testid="status-bar"]')).toHaveCount(0);
    // The seed folds the patches in before it builds the Monitor, so the Monitor shows the two
    // stopped as the board does. Applied to the rows afterwards, both rows still read running.
    expect((await monitorFields(page, SESSION_EMPTY_STATES))?.status).toBe('suspended');
    expect((await monitorFields(page, SESSION_RATE_LIMIT))?.status).toBe('queued');
    // A card that is not live shows its task's description (monitorSlotKind), which main's
    // snapshot always carries; without it the paused and queued cards printed agent output.
    const description = (taskId: string) => DEMO_TASKS.find((task) => task.id === taskId)?.description;
    expect((await monitorFields(page, SESSION_EMPTY_STATES))?.description).toBe(description('task-cw-empty-states'));
    expect((await monitorFields(page, SESSION_RATE_LIMIT))?.description).toBe(description('task-cw-rate-limit'));
    // A queued session has never started, so it has no usage: no model and no context.
    expect(await monitorFields(page, SESSION_RATE_LIMIT)).toMatchObject({ modelDisplayName: null, contextPercent: null });
    const queuedUsage = await page.evaluate(async (sessionId) => {
      const usage = await (window as unknown as { electronAPI: { sessions: { getUsage: () => Promise<Record<string, unknown>> } } }).electronAPI.sessions.getUsage();
      return usage[sessionId] ?? null;
    }, SESSION_RATE_LIMIT);
    expect(queuedUsage).toBeNull();
  },
  'session-resume': async (page) => {
    // The resuming card draws the spinner footer rather than a model: main has no usage for a
    // respawned agent until its status line paints, and the seed holds the session's back.
    const resumingCard = page.locator(`[data-task-id="${TASK_WEBSOCKET}"]`);
    await expect(resumingCard.locator('[data-testid="usage-bar"]')).toContainText('Resuming agent...');
    await expect(resumingCard.locator('[data-testid="usage-bar-model"]')).toHaveCount(0);
    // A resumed agent keeps what its previous run said (message-trail-tracker.ts reads it at once).
    await expect(resumingCard.locator('[data-testid="task-card-trail"]')).toBeVisible();
    const pausedCard = page.locator('[data-task-id="task-cw-empty-states"]');
    await expect(pausedCard.locator('[data-testid="status-bar"]')).toContainText('Paused');
    // Sibling negative: a session the scene does not patch keeps its model footer, so the held
    // usage landed on the resuming session alone.
    await expect(page.locator(`[data-task-id="${TASK_MIDDLEWARE}"] [data-testid="usage-bar-model"]`)).toBeVisible();
    // The Monitor row agrees with the card: no model and no context before the usage arrives.
    expect(await monitorFields(page, SESSION_WEBSOCKET)).toMatchObject({ status: 'running', modelDisplayName: null, contextPercent: null });
  },
  'notification-toast': async (page) => {
    // The exit push raised the app's own toast, in its titled shape.
    const toast = page.locator('[data-testid="toast"]');
    await expect(toast.getByTestId('toast-title')).toHaveText('Session ended');
    await expect(toast.getByTestId('toast-body')).toContainText('exited with code 0.');
    // A still holds the countdown line where it starts (boot.js freezes that one Web Animation),
    // so every shot draws it empty. Read twice, apart, so a line that was merely early fails.
    const fillScale = () => toast.getByTestId('toast-countdown').evaluate((line) => {
      const fill = line.firstElementChild;
      return fill ? new DOMMatrixReadOnly(getComputedStyle(fill).transform).a : null;
    });
    expect(await fillScale()).toBe(0);
    await page.waitForTimeout(600);
    expect(await fillScale()).toBe(0);
  },
  'completed-tasks': async (page) => {
    // Only the open project's archive, as the desktop's per-project DB answers, and every row
    // carries the stats its last session left, so the footer is not "$0.00 total cost".
    const contosoArchived = DEMO_TASKS.filter((task) => task.projectId === PROJECT_CONTOSO && task.archivedDaysAgo);
    const dialog = page.locator('[data-testid="completed-tasks-dialog"]');
    await expect(dialog).toContainText(`Completed Tasks (${contosoArchived.length})`);
    await expect(dialog).toContainText(`${contosoArchived.length} tasks`);
    await expect(dialog).not.toContainText('$0.00 total cost');
    const summarized = new Set(DEMO_ARCHIVED_SUMMARIES.map((summary) => summary.taskId));
    for (const task of contosoArchived) expect(summarized.has(task.id), `${task.id} has no summary`).toBe(true);
  },
  'completed-task': async (page) => {
    // The header strip reads the Completed Tasks row's own summary for its cost. The seeded report
    // carries the run's authored activity split, so Active and Waiting replace Agent runtime, each
    // the report's own figure (their sum is the row's runtime, held in demo-archived-summaries).
    const rowSummary = DEMO_COMPLETED_TASK_SUMMARY;
    const activity = DEMO_COMPLETED_TASK_REPORT.activity;
    expect(activity, 'the seeded report carries no activity split').not.toBeNull();
    const strip = page.locator('[data-testid="completed-header-strip"]');
    await expect(strip.locator('[data-testid="completed-metric-cost"]')).toContainText(formatCost(rowSummary.costUsd));
    await expect(strip.locator('[data-testid="completed-metric-agent-runtime"]')).toHaveCount(0);
    await expect(strip.locator('[data-testid="completed-metric-active"]')).toContainText(formatSpan(activity?.activeMs ?? 0));
    await expect(strip.locator('[data-testid="completed-metric-waiting"]')).toContainText(formatSpan(activity?.waitingMs ?? 0));
    await expect(page.locator('[data-testid="completed-panel-summary"]')).toBeVisible();
    // The Route card's timeline draws over the route.
    await expect(page.locator('[data-testid="route-timeline-lane"]')).toBeVisible();
    // The seeded report, not the one the mock derives: a written summary, a route whose repeated
    // columns draw a card per visit, the commits, and the run's own changed files.
    await expect(page.locator('[data-testid="completed-task-summary-text"]')).toBeVisible();
    await expect(page.locator('[data-testid="completed-summary-state-pending"]')).toHaveCount(0);
    await expect(page.locator('[data-testid="route-column-pill"]')).toHaveCount(DEMO_COMPLETED_TASK_REPORT.route.length);
    await expect(page.locator('[data-testid="route-visit"]')).toHaveCount(DEMO_COMPLETED_TASK_REPORT.route.reduce((sum, column) => sum + column.visits.length, 0));
    await expect(page.locator('[data-testid="completed-commits"]')).toBeVisible();
    await expect(page.locator('[data-testid="completed-changed-file"]')).toHaveCount(rowSummary.filesChanged);
  },
  'completed-task-usage': async (page) => {
    const rowSummary = DEMO_COMPLETED_TASK_SUMMARY;
    await expect(page.locator('[data-testid="completed-panel-usage"]')).toBeVisible();
    // Every run, each naming its conversation in a Session pill: two distinct pills, the main
    // conversation and Code Review's isolated one.
    await expect(page.locator('[data-testid="completed-run-row"]')).toHaveCount(DEMO_COMPLETED_TASK_REPORT.conversations.reduce((sum, conversation) => sum + conversation.runs.length, 0));
    const sessionPills = await page.locator('[data-testid="completed-copy-conversation-id"]').allTextContents();
    expect(new Set(sessionPills).size).toBe(DEMO_COMPLETED_TASK_REPORT.conversations.length);
    // The Runs Total adds back to the row's cost.
    await expect(page.locator('[data-testid="completed-runs-total"]')).toContainText(formatCost(rowSummary.costUsd));
    // The Agents card reads the seeded ledger, never the derived report's session totals.
    const agents = page.locator('[data-testid="completed-agents"]');
    await expect(agents.locator('[data-testid="completed-agent-row"]')).toHaveCount(DEMO_COMPLETED_TASK_REPORT.agents.length);
    await expect(agents).not.toContainText('From session totals');
    // Its Total is the strip's Cost.
    await expect(agents.locator('[data-testid="completed-agents-total"]')).toContainText(formatCost(rowSummary.costUsd));
    // A condition met and a condition not met, in the order they were asked.
    const outcomes = await page.locator('[data-testid="completed-call-outcome"]').evaluateAll((nodes) => nodes.map((node) => node.getAttribute('data-outcome')));
    expect(outcomes).toEqual(['ran', 'skipped']);
  },
  'knowledge-graph': async (page) => {
    // The map drew in a real 3D context. This tier runs on the headless shell the release's
    // poster job shoots with, so this is the proof the poster gets one, not the no-map card.
    for (const fallback of NO_GPU_FALLBACKS) await expect(page.locator(fallback)).toHaveCount(0);
    // One island per project, each labelled. An island label's inline opacity is written only by
    // a frame the WebGL scene drew (positionLabels), so `1` is a frame landing, not a mount.
    const projectIds = Object.keys(DEMO_KNOWLEDGE_GRAPH.projects);
    const islandLabels = page.locator('[data-testid="knowledge-graph-island-label"]');
    await expect(islandLabels).toHaveCount(projectIds.length);
    const islandOpacities = await islandLabels.evaluateAll((elements) => elements.map((element) => (element as HTMLElement).style.opacity));
    expect(islandOpacities).toEqual(projectIds.map(() => '1'));
    // Named regions showing: at least one pill drawn, and every drawn pill carries a region name
    // the fixture holds, never a placeholder.
    const regionNames = new Set(Object.values(DEMO_KNOWLEDGE_GRAPH.projects).flatMap((project) => project.projection.clusterings.flatMap((clustering) => clustering.regions.map((region) => region.label))));
    const shownPills = await shownTexts(page, '[data-testid="knowledge-graph-cluster-label"]');
    expect(shownPills.length).toBeGreaterThan(0);
    for (const pill of shownPills) expect(regionNames.has(pill), `region pill "${pill}"`).toBe(true);
  },
  // One project's map alone: framed close enough that conversation titles show, each one of that
  // project's own task titles, and no island labels (a single map is not an island).
  ...Object.fromEntries(DEMO_PROJECTS.map((project) => [`knowledge-graph-${project.name}`, async (page: Page) => {
    for (const fallback of NO_GPU_FALLBACKS) await expect(page.locator(fallback)).toHaveCount(0);
    await expect(page.locator('[data-testid="knowledge-graph-island-label"]')).toHaveCount(0);
    const ownTitles = new Set(DEMO_TASKS.filter((task) => task.projectId === project.id).map((task) => task.title));
    const shownTitles = await shownTexts(page, '[data-testid="knowledge-graph-node-title"]');
    expect(shownTitles.length, `${project.name} shows no conversation title`).toBeGreaterThan(0);
    // A chip may truncate a long title with an ellipsis, so it is matched as a prefix.
    for (const shown of shownTitles) {
      const prefix = shown.replace(/…$|\.\.\.$/, '').trim();
      expect([...ownTitles].some((title) => title.startsWith(prefix)), `${project.name} shows "${shown}", not one of its own tasks`).toBe(true);
    }
  }])),
  'activity-overlay': async (page) => {
    const overlay = page.locator('[data-testid="activity-debug-overlay"]');
    // `ready` only waits for this element to mount, which happens as soon as ANY session in the
    // project is 'running' - with or without real snapshot data (ActivityDebugOverlayContent
    // renders on `projectSessionIds.length > 0` alone). If activityStatsCache never populated, or
    // activityStatsFor threw while the seed built it, the panel falls back to its own "no state"
    // diagnostic instead of failing the boot, which the ready gate would not catch.
    await expect(overlay).not.toContainText('Activity engine has no state');
    // One row per running contoso-web session, proving activityStatsCache was populated for
    // every one of them and not just enough to dodge the diagnostic above.
    const runningContosoSessionIds = DEMO_SESSIONS
      .filter((session) => session.projectId === PROJECT_CONTOSO && session.status === 'running')
      .map((session) => session.id);
    for (const sessionId of runningContosoSessionIds) {
      await expect(overlay.locator(`[data-session-id="${sessionId}"]`)).toBeVisible();
    }
    // The derived reason branches, read off one session of each activity kind: activityStatsFor's
    // three-way switch (permission / thinking-with-tool / idle) drives the pill label straight
    // from the seeded session, so a wrong branch here means the derivation broke, not the wiring
    // checked above. currentTool is the seeded session's own last event, not an invented value.
    const middlewareRow = overlay.locator(`[data-session-id="${SESSION_MIDDLEWARE}"]`);
    await expect(middlewareRow).toContainText('Thinking');
    await expect(middlewareRow).toContainText('running Bash');
    await expect(overlay.locator(`[data-session-id="${SESSION_WEBSOCKET}"]`)).toContainText('Awaiting permission');
    await expect(overlay.locator(`[data-session-id="${SESSION_RATE_LIMIT}"]`)).toContainText('Idle');
  },
};

export interface DemoReadyMessage { type: string; scene: string | null; version: string; focus: { x: number; y: number; w: number; h: number } | null }

export interface HostFrameOptions {
  /** The frame's parameters beside `view` and `embed`. Given, they replace the default `still=1`. */
  params?: Record<string, string>;
  /**
   * Put the frame in a page taller than the viewport, scrolled so half the frame is on screen
   * before it loads (its top half, or its bottom half), and record in `window.__hostMoves` every
   * position the page takes after that.
   */
  halfOnScreen?: HostHalf;
}

/** Which half of a frame hosted half on screen the viewport shows. */
export type HostHalf = 'top' | 'bottom';

/** Page above and below a frame hosted half on screen. */
export const HOST_MARGIN_PX = 1500;

/** How much of the 1000 px frame sits on the other side of the viewport's edge, in the host. */
export const HOST_OFFSCREEN_PX = 500;

/** Where the host page is scrolled before the frame loads: the frame's top half or bottom half in view. */
export function hostStartY(half: HostHalf): number {
  return half === 'top' ? HOST_MARGIN_PX - HOST_OFFSCREEN_PX : HOST_MARGIN_PX + HOST_OFFSCREEN_PX;
}

/** Where the demo server serves the page that hosts a frame half on screen. */
export const HALF_ON_SCREEN_HOST_PATH = '/host-half-on-screen.html';

/**
 * Scrolls the host before the frame loads: Chromium paints no frames for a cross-origin frame
 * that is off screen, so one hosted below the fold never boots. The recorder samples every
 * animation frame as well as each scroll event, so a scroll that a later one puts back still shows.
 */
export function hostScrollRecorder(half: HostHalf): string {
  return `<script>
  window.scrollTo(0, ${hostStartY(half)});
  var start = { x: window.scrollX, y: window.scrollY };
  window.__hostStart = start;
  window.__hostMoves = [];
  function recordHostMove() {
    if (window.scrollX !== start.x || window.scrollY !== start.y) window.__hostMoves.push(window.scrollX + ',' + window.scrollY);
  }
  window.addEventListener('scroll', recordHostMove);
  (function sample() { recordHostMove(); window.requestAnimationFrame(sample); })();
</script>`;
}

/** Host the frame in an iframe the site's way and hand back the frame plus a message reader. */
export async function hostFrame(page: Page, sceneName: string, options: HostFrameOptions = {}): Promise<() => Promise<DemoReadyMessage[]>> {
  const src = demoUrl({ view: sceneName, embed: '1', ...(options.params ?? { still: '1' }) });
  const messageRecorder = '<script>window.__demoMessages = []; window.addEventListener("message", (event) => { window.__demoMessages.push(event.data); });</script>';
  const iframe = `<iframe id="demo" width="1600" height="1000" style="border:0" src="${src}"></iframe>`;
  if (options.halfOnScreen) {
    const spacer = `<div style="height:${HOST_MARGIN_PX}px"></div>`;
    const body = `${messageRecorder}<style>body { margin: 0 } iframe { display: block }</style>${spacer}${iframe}${spacer}${hostScrollRecorder(options.halfOnScreen)}`;
    // Served, not set as content: an about:blank host is not a secure context, so neither is the
    // frame, and crypto.randomUUID and the microphone are missing. kangentic.com is https; localhost
    // is a secure context too, and a different site from the server's 127.0.0.1.
    // The icon link keeps a full browser from asking the server for a favicon it 404s.
    server.routes[HALF_ON_SCREEN_HOST_PATH] = { body: `<!doctype html><html><head><link rel="icon" href="data:,"></head><body>${body}</body></html>` };
    await page.goto(`http://localhost:${server.port}${HALF_ON_SCREEN_HOST_PATH}`);
  } else {
    await page.setContent(messageRecorder + iframe);
  }
  await expect(page.frameLocator('#demo').locator('html')).toHaveAttribute('data-demo-ready', '1', { timeout: READY_TIMEOUT_MS });
  return () => page.evaluate(() => (window as { __demoMessages?: DemoReadyMessage[] }).__demoMessages ?? []);
}

/** The frame inside the page's `#demo` iframe, to evaluate in. */
export async function demoContentFrame(page: Page): Promise<Frame> {
  const frame = await (await page.locator('#demo').elementHandle())?.contentFrame();
  if (!frame) throw new Error('the demo iframe has no content frame');
  return frame;
}

// ---- live replay and what a visitor can start ----------------------------------------------
// A still frame paints each terminal's final state from the inline seed and never fetches a
// recording; the live frame replays each recording's timed stream, fetched from the same origin
// when a terminal mounts, and a drag into an auto-spawn column or a new Command Terminal starts
// the boot recorded for it, the way the desktop starts the agent.

export interface DemoSessionRow { id: string; taskId: string | null; projectId: string; status: string; transient?: boolean; workflowId?: string | null }

export interface DemoTaskRow { id: string; title: string; session_id: string | null }

export interface DemoElectronWindow {
  electronAPI: {
    sessions: {
      list: () => Promise<DemoSessionRow[]>;
      getActivity: () => Promise<Record<string, string>>;
      onData: (callback: (sessionId: string, data: string) => void) => () => void;
      getScrollback: (sessionId: string) => Promise<string>;
      __resizeCalls?: Array<{ sessionId: string; cols: number; rows: number }>;
    };
    tasks: { list: () => Promise<DemoTaskRow[]> };
  };
}

export interface DemoMonitorWindow {
  __mockMonitorRows?: Array<{
    sessionId: string; activity: string; outputPeek?: string[]; columnName?: string;
    status?: string; modelDisplayName?: string | null; contextPercent?: number | null; description?: string | null;
  }>;
}

export interface MonitorFields { status?: string; modelDisplayName?: string | null; contextPercent?: number | null; description?: string | null }

/** The Monitor snapshot fields a row carries beyond its activity: the status, model, context, and description. */
export function monitorFields(page: Page, sessionId: string): Promise<MonitorFields | null> {
  return page.evaluate((id) => {
    const row = ((window as unknown as DemoMonitorWindow).__mockMonitorRows ?? []).find((candidate) => candidate.sessionId === id);
    return row ? { status: row.status, modelDisplayName: row.modelDisplayName, contextPercent: row.contextPercent, description: row.description } : null;
  }, sessionId);
}

/** The Monitor row state the mock publishes: what a card shows without opening a terminal. */
export function monitorRow(page: Page, sessionId: string): Promise<{ activity: string; peek: string; columnName: string | null } | null> {
  return page.evaluate((id) => {
    const row = ((window as unknown as DemoMonitorWindow).__mockMonitorRows ?? []).find((candidate) => candidate.sessionId === id);
    return row ? { activity: row.activity, peek: (row.outputPeek ?? []).join(' | '), columnName: row.columnName ?? null } : null;
  }, sessionId);
}

/**
 * How many DISTINCT output peeks a session's Monitor row shows over the given span.
 *
 * A caller proving a positive claim ("it changes") passes `stopAtChanges` and gets the count as
 * soon as it reaches that many, with the span as the ceiling. A caller proving "nothing changes"
 * omits it and always waits the whole span.
 */
export async function countPeekChanges(page: Page, sessionId: string, spanMs: number, stopAtChanges?: number): Promise<number> {
  return page.evaluate(({ id, span, stopAt }) => new Promise<number>((resolve) => {
    let previous: string | null = null;
    let changes = 0;
    const finish = (): void => { clearInterval(timer); clearTimeout(ceiling); resolve(changes); };
    const timer = setInterval(() => {
      const row = ((window as unknown as DemoMonitorWindow).__mockMonitorRows ?? []).find((candidate) => candidate.sessionId === id);
      const peek = (row?.outputPeek ?? []).join(' | ');
      if (previous !== null && peek !== previous) changes += 1;
      previous = peek;
      if (stopAt !== null && changes >= stopAt) finish();
    }, 100);
    const ceiling = setTimeout(finish, span);
  }), { id: sessionId, span: spanMs, stopAt: stopAtChanges ?? null });
}

export interface WindowGeometry { x: number; y: number; w: number; h: number }

/** The window manager's DEFAULT rect (defaultWindowGeometry: 0.58 of the frame, centred). */
export const DEFAULT_WINDOW_GEOMETRY: WindowGeometry = { x: 0.21, y: 0.15, w: 0.58, h: 0.7 };

/**
 * One floating task-detail window, by default at the window manager's default rect: the window a
 * visitor's own click opens and the one each task session was recorded at. Unlike the fitted
 * `task` scene it is a fixed fraction, so its grid moves with the display, which is what the hold
 * cases below need.
 */
export function floatingWindowState(taskId: string, title: string, geometry: WindowGeometry = DEFAULT_WINDOW_GEOMETRY) {
  return {
    config: {
      workspaceByProject: {
        'proj-contoso-web': {
          version: 1,
          windows: [{
            taskId,
            kind: 'task-detail',
            title,
            geometry,
            restoreGeometry: null,
            state: 'floating',
          }],
          tileTree: null,
          tileTreeRect: { x: 0, y: 0, w: 1, h: 1 },
          focusedTaskId: taskId,
        },
      },
    },
  };
}

export function encodeState(state: unknown): string {
  return Buffer.from(JSON.stringify(state)).toString('base64url');
}

/**
 * Total bytes the mock delivers for one session over the given span, through its own data path.
 * A caller proving a positive claim passes `stopAtBytes` and gets the total as soon as it reaches
 * that many, with the span as the ceiling. A caller proving "nothing streams" omits it.
 */
export function streamedBytes(page: Page, sessionId: string, spanMs: number, stopAtBytes?: number): Promise<number> {
  return page.evaluate(({ id, span, stopAt }) => new Promise<number>((resolve) => {
    const api = (window as unknown as DemoElectronWindow).electronAPI;
    let total = 0;
    const finish = (): void => { unsubscribe(); clearTimeout(ceiling); resolve(total); };
    const unsubscribe = api.sessions.onData((candidate, data) => {
      if (candidate === id) total += data.length;
      if (stopAt !== null && total >= stopAt) finish();
    });
    const ceiling = setTimeout(finish, span);
  }), { id: sessionId, span: spanMs, stopAt: stopAtBytes ?? null });
}

export function recordingRequests(page: Page): () => string[] {
  const urls: string[] = [];
  page.on('request', (request) => {
    if (request.url().includes('/recordings/')) urls.push(request.url());
  });
  return () => urls.slice();
}

/**
 * A terminal frame as plain text. A frame spells runs of spaces as cursor-forward moves, so those
 * become a space before the rest of the escapes go.
 */
export function stripAnsi(text: string): string {
  return text.replace(/\x1b\[\d*C/g, ' ').replace(/\x1b\[[0-9;?]*[A-Za-z]/g, '').replace(/ +/g, ' ');
}

/**
 * Resolves with the first session id the mock's onData listeners deliver bytes for. `only` scopes
 * it to one session, which every caller wants: the sample install's pre-seeded working sessions
 * now play frames into whatever terminal is mounted, so an unscoped listener resolves on whoever
 * happens to repaint first rather than on the session the test started.
 */
export function firstStreamedSession(page: Page, timeoutMs: number, only?: string): Promise<string | null> {
  return page.evaluate(({ timeout, wanted }) => new Promise<string | null>((resolve) => {
    const api = (window as unknown as DemoElectronWindow).electronAPI;
    // Whatever the sample install already has running: those play their recordings' frames into
    // whichever terminal is mounted, so without this the listener resolves on whoever repaints
    // first rather than on the session the test started. A spawn's id is minted at spawn time,
    // so it cannot be named up front; not being one of these is what identifies it.
    const seeded = new Set(((window as unknown as DemoMonitorWindow).__mockMonitorRows ?? []).map((row) => row.sessionId));
    const timer = setTimeout(() => resolve(null), timeout);
    const unsubscribe = api.sessions.onData((sessionId, data) => {
      if (!data) return;
      if (wanted === null ? seeded.has(sessionId) : sessionId !== wanted) return;
      clearTimeout(timer);
      unsubscribe();
      resolve(sessionId);
    });
  }), { timeout: timeoutMs, wanted: only ?? null });
}

export interface Grid { cols: number; rows: number }

/** The grid the session's terminal mounted with: the last resize the renderer sent the mock for it. */
export function mountedGrid(page: Page, sessionId: string): Promise<Grid | null> {
  return page.evaluate((id) => {
    const calls = (window as unknown as DemoElectronWindow).electronAPI.sessions.__resizeCalls ?? [];
    const last = calls.filter((call) => call.sessionId === id).pop();
    return last ? { cols: last.cols, rows: last.rows } : null;
  }, sessionId);
}

export interface ReplayState { mode: 'bytes' | 'frames' | null; held: Grid | null }

/** How the seed is feeding a session's terminal (window.__demoReplayMode) and the grid it holds it at, if any (window.__demoHeldGrid). */
export function replayState(page: Page, sessionId: string): Promise<ReplayState> {
  return page.evaluate((id) => {
    const demo = window as unknown as { __demoReplayMode?: Record<string, 'bytes' | 'frames'>; __demoHeldGrid?: Record<string, Grid | null> };
    return { mode: demo.__demoReplayMode?.[id] ?? null, held: demo.__demoHeldGrid?.[id] ?? null };
  }, sessionId);
}

// ---- choreography ------------------------------------------------------------------------------
// A scene's pointer steps, which the frame plays by itself under loop=1 (demo/choreography.ts).
// The tests divide its pacing (never its waitFor, which is the app's own timing) so a cycle fits.

/** The pacing divisor the choreography reads; set before any script runs. */
export const CHOREOGRAPHY_TEST_RATE = 8;

/**
 * How long a scene's first cycle may take at the test pacing. A `send` waits out a recorded agent
 * turn on the recording's own clock, which the pacing rate never shortens, so its scene gets the
 * player's own allowance for that turn on top.
 */
export function firstCycleTimeoutMs(scene: SceneDefinition): number {
  return (scene.choreography ?? []).some((step) => 'send' in step) ? 60_000 + SEND_TURN_TIMEOUT_MS : 60_000;
}

/** The scenes that carry a choreography, and whether each plays a cycle (steps after its pose, or no pose). */
export const CHOREOGRAPHED_SCENES = Object.values(SCENES)
  .filter((scene) => (scene.choreography ?? []).length > 0)
  .map((scene) => ({ scene, cycles: playsCycle(scene.choreography) }));

/** Set the choreography's pacing divisor before any of the page's scripts run. */
export async function setChoreographyRate(page: Page, rate: number): Promise<void> {
  await page.addInitScript((divisor) => { (window as { __demoChoreographyRate?: number }).__demoChoreographyRate = divisor; }, rate);
}
