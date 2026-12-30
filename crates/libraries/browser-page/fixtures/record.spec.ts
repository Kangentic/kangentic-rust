/**
 * Asks Playwright what it says about `page.html`, and writes the answers to `answers.json`. `tests/answers.rs` puts the same
 * questions to this crate. A new kind of question or element goes here first.
 *
 *   npx playwright test --config crates/libraries/browser-page/fixtures/playwright.config.ts
 */
import fs from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
import { expect, test } from '@playwright/test';
import type { Locator, Page, Route } from '@playwright/test';

type Text = string | { source: string; flags: string };
type Ask = { selector: string; to: string; not?: boolean; text?: Text; texts?: string[]; name?: string; value?: unknown; focus?: string; holds?: boolean };
type Fill = { selector: string; does: 'fill' | 'press' | 'type' | 'check' | 'uncheck' | 'select' | 'keys'; text: string; ends?: unknown };
type Press = { selector: string; does: 'click' | 'hover' | 'right' | 'double' | 'force' | 'place'; at?: number; ends?: Record<string, unknown> };

const HERE = __dirname;
const id = (name: string) => `#${name}`;
const button = (rest: string) => `internal:role=button${rest}`;
/** Writes down what reached the page, and how far it and its box were scrolled. */
const LISTEN = fs.readFileSync(path.join(HERE, 'listen.js'), 'utf8');
/** Writes down which keys and changes the page heard, and what stands in the fields. */
const HEAR = fs.readFileSync(path.join(HERE, 'hear.js'), 'utf8');
/** Tells the date of a page in the ways a page can read it, and what rang. */
const TELL_TIME = fs.readFileSync(path.join(HERE, 'time.js'), 'utf8');
/** Asks a server, and keeps the answers by their address. */
const ASK = fs.readFileSync(path.join(HERE, 'ask.js'), 'utf8');
const CONTROLS = 'button, input, a[href], [role], [aria-label], [aria-describedby]';
/** Long enough for some looks at a busy page. A check that cannot hold waits for all of it. */
const LOOK = 700;

const SELECTORS = [
  // By role, with the whole name, a part of it, a pattern and a state.
  ...['button', 'link', 'textbox', 'checkbox', 'radio', 'heading', 'img', 'dialog', 'tab', 'switch', 'menuitem', 'menu', 'option', 'listbox', 'combobox',
    'list', 'listitem', 'table', 'row', 'cell', 'columnheader', 'navigation', 'main', 'region', 'group', 'progressbar', 'paragraph', 'presentation', 'generic', 'document']
    .map((role) => `internal:role=${role}`),
  button('[name="Save"s]'), button('[name="Save"i]'), button('[name="save"i]'), button('[name="save"s]'), button('[name="SAVE ALL"s]'),
  button('[name="First part"s]'), button('[name="First part hidden part"s]'), button('[name="Close the window"s]'), button('[name="close"i]'),
  button('[name=/^sav/i]'), button('[name=/^sav/]'), button('[name="b"s]'), button('[name="In the shadow"s]'), button('[name="nothing has this"i]'),
  button('[name="covered"s]'), button('[disabled=true]'), button('[disabled=false][name="off"s]'), button('[include-hidden=true][name="Save"i]'),
  'internal:role=heading[level=2]', 'internal:role=heading[level=3]', 'internal:role=heading[name="A heading"s]', 'internal:role=checkbox[checked=true]',
  'internal:role=checkbox[checked=false]', 'internal:role=switch[checked=true]', 'internal:role=tab[selected=true]', 'internal:role=tab[selected=false]',
  'internal:role=dialog[name="Delete task"s]', 'internal:role=textbox[name="Your name"i]', 'internal:role=option[name="Large one"s]', 'internal:role=option[name="inner"s]',
  // By text. The smallest element that holds it counts, and a script or a hidden element is as good as any.
  'internal:text="inner"i', 'internal:text="inner"s', 'internal:text="Two words here"i', 'internal:text="Two words here"s', 'internal:text="two"s', 'internal:text="two"i',
  'internal:text="outer inner end"i', 'internal:text="hidden part"i', 'internal:text="insideScript"i', 'internal:text="hard space"s', 'internal:text="zerowidth"s',
  'internal:text="softhyphen"s', 'internal:text="small"s', 'internal:text="SMALL"s', 'internal:text=/^tw/', 'internal:text=/^TW/i', 'internal:text="In the shadow"s',
  'internal:text="Go"s', 'internal:text="say \\"hi\\" >> there\'s"s', 'text=inner', 'text="inner"', 'text=OUTER', 'text=/^twenty/', 'text=two', 'text="two"', 'text=Agree', 'text=First part',
  // By label, hint, title, picture and test id.
  'internal:label="Its label"i', 'internal:label="its"i', 'internal:label="Your name"s', 'internal:label="Close the window"i', 'internal:label="Size"s', 'internal:label="One"s',
  'internal:label="First part"i', 'internal:label="Agree"s', 'internal:attr=[placeholder="hint"i]', 'internal:attr=[placeholder="hint"s]', 'internal:attr=[placeholder="Only a hint"s]',
  'internal:attr=[title="a title"i]', 'internal:attr=[title="A title"s]', 'internal:attr=[alt="a picture"i]',
  // Parts of CSS that Playwright adds.
  'button:has-text("save")', 'button:has-text("SAVE")', 'section:has-text("scrolled out")', 'p:has-text("two words here")', 'li:text("two")', 'li:text-is("two")', 'li:text-is("Two")',
  'button:visible', '#seen :visible', '#names button:not(:visible)', 'ul:has(li)', 'ul:has(> li)', '#t-list li:nth-child(2)', 'li:nth-match(li, 2)', ':is(h2, h3)', '#in-shadow', 'section button:first-child',
  // One after the other, by place, and with something inside.
  '#t-list >> li', '#t-list >> li >> nth=0', '#t-list >> li >> nth=-1', '#t-list >> li >> nth=9', '#names >> internal:role=button[name="Save"i] >> nth=0', 'section >> li >> nth=1',
  'li >> internal:has-text="two"i', 'li >> internal:has-text="two"s', 'li >> internal:has-text=/^two$/', 'li >> internal:has-not-text="two"i', 'section >> internal:has="#t-list"',
  'section >> internal:has-not="button"', 'section >> internal:has="internal:role=dialog"', 'section >> internal:has="internal:text=\\"twenty two\\"s"', '#t-list >> internal:or="#t-nested"', 'li >> internal:and=".none"',
  'button >> internal:and="[title]"', '#t-list >> visible=true', '#s-off >> visible=true', 'section >> visible=true', '#t-inner >> xpath=..', '//ul/li', '#t-inner >> ..', '.many >> nth=1', '.a.b', '.many.a',
];

