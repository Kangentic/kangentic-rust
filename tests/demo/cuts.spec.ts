/**
 * A cut puts an edit back only behind an opaque veil.
 */
import { expect } from '@playwright/test';
import { SCENES } from '../captures/scenes';
import { test, collectUnexpectedErrors, gotoScene, CHOREOGRAPHY_TEST_RATE, firstCycleTimeoutMs } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

/** A keystroke into the New task title, with what covered the frame when it landed. */
type TitleEdit = { inputType: string; veil: string; cursor: string };

/** The new-task frame as its first cycle ends, with the title keystrokes that cycle made. */
type TitleCycleEnd = { state: string | null; veil: string; title: string | null; edits: TitleEdit[] };

test('a cut fades the frame out, puts the edit back behind the veil, and fades in at rest', async ({ page }) => {
  // new-task types its story in view and ends on a cut; the steps after it erase the form. Every
  // keystroke into the title is logged with what covered the frame when it landed.
  test.setTimeout(90_000);
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await page.addInitScript((rate) => {
    (window as { __demoChoreographyRate?: number }).__demoChoreographyRate = rate;
    const edits: TitleEdit[] = [];
    const veilOpacity = (): string => {
      const veil = document.querySelector('[data-demo-veil]');
      return veil ? getComputedStyle(veil).opacity : 'none';
    };
    document.addEventListener('input', (event) => {
      const field = event.target;
      if (!(field instanceof HTMLInputElement) || field.placeholder !== 'Task title') return;
      const cursor = document.querySelector<HTMLElement>('[data-demo-cursor]');
      edits.push({
        inputType: (event as InputEvent).inputType,
        veil: veilOpacity(),
        cursor: cursor ? cursor.style.opacity : 'none',
      });
    }, true);
    // The rest lasts under half a second at this pacing before the next cycle types the title
    // again, so it is read in the page, not from the test's side. The player writes the cycle count
    // and then waits on a timer, so this callback runs before the next cycle can start.
    new MutationObserver((_records, observer) => {
      const root = document.documentElement;
      if (root.getAttribute('data-demo-cycles') !== '1') return;
      observer.disconnect();
      const title = document.querySelector<HTMLInputElement>('[data-testid="new-task-dialog"] input[placeholder="Task title"]');
      const cycleEnd: TitleCycleEnd = {
        state: root.getAttribute('data-demo-choreography'),
        veil: veilOpacity(),
        title: title ? title.value : null,
        edits: [...edits],
      };
      Object.assign(window, { __titleCycleEnd: cycleEnd });
    }).observe(document, { subtree: true, attributes: true, attributeFilter: ['data-demo-cycles'] });
  }, CHOREOGRAPHY_TEST_RATE);
  await gotoScene(page, { view: 'new-task', embed: '1', loop: '1' });
  const captured = await page.waitForFunction(() => (window as unknown as { __titleCycleEnd?: TitleCycleEnd }).__titleCycleEnd, undefined, { timeout: 60_000 });
  const cycleEnd = await captured.jsonValue();
  if (!cycleEnd) throw new Error('the first cycle ended with nothing captured');
  const typed = cycleEnd.edits.filter((edit) => edit.inputType === 'insertText');
  const erased = cycleEnd.edits.filter((edit) => edit.inputType === 'deleteContentBackward');
  expect(typed.length, 'the story types a title').toBeGreaterThan(0);
  expect(erased.length, 'the reset erases it').toBeGreaterThan(0);
  expect(typed.filter((edit) => edit.veil !== 'none' && edit.veil !== '0'), 'the title is typed in view').toEqual([]);
  expect(erased.filter((edit) => edit.veil !== '1' || edit.cursor !== '0'), 'the title is erased behind a veil that has landed, with no pointer drawn').toEqual([]);
  expect(
    { state: cycleEnd.state, veil: cycleEnd.veil, title: cycleEnd.title },
    'the cycle ends at rest, faded back in, with the title empty',
  ).toEqual({ state: 'rest', veil: '0', title: '' });
  expect(getUnexpectedErrors()).toEqual([]);
});

/** A change a visitor could see, logged with the cut's phase and what covered the frame when it landed. */
type CutChange = { what: string; phase: string; veil: string; cursor: string; mark?: true };

/** The scenes whose choreography ends its story on a cut. */
const CUT_SCENES = Object.values(SCENES).filter((scene) => (scene.choreography ?? []).some((step) => 'cut' in step));

test('the registry carries cuts to check', () => {
  // Vacuity guard for the loop below.
  expect(CUT_SCENES.length).toBeGreaterThan(1);
});

