/**
 * What a state= blob may hold, and in which words the others are refused.
 */
import { expect } from '@playwright/test';
import { DEMO_SESSIONS, SESSION_WEBSOCKET, TASK_WEBSOCKET } from '../captures/helpers/demo-dataset';
import { test, demoUrl, gotoScene, encodeState } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

test('loop=1 and still=1 together are refused rather than silently reconciled', async ({ page }) => {
  await page.goto(demoUrl({ view: 'monitor', embed: '1', still: '1', loop: '1' }));
  const card = page.locator('[data-testid="demo-error"]');
  await expect(card).toBeVisible();
  await expect(card).toContainText('a still frame has no replay to loop');
});

test('a state= blob carrying a pointer gesture as a step is refused', async ({ page }) => {
  // boot.js's validateState checks a step's SHAPE (one of click/type/press) before it ever
  // checks the per-key allowlist, so a bare `{ hover: ... }` step is refused for missing a
  // discriminant key rather than for naming a gesture key. To reach the allowlist branch and
  // pin its message, the step needs a valid `click` alongside the stray `hover` key. The click
  // target is a real swimlane, which the mutation below depends on: it is a column container
  // with no click handler, so clicking it is a no-op rather than something that opens a dialog.
  const hoverStepBlob = encodeState({
    steps: [{ click: '[data-swimlane-name="Executing"]', hover: '[data-swimlane-name="Executing"]' }],
  });
  await page.goto(demoUrl({ state: hoverStepBlob, embed: '1', still: '1' }));
  const errorCard = page.locator('[data-testid="demo-error"]');
  await expect(errorCard).toBeVisible();
  await expect(errorCard).toContainText('"hover" is not a boot step');
  // Nothing was seeded: the seed script's afterSeed() call (applyScene) returns before it
  // patches rows or calls __demoApplyFixture whenever validateState already recorded an error,
  // so the board never mounts a single swimlane. Checked only after the card is visible, so this
  // is not a race against a boot that was never going to happen.
  await expect(page.locator('[data-swimlane-name]')).toHaveCount(0);
  await expect(page.locator('html')).not.toHaveAttribute('data-demo-ready');

  // Positive control, in the same test: a press step carries only one discriminant key (press),
  // so the same state= plumbing validates it and the sample install boots normally.
  const pressStepBlob = encodeState({ steps: [{ press: 'Mouse:Back' }] });
  await gotoScene(page, { state: pressStepBlob, embed: '1', still: '1' });
  await expect(page.locator('[data-testid="demo-error"]')).toHaveCount(0);
  await expect(page.locator('html')).toHaveAttribute('data-demo-scene', 'state');
});

test('a state= blob naming only part of a nested config block is refused', async ({ page }) => {
  // The merge is a shallow Object.assign twice over (boot.js into __mockConfigOverrides, then the
  // mock into its defaults), so a nested block REPLACES the default. A partial block used to boot
  // fine with its unnamed siblings undefined, which is a figure that is quietly wrong rather than
  // one that fails. The registry test catches this for SCENES; this is the same guard for the
  // hand-written state= URL the README points developers at.
  const partialBlock = encodeState({ config: { monitor: { layout: 'table' } } });
  await page.goto(demoUrl({ state: partialBlock, embed: '1', still: '1' }));
  const errorCard = page.locator('[data-testid="demo-error"]');
  await expect(errorCard).toBeVisible();
  await expect(errorCard).toContainText('must name every field');
  // Named, so the fix is mechanical rather than a hunt through AppConfig.
  await expect(errorCard).toContainText('groupBy');
  await expect(page.locator('html')).not.toHaveAttribute('data-demo-ready');

  // Positive control: the same block spelled whole boots, and so does a flat key on its own.
  const wholeBlock = encodeState({
    config: {
      monitor: {
        layout: 'table', groupBy: 'project', sort: 'longest-running', liveOnly: false,
        projectFilter: [], stateFilter: [], textFilter: '',
      },
    },
  });
  await gotoScene(page, { state: wholeBlock, embed: '1', still: '1' });
  await expect(page.locator('[data-testid="demo-error"]')).toHaveCount(0);
  await expect(page.locator('html')).toHaveAttribute('data-demo-scene', 'state');
});

test('a state= blob that resumes a stopped session is refused', async ({ page }) => {
  // Main marks only a live respawn as resuming, so a resume on a paused session is a state the
  // desktop never draws. validateState refuses it before anything is seeded.
  const stoppedResumeBlob = encodeState({ sessions: { [SESSION_WEBSOCKET]: { resuming: true, status: 'suspended' } } });
  await page.goto(demoUrl({ state: stoppedResumeBlob, embed: '1', still: '1' }));
  const errorCard = page.locator('[data-testid="demo-error"]');
  await expect(errorCard).toBeVisible();
  await expect(errorCard).toContainText('a resuming session is running');
  await expect(page.locator('[data-swimlane-name]')).toHaveCount(0);

  // Positive control, same plumbing: a resume alone boots, and the card reads it.
  await gotoScene(page, { state: encodeState({ sessions: { [SESSION_WEBSOCKET]: { resuming: true } } }), embed: '1', still: '1' });
  await expect(page.locator(`[data-task-id="${TASK_WEBSOCKET}"] [data-testid="usage-bar"]`)).toContainText('Resuming agent...');
});

test('a state= blob patching a session the sample install does not seed throws rather than silently no-op-ing', async ({ page }) => {
  // Unlike the refusals above, this is NOT a validateState() check: `sessions` is validated up
  // front for its shape and its fields, not its ids, so a bad id sails through that gate with
  // nothing pushed to `errors`. The "is this id one the sample install seeds" check
  // happens later, inside applyScene()'s __mockPreConfigure callback, called from the generated
  // seed script's bare top-level `window.__demoBoot.afterSeed();` (demo/assets.mts) with no
  // try/catch anywhere above it. So the throw is an UNCAUGHT exception, not a caught error: it
  // never reaches the [data-testid="demo-error"] card path at all, and surfaces only as a
  // Playwright pageerror.
  const pageErrors: string[] = [];
  page.on('pageerror', (error) => { pageErrors.push(error.message); });

  const unknownSessionBlob = encodeState({ sessions: { 'sess-does-not-exist': { status: 'queued' } } });
  await page.goto(demoUrl({ state: unknownSessionBlob, embed: '1', still: '1' }));
  await expect
    .poll(() => pageErrors.some((message) => message.includes('Scene patches session "sess-does-not-exist", which the sample install does not contain')))
    .toBe(true);

  // Positive control, same plumbing: patching a session id the sample install DOES seed throws
  // nothing and boots clean.
  pageErrors.length = 0;
  const knownSessionBlob = encodeState({ sessions: { [DEMO_SESSIONS[0].id]: { status: 'queued' } } });
  await gotoScene(page, { state: knownSessionBlob, embed: '1', still: '1' });
  expect(pageErrors).toEqual([]);
});