const words = (selector: string, to: string, text: Text, more: Partial<Ask> = {}): Ask => ({ selector: id(selector), to, text, ...more });
const pattern = (source: string, flags = ''): Text => ({ source, flags });

/** Each is asked as it stands and with `not`. */
function asks(ids: string[]): Ask[] {
  const all: Ask[] = [];
  // Every element, for each state it can have.
  for (const one of ids) for (const to of ['visible', 'hidden', 'attached', 'enabled', 'disabled', 'editable', 'empty', 'in-viewport']) all.push({ selector: id(one), to });
  // Nobody, and two at once. Both decide whether a check says no or cannot say anything.
  for (const selector of ['#nobody', '.many']) {
    for (const to of ['visible', 'hidden', 'attached', 'enabled', 'disabled', 'editable', 'empty', 'in-viewport', 'focused', 'checked']) all.push({ selector, to });
    all.push({ selector, to: 'text', text: '1' }, { selector, to: 'text', text: '' }, { selector, to: 'contains', text: '1' }, { selector, to: 'attribute', name: 'class', text: 'many a' });
    all.push({ selector, to: 'name', text: '' }, { selector, to: 'description', text: '' }, { selector, to: 'class', text: 'many a' }, { selector, to: 'css', name: 'display', text: 'block' });
    all.push({ selector, to: 'count', value: 0 }, { selector, to: 'count', value: 3 }, { selector, to: 'texts', texts: ['1', '2', '3'] }, { selector, to: 'texts', texts: [] });
  }
  for (const one of ['check', 'check-inside', 'c-mixed', 'c-radio', 'c-role', 'switch', 'plain', 'r-label', 'around', 'e-label-check', 'e-in-check', 'n-menu-check', 'n-switch', 'tree-item']) all.push({ selector: id(one), to: 'checked' });
  all.push(
    words('t-spaces', 'text', 'Two words here'), words('t-spaces', 'text', ' Two  words here '), words('t-spaces', 'text', 'two words here'), words('t-spaces', 'text', 'Two words'),
    words('t-spaces', 'contains', 'words here'), words('t-spaces', 'contains', 'Words'), words('t-spaces', 'text', pattern('^Two')), words('t-spaces', 'text', pattern('Two\\s+words')),
    words('t-spaces', 'text', pattern('^\\s+Two')), words('t-spaces', 'contains', pattern('here')), words('t-spaces', 'text', ''),
    words('t-nested', 'text', 'Outer inner end'), words('t-off', 'text', 'seen off'), words('t-off', 'text', 'seen'), words('t-upper', 'text', 'small'), words('t-upper', 'text', 'SMALL'),
    words('t-shy', 'text', 'softhyphen'), words('t-nbsp', 'text', 'hard space'), words('t-zero', 'text', 'zerowidth'), words('t-script', 'text', 'text'), words('t-script', 'text', 'var insideScript;text'),
    words('host', 'text', 'In the shadow'), words('host', 'contains', 'shadow'), words('blocks', 'text', 'OneTwo'), words('s-off', 'text', 'off'), words('s-empty', 'text', ''),
    words('v-area', 'text', 'lines'), words('v-text', 'text', ''), words('button-value', 'text', 'Go'),
    { selector: '#t-list li', to: 'texts', texts: ['one', 'two', 'twenty two'] }, { selector: '#t-list li', to: 'texts', texts: ['two', 'one', 'twenty two'] },
    { selector: '#t-list li', to: 'texts', texts: ['one', 'two'] }, { selector: '#t-list li', to: 'texts', texts: ['one', 'two', 'twenty'] },
    ...[['one', 'two', 'twenty two'], ['one', 'twenty'], ['wen'], ['two', 'one'], ['one', 'one'], ['one', 'two', 'two', 'two'], ['three'], []]
      .map((texts) => ({ selector: '#t-list li', to: 'contains-texts', texts })),
    { selector: '#t-list li', to: 'count', value: 3 }, { selector: '#t-list li', to: 'count', value: 2 },
    words('v-text', 'value', '  two  spaces '), words('v-text', 'value', 'two spaces'), words('v-text', 'value', pattern('two')), words('v-select', 'value', 'b'), words('v-area', 'value', 'lines'), words('around', 'value', 'typed'),
    words('v-empty', 'value', ''), words('plain', 'value', ''), words('e-label-text', 'value', 'in it'), words('plain-div', 'value', ''), words('v-number', 'value', ''),
    words('plain', 'attribute', 'plain', { name: 'id' }), words('plain', 'attribute', 'Plain', { name: 'id' }), words('plain', 'attribute', '', { name: 'title' }), words('d-title', 'attribute', 'A title', { name: 'title' }),
    words('d-title', 'attribute', 'A  title', { name: 'title' }), words('d-title', 'attribute', pattern('title$'), { name: 'title' }), words('e-off', 'attribute', '', { name: 'disabled' }),
    { selector: '#e-off', to: 'some-attribute', name: 'disabled' }, { selector: '#plain', to: 'some-attribute', name: 'disabled' }, { selector: '#nobody', to: 'some-attribute', name: 'disabled' },
    { selector: '.many >> nth=1', to: 'class', text: 'many b' }, { selector: '.many >> nth=1', to: 'class', text: 'many  b' }, { selector: '.many >> nth=1', to: 'class', text: pattern('\\bb\\b') }, words('plain', 'class', ''),
    words('t-upper', 'css', 'uppercase', { name: 'text-transform' }), words('t-upper', 'css', 'none', { name: 'text-transform' }), words('s-clear', 'css', '0', { name: 'opacity' }), words('box', 'css', pattern('^200'), { name: 'width' }),
    words('box', 'css', '200px', { name: '--nothing' }), words('box', 'css', '', { name: '--nothing' }),
    { selector: '#v-text', to: 'property', name: 'value', value: '  two  spaces ' }, { selector: '#c-radio', to: 'property', name: 'checked', value: true }, { selector: '#c-radio', to: 'property', name: 'checked', value: false },
    { selector: '#c-mixed', to: 'property', name: 'indeterminate', value: true }, { selector: '#plain', to: 'property', name: 'tabIndex', value: 0 }, { selector: '#plain', to: 'property', name: 'nothing', value: 'x' },
    // null, a fraction, a list and an object, right and wrong, and a name that goes on into the property.
    ...([['own.none', null], ['own.none', 0], ['own.none', false], ['own.none', ''], ['nothing', null], ['own.half', 1.5], ['own.half', 1], ['own.whole', 2], ['own.whole', 2.5], ['own.whole', '2'], ['own.whole', null], ['own.text', 'words'], ['own.text', 'word'],
      ['own.list', [1, 1.5, null, 'a']], ['own.list', [1, 1.5, null]], ['own.list', [1, 1.5, 0, 'a']], ['own.list', { 0: 1, 1: 1.5, 2: null, 3: 'a' }], ['own.list', []], ['own.list.length', 4], ['own.list.1', 1.5],
      ['own.deep', { down: [{ is: true }] }], ['own.deep', { down: [{ is: false }] }], ['own.deep', { down: [{ is: true }], more: 1 }], ['own.deep', {}], ['own.deep.down.0.is', true], ['own.empty', {}], ['own.empty', []], ['own.empty', null], ['own.day', {}],
      ['own.nothing', null], ['own.nothing.more', 1], ['own.text.length', 5], ['own.half.more', 1], ['id', 'v-own'], ['dataset', {}], ['id', null], ['parentElement.localName', 'section']] as [string, unknown][])
      .map(([name, value]): Ask => ({ selector: '#v-own', to: 'property', name, value })),
    { selector: '#half', to: 'in-viewport', value: 0.4 }, { selector: '#half', to: 'in-viewport', value: 0.9 },
    words('plain', 'name', 'Save'), words('plain', 'name', 'save'), words('plain', 'name', pattern('^sav', 'i')), words('plain', 'name', 'Sav'), words('d-children', 'description', 'Outer bold'), words('d-children', 'description', 'Outer'),
  );
  return all;
}

