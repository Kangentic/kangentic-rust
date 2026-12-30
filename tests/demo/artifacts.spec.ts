/**
 * The Artifacts scenes: marks, notes, the recorded Send, and the pictures that Copy puts on the clipboard.
 */
import { expect, type Page } from '@playwright/test';
import { ARTIFACT_VIEWER_FRAME } from '../captures/scenes';
import { cropOnPage } from '../../demo/from-app/picture-crop';
import { test, collectUnexpectedErrors, gotoScene, CHOREOGRAPHY_TEST_RATE, firstCycleTimeoutMs, CHOREOGRAPHED_SCENES, setChoreographyRate } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

// A browser keeps one localStorage per origin, so a frame opens on what the last frame of the site
// stored. artifacts-canvas clicks Select and waits for it to light, and a frame that started with
// Select stored turned it off instead and posted kangentic-demo-error, every other boot on
// kangentic.com. demo/boot.js clears the renderer's `kng-` keys at boot. Each Artifacts scene that
// picks a canvas tool is booted here as a still, which plays its pose and stores the tool it left
// lit, and then again under loop=1 in the same page, which has to play a whole cycle. A scene that
// stores nothing already plays its cycle in the choreography loop above.
const TOOL_STORING_SCENES = CHOREOGRAPHED_SCENES.filter((entry) => entry.scene.name.startsWith('artifacts-')
  && JSON.stringify(entry.scene.choreography).includes('artifact-tool-select'));

test('the registry carries an Artifacts scene that stores a tool and boots twice in one browser', () => {
  // Vacuity guard: without one, nothing below runs.
  expect(TOOL_STORING_SCENES.length).toBeGreaterThan(0);
});

for (const { scene } of TOOL_STORING_SCENES) {
  test(`view=${scene.name} boots twice in a row in one browser`, async ({ page }) => {
    test.setTimeout(firstCycleTimeoutMs(scene) + 45_000);
    const getUnexpectedErrors = collectUnexpectedErrors(page);
    await setChoreographyRate(page, CHOREOGRAPHY_TEST_RATE);
    await gotoScene(page, { view: scene.name, embed: '1' });
    await expect.poll(() => page.evaluate(() => window.localStorage.getItem('kng-artifact-tool')), {
      message: 'the still played its pose and left Select stored',
    }).toBe('select');
    await gotoScene(page, { view: scene.name, embed: '1', loop: '1' });
    const root = page.locator('html');
    await expect(root).toHaveAttribute('data-demo-choreography', 'playing', { timeout: 15_000 });
    await expect(root).toHaveAttribute('data-demo-cycles', '1', { timeout: firstCycleTimeoutMs(scene) });
    await expect(root).not.toHaveAttribute('data-demo-choreography', 'stopped');
    expect(getUnexpectedErrors()).toEqual([]);
  });
}

// The build emits each version's still and keys it `id:version` (demo/assets.mts,
// planArtifactStills). A miss is quiet: the mock answers null and the card keeps its icon, so the
// scene still plays with a clean console.
test('view=artifacts-timeline draws each version\'s own still on its Timeline card', async ({ page }) => {
  await gotoScene(page, { view: 'artifacts-timeline', embed: '1', still: '1' });
  const pictures = () => page.getByTestId('artifact-timeline-card').evaluateAll((cards) => cards.map((card) => {
    const image = card.querySelector('img');
    return {
      version: card.getAttribute('data-version'),
      drawn: image !== null && image.complete && image.naturalWidth > 0,
      still: image === null ? null : (/-v(\d+)-[0-9a-f]{8}\.jpg$/.exec(new URL(image.src).pathname)?.[1] ?? image.src),
    };
  }));
  await expect.poll(pictures, { timeout: 15_000 }).toEqual(['1', '2', '3'].map((version) => ({ version, drawn: true, still: version })));
});

/** The table board inside the Artifacts view's canvas page (ARTIFACT_VIEWER_FRAME). */
const TABLE_BOARD_FRAME = 'iframe[title="A. Table"]';

/** The width the subscriptions boards lay out at, in their own pixels (canvas.json). */
const SUBSCRIPTIONS_BOARD_WIDTH = 1280;

/** One note of a Send, as the mock keeps it. */
type SentNote = { selector?: string; elementText?: string; text: string };

/** What the mock kept of each Send a frame that plays nothing made (mock-electron-api.js). */
async function sentNotes(page: Page): Promise<SentNote[]> {
  return page.evaluate(() => {
    const sends = (window as unknown as { __mockArtifactSends?: Array<{ input: { notes: SentNote[] } }> }).__mockArtifactSends ?? [];
    return sends.flatMap((send) => send.input.notes);
  });
}

