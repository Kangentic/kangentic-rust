/**
 * What a person loses when this goes: the comparison of the file they looked at before answers late, and it paints
 * its change marks on the file they look at now, or an error is thrown, also after the panel is closed.
 *
 * No real timing makes an answer late, so the test holds it. 0.74.0 compares in a worker, and the answer is held
 * on its way back from it. The port compares in the page and starts after a message the page sends itself. That
 * message is held, so there the old comparison goes on after the file has gone, and has to be dropped before it
 * starts its work. Everything else is read from what is drawn.
 *
 * Dropped from the old spec: "a close before the editor reports mounted cancels its view model, and its late
 * diff rejects nothing". It closes the window between monaco creating its editor and the editor reporting that
 * it is mounted, which only monaco's own creation event reaches. The port draws its diff with an editor of its
 * own (crates/libraries/diff-editor), so it has no such event. The close before the first diff below comes later
 * than that, so it does not stand in for it.
 */
import { test, expect, type Page } from '@playwright/test';
import { loadApp, collectPageErrors, scrollModifiedToBottom } from './helpers';

const IS_ORIGINAL = process.env.PORT_SPEC_PROGRAM !== 'port';

const PROJECT_ID = 'proj-diff-swap';
const TASK_ID = 'task-diff-swap';
const TASK_TITLE = 'Diff Swap Task';

const START_FILE = 'start.txt';
const LONG_FILE = 'long.txt';
const SHORT_FILE = 'short.txt';
const START_MARK = 'start line changed';
const LONG_MARK = 'yyyyyyyyyyyyyyyyyyyyyyyy';
const SHORT_MARK = 'short line changed';

// long.txt rewrites two whole lines with letters the old ones do not have. Line 7 is one that short.txt has too and
// did not change, so an old answer would mark it there. Line 300 is far past the end of short.txt, which is what
// 0.74.0 once threw on. The panel shows the first file of the list.
const SEED = `
  window.__mockPreConfigure(function (state) {
    var timestamp = new Date().toISOString();
    state.projects.push({
      id: '${PROJECT_ID}', name: 'Diff Swap', path: '/mock/diff-swap', github_url: null, default_agent: 'claude',
      last_opened: timestamp, created_at: timestamp,
    });
    var reviewLane;
    state.DEFAULT_SWIMLANES.forEach(function (swimlane, index) {
      var id = 'lane-' + index;
      if (swimlane.name === 'Code Review') reviewLane = id;
      state.swimlanes.push(Object.assign({}, swimlane, { id: id, position: index, created_at: timestamp }));
    });
    state.sessions.push({
      id: 'sess-diff-swap', taskId: '${TASK_ID}', projectId: '${PROJECT_ID}', pid: 9999, status: 'running', shell: 'bash',
      cwd: '/mock/diff-swap', startedAt: timestamp, exitCode: null,
    });
    state.tasks.push({
      id: '${TASK_ID}', title: '${TASK_TITLE}', description: '', swimlane_id: reviewLane, position: 0, agent: 'claude',
      session_id: 'sess-diff-swap', worktree_path: '/mock/worktrees/diff-swap', branch_name: 'feature/diff-swap',
      pr_number: null, pr_url: null, base_branch: 'main', archived_at: null, created_at: timestamp, updated_at: timestamp,
    });
    return { currentProjectId: '${PROJECT_ID}' };
  });

  (function () {
    function file(path, count, changes) {
      var original = [];
      for (var line = 1; line <= count; line++) original.push('shared line ' + line);
      var modified = original.slice();
      changes.forEach(function (change) {
        original[change[0] - 1] = change[1];
        modified[change[0] - 1] = change[2];
      });
      return {
        path: path, status: 'M', insertions: changes.length, deletions: changes.length,
        original: original.join('\\n'), modified: modified.join('\\n'), language: 'plaintext',
      };
    }
    var rewritten = 'xxxxxxxxxxxxxxxxxxxxxxxx';
    var start = file('${START_FILE}', 30, [[5, 'start line', '${START_MARK}']]);
    var long = file('${LONG_FILE}', 400, [[7, rewritten, '${LONG_MARK}'], [300, rewritten, '${LONG_MARK}']]);
    var short = file('${SHORT_FILE}', 10, [[3, 'short line', '${SHORT_MARK}']]);
    window.__mockGitDiff = { files: [start, long, short] };
    window.__longFirst = { files: [long, short] };
  })();
`;

/** Holds what brings a comparison its answer while it is told to. It keeps what it holds until release. */
const GATE = `
  (function () {
    var held = [];
    var gate = {
      holding: false,
      keep: function (deliver) { held.push(deliver); },
      count: function () { return held.length; },
      release: function () {
        gate.holding = false;
        held.splice(0).forEach(function (deliver) { deliver(); });
      },
    };
    window.__gate = gate;
    window.__rejections = [];
    window.addEventListener('unhandledrejection', function (event) {
      window.__rejections.push(String(event.reason && event.reason.message || event.reason));
    });
  })();
`;