const FOCUS: Ask[] = [
  { selector: '#f-button', to: 'focused', focus: '#f-button' }, { selector: '#f-none', to: 'focused', focus: '#f-button' }, { selector: '#f-none', to: 'focused', focus: '#f-none' },
  { selector: '#f-in-shadow', to: 'focused', focus: '#f-in-shadow' }, { selector: '#f-host', to: 'focused', focus: '#f-in-shadow' }, { selector: '#nobody', to: 'focused', focus: '#f-button' },
];

const PRESSES: Press[] = [
  ...['plain', 'r-covered', 'r-through', 'r-no-events', 'r-moving', 'r-crawling', 'r-label', 'r-in-label', 'r-child', 'r-off', 'r-lines', 'r-wrapped', 'e-aria', 'e-aria-parent', 'e-legend', 'e-fieldset',
    's-off', 's-unseen', 's-clear', 's-flat', 's-in-flat', 's-contents', 'b-first', 'b-last', 'half', 'beside', 'far-one', 'far-two', 'in-shadow', 'nobody', 'around', 'link', 'e-label-off', 'e-in-off', 'e-in-role-off', 'e-label-check', 'e-in-check', 'e-inert', 'n-label-select', 'n-inner-svg', 'n-flex', 'r-lid-comes', 'r-lid-goes']
    .map((name): Press => ({ selector: id(name), does: 'click' })),
  ...['plain', 'r-covered', 'r-off', 'r-moving', 'b-last', 'r-lid-comes', 'r-lid-goes'].map((name): Press => ({ selector: id(name), does: 'hover' })),
  ...['plain', 'r-covered', 'r-off', 's-off', 'r-lid-comes'].map((name): Press => ({ selector: id(name), does: 'force' })),
  { selector: '.many', does: 'click' }, { selector: '#plain', does: 'right' }, { selector: '#plain', does: 'double' }, { selector: '#box', does: 'place', at: 5 }, { selector: '#far-one', does: 'place', at: 3 },
];

