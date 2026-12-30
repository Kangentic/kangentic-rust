/**
 * What the specs that are left in TypeScript need: a server over the finished build, the way into a frame, and what a frame says about
 * itself. `npm run build:demo` writes dist/demo/, and demo/boot.js documents the URL contract these specs drive. The tests in Rust have
 * theirs in `crates/port-tools/screen-tests/tests/demo/frame.rs`.
 */
import { test as base, expect, type Page, type Locator } from '@playwright/test';
import path from 'node:path';
import { demoDistDir } from '../../demo/dist-dir.mjs';
import { startDemoServer } from '../../demo/static-server.mjs';
import { DEMO_LANES_BY_PROJECT, PROJECT_CONTOSO, TASK_API_ERRORS, TASK_AUTH, TASK_LOGGING, TASK_MIDDLEWARE, TASK_RATE_LIMIT, TASK_SCHEMA } from '../captures/helpers/demo-dataset';
import { isBenignRendererError } from '../../demo/from-app/benign-page-errors';

const DIST_DIR = demoDistDir(path.resolve(__dirname, '..', '..'));

/** demo/boot.js gives itself 20s to reach the reveal; the cold module load rides on top of that. */
const READY_TIMEOUT_MS = 25_000;

/**
 * The stops a contoso step track draws when its route takes every column: To Do, each of
 * contoso's route columns (neither To Do nor Done, and not archived), and Done. A route read
 * across every project's columns drew about seventeen.
 */
const CONTOSO_FULL_TRACK_STOPS = DEMO_LANES_BY_PROJECT[PROJECT_CONTOSO].filter((lane) => lane.role === null && !lane.is_archived).length + 2;

/**
 * How many stops each Harden the API card's step track draws (the workflows scenes' seed).
 * Refactor API error handling starts at Executing, so its track skips Planning. Extract auth
 * middleware's route ends at Executing, so its track skips Code Review, Testing and Merge.
 */
const WORKFLOW_TRACK_STOPS: Record<string, number> = {
  [TASK_SCHEMA]: CONTOSO_FULL_TRACK_STOPS,
  [TASK_LOGGING]: CONTOSO_FULL_TRACK_STOPS,
  [TASK_MIDDLEWARE]: CONTOSO_FULL_TRACK_STOPS - 3,
  [TASK_RATE_LIMIT]: CONTOSO_FULL_TRACK_STOPS,
  [TASK_AUTH]: CONTOSO_FULL_TRACK_STOPS,
  [TASK_API_ERRORS]: CONTOSO_FULL_TRACK_STOPS - 1,
};

/** The stops each element's step track draws, keyed by the attribute that names its task. */
async function trackStopCounts(elements: Locator, keyAttribute: string): Promise<Record<string, number>> {
  return elements.evaluateAll((nodes, attribute) => Object.fromEntries(nodes.map((node) => [
    node.getAttribute(attribute) ?? '',
    node.querySelectorAll('[data-testid="workflow-step-track"] > [data-step-state]').length,
  ])), keyAttribute);
}

type DemoServer = Awaited<ReturnType<typeof startDemoServer>>;

let server: DemoServer;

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

function demoUrl(params: Record<string, string>): string {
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

async function waitForDemoReady(page: Page): Promise<void> {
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

/** The canvas of the `workflows` scene as it opens. */
export async function expectWorkflowsScene(page: Page): Promise<void> {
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
}

interface DemoSessionRow { id: string; taskId: string | null; projectId: string; status: string; transient?: boolean; workflowId?: string | null }

interface DemoTaskRow { id: string; title: string; session_id: string | null }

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
