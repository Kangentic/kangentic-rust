/** Keys, the clipboard and input methods: what goes to the program, and where the text box is. xterm.js is the judge. */
import { expect, test } from '../../../../../scripts/port-page/test';
import { box, cell, classes, clipboard, heard, open, rest, send, settle, SOFTWARE, styles, write } from './page';

test.use({ launchOptions: SOFTWARE });

const BOX = '.xterm-helper-textarea';
const value = (page: Parameters<typeof open>[0]) => page.locator(BOX).inputValue();

for (const system of ['Win32', 'MacIntel', 'Linux x86_64'] as const) {
  test(`keys on ${system}`, async ({ page, same }) => {
    await open(page, { system });
    await page.evaluate(() => window.terminal.focus());
    for (const key of ['a', 'Shift+A', 'Enter', 'Backspace', 'Tab', 'Shift+Tab', 'Escape', 'ArrowUp', 'Control+ArrowLeft', 'Alt+ArrowLeft', 'Home', 'Delete', 'F5', 'Shift+F5', 'Control+c', 'Alt+b', 'Control+Alt+x', 'Control+Shift+K', 'Meta+k', 'PageUp', 'Shift+Insert']) {
      await page.keyboard.press(key);
      same(key, await heard(page, 'send', 'bytes'));
    }
    await write(page, '\x1b[?1h');
    await page.keyboard.press('ArrowUp');
    same('an arrow for a program that asked', await heard(page, 'send'));
  });
}

test('text that comes without keys', async ({ page, same }) => {
  await open(page);
  await page.evaluate(() => window.terminal.focus());
  await page.keyboard.insertText('\u4f60\u597d');
  same('put in at once', await heard(page, 'send'));
  await send(page, BOX, 'input', 'input', { inputType: 'insertText', data: 'x', composed: false });
  await send(page, BOX, 'input', 'input', { inputType: 'insertText' });
  await send(page, BOX, 'input', 'input', { inputType: 'deleteContentBackward', data: 'y' });
  same('put in by a script', await heard(page, 'send'));
  await send(page, BOX, 'key', 'keypress', { charCode: 0x7a, key: 'z' });
  same('a letter without the key before it', await heard(page, 'send'));
  same('the screen', await page.evaluate(() => window.terminal.line(0)));
});

test('a key that the page keeps', async ({ page, same }) => {
  await open(page);
  await page.evaluate(() => { window.terminal.leaveKey('x'); window.terminal.focus(); });
  await page.keyboard.type('axb');
  same('all others', await heard(page, 'send'));
  await page.keyboard.press('Control+x');
  same('with a second key', await heard(page, 'send'));
});

test('a click gives the keyboard, and a program hears of it', async ({ page, same }) => {
  await open(page);
  same('before', [await page.evaluate(() => window.terminal.isFocused()), await classes(page, '.xterm')]);
  await page.mouse.click(...await cell(page, 3, 3));
  same('after a click', [await page.evaluate(() => window.terminal.isFocused()), await classes(page, '.xterm')]);
  await write(page, '\x1b[?1004h');
  await heard(page);
  await page.evaluate(() => window.terminal.blur());
  same('gone', [await heard(page, 'send'), await classes(page, '.xterm')]);
  await page.evaluate(() => window.terminal.focus());
  same('back', [await heard(page, 'send'), await classes(page, '.xterm')]);
});

test('copy and paste', async ({ page, same }) => {
  await open(page);
  await write(page, 'one two');
  same('nothing to copy', await clipboard(page, '.xterm', 'copy', 'old'));
  await page.evaluate(() => window.terminal.select(4, 0, 3));
  same('selected text', await clipboard(page, '.xterm', 'copy', 'old'));
  await heard(page);
  same('into the text box', [await clipboard(page, BOX, 'paste', 'a\r\nb\nc'), await heard(page, 'send')]);
  same('into the terminal', [await clipboard(page, '.xterm-screen', 'paste', 'd'), await heard(page, 'send')]);
  await write(page, '\x1b[?2004h');
  await page.evaluate(() => window.terminal.paste('e\nf'));
  same('for a program that wants to know', await heard(page, 'send'));
  await page.evaluate(() => document.querySelector('.xterm-screen')!.dispatchEvent(new ClipboardEvent('paste', { bubbles: true })));
  same('with no data at all', await heard(page, 'send'));
  await page.evaluate(() => {
    window.terminal.select(0, 0, 3);
    document.querySelector('.xterm-screen')!.dispatchEvent(new ClipboardEvent('paste', { bubbles: true }));
  });
  same('the selection stays', await page.evaluate(() => window.terminal.selectedText()));
});

test('the text box is where the cursor is', async ({ page, same }) => {
  await open(page);
  await write(page, 'abc');
  await rest(page);
  same('after some text', await box(page, BOX));
  await write(page, '\r\nde\u4f60\b');
  await rest(page);
  same('on a wide letter', await box(page, BOX));
  await page.evaluate(() => window.terminal.resize(20, 5));
  await rest(page);
  same('after a new size', await box(page, BOX));
  await write(page, '\r\n'.repeat(20));
  await rest(page);
  await page.evaluate(() => window.terminal.scrollLines(-10));
  await write(page, 'below');
  await rest(page);
  same('out of view it stays', (await box(page, BOX)).slice(1, 2));
  await page.evaluate(() => { window.terminal.scrollToBottom(); window.terminal.reset(); });
  await write(page, 'x');
  await rest(page);
  same('after a new start', await box(page, BOX));
});