/** What is written, and what the page heard of it. */
const FILLS: Fill[] = [
  ...['i-text', 'i-number', 'i-date', 'i-range', 'i-color', 'i-area', 'i-rich', 'i-rich-part', 'i-label', 'i-in-label', 'i-short', 'i-check', 'i-pass', 'e-off-input', 'e-read', 's-hidden-input', 'e-role-text', 'plain', 'i-select', 'nobody', 'e-inert']
    .map((name): Fill => ({ selector: id(name), does: 'fill', text: '12345' })),
  { selector: '#i-text', does: 'fill', text: '' }, { selector: '#i-area', does: 'fill', text: 'two\nlines' }, { selector: '#i-area', does: 'fill', text: '' }, { selector: '#i-text', does: 'fill', text: 'a "b" \u00e9 \u4f60 \ud83d\ude00' },
  { selector: '#i-text', does: 'fill', text: 'old' }, { selector: '#i-number', does: 'fill', text: 'abc' }, { selector: '#i-number', does: 'fill', text: ' 7 ' }, { selector: '#i-date', does: 'fill', text: '2026-02-03' }, { selector: '#i-range', does: 'fill', text: '70' },
  { selector: '#i-color', does: 'fill', text: '#ff0000' }, { selector: '#i-rich', does: 'fill', text: '' }, { selector: '.many', does: 'fill', text: 'x' },
  ...['Enter', 'Escape', 'Tab', 'Shift+Tab', 'a', 'A', 'Shift+a', 'Shift+A', 'Control+a', 'Control+A', 'Control+Shift+p', 'Control+KeyB', 'Alt+ArrowLeft', 'Meta+k', 'ControlOrMeta+z', 'Backspace', 'Delete', 'Home', 'End', 'PageDown', 'ArrowDown', 'F2', 'F12', 'Space', ' ', '+', 'Control++',
    'Control+-', 'Control+=', '/', '?', 'Shift+/', '1', '!', 'Shift+1', 'Digit5', 'KeyC', 'Shift+KeyC', 'Shift+Digit5', 'Comma', 'Control+,', 'Control+Comma', 'Period', '[', '{', 'Backquote', 'Control+`', 'Shift+Backquote', "'", '"', 'Control', 'Shift', 'Alt', 'Meta', 'ControlLeft', 'ShiftRight', 'Numpad1', 'NumpadEnter',
    'NumpadAdd', 'Insert', 'ContextMenu', 'CapsLock', 'Control+Enter', 'Shift+Enter', 'Control+Alt+Shift+x', 'nothing', '\u00e9', 'Control+Tab', 'Shift+ArrowDown', 'Control+Home', 'Control+Backspace']
    .map((text): Fill => ({ selector: '#i-text', does: 'press', text })),
  ...['Enter', 'Shift+Enter', 'Control+End', 'x'].map((text): Fill => ({ selector: '#i-area', does: 'press', text })), { selector: '#i-in-form', does: 'press', text: 'Enter' }, { selector: '#i-focus', does: 'press', text: 'Enter' }, { selector: '#i-focus', does: 'press', text: ' ' },
  { selector: '#plain', does: 'press', text: 'Enter' }, { selector: '#plain', does: 'press', text: 'Space' }, { selector: '#e-off', does: 'press', text: 'a' }, { selector: '#f-none', does: 'press', text: 'a' }, { selector: '#s-off', does: 'press', text: 'a' }, { selector: '#i-rich-part', does: 'press', text: 'a' },
  { selector: '#nobody', does: 'press', text: 'a' }, { selector: '.many', does: 'press', text: 'a' }, { selector: '#i-text', does: 'type', text: 'aB 1!\u00e9\n' }, { selector: '#i-area', does: 'type', text: 'x\ny' }, { selector: '#i-short', does: 'type', text: 'abcd' }, { selector: '#i-text', does: 'type', text: '\u4f60{}~' },
  { selector: '#i-text', does: 'keys', text: '+Shift a b -Shift c' }, { selector: '#i-text', does: 'keys', text: '+Control a -Control x' }, { selector: '#i-text', does: 'keys', text: '+a +a -a' }, { selector: '#i-text', does: 'keys', text: '+Shift +ArrowLeft -ArrowLeft -Shift x' }, { selector: '#i-text', does: 'keys', text: '+Alt Shift+b -Alt' },
  ...['i-check', 'check', 'check-inside', 'c-radio', 'c-role', 'c-mixed', 'switch', 'plain', 'r-in-label', 'r-label', 'e-label-check', 'e-in-check', 'n-inner-check', 'nobody', 'e-off'].flatMap((name): Fill[] => [{ selector: id(name), does: 'check', text: '' }, { selector: id(name), does: 'uncheck', text: '' }]),
  ...['a', 'b', 'First', 'Second one', 'Second  one', 'c', 'Third', 'nothing', ''].map((text): Fill => ({ selector: '#i-select', does: 'select', text })), { selector: '#i-many', does: 'select', text: 'y' }, { selector: '#n-label-select', does: 'select', text: 'a' }, { selector: '#plain', does: 'select', text: 'a' },
];