for (const scene of CUT_SCENES) {
  test(`view=${scene.name} puts its edit back only behind an opaque veil, and fades in on a settled frame`, async ({ page }) => {
    // Every state change a visitor could see (a field's value, a switch, a pressed or selected
    // control, a card or a dialog coming or going) is logged with the cut's phase and what covered
    // the frame when it landed. The reset's changes belong under the landed veil with no pointer
    // drawn, and nothing changes while the frame fades back in.
    test.setTimeout(firstCycleTimeoutMs(scene) + 30_000);
    const getUnexpectedErrors = collectUnexpectedErrors(page);
    await page.addInitScript((rate) => {
      (window as { __demoChoreographyRate?: number }).__demoChoreographyRate = rate;
      const changes: CutChange[] = [];
      const phases: CutChange[] = [];
      Object.assign(window, { __cutChanges: changes, __cutPhases: phases });
      const covering = (what: string): CutChange => {
        const veil = document.querySelector('[data-demo-veil]');
        const cursor = document.querySelector<HTMLElement>('[data-demo-cursor]');
        return {
          what,
          phase: document.documentElement.getAttribute('data-demo-cut') ?? 'none',
          veil: veil ? getComputedStyle(veil).opacity : 'none',
          cursor: cursor ? cursor.style.opacity : 'none',
        };
      };
      const ours = (node: Node): boolean => node instanceof Element && (node.closest('[data-demo-veil], [data-demo-cursor], .xterm') !== null);
      // A menu is shown as much as a dialog is: a Command Terminal row's menu is a body portal with
      // no dismissable-layer marker, so it is named here, or a reset that closes one reads as none.
      const SHOWN = '[data-task-id], [role="dialog"], [role="menu"], [data-dismissable-layer]';
      // A dragged card, which plays its drop animation after the release; dnd-kit unmounts the
      // wrapper around it, so the overlay is looked for inside what came and went too.
      const OVERLAY = '.drag-overlay';
      const shown = (node: Node): node is Element => node instanceof Element && (node.matches(SHOWN) || node.matches(OVERLAY) || node.querySelector(OVERLAY) !== null);
      // A task window's rect is its frame's inline style: a window docked and floated again
      // changes nothing else a visitor would see.
      const WINDOW = '[data-testid^="window-frame-"]';
      for (const type of ['input', 'change']) {
        document.addEventListener(type, (event) => {
          if (event.target instanceof Node && !ours(event.target)) changes.push(covering(`${type} ${(event.target as Element).getAttribute?.('data-testid') ?? ''}`));
        }, true);
      }
      new MutationObserver((records) => {
        for (const record of records) {
          if (record.target === document.documentElement && record.attributeName === 'data-demo-cut') {
            phases.push(covering(document.querySelector(OVERLAY) ? 'phase, a dragged card still landing' : 'phase'));
            continue;
          }
          if (ours(record.target)) continue;
          if (record.attributeName === 'style' && !(record.target as Element).matches(WINDOW)) continue;
          // An activity mark changing is a session changing (ActivityMark's data-mark), which is
          // what a recorded Send's reset puts back. Logged apart, because a session's own clock can
          // flip a mark at any moment, the fade-in included; the Send test holds the browser
          // scene's mark to the reset itself.
          if (record.attributeName === 'data-mark') {
            changes.push({ ...covering(`data-mark ${(record.target as Element).getAttribute('data-mark') ?? ''}`), mark: true });
            continue;
          }
          if (record.type === 'attributes') {
            changes.push(covering(`${record.attributeName} ${(record.target as Element).getAttribute('data-testid') ?? (record.target as Element).tagName}`));
            continue;
          }
          for (const node of [...Array.from(record.addedNodes), ...Array.from(record.removedNodes)]) {
            if (shown(node)) changes.push(covering(`${record.addedNodes.length > 0 ? 'added' : 'removed'} ${node.getAttribute('data-testid') ?? node.getAttribute('data-task-id') ?? (node.matches(OVERLAY) || node.querySelector(OVERLAY) ? 'drag overlay' : node.tagName)}`));
          }
        }
      }).observe(document, {
        subtree: true,
        childList: true,
        attributes: true,
        attributeFilter: ['data-demo-cut', 'aria-checked', 'aria-pressed', 'aria-selected', 'aria-expanded', 'checked', 'disabled', 'data-selected', 'style', 'data-mark'],
      });
    }, CHOREOGRAPHY_TEST_RATE);
    await gotoScene(page, { view: scene.name, embed: '1', loop: '1' });
    const root = page.locator('html');
    await expect(root).toHaveAttribute('data-demo-cycles', '1', { timeout: firstCycleTimeoutMs(scene) });
    const { changes, phases } = await page.evaluate(() => ({
      changes: (window as unknown as { __cutChanges: CutChange[] }).__cutChanges,
      phases: (window as unknown as { __cutPhases: CutChange[] }).__cutPhases,
    }));
    expect(phases.map((entry) => entry.phase).slice(0, 4), 'the cut fades out, resets, fades in, and ends').toEqual(['out', 'reset', 'in', 'none']);
    const reset = phases.find((entry) => entry.phase === 'reset');
    expect(reset && { veil: reset.veil, cursor: reset.cursor }, 'the reset starts under a landed veil with no pointer').toEqual({ veil: '1', cursor: '0' });
    const behind = changes.filter((change) => change.phase === 'reset');
    expect(behind.length, 'the reset puts something back').toBeGreaterThan(0);
    expect(behind.filter((change) => change.veil !== '1' || change.cursor !== '0'), 'the reset changes nothing in view').toEqual([]);
    expect(phases.find((entry) => entry.phase === 'in')?.what, 'a drag the reset dropped has landed before the frame fades back in').toBe('phase');
    expect(changes.filter((change) => change.phase === 'in' && !change.mark), 'nothing changes while the frame fades back in').toEqual([]);
    await expect(page.locator('[data-demo-veil]')).toHaveCSS('opacity', '0');
    await expect(root).not.toHaveAttribute('data-demo-choreography', 'stopped');
    expect(getUnexpectedErrors()).toEqual([]);
  });
}