// The worker of 0.74.0 answers { type: 1, seq } to a request { type: 0, req, method }.
const WORKER_GATE = `
  (function () {
    var NativeWorker = window.Worker;
    var comparisons = new Set();
    window.Worker = class extends NativeWorker {
      postMessage(message, transfer) {
        if (message && message.type === 0 && message.method === '$computeDiff') comparisons.add(String(message.req));
        return transfer === undefined ? super.postMessage(message) : super.postMessage(message, transfer);
      }
      get onmessage() { return super.onmessage; }
      set onmessage(handler) {
        var worker = this;
        super.onmessage = typeof handler !== 'function' ? handler : function (event) {
          var data = event.data;
          var deliver = function () { handler.call(worker, event); };
          if (window.__gate.holding && data && data.type === 1 && comparisons.has(String(data.seq))) {
            window.__gate.keep(deliver);
          } else {
            deliver();
          }
        };
      }
    };
  })();
`;

const PAGE_GATE = `
  (function () {
    var onmessage = Object.getOwnPropertyDescriptor(MessagePort.prototype, 'onmessage');
    Object.defineProperty(MessagePort.prototype, 'onmessage', {
      configurable: true,
      get: onmessage.get,
      set: function (handler) {
        var port = this;
        onmessage.set.call(port, typeof handler !== 'function' ? handler : function (event) {
          var deliver = function () { handler.call(port, event); };
          if (window.__gate.holding) window.__gate.keep(deliver);
          else deliver();
        });
      },
    });
  })();
`;

interface GateWindow {
  __gate: { holding: boolean; count: () => number; release: () => void };
  __rejections: string[];
  __mockGitDiff: unknown;
  __longFirst: unknown;
}

test.use({ viewport: { width: 1920, height: 1080 } });

async function open(page: Page): Promise<() => Promise<string[]>> {
  const pageErrors = collectPageErrors(page);
  // The port writes a panic to the console.
  const panics: string[] = [];
  page.on('console', (message) => {
    if (message.type() === 'error' && message.text().includes('panicked')) panics.push(message.text());
  });
  await loadApp(page, {
    beforeLoad: async (loading) => {
      await loading.addInitScript(SEED);
      await loading.addInitScript(GATE);
      await loading.addInitScript(IS_ORIGINAL ? WORKER_GATE : PAGE_GATE);
    },
  });
  return async () => [...pageErrors(), ...panics, ...await page.evaluate(() => (window as unknown as GateWindow).__rejections)];
}

async function openPanel(page: Page): Promise<void> {
  await page.locator('[data-swimlane-name="Code Review"]').getByText(TASK_TITLE).click();
  await expect(page.getByTestId('task-detail-dialog')).toBeVisible();
  const area = page.getByTestId('diff-editor-area');
  await page.getByTestId('changes-toggle').click();
  await expect(area).toBeVisible();
}

/** The panel comes back open with its task. */
async function reopenPanel(page: Page): Promise<void> {
  await page.locator('[data-swimlane-name="Code Review"]').getByText(TASK_TITLE).click();
  await expect(page.getByTestId('diff-editor-area')).toBeVisible();
}

async function closePanel(page: Page): Promise<void> {
  // Not Escape, which the editor may keep for itself.
  await page.keyboard.press('Control+Shift+W');
  await expect(page.getByTestId('task-detail-dialog')).toHaveCount(0);
}

async function showFile(page: Page, name: string): Promise<void> {
  await page.locator('button', { hasText: name }).first().click();
}

/** A line of the file as it is now that the editor has drawn. */
function drawnLine(page: Page, text: string) {
  return page.getByTestId('diff-editor-area').locator('.editor.modified .view-line').filter({ hasText: text }).first();
}

/** The text of each drawn line that is marked as added, on the side of the file as it is now. */
async function markedLines(page: Page): Promise<string[]> {
  return page.getByTestId('diff-editor-area').locator('.editor.modified').first().evaluate((editor) => {
    const tops = [...editor.querySelectorAll('.view-overlays .line-insert')].map((mark) => mark.getBoundingClientRect().top);
    return [...editor.querySelectorAll('.view-line')]
      .filter((line) => tops.some((top) => Math.abs(top - line.getBoundingClientRect().top) < 2))
      .map((line) => (line.textContent ?? '').replace(/\u00a0/g, ' '));
  });
}

async function hold(page: Page): Promise<void> {
  await page.evaluate(() => { (window as unknown as GateWindow).__gate.holding = true; });
}

/** What comes from now on passes. What is held stays held. */
async function letNewThrough(page: Page): Promise<void> {
  await page.evaluate(() => { (window as unknown as GateWindow).__gate.holding = false; });
}

/** long.txt is drawn and its comparison is held, so it has no mark. */
async function waitForHeldLongFile(page: Page): Promise<void> {
  await expect(drawnLine(page, LONG_MARK)).toBeVisible();
  await expect.poll(() => page.evaluate(() => (window as unknown as GateWindow).__gate.count())).toBeGreaterThan(0);
  await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  expect(await markedLines(page)).toEqual([]);
}

