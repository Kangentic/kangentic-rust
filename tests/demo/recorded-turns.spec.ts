/**
 * A Send and a workflow request play the turn that was recorded for them, and only for that text.
 */
import { expect } from '@playwright/test';
import { PLANNED_HEADER_TOGGLE, SCENES, WORKFLOW_DARK_MODE, WORKFLOW_DARK_MODE_REQUEST, WORKFLOW_AGENT_TERMINAL } from '../captures/scenes';
import DEMO_MANIFEST from '../captures/fixtures/demo/manifest.json';
import { PROJECT_CONTOSO, SESSION_MIDDLEWARE } from '../captures/helpers/demo-dataset';
import { test, collectUnexpectedErrors, gotoScene, CHOREOGRAPHY_TEST_RATE, firstCycleTimeoutMs } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

/** A frame's text with its escape sequences dropped; frames move the cursor for spaces, so read single words. */
function withoutEscapes(bytes: string): string {
  return bytes.replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g, '').replace(/\x1b\[[0-9;?<>=]*[A-Za-z~]/g, '');
}

test('view=browser sends its recorded note: the payload reaches the agent, it goes to work, and the cut takes it back', async ({ page }) => {
  // The loop's Send plays the matrix's recording of exactly that note going into this conversation
  // (send-sess-cw-middleware.json): the bytes reach the session's terminal through the mock's data
  // path, the pause button turns to working when the agent takes the Enter, and the cut's reset
  // repaints the frame the session rested on and sets it back to needs-you, all under the veil.
  test.setTimeout(90_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await page.addInitScript(({ rate, sessionId }) => {
    (window as { __demoChoreographyRate?: number }).__demoChoreographyRate = rate;
    const phase = (): string => document.documentElement.getAttribute('data-demo-cut') ?? 'none';
    const bytes: Array<{ phase: string; bytes: string }> = [];
    // Each flip keeps how many chunks the terminal had been given when it landed.
    const marks: Array<{ phase: string; mark: string; received: number }> = [];
    Object.assign(window, { __sendBytes: bytes, __sendMarks: marks });
    // The mock adds its listeners to this list rather than replacing it (mock-electron-api.js).
    (window as unknown as { __mockDataListeners: Array<(id: string, data: string) => void> }).__mockDataListeners = [
      (id, data) => { if (id === sessionId) bytes.push({ phase: phase(), bytes: data }); },
    ];
    new MutationObserver((records) => {
      for (const record of records) {
        const target = record.target as Element;
        if (target.closest('button[aria-label="Pause session"]')) marks.push({ phase: phase(), mark: target.getAttribute('data-mark') ?? '', received: bytes.length });
      }
    }).observe(document, { subtree: true, attributes: true, attributeFilter: ['data-mark'] });
  }, { rate: CHOREOGRAPHY_TEST_RATE, sessionId: SESSION_MIDDLEWARE });
  await gotoScene(page, { view: 'browser', embed: '1', loop: '1' });
  await expect(page.locator('html')).toHaveAttribute('data-demo-cycles', '1', { timeout: 60_000 });
  const { bytes, marks } = await page.evaluate(() => ({
    bytes: (window as unknown as { __sendBytes: Array<{ phase: string; bytes: string }> }).__sendBytes,
    marks: (window as unknown as { __sendMarks: Array<{ phase: string; mark: string; received: number }> }).__sendMarks,
  }));
  const sent = withoutEscapes(bytes.filter((entry) => entry.phase === 'none').map((entry) => entry.bytes).join(''));
  expect(sent, 'the payload the pane sent, echoed in the agent\'s terminal').toContain('<browser_context>');
  expect(sent, 'the screenshot the payload names').toMatch(/captures[\\/]capture-\d+\.png/);
  // The cut waits on the card turning to working, so the echo has to be in the terminal by then.
  // Turned on a clock of its own, the card led the echo, and a loaded runner cut it off unpainted.
  const atWorking = bytes.slice(0, marks[0]?.received ?? 0).map((entry) => entry.bytes).join('');
  expect(withoutEscapes(atWorking), 'the payload is in the terminal before the card says the agent took it').toContain('<browser_context>');
  // The first cycle's two flips; the next cycle may already be typing.
  expect(marks.slice(0, 2).map((entry) => `${entry.mark} during ${entry.phase}`), 'working once the agent takes the Enter, needs-you again only under the veil').toEqual([
    'control-pause-working during none',
    'control-pause-idle during reset',
  ]);
  const rewound = bytes.filter((entry) => entry.phase === 'reset');
  expect(rewound.length, 'the reset repaints the terminal').toBeGreaterThan(0);
  expect(withoutEscapes(rewound.map((entry) => entry.bytes).join('')), 'onto the frame from before the note').not.toContain('browser_context');
  expect(bytes.filter((entry) => entry.phase === 'in'), 'nothing reaches the terminal while the frame fades back in').toEqual([]);
  expect(getUnexpectedErrors()).toEqual([]);
});

/** What workflow-create's first cycle showed: the plan as its task is picked, and the frame the cycle ends on. */
type WorkflowCycle = {
  picked: { cards: number; visible: boolean } | null;
  state: string | null;
  finishedProjects: string[];
  rows: string[];
  canvasCards: number;
  bytes: Array<{ phase: string; bytes: string }>;
  states: Array<{ phase: string; state: string }>;
};

test('view=workflow-create types its recorded request: the agent asks, plans, the plan lands, and the cut deletes the draft', async ({ page }) => {
  // The loop's New workflow gets the recorded workflow's id (__mockNewWorkflowId), so its agent
  // plays the matrix's recording of exactly this request (workflow-wf-cw-dark-mode.json): it rests
  // waiting on its question, the typed keys bring in the recorded echo, Enter turns it to working,
  // and the end of the turn lands the plan it saved on the canvas. The cut deletes the draft behind
  // the veil, which ends the agent and leaves the list as the frame opened on it.
  test.setTimeout(firstCycleTimeoutMs(SCENES['workflow-create']) + 30_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await page.addInitScript(({ rate, headerToggle }) => {
    (window as { __demoChoreographyRate?: number }).__demoChoreographyRate = rate;
    const phase = (): string => document.documentElement.getAttribute('data-demo-cut') ?? 'none';
    const bytes: Array<{ phase: string; bytes: string }> = [];
    const states: Array<{ phase: string; state: string }> = [];
    // The agent's session id is the mock's own, so every session's bytes are kept; only this one
    // streams while the scene is on the canvas.
    (window as unknown as { __mockDataListeners: Array<(id: string, data: string) => void> }).__mockDataListeners = [
      (_id, data) => { bytes.push({ phase: phase(), bytes: data }); },
    ];
    new MutationObserver((records) => {
      for (const record of records) {
        const target = record.target as Element;
        if (record.type === 'attributes' && target.getAttribute('data-testid') === 'workflow-agent-pane') {
          states.push({ phase: phase(), state: target.getAttribute('data-agent-state') ?? '' });
        }
      }
    }).observe(document, { subtree: true, attributes: true, attributeFilter: ['data-agent-state'] });
    // The planned cards last only until the cut, and the next cycle's New workflow click leaves the
    // list under half a second into the rest at this pacing. So both are read in the page: the plan
    // as its task is picked, and the list as the cycle count reaches 1.
    const textOf = (element: Element): string => (element.textContent ?? '').replace(/\s+/g, ' ').trim();
    const canvasCards = (): number => document.querySelectorAll('[data-testid="workflow-canvas-card"]').length;
    let picked: WorkflowCycle['picked'] = null;
    new MutationObserver((_records, observer) => {
      const toggle = document.querySelector(`[data-workflow-task-key="${headerToggle}"][data-selected="true"]`);
      if (picked === null && toggle) {
        const rect = toggle.getBoundingClientRect();
        picked = { cards: canvasCards(), visible: rect.width > 0 && rect.height > 0 && getComputedStyle(toggle).visibility !== 'hidden' };
      }
      const root = document.documentElement;
      if (root.getAttribute('data-demo-cycles') !== '1') return;
      observer.disconnect();
      const finished = Array.from(document.querySelectorAll('[data-testid="workflows-finished"] [data-testid="workflows-row"]'))
        .filter((row) => textOf(row).includes('Bump the language toolchains'));
      const cycle: WorkflowCycle = {
        picked,
        state: root.getAttribute('data-demo-choreography'),
        finishedProjects: finished.flatMap((row) => Array.from(row.querySelectorAll('[data-testid="workflows-row-project"]')).map(textOf)),
        rows: Array.from(document.querySelectorAll('[data-testid="workflows-row"]')).map(textOf),
        canvasCards: canvasCards(),
        bytes: [...bytes],
        states: [...states],
      };
      Object.assign(window, { __workflowCycle: cycle });
    }).observe(document, { subtree: true, attributes: true, attributeFilter: ['data-selected', 'data-demo-cycles'] });
  }, { rate: CHOREOGRAPHY_TEST_RATE, headerToggle: PLANNED_HEADER_TOGGLE });
  await gotoScene(page, { view: 'workflow-create', embed: '1', loop: '1' });
  const captured = await page.waitForFunction(() => (window as unknown as { __workflowCycle?: WorkflowCycle }).__workflowCycle, undefined, { timeout: firstCycleTimeoutMs(SCENES['workflow-create']) });
  const cycle = await captured.jsonValue();
  if (!cycle) throw new Error('the first cycle ended with nothing captured');
  expect(cycle.picked, 'the plan the recorded turn saved lands on the canvas, and its header toggle task is picked').toEqual({ cards: 3, visible: true });
  expect(cycle.state, 'the cycle ends at rest').toBe('rest');
  // The finished workflow's tasks sit on two projects (the mock reads each started task's projectId),
  // so its row carries one chip per project: the home project and the other.
  expect(cycle.finishedProjects, 'the finished workflow spanning two projects shows two project chips').toEqual(['spring-petclinic', 'online-boutique']);
  expect(cycle.rows, 'the cut leaves the list the frame opened on').toHaveLength(4);
  expect(cycle.canvasCards, 'the cut leaves no planned card').toBe(0);
  const { bytes, states } = cycle;
  const shown = states.filter((entry) => entry.phase === 'none').map((entry) => entry.state);
  const waiting = shown.indexOf('waiting');
  expect(waiting, `the agent rests waiting on its question (states: ${shown.join(', ')})`).toBeGreaterThanOrEqual(0);
  expect(shown.indexOf('working', waiting), 'and goes to work once the request is sent').toBeGreaterThan(waiting);
  const streamed = withoutEscapes(bytes.filter((entry) => entry.phase === 'none').map((entry) => entry.bytes).join(''));
  // Frames move the cursor for spaces, so single words: the request's last one, echoed as typed,
  // and the planning tool the turn calls.
  expect(WORKFLOW_DARK_MODE_REQUEST).toContain('account.');
  expect(streamed, 'the request echoed in the agent\'s terminal').toContain('account.');
  // The apostrophe goes in as keyCode 186 plus a keypress (legacyKeyCode), the one key of the
  // request that is not a letter, a space or a plain mark. The question, the plan and the turn's
  // reply all print "the user's" too, so the echo is read from the raw bytes: the recording's input
  // box repaints each typed word with a one-column cursor move for every space, which no other
  // text does ("choice", "to", "the", "user's" and the typed start of "account" in one frame).
  expect(WORKFLOW_DARK_MODE_REQUEST).toContain('choice to the user\'s account.');
  const rawStream = bytes.filter((entry) => entry.phase === 'none').map((entry) => entry.bytes).join('');
  expect(rawStream, 'the apostrophe typed into the request is echoed in the input box').toMatch(/choice\x1b\[1Cto\x1b\[1Cthe\x1b\[1Cuser's\x1b\[1Cac/);
  expect(streamed, 'the recorded turn saves its plan').toContain('kangentic_save_workflow');
  expect(bytes.filter((entry) => entry.phase === 'in'), 'nothing reaches a terminal while the frame fades back in').toEqual([]);
  expect(cycle.rows.filter((row) => row.toLowerCase().includes('dark mode')), `the deleted draft ${WORKFLOW_DARK_MODE} is gone from the list`).toEqual([]);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('view=workflow-create plays nothing for a key that is not the request\'s next one, or an Enter before the whole request is typed', async ({ page }) => {
  // The seed plays the recording only for the exact request (no loop here: a visitor typing by hand).
  // A wrong first key and an early Enter reach the mock and nothing else, so the agent keeps waiting
  // on its question; the request's own first key then plays its echo, which is what keeps the first
  // half from passing against a terminal that never echoes anything.
  test.setTimeout(120_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await page.addInitScript(() => {
    const bytes: string[] = [];
    Object.assign(window, { __lateBytes: bytes });
    (window as unknown as { __mockDataListeners: Array<(id: string, data: string) => void> }).__mockDataListeners = [
      (_id, data) => { bytes.push(data); },
    ];
  });
  await gotoScene(page, { view: 'workflow-create', embed: '1' });
  await page.locator('[data-testid="app-rail-workflows"]').click();
  await page.locator('[data-testid="workflows-new"]').click();
  await page.locator(`[data-testid="workflows-new-menu-project"][data-project-id="${PROJECT_CONTOSO}"]`).click();
  const pane = page.locator('[data-testid="workflow-agent-pane"]');
  await expect(pane, 'the agent rests on its question').toHaveAttribute('data-agent-state', 'waiting', { timeout: 60_000 });
  const arrived = () => page.evaluate(() => (window as unknown as { __lateBytes: string[] }).__lateBytes.join('').length);
  // The pane reads waiting from the session's activity, which can flip before the last chunk of the
  // question's recording has played, so waiting alone does not say the question is whole (a loaded
  // runner read 6.8 kB short). Take its length once the output has not grown across three samples.
  let previousLength = -1;
  let steadySamples = 0;
  await expect.poll(async () => {
    const currentLength = await arrived();
    steadySamples = currentLength === previousLength ? steadySamples + 1 : 0;
    previousLength = currentLength;
    return steadySamples;
  }, { message: 'the question finishes arriving', intervals: [500], timeout: 30_000 }).toBeGreaterThanOrEqual(3);
  const askedLength = previousLength;
  expect(askedLength, 'the question reached the terminal').toBeGreaterThan(0);

  const firstKey = WORKFLOW_DARK_MODE_REQUEST.charAt(0);
  const wrongKey = firstKey === 'z' ? 'q' : 'z';
  const input = page.locator(`${WORKFLOW_AGENT_TERMINAL} .xterm-helper-textarea`);
  await input.focus();
  await page.keyboard.type(wrongKey);
  await page.keyboard.press('Enter');
  // Nothing to poll for a non-event: a latent echo would land within a couple of frames.
  await page.waitForTimeout(1_500);
  expect(await arrived(), 'a key that is not the request\'s next one and an early Enter play nothing').toBe(askedLength);
  await expect(pane, 'and the agent is still waiting on its question').toHaveAttribute('data-agent-state', 'waiting');

  await page.keyboard.type(firstKey);
  await expect.poll(arrived, { message: 'the request\'s own first key plays its echo' }).toBeGreaterThan(askedLength);
  await expect(pane).toHaveAttribute('data-agent-state', 'waiting');
  expect(getUnexpectedErrors()).toEqual([]);
});

test('a still of view=browser paints the frame its Send starts from, and fetches nothing for it', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  const fetched: string[] = [];
  page.on('request', (request) => { if (request.url().includes('/recordings/')) fetched.push(request.url()); });
  await gotoScene(page, { view: 'browser', embed: '1', still: '1' });
  const painted = () => page.evaluate((sessionId) => (window as unknown as { __demoPainted?: Record<string, { frame: string }> }).__demoPainted?.[sessionId]?.frame ?? '', SESSION_MIDDLEWARE);
  // The conversation's last answer, as the resumed agent reprinted it before the note went in.
  await expect.poll(async () => withoutEscapes(await painted()), { timeout: 15_000 }).toContain('rate-limit.ts');
  expect(withoutEscapes(await painted())).not.toContain('browser_context');
  expect(fetched).toEqual([]);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('the browser scene\'s guest page is the size its recorded Send was captured at', async ({ page }) => {
  // The capture rig screenshots the guest page at the manifest's guestSize
  // (scripts/capture-demo-sessions.mjs) and the agent reads that screenshot, so the recording is
  // only the Send a visitor would make if that is the size the pane gives its guest at the spec's
  // 1600 by 1000 frame. The iframe is 877.9 px wide there, so clientWidth rounds to the same 878
  // on any platform's layout; Linux CI is the real check of that.
  const send = DEMO_MANIFEST.browserSends.find((entry) => entry.sessionId === SESSION_MIDDLEWARE);
  if (!send) throw new Error(`the manifest lists no browser send for ${SESSION_MIDDLEWARE}`);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'browser', embed: '1', still: '1' });
  const guest = page.locator('[data-testid="browser-webview"] iframe');
  await expect.poll(
    () => guest.evaluate((element) => ({ width: element.clientWidth, height: element.clientHeight })),
    { message: `the Browser pane's guest is not the ${send.guestSize.width} by ${send.guestSize.height} the Send was captured at` },
  ).toEqual(send.guestSize);
  expect(getUnexpectedErrors()).toEqual([]);
});