/** What stands inside of a frame. Playwright's `frameLocator` writes it like this. */
const inside = (frame: string, rest: string) => `${frame} >> internal:control=enter-frame >> ${rest}`;
const FRAMES = ['#near', '#far', '.two >> nth=0', '.two >> nth=1', '#late', '#gone', 'iframe >> nth=1', '.two', '#title', '#nobody'];
const IN_FRAMES: Ask[] = FRAMES.flatMap((frame) => [
  { selector: inside(frame, '#who'), to: 'visible' }, { selector: inside(frame, '#who'), to: 'attached' }, { selector: inside(frame, '#hidden'), to: 'hidden' }, { selector: inside(frame, '#nobody'), to: 'hidden' },
  { selector: inside(frame, '#nobody'), to: 'count', value: 0 }, { selector: inside(frame, 'button'), to: 'count', value: 1 }, { selector: inside(frame, '#who'), to: 'text', text: frame.slice(1) },
  { selector: inside(frame, 'internal:role=button[name="Press"s]'), to: 'visible' }, { selector: inside(frame, 'internal:label="A field"s'), to: 'value', text: '' }, { selector: inside(frame, inside('#deeper', '#low')), to: 'text', text: 'Low' },
  { selector: inside(frame, '#field'), to: 'name', text: 'A field' }, { selector: inside(frame, '#press'), to: 'in-viewport' }, { selector: inside(frame, '#who'), to: 'css', name: 'display', text: 'block' },
  // A count takes the first of two frames without a word. Ours refuses them, as Playwright does for every other question.
]).filter((one) => one.to !== 'count' || !one.selector.startsWith('.two >> internal'));
/** What is done inside of a frame, and where its page writes down what it heard. */
type Touch = { selector: string; does: 'click' | 'right' | 'hover' | 'fill' | 'press'; told: string; ends?: unknown };
const TOUCHES: Touch[] = FRAMES.flatMap((frame): Touch[] => [
  ...(['click', 'right', 'hover'] as const).map((does): Touch => ({ selector: inside(frame, '#press'), does, told: inside(frame, '#who') })),
  { selector: inside(frame, '#field'), does: 'fill', told: inside(frame, '#who') }, { selector: inside(frame, '#field'), does: 'press', told: inside(frame, '#who') },
  { selector: inside(frame, inside('#deeper', '#low')), does: 'click', told: inside(frame, inside('#deeper', '#low')) },
]);
// A frame that is drawn smaller than it is. What lies in it lies closer to its corner too.
TOUCHES.push(
  { selector: inside('#small', '#field'), does: 'fill', told: inside('#small', '#field') },
  { selector: inside('#small', '#field'), does: 'fill', told: inside('#small', inside('#deeper', '#low')) },
);

