/**
 * What a person does with the window, for board-both.mjs: press, write, drag, use the keyboard. Both apps show the same
 * page, so every step finds its place by the same test ids and texts.
 */
import { sleep } from '../../port-bench/cdp.mjs';

const MOD = process.platform === 'darwin' ? 4 : 2;
const ALT = 1;
const SHIFT = 8;
const NAMED = {
  Tab: 9, Enter: 13, Escape: 27, Backspace: 8, Delete: 46, PageUp: 33, PageDown: 34, End: 35, Home: 36,
  ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, F5: 116, F7: 118,
};
const TYPED = { Space: [' ', 'Space', 32], Backquote: ['`', 'Backquote', 192], '=': ['=', 'Equal', 187], '-': ['-', 'Minus', 189] };

/** Reads a combo of `KEYBINDINGS`, such as `Mod+Shift+B`, as a key press of the browser's protocol. */
export function keyOf(combo) {
  const words = combo.split('+').filter((word) => word !== '');
  const main = words.pop();
  let modifiers = 0;
  for (const word of words) modifiers |= { Mod: MOD, Ctrl: 2, Alt: ALT, Shift: SHIFT }[word];
  if (NAMED[main]) return { key: main, code: main, keyCode: NAMED[main], modifiers, ...(main === 'Enter' && modifiers === 0 && { text: '\r' }) };
  const [key, code, keyCode] = TYPED[main]
    ?? (/^\d$/.test(main) ? [main, `Digit${main}`, main.charCodeAt(0)] : [main.toLowerCase(), `Key${main.toUpperCase()}`, main.toUpperCase().charCodeAt(0)]);
  const shown = modifiers & SHIFT ? { '`': '~' }[key] ?? key.toUpperCase() : key;
  return { key: shown, code, keyCode, modifiers, ...((modifiers & ~SHIFT) === 0 && { text: shown }) };
}

export class Hand {
  constructor(page) {
    this.page = page;
  }

  /** The middle of the first element of `selector` that is drawn, scrolled into view. With `text`, of the one that says it. */
  async place(selector, { text = null, timeoutMs = 10_000, scroll = true } = {}) {
    const what = text === null ? selector : `${selector} that says "${text}"`;
    let last = null;
    return this.page.waitFor(({ selector: wanted, text: words, scroll: bring }) => {
      const flat = (element) => element.innerText.replace(/\s+/g, ' ').trim();
      const element = [...document.querySelectorAll(wanted)]
        .find((one) => one.getClientRects().length > 0 && (words === null || flat(one) === words));
      if (!element) return null;
      if (bring) element.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' });
      const { x, y, width, height } = element.getBoundingClientRect();
      return width > 0 && height > 0 && { x: x + width / 2, y: y + height / 2, width, height };
    }, { selector, text, scroll }, { what, timeoutMs }).then(async (first) => {
      // An element that still moves, as a dialog that opens does, is pressed where it stops. One that something lies over,
      // such as a panel that still fades out, is pressed when that is gone.
      last = first;
      const deadline = Date.now() + timeoutMs;
      while (Date.now() < deadline) {
        await sleep(40);
        const now = await this.page.evaluate(({ selector: wanted, text: words }) => {
          const flat = (element) => element.innerText.replace(/\s+/g, ' ').trim();
          const element = [...document.querySelectorAll(wanted)]
            .find((one) => one.getClientRects().length > 0 && (words === null || flat(one) === words));
          const box = element?.getBoundingClientRect();
          if (!box) return null;
          const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
          const hit = document.elementFromPoint(x, y);
          return { x, y, width: box.width, height: box.height, isFree: !!hit && (element.contains(hit) || hit.contains(element)) };
        }, { selector, text });
        if (now?.isFree && Math.abs(now.x - last.x) < 0.5 && Math.abs(now.y - last.y) < 0.5) return now;
        last = now ?? last;
      }
      throw new Error(`${what} never stood still with nothing over it`);
    });
  }

  async press(selector, options) {
    await this.page.click(await this.place(selector, options));
  }

  /** Presses the button with this text. */
  async pressNamed(selector, text) {
    await this.press(`${selector} button, ${selector} [role="menuitem"], ${selector} [role="option"]`, { text });
  }