test('a cursor that never stands still', async ({ page }) => {
  await open(page);
  // For half a second it moves in each frame, and the text box waits.
  const [during, after] = await page.evaluate(async () => {
    const place = () => (document.querySelector('.xterm-helper-textarea') as HTMLElement).style.left;
    for (let step = 1; step < 25; step += 1) {
      window.terminal.write('m');
      await new Promise((done) => { requestAnimationFrame(done); });
    }
    const moving = place();
    await new Promise((done) => { setTimeout(done, 400); });
    return [moving, place()];
  });
  expect(after).toBe('192px');
  if (!process.env.PORT_PAGE_RECORDS) expect(during).not.toBe(after);
});

test.describe('an input method', () => {
  const VIEW = '.composition-view';
  const shown = async (page: Parameters<typeof open>[0]) => [await classes(page, VIEW), await page.locator(VIEW).textContent(), await box(page, VIEW), await box(page, BOX), await styles(page, VIEW, 'font-size', 'font-family', 'direction', 'overflow', 'max-width')];

  test('shows what is not finished, and sends what is', async ({ page, same }) => {
    await open(page);
    await write(page, '> ');
    await page.evaluate(() => window.terminal.focus());
    await send(page, BOX, 'composition', 'compositionstart');
    // The font of the page is one of the system, so only the text counts for the width.
    await page.addStyleTag({ content: '.composition-view { width: 40px; }' });
    await page.evaluate((selector) => { (document.querySelector(selector) as HTMLTextAreaElement).value = 'ni'; }, BOX);
    await send(page, BOX, 'composition', 'compositionupdate', { data: 'ni' });
    await settle(page);
    same('two letters', await shown(page));
    await write(page, 'more ');
    same('after the cursor moved', await shown(page));
    await page.evaluate((selector) => { (document.querySelector(selector) as HTMLTextAreaElement).value = '\u4f60'; }, BOX);
    await send(page, BOX, 'composition', 'compositionend', { data: '\u4f60' });
    await settle(page);
    same('finished', [await classes(page, VIEW), await heard(page, 'send')]);
  });

  test('ends with a key', async ({ page, same }) => {
    await open(page);
    await page.evaluate(() => window.terminal.focus());
    await send(page, BOX, 'composition', 'compositionstart');
    await page.evaluate((selector) => { (document.querySelector(selector) as HTMLTextAreaElement).value = 'ka'; }, BOX);
    await send(page, BOX, 'composition', 'compositionupdate', { data: 'ka' });
    await send(page, BOX, 'key', 'keydown', { key: 'Process', keyCode: 229 });
    same('a key of its own', [await classes(page, VIEW), await heard(page, 'send')]);
    await page.keyboard.press('Enter');
    await settle(page);
    same('Enter', [await classes(page, VIEW), await heard(page, 'send')]);
  });

  test('out of view', async ({ page, same }) => {
    await open(page, { rows: 4 });
    await write(page, '\r\n'.repeat(12));
    await rest(page);
    await page.evaluate(() => { window.terminal.scrollLines(-8); window.terminal.focus(); });
    await send(page, BOX, 'composition', 'compositionstart');
    await send(page, BOX, 'composition', 'compositionupdate', { data: 'ni' });
    await settle(page);
    same('the text is there', [await classes(page, VIEW), await page.locator(VIEW).textContent()]);
    await send(page, BOX, 'composition', 'compositionupdate');
    same('and gone', [await classes(page, VIEW), await page.locator(VIEW).textContent()]);
  });
});

test('the menu of the right button', async ({ page, same }) => {
  await open(page);
  await write(page, 'one two');
  await rest(page);
  await page.mouse.click(...await cell(page, 5, 0), { button: 'right' });
  same('the box is under the mouse', [await box(page, BOX), await styles(page, BOX, 'z-index'), await value(page)]);
  await write(page, '\r\nmore');
  same('and goes back with the next output', [await styles(page, BOX, 'z-index')]);
  await page.evaluate(() => window.terminal.select(0, 0, 3));
  await page.mouse.click(...await cell(page, 1, 0), { button: 'right' });
  same('with a selection', [await value(page), await page.evaluate(() => window.terminal.selectedText())]);
  await write(page, '\r\n'.repeat(20));
  await page.evaluate(() => window.terminal.scrollLines(-10));
  await page.mouse.click(...await cell(page, 1, 0), { button: 'right' });
  await write(page, 'below');
  await page.evaluate(() => window.terminal.scrollLines(-1));
  await settle(page);
  same('it stays while the cursor is out of view', await styles(page, BOX, 'z-index'));
});

test('the middle button on Linux', async ({ page, same }) => {
  await open(page, { system: 'Linux x86_64' });
  await write(page, 'one two');
  await rest(page);
  await page.mouse.click(...await cell(page, 5, 3), { button: 'middle' });
  same('the box is under the mouse', [await box(page, BOX), await styles(page, BOX, 'z-index')]);
  await write(page, '\r\n');
  await rest(page);
  await send(page, '.xterm', 'mouse', 'auxclick', { button: 3, clientX: 100, clientY: 100 });
  same('another button leaves it', await styles(page, BOX, 'z-index'));
});
