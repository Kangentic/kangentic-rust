import type { ReplyRule, Scenario, Step } from './scenario';

const attach: Step = { call: 'attachDebugger' };
const later: Step = { advance: 400 };

const page: ReplyRule = { on: 'DOM.getDocument', value: { root: { nodeId: 1, backendNodeId: 1 } } };
const css = (nodeId: number, times?: number): ReplyRule => ({ on: 'DOM.querySelector', value: { nodeId }, times });
const evaluated = (value: object, times?: number): ReplyRule => ({ on: 'Runtime.evaluate', value: value as ReplyRule['value'], times });
const node: ReplyRule = evaluated({ result: { type: 'object', subtype: 'node', objectId: 'o1' } });
const several: ReplyRule = evaluated({ result: { type: 'object', objectId: 'o1' } });
const threw = evaluated({ result: { type: 'object', subtype: 'error', objectId: 'o1' }, exceptionDetails: { text: 'Uncaught' } });
const numbered: ReplyRule = { on: 'DOM.requestNode', value: { nodeId: 7 } };
const described = (value?: object): ReplyRule => ({ on: 'Runtime.callFunctionOn', value: { result: { value: value as ReplyRule['value'] } } });
const square = (left: number, top: number, side: number): number[] => [left, top, left + side, top, left + side, top + side, left, top + side];
const laidOut = (left: number, top: number, times?: number): ReplyRule => ({
  on: 'DOM.getBoxModel',
  value: { model: { content: square(left, top, 20), padding: square(left - 1, top - 1, 22), border: square(left - 2, top - 2.5, 25), margin: square(left - 3, top - 3, 26), width: 22, height: 22.5 } },
  times,
});
const metrics = (value: ReplyRule['value']): ReplyRule => ({ on: 'Page.getLayoutMetrics', value });
const candidate = (selector: string): object => ({ index: 0, tag: 'button', text: 'Save', id: null, inDialog: false, topmost: true, box: { x: 1, y: 2, width: 3, height: 4 }, selector });

/** One call on an attached page. */
const one = (replies: ReplyRule[], call: string, ...args: unknown[]): Scenario => ({
  replies: [page, ...replies],
  steps: [attach, { call, args: args as never[] }, later],
});
const observed = (replies: ReplyRule[], call: string, ...args: unknown[]): Scenario => ({
  replies: [page, ...replies],
  steps: [attach, { call, args: args as never[], tier: 'observe' }, later],
});
const refused = (on: string, message = 'no'): ReplyRule => ({ on, refuse: message });

const strict = { strict: true };
const loose = { strict: false };
const queryFields = { includeHtml: true, includeAttributes: false, limit: 100, htmlMaxChars: 1024 };

/** What the page's own code builds, with every field it can have. */
const queryResult = {
  selector: 'li',
  kind: 'css',
  total: 3,
  returned: 2,
  truncated: true,
  elements: [
    { index: 0, tag: 'li', box: { x: 1.5, y: 2, width: 3, height: 4, top: 2, right: 4.5, bottom: 6, left: 1.5 }, attributes: { id: 'a', class: '' }, outerHTML: '<li id="a"', outerHTMLTruncated: true },
    { index: 1, tag: 'li', box: { x: 0, y: 0, width: 0, height: 0, top: 0, right: 0, bottom: 0, left: 0 } },
  ],
};