  async mouseWith(button, point, clickCount = 1) {
    const buttons = { left: 1, right: 2, middle: 4 }[button];
    await this.page.mouse('mouseMoved', point);
    for (let count = 1; count <= clickCount; count += 1) {
      await this.page.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: point.x, y: point.y, button, buttons, clickCount: count });
      await this.page.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: point.x, y: point.y, button, buttons: 0, clickCount: count });
    }
  }

  async pressRight(selector, options) {
    await this.mouseWith('right', await this.place(selector, options));
  }

  async pointAt(selector, options) {
    await this.page.mouse('mouseMoved', await this.place(selector, options));
  }

  key(combo) {
    return this.page.press(keyOf(combo));
  }

  write(text) {
    return this.page.send('Input.insertText', { text });
  }

  async replace(selector, text) {
    await this.press(selector);
    await this.page.evaluate((wanted) => [...document.querySelectorAll(wanted)].find((one) => one.getClientRects().length > 0).select(), selector);
    if (text === '') await this.key('Delete');
    else await this.write(text);
  }

  there(selector, timeoutMs = 10_000) {
    return this.page.waitFor((wanted) => [...document.querySelectorAll(wanted)].some((one) => one.getClientRects().length > 0), selector, { what: selector, timeoutMs });
  }

  gone(selector, timeoutMs = 10_000) {
    return this.page.waitFor((wanted) => ![...document.querySelectorAll(wanted)].some((one) => one.getClientRects().length > 0), selector, { what: `${selector} to go`, timeoutMs });
  }

  has(selector) {
    return this.page.evaluate((wanted) => [...document.querySelectorAll(wanted)].some((one) => one.getClientRects().length > 0), selector);
  }

  /** The id of the card with this title, on the board. */
  card(title) {
    return this.page.waitFor(
      (wanted) => [...document.querySelectorAll('[data-swimlane-name] [data-task-id]')].find((card) => card.innerText.split('\n').some((line) => line.trim() === wanted))?.dataset.taskId,
      title, { what: `the card ${title}` },
    );
  }

  async cardSelector(title) {
    return `[data-swimlane-name] [data-task-id="${await this.card(title)}"]`;
  }

  async inColumn(title, column) {
    await this.page.waitFor(({ title: wanted, column: name }) => {
      if (document.querySelector('.drag-overlay, .flying-card')) return false;
      const card = [...document.querySelectorAll('[data-swimlane-name] [data-task-id]')].find((one) => one.innerText.split('\n').some((line) => line.trim() === wanted));
      return card?.closest('[data-swimlane-name]')?.dataset.swimlaneName === name;
    }, { title, column }, { what: `the card ${title} in ${column}`, timeoutMs: 20_000 });
  }

  /** Files as a drop or a paste gives them. Nothing of this computer's clipboard is touched. */
  async giveFiles(selector, kind, files) {
    await this.page.evaluate(({ selector: wanted, kind: type, files: given }) => {
      const carried = new DataTransfer();
      for (const { name, type: media, base64 } of given) {
        carried.items.add(new File([Uint8Array.from(atob(base64), (letter) => letter.charCodeAt(0))], name, { type: media }));
      }
      const target = document.querySelector(wanted);
      if (type === 'paste') {
        target.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: carried }));
        return;
      }
      for (const name of ['dragenter', 'dragover', 'drop']) {
        target.dispatchEvent(new DragEvent(name, { bubbles: true, cancelable: true, dataTransfer: carried }));
      }
    }, { selector, kind, files });
  }

  async newTask(title, column = 'To Do') {
    await this.press(`[data-swimlane-name="${column}"] [data-testid="swimlane-add-task"]`);
    await this.page.waitFor(() => document.activeElement?.placeholder === 'Task title', undefined, { what: 'the title to have the keyboard' });
    if (title) await this.write(title);
  }

  async createTask(title, column) {
    await this.newTask(title, column);
    await this.press('[data-testid="new-task-dialog"] button[type="submit"]');
    await this.gone('[data-testid="new-task-dialog"]');
    await this.card(title);
  }

  async menuOf(title) {
    await this.pressRight(await this.cardSelector(title));
    await this.there('[data-dismissable-layer]');
  }

  async openTask(title) {
    await this.press(await this.cardSelector(title));
    await this.there('[data-testid="task-detail-dialog"]');
    await sleep(400);
  }

  async closeTask() {
    if (!(await this.has('[data-testid="task-detail-dialog"]'))) return;
    await this.press('[data-testid="task-detail-close"]');
    await this.gone('[data-testid="task-detail-dialog"]');
  }

  /** Drags a card to a column, or onto another card. */
  async drag(title, target, { letGo = true } = {}) {
    const card = await this.cardSelector(title);
    // A card held near the edge of the board scrolls it, so both ends go in the middle first.
    await this.page.evaluate((selectors) => {
      const [from, to] = selectors.map((selector) => document.querySelector(selector).getBoundingClientRect());
      const middle = (from.left + from.right + to.left + to.right) / 4;
      const board = document.querySelector('[data-board-lanes]').parentElement;
      const { left, width } = board.getBoundingClientRect();
      board.scrollBy({ left: middle - (left + width / 2), behavior: 'instant' });
    }, [card, target]);
    const from = await this.place(card, { scroll: false });
    const to = await this.place(target, { scroll: false });
    await this.page.mouse('mouseMoved', from);
    await this.page.mouse('mousePressed', from, 1);
    for (let step = 1; step <= 15; step += 1) {
      const share = step / 15;
      await this.page.mouse('mouseMoved', { x: from.x + (to.x - from.x) * share, y: from.y + (to.y - from.y) * share }, 1);
      await sleep(16);
    }
    if (letGo) await this.page.mouse('mouseReleased', to);
    return to;
  }

  async dragTo(title, column) {
    await this.drag(title, column === 'Done' ? '[data-done-drop-zone]' : `[data-swimlane-name="${column}"] [data-swimlane-task-list]`);
  }

  /** Gives a card the keyboard with Tab, as a person does. */
  async tabTo(title) {
    const id = await this.card(title);
    await this.press('input[placeholder="Search board..."]');
    for (let turn = 0; turn < 150; turn += 1) {
      await this.key('Tab');
      if (await this.page.evaluate((wanted) => document.activeElement?.dataset.taskId === wanted, id)) return;
    }
    throw new Error(`Tab never reached the card ${title}`);
  }

  async lift(title) {
    await this.tabTo(title);
    await this.key('Space');
    await this.there('.drag-overlay');
    await sleep(300);
  }
}
