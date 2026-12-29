/**
 * What `board-both.mjs --look artifacts-night` and its sisters open: the Artifacts view, on what the tools of an agent saved.
 * The page of the viewer itself is left out, because it is a page of its own in both apps, which `artifact-viewer-page` compares.
 */
import { sleep } from '../../port-bench/cdp.mjs';
import { callTools } from './agent.mjs';
import { tips } from './agents.mjs';
import { PNG, save, SAVED, test, TITLE, writeAll } from './artifacts.mjs';

const VIEW = test('artifacts-view');
const press = (id, wait = 900) => async (hand) => { await hand.press(test(id)); await sleep(wait); };
const away = async (hand) => { await hand.page.mouse('mouseMoved', { x: 3, y: 3 }); await sleep(400); };
const escape = async (hand) => { await hand.key('Escape'); await sleep(500); };
const after = (...works) => async (hand, run) => { for (const work of works) await work(hand, run); };
/** Opens the card with these words, also one that lies below the small window. Step `artifacts` presses a card as a person does. */
const card = (words) => async (hand) => {
  await hand.page.evaluate(({ selector, wanted }) => {
    [...document.querySelectorAll(selector)].find((one) => one.textContent.includes(wanted)).click();
  }, { selector: test('artifacts-view-card'), wanted: words });
  await sleep(3000);
};
const back = after(press('artifacts-view-back', 1500), away);

/** Through the bridge, because the words of the form are in another language in some passes. */
async function makeTask(hand, run) {
  writeAll(run);
  await run.giveBridge();
  await hand.page.evaluate(async (title) => {
    const bridge = window.electronAPI;
    const lane = (await bridge.swimlanes.list()).find((one) => one.name === 'Planning');
    const { id } = await bridge.tasks.create({ title, description: '', swimlane_id: lane.id, useWorktree: false });
    if ((await bridge.tasks.list()).find((task) => task.id === id).swimlane_id !== lane.id) await bridge.tasks.move({ taskId: id, targetSwimlaneId: lane.id, targetPosition: 0 });
  }, TITLE);
  await sleep(1000);
  await run.restart();
  return false;
}

async function saveSome(hand, run) {
  await callTools(run, [...SAVED,
    save('the page, changed', 'page 2.html', (kept) => ({ artifactId: kept.page })),
    save('some notes', 'notes.md', { name: 'Some notes' }), save('a picture', 'one.png', { name: 'A picture with a name that is long' })]);
  await sleep(4000);
}

const LOOKS = [
  ['the task', makeTask],
  ['the first words about the view', async (hand) => { await hand.openTask(TITLE); await hand.key('Mod+Shift+O'); await hand.there(VIEW); await sleep(1200); await away(hand); }],
  ['the view with nothing in it', after(press('artifacts-intro-dismiss'), away)],
  // The first save opens the view on it.
  ['all of them', async (hand, run) => {
    await saveSome(hand, run);
    if (await hand.has(test('artifacts-view-back'))) await back(hand);
    await away(hand);
  }],
  ...tips('the overview, control', VIEW, 12),
  ['the menu of a card', async (hand) => { await away(hand); await hand.pressRight(test('artifacts-view-card')); await sleep(600); }],
  ['a canvas', after(escape, card('The canvas'), away)],
  ...tips('a canvas, control', VIEW, 14),
  ['the menu of its name', after(away, press('artifacts-view-name'))],
  ['the question before it is deleted', async (hand) => { await hand.press(test('artifact-delete')); await sleep(800); await away(hand); }],
  ['a page of two versions', async (hand) => { await escape(hand); await escape(hand); if (await hand.has(test('artifacts-view-back'))) await back(hand); await card('The page')(hand); await away(hand); }],
  ['its versions', press('artifact-version-chip')],
  ['the question before one goes', async (hand) => { await hand.press(test('artifact-version-delete')); await sleep(800); await away(hand); }],
  ['its time line', async (hand) => {
    await escape(hand);
    await escape(hand);
    if (!(await hand.has(test('artifacts-view-timeline')))) return false;
    await press('artifacts-view-timeline', 1500)(hand);
    await away(hand);
    return undefined;
  }],
  ['with the keyboard', async (hand) => { await escape(hand); await away(hand); for (let turn = 0; turn < 3; turn += 1) await hand.key('Tab'); await sleep(500); }],
  ['a picture', async (hand) => { if (await hand.has(test('artifacts-view-back'))) await back(hand); await card('A picture')(hand); await away(hand); }],
  ['a file held over the view', async (hand) => {
    await back(hand);
    await hand.page.evaluate(({ selector, base64 }) => {
      const carried = new DataTransfer();
      carried.items.add(new File([Uint8Array.from(atob(base64), (letter) => letter.charCodeAt(0))], 'held.png', { type: 'image/png' }));
      const target = document.querySelector(selector);
      for (const name of ['dragenter', 'dragover']) target.dispatchEvent(new DragEvent(name, { bubbles: true, cancelable: true, dataTransfer: carried }));
    }, { selector: VIEW, base64: PNG });
    await sleep(600);
  }],
];

/** Added to the passes of looks.mjs, whose theme, language and size they take. */
export const artifactPasses = (passes) => Object.fromEntries(Object.entries(passes).filter(([, pass]) => !pass.looks)
  .map(([name, pass]) => [`artifacts-${name}`, { ...pass, looks: LOOKS, seed: 'seed', without: test('artifact-viewer-frame'), hasPages: true }]));