export const elements: Scenario[] = [
  one([css(5)], 'resolveSelectorPublic', '  .save  '),
  one([css(0)], 'resolveSelectorPublic', '.save'),
  { replies: [refused('DOM.getDocument', 'gone')], steps: [attach, { call: 'resolveSelectorPublic', args: ['.save'] }] },
  one([refused('DOM.querySelector', 'DOM Error while querying')], 'resolveSelectorPublic', '..save'),
  one([node, numbered], 'resolveSelectorPublic', 'text="Save"'),
  one([node, numbered], 'resolveSelectorPublic', '[role=dialog] :has-text("Save")'),
  one([node, { on: 'DOM.requestNode', value: { nodeId: 0 } }], 'resolveSelectorPublic', 'aria=Save'),
  one([threw, numbered], 'resolveSelectorPublic', 'text=Save'),
  one([evaluated({ result: { type: 'object', subtype: 'null', objectId: 'o1' } }), numbered], 'resolveSelectorPublic', 'text=Save'),
  one([evaluated({ result: { type: 'object', subtype: 'null', value: null } }), numbered], 'resolveSelectorPublic', 'text=Save'),
  one([evaluated({ result: { type: 'object', subtype: 'node', objectId: '' } }), numbered], 'resolveSelectorPublic', 'text=Save'),
  one([refused('Runtime.evaluate', 'gone')], 'resolveSelectorPublic', 'text=Save'),
  // The page's object is let go of whatever happens, and the answer waits for that.
  one([node, refused('DOM.requestNode', 'No node')], 'resolveSelectorPublic', 'text=Save'),
  one([node, numbered, { on: 'Runtime.releaseObject', refuse: 'no', afterMs: 30 }], 'resolveSelectorPublic', 'text=Save'),

  // A lookup the page refuses is an error, not an element that is not there.
  ...['getOuterHtml', 'getBoundingBox', 'getComputedStyle'].map((call): Scenario => ({
    replies: [refused('DOM.getDocument', 'gone')],
    steps: [attach, { call, args: ['b'] }, later],
  })),
  one([css(5), { on: 'DOM.getOuterHTML', value: { outerHTML: '<b>x</b>' } }], 'getOuterHtml', 'b'),
  one([css(5), { on: 'DOM.getOuterHTML', value: { outerHTML: '' } }], 'getOuterHtml', 'b'),
  one([css(5)], 'getOuterHtml', 'b'),
  one([css(0)], 'getOuterHtml', 'b'),
  one([css(5), refused('DOM.getOuterHTML', 'No node')], 'getOuterHtml', 'b'),
  one([css(5), { on: 'DOM.getOuterHTML', value: { outerHTML: '<b>x</b>' } }], 'readTwice', 'b'),
  one([css(5), laidOut(10, 20)], 'getBoundingBox', 'b'),
  one([css(5), { on: 'DOM.getBoxModel', value: { model: { content: [], padding: [], border: [], margin: [], width: 0, height: 0, shapeOutside: { bounds: [1.5], shape: [] } } } }], 'getBoundingBox', 'b'),
  one([css(0), laidOut(10, 20)], 'getBoundingBox', 'b'),
  one([css(5), refused('DOM.getBoxModel', 'Could not compute box model.')], 'getBoundingBox', 'b'),
  one([css(5)], 'getBoundingBox', 'b'),
  one([css(5), { on: 'DOM.getBoxModel', value: [] }], 'getBoundingBox', 'b'),
  one([css(5), { on: 'CSS.getComputedStyleForNode', value: { computedStyle: [{ name: 'color', value: 'red' }, { name: 'width', value: 'auto' }, { name: 'color', value: 'blue' }] } }], 'getComputedStyle', 'b'),
  one([css(5), refused('CSS.getComputedStyleForNode')], 'getComputedStyle', 'b'),
  one([css(5)], 'getComputedStyle', 'b'),
  one([css(0)], 'getComputedStyle', 'b'),
  one([{ on: 'Accessibility.getFullAXTree', value: { nodes: [{ nodeId: '1' }] } }], 'getAccessibilityTree'),
  one([refused('Accessibility.getFullAXTree')], 'getAccessibilityTree'),

  one([metrics({ cssLayoutViewport: { clientWidth: 740, clientHeight: 749.5 }, layoutViewport: { clientWidth: 1, clientHeight: 1 }, cssContentSize: { width: 740, height: 3000 } }), evaluated({ result: { value: 1.25 } })], 'getLayoutMetrics'),
  one([metrics({ layoutViewport: { clientWidth: 740, clientHeight: 749 }, contentSize: { width: 800, height: 900 } }), evaluated({ result: { value: '2' } })], 'getLayoutMetrics'),
  one([metrics({ cssLayoutViewport: { clientWidth: 740, clientHeight: 749 } }), evaluated({ result: {} })], 'getLayoutMetrics'),
  one([metrics({ cssContentSize: { width: 1, height: 1 } })], 'getLayoutMetrics'),
  one([refused('Page.getLayoutMetrics')], 'getLayoutMetrics'),
  one([metrics({ cssLayoutViewport: { clientWidth: 740, clientHeight: 749 } }), refused('Runtime.evaluate')], 'getLayoutMetrics'),

  one([evaluated({ result: { value: queryResult } })], 'queryAllElements', 'li', queryFields),
  one([evaluated({ result: { type: 'object' }, exceptionDetails: { text: 'Uncaught', exception: { description: "SyntaxError: '..' is not a valid selector." } } })], 'queryAllElements', '..', queryFields),
  one([evaluated({ result: {} })], 'runtimeEvaluate', 'void 0'),
  one([], 'runtimeEvaluate', '1'),
  one([evaluated({ result: { value: false } })], 'runtimeEvaluate', 'false', { awaitPromise: false }),
  one([evaluated({ result: { value: 0 } })], 'runtimeEvaluate', '0', { awaitPromise: false, returnByValue: false }),
  one([evaluated({ result: {}, exceptionDetails: { text: 'Uncaught' } })], 'runtimeEvaluate', 'throw 1'),
  one([evaluated({ result: {}, exceptionDetails: { exception: {} } })], 'runtimeEvaluate', 'throw 1'),
  one([refused('Runtime.evaluate', 'Inspected target navigated or closed')], 'runtimeEvaluate', '1'),
  { steps: [{ call: 'runtimeEvaluate', args: ['1'] }] },
  one([evaluated({ result: { value: 'done' } })], 'boundedEvaluate', 'later()'),
  { replies: [{ on: 'Runtime.evaluate', never: true }], steps: [attach, { call: 'boundedEvaluate', args: ['new Promise(() => {})'] }, { advance: 20001 }] },
  { replies: [{ on: 'Runtime.evaluate', value: { result: { value: 1 } }, afterMs: 19999 }], steps: [attach, { call: 'boundedEvaluate', args: ['slow()'] }, { advance: 20001 }] },
];