/** Lets the old answer come, and gives the page two frames to draw what it makes of it. */
async function releaseOld(page: Page): Promise<void> {
  await page.evaluate(async () => {
    (window as unknown as GateWindow).__gate.release();
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  });
}

/** From the held long file to the short one, and then the old answer. */
async function swapUnderAHeldAnswer(page: Page): Promise<void> {
  await waitForHeldLongFile(page);
  await letNewThrough(page);
  await showFile(page, SHORT_FILE);
  await expect(drawnLine(page, SHORT_MARK)).toBeVisible();
  await expect.poll(() => markedLines(page)).toEqual([SHORT_MARK]);

  await releaseOld(page);
  await expect(drawnLine(page, SHORT_MARK)).toBeVisible();
  expect(await markedLines(page)).toEqual([SHORT_MARK]);
}

test.describe('Diff view model across a content swap (Sentry DESKTOP-22)', () => {
  test('a diff still computing when a shorter file swaps in throws nothing and marks nothing in it', async ({ page }) => {
    const errors = await open(page);
    await openPanel(page);
    await expect.poll(() => markedLines(page)).toEqual([START_MARK]);

    await hold(page);
    await showFile(page, LONG_FILE);
    await swapUnderAHeldAnswer(page);
    expect(await errors()).toEqual([]);
  });

  // 0.74.0 compares the file it first shows by another road than the ones after it.
  test('the diff of the file first shown, still computing at the first swap, throws nothing and marks nothing', async ({ page }) => {
    const errors = await open(page);
    await page.evaluate(() => {
      const pageWindow = window as unknown as GateWindow;
      pageWindow.__mockGitDiff = pageWindow.__longFirst;
    });
    await hold(page);
    await openPanel(page);
    await swapUnderAHeldAnswer(page);
    expect(await errors()).toEqual([]);
  });
});

test('a file whose comparison takes too long is drawn anyway, and leaves nothing of its end in a shorter one', async ({ page }) => {
  const errors = await open(page);
  await openPanel(page);
  await expect.poll(() => markedLines(page)).toEqual([START_MARK]);
  const area = page.getByTestId('diff-editor-area');

  await test.step('the veil gives way while there is still no comparison', async () => {
    await hold(page);
    await showFile(page, LONG_FILE);
    await waitForHeldLongFile(page);
    await expect(area.locator('[data-diff-veil]')).toHaveAttribute('data-diff-veil', 'timed-out');
    await expect(area.locator('.monaco-diff-editor').first()).toHaveCSS('opacity', '1');
    expect(await markedLines(page)).toEqual([]);
  });

  await test.step('from its last line to a file of ten lines', async () => {
    await scrollModifiedToBottom(page);
    await expect(drawnLine(page, 'shared line 400')).toBeInViewport();
    await letNewThrough(page);
    await showFile(page, SHORT_FILE);
    await expect.poll(() => markedLines(page)).toEqual([SHORT_MARK]);
    await expect(drawnLine(page, SHORT_MARK)).toBeInViewport();
    // None of the lines past the end of the short file.
    await expect(area.locator('.editor.modified .view-line').filter({ hasText: /line.\d{3}/ })).toHaveCount(0);
    await releaseOld(page);
    expect(await markedLines(page)).toEqual([SHORT_MARK]);
    expect(await errors()).toEqual([]);
  });
});

test.describe('Diff view model when the task window closes', () => {
  test('a close after a file swap, with the answer before it still to come, throws nothing', async ({ page }) => {
    const errors = await open(page);
    await openPanel(page);
    await expect.poll(() => markedLines(page)).toEqual([START_MARK]);

    await hold(page);
    await showFile(page, LONG_FILE);
    await waitForHeldLongFile(page);
    await letNewThrough(page);
    await showFile(page, SHORT_FILE);
    await expect.poll(() => markedLines(page)).toEqual([SHORT_MARK]);
    await closePanel(page);
    await releaseOld(page);

    await reopenPanel(page);
    await showFile(page, SHORT_FILE);
    await expect.poll(() => markedLines(page)).toEqual([SHORT_MARK]);
    expect(await errors()).toEqual([]);
  });

  test('a close before the first diff is in throws nothing when it answers, and the next open shows the diff', async ({ page }) => {
    const errors = await open(page);
    await page.evaluate(() => {
      const pageWindow = window as unknown as GateWindow;
      pageWindow.__mockGitDiff = pageWindow.__longFirst;
    });
    await hold(page);
    await openPanel(page);
    await waitForHeldLongFile(page);
    await letNewThrough(page);
    await closePanel(page);
    await releaseOld(page);

    // The next open compares after the old answer came, so anything that answer threw has been thrown.
    await reopenPanel(page);
    await expect.poll(() => markedLines(page)).toEqual([LONG_MARK]);
    expect(await errors()).toEqual([]);
  });
});