// The scene's box is a drag between two points on the table board, in the board's own pixels
// (scenes.ts, SUBSCRIPTIONS_BOX), and the pick is main's own script run over a copy of the board
// (demo/board-pick.ts). So at every frame size the site embeds, the mark holds the search field and
// the status chips. At 2000 wide the drag once landed on the table header instead.
for (const viewport of [{ width: 1280, height: 800 }, { width: 1600, height: 1000 }, { width: 2000, height: 1020 }, { width: 2560, height: 1440 }]) {
  test(`view=artifacts-canvas marks the search field and the status chips at ${viewport.width} by ${viewport.height}`, async ({ browser }) => {
    const context = await browser.newContext({ viewport });
    try {
      const page = await context.newPage();
      const getUnexpectedErrors = collectUnexpectedErrors(page);
      // A still plays nothing, so its Send goes to the mock, which keeps what the view sent.
      await gotoScene(page, { view: 'artifacts-canvas', embed: '1', still: '1' });
      await page.getByTestId('artifact-notes-send').click();
      await expect.poll(() => sentNotes(page)).toHaveLength(1);
      const [note] = await sentNotes(page);
      // The search field and the chips group, named by their own labels (fixtures/demo/artifacts).
      expect(note.selector).toBe('main > div.tools > input, main > div.tools > div.chips');
      expect(note.elementText).toBe('Search subscriptions; Filter by status');
      expect(getUnexpectedErrors()).toEqual([]);
    } finally {
      await context.close();
    }
  });
}

test('view=artifacts-canvas: a Select click marks the element under the pointer', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'artifacts-canvas', embed: '1', still: '1' });
  const board = page.frameLocator(ARTIFACT_VIEWER_FRAME).locator(TABLE_BOARD_FRAME);
  const box = await board.boundingBox();
  expect(box, 'the table board is on screen').not.toBeNull();
  if (!box) return;
  // The page's heading, at (120, 100) on the board's own page (fixtures/demo/artifact-pictures),
  // outside the scene's box, whose mark a click inside would land on instead.
  const zoom = box.width / SUBSCRIPTIONS_BOARD_WIDTH;
  await page.mouse.click(box.x + 120 * zoom, box.y + 100 * zoom);
  const field = page.getByTestId('artifact-mark-note-input');
  await expect(field).toBeFocused();
  await field.fill('Make this a link');
  await field.press('Enter');
  await page.getByTestId('artifact-notes-send').click();
  await expect.poll(() => sentNotes(page)).toHaveLength(2);
  const picked = (await sentNotes(page)).find((note) => note.text === 'Make this a link');
  expect(picked?.elementText).toBe('Subscriptions');
  expect(picked?.selector).toBe('main > h1');
  expect(getUnexpectedErrors()).toEqual([]);
});

test('view=artifacts-canvas: Send with the scene\'s note plays the recorded turn, and v2 lands on its save', async ({ page }) => {
  // The session rests on the frame before send 1's paste (artifact-send-1-...json). The visitor's
  // notes format to the block that recording pasted (demo/artifact-send.ts), so the seed answers
  // sent, plays the reply, and adds the version it saved where the capture cut it.
  test.setTimeout(120_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'artifacts-canvas', embed: '1' });
  await page.getByTestId('artifact-notes-send').click();
  const versions = () => page.evaluate(async () => {
    const list = await window.electronAPI.localArtifacts.list('task-cw-subscriptions-layout', 'proj-contoso-web');
    return list[0]?.versions.map((version) => version.number) ?? [];
  });
  await expect.poll(versions, { timeout: 90_000, message: 'the recorded reply saved v2' }).toEqual([1, 2]);
  await expect(page.getByTestId('toast')).toHaveCount(0);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('view=artifacts-canvas: Send with another note is refused with the reason, and the notes stay', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'artifacts-canvas', embed: '1' });
  const notesBefore = await page.getByTestId('artifact-note').count();
  await page.getByTestId('artifact-notes-input').fill('Make the header blue');
  await page.getByTestId('artifact-notes-send').click();
  const toast = page.getByTestId('toast');
  await expect(toast.getByTestId('toast-body')).toHaveText('The demo has no agent to answer this note.');
  // Every note stays, and the view keeps the typed message on the list beside them.
  await expect(page.getByTestId('artifact-note')).toHaveCount(notesBefore + 1);
  await expect(page.getByTestId('artifact-notes-list')).toContainText('Make the header blue');
  const versions = await page.evaluate(async () => {
    const list = await window.electronAPI.localArtifacts.list('task-cw-subscriptions-layout', 'proj-contoso-web');
    return list[0]?.versions.map((version) => version.number) ?? [];
  });
  expect(versions, 'nothing was saved for a note no agent answered').toEqual([1]);
  expect(getUnexpectedErrors()).toEqual([]);
});