const clickable = [css(5), laidOut(10, 20)];

export const mouse: Scenario[] = [
  one(clickable, 'clickAtCenterOfSelector', '.save'),
  one(clickable, 'clickAtCenterOfSelector', '.save', loose, 'right'),
  one(clickable, 'clickAtCenterOfSelector', '.save', loose, 'middle'),
  one([css(0)], 'clickAtCenterOfSelector', '.save'),
  one([css(5), refused('DOM.getBoxModel')], 'clickAtCenterOfSelector', '.save'),
  one([css(5), { on: 'DOM.getBoxModel', value: { model: { content: [1, 2], width: 1, height: 1 } } }], 'clickAtCenterOfSelector', '.save'),
  one([...clickable, refused('DOM.scrollIntoViewIfNeeded')], 'clickAtCenterOfSelector', '.save'),
  // A window that draws nothing answers a move late or not at all, and refuses one while it closes.
  one([...clickable, { on: 'Input.dispatchMouseEvent', afterMs: 16, times: 1 }], 'clickAtCenterOfSelector', '.save'),
  one([...clickable, { on: 'Input.dispatchMouseEvent', never: true, times: 1 }], 'clickAtCenterOfSelector', '.save'),
  one([...clickable, { on: 'Input.dispatchMouseEvent', refuse: 'gone', afterMs: 150, times: 1 }], 'clickAtCenterOfSelector', '.save'),
  one([...clickable, { on: 'Input.dispatchMouseEvent', refuse: 'gone', times: 1 }], 'clickAtCenterOfSelector', '.save'),
  one([...clickable, { on: 'Input.dispatchMouseEvent', times: 1 }, refused('Input.dispatchMouseEvent', 'closed')], 'clickAtCenterOfSelector', '.save'),
  one([], 'pressAndRelease', { x: 10.5, y: 20 }),
  one([], 'pressAndRelease', { x: 10.5, y: 20 }, 'right'),
  one(clickable, 'hoverSelector', '.save'),
  one([css(0)], 'hoverSelector', '.save'),

  // Exactly one element a user could act on, or none is touched.
  one([node, numbered, laidOut(10, 20)], 'clickAtCenterOfSelector', '.save', strict),
  one([node, { on: 'DOM.requestNode', value: { nodeId: 0 } }], 'clickAtCenterOfSelector', '.save', strict),
  one([node, refused('DOM.requestNode', 'No node')], 'clickAtCenterOfSelector', '.save', strict),
  one([several, described({ total: 3, candidates: [candidate('#one'), candidate('#two'), null] })], 'clickAtCenterOfSelector', 'text*="Save"', strict),
  one([several, described({ total: 2, candidates: 'patched' })], 'hoverSelector', 'aria=Save', strict),
  one([several, described({ total: 2.5 })], 'hoverSelector', '.save', strict),
  one([several, described({ total: 1, candidates: [] }), ...clickable], 'hoverSelector', '.save', strict),
  one([several, described({ total: '2', candidates: [] }), css(0)], 'hoverSelector', '.save', strict),
  one([several, described(), css(0)], 'hoverSelector', '.save', strict),
  one([several, refused('Runtime.callFunctionOn', 'gone')], 'hoverSelector', '.save', strict),
  one([threw, ...clickable], 'hoverSelector', '..save', strict),
  one([evaluated({ result: {}, exceptionDetails: { text: 'Uncaught' } }), ...clickable], 'hoverSelector', '..save', strict),
  one([evaluated({ result: { type: 'object', subtype: 'null', value: null } })], 'hoverSelector', '.save', strict),
  one([refused('Runtime.evaluate', 'gone')], 'hoverSelector', '.save', strict),
  // The page's object is let go of here too, and a refusal of that changes nothing.
  { replies: [node, refused('DOM.getDocument', 'gone'), numbered], steps: [attach, { call: 'clickAtCenterOfSelector', args: ['.save', strict] }, later] },
  one([node, numbered, laidOut(10, 20), { on: 'Runtime.releaseObject', refuse: 'no', afterMs: 30 }], 'clickAtCenterOfSelector', '.save', strict),

  one([metrics({ cssLayoutViewport: { clientWidth: 741, clientHeight: 749 } }), evaluated({ result: { value: 1 } })], 'scrollBy', { deltaY: 600 }),
  one([metrics({ cssLayoutViewport: { clientWidth: 740, clientHeight: 749 } }), evaluated({ result: { value: 1 } })], 'scrollBy', { selector: '', deltaX: -40 }),
  one([refused('Page.getLayoutMetrics')], 'scrollBy', {}),
  one([], 'dispatchMouseEvent', { type: 'mouseWheel', x: 412.25, y: 300, deltaY: -120 }),
  one([], 'dispatchMouseEvent', { type: 'mouseWheel', x: 0, y: 7, deltaX: 3.5 }),
  one([refused('Input.dispatchMouseEvent')], 'dispatchMouseEvent', { type: 'mouseWheel', x: 1, y: 2, deltaY: 1 }),
  one(clickable, 'scrollBy', { selector: '.panel', deltaX: 1.5, deltaY: -10 }),
  one([css(0)], 'scrollBy', { selector: '.panel', deltaY: 10 }),
  one([several, described({ total: 2, candidates: [candidate('#one')] })], 'scrollBy', { selector: '.panel', deltaY: 10, strict: true }),

  one([css(5), { on: 'DOM.resolveNode', value: { object: { objectId: 'o2' } } }, described({ ok: true, value: 'nl' })], 'selectOptionOnSelector', 'select', { value: 'nl' }),
  one([css(5), { on: 'DOM.resolveNode', value: { object: { objectId: 'o2' } } }, described({ ok: true })], 'selectOptionOnSelector', 'select', { label: 'Größe "L"', index: 0 }),
  one([css(5), { on: 'DOM.resolveNode', value: { object: { objectId: 'o2' } } }, described({ ok: false, reason: 'not-a-select' })], 'selectOptionOnSelector', 'div', { index: 2 }),
  one([css(5), { on: 'DOM.resolveNode', value: { object: { objectId: 'o2' } } }, described({ ok: false, reason: 'no-match' })], 'selectOptionOnSelector', 'select', {}),
  one([css(5), { on: 'DOM.resolveNode', value: { object: { objectId: 'o2' } } }, described()], 'selectOptionOnSelector', 'select', { value: 'x' }),
  one([css(5), { on: 'DOM.resolveNode', value: { object: { objectId: 'o2' } } }, refused('Runtime.callFunctionOn')], 'selectOptionOnSelector', 'select', { value: 'x' }),
  one([css(5), { on: 'DOM.resolveNode', value: { object: {} } }], 'selectOptionOnSelector', 'select', { value: 'x' }),
  one([css(5), { on: 'DOM.resolveNode', value: { object: { objectId: '' } } }], 'selectOptionOnSelector', 'select', { value: 'x' }),
  one([css(5), refused('DOM.resolveNode')], 'selectOptionOnSelector', 'select', { value: 'x' }),
  one([css(0)], 'selectOptionOnSelector', 'select', { value: 'x' }),
  one([several, described({ total: 2, candidates: [candidate('#one')] })], 'selectOptionOnSelector', 'select', { value: 'x' }, strict),

  one([css(5, 1), css(6, 1), css(7, 1), laidOut(10, 20, 1), laidOut(100, 50, 1)], 'dragFromTo', '.card', '.column'),
  one([css(5), laidOut(10, 20, 1), laidOut(100, 50, 1)], 'dragFromTo', '.card', '.column', { steps: 1 }),
  one([css(5), laidOut(10, 20, 1), laidOut(100, 50, 1)], 'dragFromTo', '.card', '.column', { steps: 3 }),
  one([css(0)], 'dragFromTo', '.card', '.column'),
  one([css(5, 1), css(0)], 'dragFromTo', '.card', '.column'),
  one([css(5, 2), css(0), laidOut(10, 20)], 'dragFromTo', '.card', '.column'),
  one([css(5), refused('DOM.getBoxModel')], 'dragFromTo', '.card', '.column'),
  // In a hidden window each step waits its 100 ms and no longer.
  one([css(5), laidOut(10, 20, 1), laidOut(100, 50, 1), { on: 'Input.dispatchMouseEvent', times: 1 }, { on: 'Input.dispatchMouseEvent', never: true, times: 2 }], 'dragFromTo', '.card', '.column', { steps: 2 }),
  one([node, numbered, laidOut(10, 20)], 'dragFromTo', '.card', 'text=Done', { steps: 2, strict: true }),

  one(clickable, 'dropFilesOnSelector', '.drop', ['C:\\Users\\dev\\a file.png', '/tmp/é.txt']),
  one([css(0)], 'dropFilesOnSelector', '.drop', ['a']),
  one([several, described({ total: 2, candidates: [candidate('#one')] })], 'dropFilesOnSelector', '.drop', ['a'], strict),
  one([...clickable, { on: 'Input.dispatchDragEvent', times: 1 }, refused('Input.dispatchDragEvent', 'gone')], 'dropFilesOnSelector', '.drop', ['a']),

  // An observe tool never touches the page, however it gets here.
  observed(clickable, 'clickAtCenterOfSelector', '.save'),
  observed(clickable, 'hoverSelector', '.save'),
  observed([], 'pressAndRelease', { x: 1, y: 2 }),
  observed([], 'dispatchMouseEvent', { type: 'mouseWheel', x: 1, y: 2, deltaY: 1 }),
  observed([metrics({ cssLayoutViewport: { clientWidth: 740, clientHeight: 749 } }), evaluated({ result: { value: 1 } })], 'scrollBy', { deltaY: 1 }),
  observed(clickable, 'selectOptionOnSelector', 'select', { value: 'x' }),
  observed(clickable, 'dragFromTo', '.card', '.column'),
  observed(clickable, 'dropFilesOnSelector', '.drop', ['a']),
  observed([{ on: 'DOM.querySelector', value: { nodeId: 5 }, afterMs: 20 }, laidOut(10, 20)], 'clickAtCenterOfSelector', '.save'),
];