/** Serves the page with the frames. `localhost` is another site than `127.0.0.1`. */
async function serveFrames(): Promise<{ address: string; close: () => void }> {
  const server = http.createServer((asked, answer) => {
    const name = asked.url?.startsWith('/frame.html') ? 'frame.html' : 'frames.html';
    const text = fs.readFileSync(path.join(HERE, name), 'utf8').replaceAll('FAR', `http://localhost:${(server.address() as AddressInfo).port}`);
    answer.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(text);
  });
  await new Promise<void>((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  return { address: `http://127.0.0.1:${(server.address() as AddressInfo).port}/`, close: () => { server.closeAllConnections(); server.close(); } };
}

/** What the page in a frame wrote down, whose window a function gets that is handed one element or all of them, and how far the element lies from
 * the corner of its frame. */
async function heard(page: Page, selector: string) {
  const told = page.locator(selector);
  const [text, moved, search] = await told.evaluate((element) => [element.textContent, element.dataset.moved ?? null, window.location.search]);
  const own = await told.boundingBox();
  const frame = await page.locator(selector.slice(0, selector.lastIndexOf(' >> internal:control=enter-frame'))).boundingBox();
  if (!own || !frame) throw new Error(`${selector} is drawn nowhere`);
  return [text, moved, search, await told.evaluateAll(() => window.location.search), Math.round(own.x - frame.x), Math.round(own.y - frame.y)];
}

function touch(page: Page, one: Touch) {
  const target = page.locator(one.selector);
  const options = { timeout: LOOK };
  const run = {
    click: () => target.click(options), right: () => target.click({ ...options, button: 'right' }), hover: () => target.hover(options),
    fill: () => target.fill('some words', options), press: () => target.press('a', options),
  };
  return holds(run[one.does]());
}

/** What is done to the clock of a page, one step after the other. `tell` writes down what the page then says of the time, and so does a step that is refused. */
const RING = fs.readFileSync(path.join(HERE, 'ring.js'), 'utf8');
const TIME = 1_790_000_000_000;
const PAUSED = ['install 0', 'pause_at 10000'];
const CLOCKS: string[][] = [
  [...PAUSED, 'tell'], [...PAUSED, 'ring', 'tell'], [...PAUSED, 'ring', 'run_for 0', 'tell'], [...PAUSED, 'ring', 'run_for 20', 'tell', 'run_for 380', 'tell', 'run_for 3000', 'tell'],
  [...PAUSED, 'ring', 'fast_forward 1000', 'tell', 'fast_forward 5000', 'tell', 'run_for 400', 'tell'], [...PAUSED, 'ring', 'pause_at 12000', 'tell'],
  // A step back is refused.
  [...PAUSED, 'ring', 'pause_at 5000', 'run_for -1', 'fast_forward -1', 'tell'], [...PAUSED, 'install 50000', 'ring', 'run_for 1000', 'tell'],
  // A page that is loaded later has the same date. How long it is there depends on the computer.
  [...PAUSED, 'load', 'date', 'run_for 1000', 'date'], [...PAUSED, 'run_for 500', 'fast_forward 700', 'load', 'date'], ['load', ...PAUSED, 'ring', 'run_for 1000', 'tell', 'load', 'date'],
  // Time goes on by itself, before it is paused and after. A minute is more than any computer needs for a step.
  ['install 0', 'goes on', 'pause_at 60000', 'stands still', 'resume', 'goes on', 'pause_at 120000', 'stands still', 'tell'], ['install 0', 'load', 'goes on', 'pause_at 60000', 'tell'], [...PAUSED, 'resume', 'load', 'goes on'],
  // Frames that the page draws are not those that a click waits for.
  [...PAUSED, 'click', 'tell'],
];

/** What a page asks for and who answers. An address is the path, and the server says its own path. */
const REQUESTS: string[][] = [
  ['ask /there', 'tell /there'], ['fulfill /a 200 text/plain some words', 'ask /a', 'tell /a', 'ask /b', 'tell /b'], ['fulfill /a 404 text/plain ', 'ask /a', 'tell /a'], ['fulfill /a 500 application/json {"a":"\u00e9"}', 'ask /a', 'tell /a'],
  ['abort /a', 'ask /a', 'tell /a', 'ask /b', 'tell /b'], ['hold /a', 'ask /a', 'ask /b', 'tell /b', 'waits /a', 'continue', 'tell /a'], ['hold /a', 'ask /a', 'refuse', 'tell /a'],
  // The one that was added last answers, and the one before it again when that is gone. Without any, the server does.
  ['fulfill /a 200 text/plain first', 'fulfill /a 200 text/plain second', 'ask /a', 'tell /a', 'unroute', 'ask /a', 'tell /a', 'unroute', 'ask /a', 'tell /a',
    'fulfill /a 200 text/plain third', 'fulfill /a 200 text/plain fourth', 'unroute_first', 'ask /a', 'tell /a'], ['hold /a', 'ask /a', 'held', 'unroute', 'tell /a'],
  // An answer that nobody waits for any more is no failure.
  ['hold /a', 'ask /a', 'held', 'load /there', 'continue', 'tell page'],
  // A page itself, what it loads, and an address the server sends on to.
  ['fulfill /page 200 text/html <title>ours</title><script src="/script"></script><img src="/picture">', 'fulfill /script 200 text/javascript window.ran = 7', 'heard', 'load /page', 'tell page', 'heard'],
  ['fulfill /there 200 text/plain ours', 'ask /moved', 'tell /moved', 'ask /there', 'tell /there'], ['heard', 'ask /a', 'tell /a', 'post /b', 'tell /b', 'ask data:,words', 'tell data:,words', 'heard'],
  // What the browser keeps is asked for again while somebody answers, and comes from the browser when nobody does any more. Only this row
  // asks for it, because the server counts.
  ['ask /kept', 'tell /kept', 'fulfill /kept 200 text/plain ours', 'ask /kept', 'tell /kept', 'unroute', 'ask /kept', 'tell /kept'],
];

async function write(page: Page, one: Fill) {
  const target = page.locator(one.selector);
  const options = { timeout: LOOK };
  const keys = async () => {
    await target.focus(options);
    for (const key of one.text.split(' ')) await (key.startsWith('+') ? page.keyboard.down(key.slice(1)) : key.startsWith('-') ? page.keyboard.up(key.slice(1)) : page.keyboard.press(key));
  };
  const run = {
    fill: () => target.fill(one.text, options), press: () => target.press(one.text, options), type: () => target.pressSequentially(one.text, options), check: () => target.check(options), uncheck: () => target.uncheck(options),
    select: () => target.selectOption(one.text, options), keys,
  };
  return holds(run[one.does]());
}

async function open(page: Page) {
  await page.setViewportSize({ width: 1000, height: 700 });
  await page.setContent(fs.readFileSync(path.join(HERE, 'page.html'), 'utf8'));
}

const holds = (check: Promise<unknown>) => check.then(() => true, () => false);

function ask(page: Page, one: Ask) {
  const target = expect(page.locator(one.selector));
  const side = one.not ? target.not : target;
  const text = typeof one.text === 'object' ? new RegExp(one.text.source, one.text.flags) : one.text ?? '';
  const options = { timeout: LOOK };
  const run: Record<string, () => Promise<void>> = {
    visible: () => side.toBeVisible(options), hidden: () => side.toBeHidden(options), attached: () => side.toBeAttached(options), enabled: () => side.toBeEnabled(options),
    disabled: () => side.toBeDisabled(options), editable: () => side.toBeEditable(options), empty: () => side.toBeEmpty(options), focused: () => side.toBeFocused(options), checked: () => side.toBeChecked(options),
    'in-viewport': () => side.toBeInViewport({ ...options, ratio: one.value as number | undefined }), text: () => side.toHaveText(text, options), contains: () => side.toContainText(text, options),
    texts: () => side.toHaveText(one.texts ?? [], options), 'contains-texts': () => side.toContainText(one.texts ?? [], options), count: () => side.toHaveCount(one.value as number, options), value: () => side.toHaveValue(text, options), class: () => side.toHaveClass(text, options),
    attribute: () => side.toHaveAttribute(one.name ?? '', text, options), 'some-attribute': () => side.toHaveAttribute(one.name ?? '', options), css: () => side.toHaveCSS(one.name ?? '', text, options),
    property: () => side.toHaveJSProperty(one.name ?? '', one.value, options), name: () => side.toHaveAccessibleName(text, options), description: () => side.toHaveAccessibleDescription(text, options),
  };
  return holds(run[one.to]());
}

/** The word that Playwright compared, which a check that cannot hold tells. */
async function said(check: Promise<void>): Promise<string | null> {
  const nobody = 'no element has this';
  try { await check; return nobody; } catch (error) { return ((error as { matcherResult?: { actual?: string } }).matcherResult?.actual) ?? null; }
}

async function press(locator: Locator, one: Press) {
  const options = { timeout: LOOK };
  const at = { x: one.at ?? 0, y: one.at ?? 0 };
  const run = {
    click: () => locator.click(options), hover: () => locator.hover(options), right: () => locator.click({ ...options, button: 'right' }), double: () => locator.dblclick(options),
    force: () => locator.click({ ...options, force: true }), place: () => locator.click({ ...options, position: at }),
  };
  return holds(run[one.does]());
}

async function timed(page: Page, steps: string[]) {
  const told: unknown[] = [];
  const now = () => page.evaluate(() => Date.now());
  for (const step of steps) {
    const [does, given] = step.split(' ');
    const time = Number(given);
    const run: Record<string, () => Promise<unknown>> = {
      install: () => page.clock.install({ time: TIME + time }), pause_at: () => page.clock.pauseAt(TIME + time), resume: () => page.clock.resume(), run_for: () => page.clock.runFor(time), fast_forward: () => page.clock.fastForward(time),
      load: () => page.goto('data:text/html,<title>there</title>'), ring: () => page.evaluate(RING), click: () => page.locator('#plain').click({ timeout: 5000 }),
      tell: async () => told.push(await page.evaluate(TELL_TIME)), date: async () => told.push(await page.evaluate(() => new Date().toISOString())),
    };
    if (step === 'goes on' || step === 'stands still') {
      const before = await now();
      await new Promise((resolve) => setTimeout(resolve, 300));
      told.push([step, (await now()) > before]);
    } else if (!(await holds(run[does]()))) told.push(`${step} is refused`);
  }
  return told;
}

/** Says its own path to whoever asks. */
function serve(): Promise<{ address: string; server: http.Server }> {
  let kept = 0;
  const server = http.createServer((asked, answer) => {
    if (asked.url === '/moved') return void answer.writeHead(302, { location: '/there' }).end();
    const time = asked.url === '/kept' ? ` for the time ${(kept += 1)}` : '';
    answer.writeHead(200, { 'content-type': 'text/html', 'cache-control': time ? 'max-age=600' : 'no-store' }).end(`server ${asked.method} ${asked.url}${time}`);
  });
  return new Promise((resolve) => server.listen(0, '127.0.0.1', () => resolve({ address: `http://127.0.0.1:${(server.address() as AddressInfo).port}`, server })));
}

async function asked(page: Page, address: string, steps: string[]) {
  const told: unknown[] = [];
  const held: Route[] = [];
  const heard: string[] = [];
  const routes: ((url: URL) => boolean)[] = [];
  await page.goto(`${address}/start`);
  await page.evaluate(ASK);
  page.on('request', (request) => heard.push(`${request.method()} ${request.url().replace(address, '')} ${request.resourceType()}`));
  const isHeld = () => expect.poll(() => held.length).toBeGreaterThan(0);
  for (const step of steps) {
    const [does, where, status, type, ...rest] = step.split(' ');
    const route = async (handler: (route: Route) => unknown) => {
      const isWanted = (url: URL) => url.pathname === where;
      routes.push(isWanted);
      await page.route(isWanted, async (one) => { await handler(one); });
    };
    const run: Record<string, () => Promise<unknown>> = {
      fulfill: () => route((one) => one.fulfill({ status: Number(status), contentType: type, body: rest.join(' ') })), abort: () => route((one) => one.abort()), hold: () => route((one) => held.push(one)),
      unroute: () => page.unroute(routes.pop()!), unroute_first: () => page.unroute(routes.shift()!), held: isHeld,
      continue: async () => { await isHeld(); await held.pop()?.continue(); }, refuse: async () => { await isHeld(); await held.pop()?.abort(); },
      load: () => page.goto(address + where), ask: () => page.evaluate((url) => { (window as unknown as { ask: (url: string) => void }).ask(url); }, where),
      post: () => page.evaluate((url) => { (window as unknown as { ask: (url: string, how: RequestInit) => void }).ask(url, { method: 'POST' }); }, where),
      waits: async () => { await isHeld(); told.push(await page.evaluate((url) => (window as unknown as { answers: Record<string, unknown> }).answers[url] ?? 'nothing yet', where)); },
      tell: async () => told.push(where === 'page'
        ? await page.evaluate(() => [document.title, (window as unknown as { ran?: number }).ran ?? null])
        : await (await page.waitForFunction((url) => (window as unknown as { answers: Record<string, unknown> }).answers[url], where)).jsonValue()),
      // The picture is asked for beside the script, in no order.
      heard: async () => told.push(heard.splice(0).sort()),
    };
    await run[does]();
  }
  return told;
}

const parts = 8;
for (let part = 0; part < parts; part += 1) {
  test(`answers ${part + 1}`, async ({ page, context }) => {
    await open(page);
    const mine = <T>(list: T[]) => list.map((one, place) => ({ one, place })).filter(({ place }) => place % parts === part);
    const ids = await page.evaluate(() => [...document.querySelectorAll('section [id]')].map((one) => one.id));
    const both = (list: Ask[]) => list.flatMap((one) => [one, { ...one, not: true }]);
    const found = await Promise.all(mine(SELECTORS).map(async ({ one, place }) => ({
      place, selector: one,
      // An element without an id is told by what it is and holds.
      found: await page.locator(one).evaluateAll((all) => all.map((element) => element.id || `${element.localName}:${(element.textContent ?? '').trim().slice(0, 30)}`)),
    })));
    const names = await Promise.all(mine(ids).map(async ({ one, place }) => ({
      place, id: one,
      name: await said(expect(page.locator(id(one))).toHaveAccessibleName('no element has this', { timeout: LOOK })),
      description: await said(expect(page.locator(id(one))).toHaveAccessibleDescription('no element has this', { timeout: LOOK })),
    })));
    const checks = await Promise.all(mine(both(asks(ids))).map(async ({ one, place }) => ({ place, ...one, holds: await ask(page, one) })));
    const focused = [];
    for (const { one, place } of mine(both(FOCUS))) {
      await page.locator(one.focus ?? '').evaluate((element: HTMLElement) => { (document.activeElement as HTMLElement | null)?.blur(); element.focus(); });
      focused.push({ place, ...one, holds: await ask(page, one) });
    }
    const presses = [];
    for (const { one, place } of mine(PRESSES)) {
      await open(page);
      await page.mouse.move(0, 0);
      await page.evaluate(() => scrollTo(0, 0));
      await page.evaluate(LISTEN);
      const done = await press(page.locator(one.selector), one);
      // Where one that never came off left the page depends on the moment it gave up.
      presses.push({ place, ...one, ends: done ? await page.evaluate(() => (window as unknown as { told: () => Record<string, unknown> }).told()) : null });
    }
    const fills = [];
    for (const { one, place } of mine(FILLS)) {
      await open(page);
      await page.evaluate(HEAR);
      const done = await write(page, one);
      fills.push({ place, ...one, ends: done ? await page.evaluate(() => (window as unknown as { written: () => unknown }).written()) : null });
    }
    const clocks = [];
    for (const { one, place } of mine(CLOCKS)) {
      const own = await (await context.browser()!.newContext()).newPage();
      await open(own);
      clocks.push({ place, steps: one, ends: await timed(own, one) });
      await own.context().close();
    }
    const requests = [];
    const { address, server } = await serve();
    for (const { one, place } of mine(REQUESTS)) {
      const own = await (await context.browser()!.newContext()).newPage();
      requests.push({ place, steps: one, ends: await asked(own, address, one) });
      await own.context().close();
    }
    server.close();
    // The controls of a whole screen, in the order they stand there.
    await page.setContent(fs.readFileSync(path.join(HERE, 'screen.html'), 'utf8'));
    const controls = page.locator(CONTROLS);
    const count = await controls.count();
    const screen = await Promise.all(mine(Array.from({ length: count }, (_, at) => at)).map(async ({ one, place }) => ({
      place, at: one,
      name: await said(expect(controls.nth(one)).toHaveAccessibleName('no element has this', { timeout: LOOK })),
      description: await said(expect(controls.nth(one)).toHaveAccessibleDescription('no element has this', { timeout: LOOK })),
    })));
    const frames = await serveFrames();
    // The first look also waits for the frame that comes late.
    const openFrames = async () => {
      await page.goto(frames.address);
      await expect(page.locator(inside('#late', '#who'))).toHaveText('late');
    };
    await openFrames();
    const inFrames = await Promise.all(mine(both(IN_FRAMES)).map(async ({ one, place }) => ({ place, ...one, holds: await ask(page, one) })));
    const touches = [];
    for (const { one, place } of mine(TOUCHES)) {
      await openFrames();
      const done = await touch(page, one);
      touches.push({ place, ...one, ends: done ? await heard(page, one.told) : null });
    }
    frames.close();
    fs.mkdirSync(test.info().project.outputDir, { recursive: true });
    fs.writeFileSync(path.join(test.info().project.outputDir, `part-${part}.json`), JSON.stringify({ found, names, checks, focused, presses, fills, clocks, requests, screen, inFrames, touches }));
  });
}