test('view=artifacts-canvas: Copy puts main\'s recorded picture of the board on the clipboard', async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 1600, height: 1000 }, permissions: ['clipboard-read', 'clipboard-write'] });
  try {
    const page = await context.newPage();
    const getUnexpectedErrors = collectUnexpectedErrors(page);
    await gotoScene(page, { view: 'artifacts-canvas', embed: '1', still: '1' });
    await page.frameLocator(ARTIFACT_VIEWER_FRAME).locator('.board-copy').first().click();
    await expect(page.getByTestId('toast-title')).toHaveText('Image copied');
    const copied = await page.evaluate(async () => {
      const [item] = await navigator.clipboard.read();
      const bitmap = await createImageBitmap(await item.getType('image/png'));
      return { width: bitmap.width, height: bitmap.height };
    });
    // The board at its own width, as main draws a copy (artifact-pictures/<id>/v1-0.png).
    expect(copied).toEqual({ width: SUBSCRIPTIONS_BOARD_WIDTH, height: 824 });
    expect(getUnexpectedErrors()).toEqual([]);
  } finally {
    await context.close();
  }
});

test('view=artifacts-canvas: Copy image on a mark puts main\'s picture cut to the mark\'s box on the clipboard', async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 1600, height: 1000 }, permissions: ['clipboard-read', 'clipboard-write'] });
  try {
    const page = await context.newPage();
    const getUnexpectedErrors = collectUnexpectedErrors(page);
    await gotoScene(page, { view: 'artifacts-canvas', embed: '1' });
    const viewer = page.frameLocator(ARTIFACT_VIEWER_FRAME);
    // The scene's note is a mark on the search field and the status chips: one outline each, lifted
    // 3px off the element, in the board's own pixels (the viewer's renderBoardMarks).
    const outlines = viewer.locator('.mark-outline');
    await expect(outlines.first()).toBeAttached();
    const rects = await outlines.evaluateAll((elements) => elements.map((element) => {
      const style = (element as HTMLElement).style;
      return { x: parseFloat(style.left) + 3, y: parseFloat(style.top) + 3, width: parseFloat(style.width) - 6, height: parseFloat(style.height) - 6 };
    }));
    expect(rects.length).toBeGreaterThan(0);
    const left = Math.min(...rects.map((rect) => rect.x));
    const top = Math.min(...rects.map((rect) => rect.y));
    const markBoxOnBoard = {
      x: left,
      y: top,
      width: Math.max(...rects.map((rect) => rect.x + rect.width)) - left,
      height: Math.max(...rects.map((rect) => rect.y + rect.height)) - top,
    };
    // Right-click the mark: the viewer asks the view for its menu, whose one row is Copy image.
    const outlineBox = await outlines.first().boundingBox();
    expect(outlineBox, 'the mark is on screen').not.toBeNull();
    if (!outlineBox) return;
    await page.mouse.click(outlineBox.x + outlineBox.width / 2, outlineBox.y + outlineBox.height / 2, { button: 'right' });
    await page.getByTestId('artifact-picture-menu-copy').click();
    await expect(page.getByTestId('toast-title')).toHaveText('Image copied');
    const copied = await page.evaluate(async () => {
      const [item] = await navigator.clipboard.read();
      const bitmap = await createImageBitmap(await item.getType('image/png'));
      return { width: bitmap.width, height: bitmap.height };
    });
    // The recorded picture is the whole board at its own width (the Copy test above).
    const expected = cropOnPage(markBoxOnBoard, { width: SUBSCRIPTIONS_BOARD_WIDTH, height: 824 });
    expect(expected, 'the mark is on the board').not.toBeNull();
    if (!expected) return;
    expect(copied.width).toBeLessThan(SUBSCRIPTIONS_BOARD_WIDTH);
    expect(copied.height).toBeLessThan(824);
    // A pixel or two of slack for the fractions the viewer's layout leaves on the outline's style.
    expect(Math.abs(copied.width - expected.width)).toBeLessThanOrEqual(2);
    expect(Math.abs(copied.height - expected.height)).toBeLessThanOrEqual(2);
    expect(getUnexpectedErrors()).toEqual([]);
  } finally {
    await context.close();
  }
});

test('view=artifacts-canvas: Copy image says so when the capture recorded no picture of the board', async ({ page }) => {
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'artifacts-canvas', embed: '1', still: '1' });
  // The refusal lives in the demo's wrapper of the bridge (demo/artifacts-entry.ts), so ask it directly.
  const refusals = await page.evaluate(async () => {
    const [artifact] = await window.electronAPI.localArtifacts.list('task-cw-subscriptions-layout', 'proj-contoso-web');
    const refusalOf = (version: number | 'original', board: number) => window.electronAPI.localArtifacts
      .copyPicture('task-cw-subscriptions-layout', artifact.id, 'proj-contoso-web', version, board)
      .then(() => null, (error: unknown) => (error instanceof Error ? error.message : String(error)));
    return { unrecordedBoard: await refusalOf(1, 99), original: await refusalOf('original', 0) };
  });
  const NO_PICTURE = /Copy image is not available in the demo for this board\./;
  expect(refusals.unrecordedBoard).toMatch(NO_PICTURE);
  expect(refusals.original).toMatch(NO_PICTURE);
  expect(getUnexpectedErrors()).toEqual([]);
});