const chords = [
  'a', 'A', '5', 'é', ' ', 'Enter', 'Space', 'PageDown', 'Shift+Enter', 'Ctrl+Enter', 'Ctrl+Shift+Enter', 'Alt+Tab',
  'Ctrl+V', 'Ctrl+v', 'Ctrl+Shift+v', 'Shift+a', 'Shift+A', 'Shift+1', 'Shift+(', 'Ctrl+(', 'Ctrl+.', 'Meta+é', 'Shift+ı', 'Alt+5', 'Ctrl+ ',
  'Hyper+a', '',
];

export const keyboard: Scenario[] = [
  one([], 'typeText', 'aZ 5.-(é😀中\r\nb\n\rc\t'),
  one([], 'typeText', ''),
  { replies: [], steps: [attach, ...chords.map((chord): Step => ({ call: 'dispatchKeypress', args: [chord] })), { call: 'pressBackspace' }] },
  // The user clicks into their terminal halfway, so the rest of the text stops.
  {
    replies: [{ on: 'Input.dispatchKeyEvent', afterMs: 10 }],
    steps: [
      attach, { call: 'typeText', args: ['abcd'] }, { advance: 25 }, { hostHasKeyboard: true }, { advance: 50 },
      { call: 'dispatchKeypress', args: ['Escape'] }, { call: 'pressBackspace' }, { hostHasKeyboard: false }, { call: 'dispatchKeypress', args: ['Escape'] }, { advance: 50 },
    ],
  },
  one([refused('Input.dispatchKeyEvent', 'gone')], 'typeText', 'ab'),
  observed([], 'typeText', 'ab'),
  observed([], 'dispatchKeypress', 'Enter'),
  // With no key to send there is nothing to refuse.
  observed([], 'typeText', ''),
  observed([], 'dispatchKeypress', 'Hyper+a'),
  // Refused as an observe tool's first, whoever has the keyboard.
  { steps: [attach, { hostHasKeyboard: true }, { call: 'typeText', args: ['a'], tier: 'observe' }, { call: 'typeText', args: ['a'], tier: 'interact' }] },
];
