// What a project keeps on disk about its panes, and the refusals of a call that ran out of time.
import { annotationCapturePath, annotationOwnerSegment, normalizeAnnotationDraft, parseAnnotationDraft, saveAnnotationCapture, saveAnnotationDraft } from '../../../../../../src/main/browser/annotation-drafts';
import { clearAllBrowserPaneReasons, getBrowserPaneReason, setBrowserPaneReason } from '../../../../../../src/main/browser/browser-pane-reason';
import { browserUrlStore } from '../../../../../../src/main/browser/browser-url-store';
import { commandTerminalBrowserStore, toCommandTerminalBrowserState } from '../../../../../../src/main/browser/command-terminal-browser-store';
import { GuestBusyError } from '../../../../../../src/main/browser/guest-drive-queue';

const PROJECT = '/repo';
type Step = [string, ...unknown[]];

/** Calls each step on the store and lists what it answered. */
const walk = (store: object) => (steps: Step[]): unknown[] => steps.map(([method, ...values]) => {
  const given = values.map((value) => (Array.isArray(value) ? new Set(value) : value));
  return (store as Record<string, (...values: unknown[]) => unknown>)[method](PROJECT, ...given) ?? null;
});

const urlFile = (text: string) => ({ '/repo/.kangentic/browser-urls.json': text });
const terminalFile = (text: string) => ({ '/repo/.kangentic/command-terminal-browser.json': text });

const point = { x: 1, y: 2.5 };
const drawing = { id: 'i0', kind: 'drawing', strokes: [[point, { x: 0, y: 0, pressure: 1 }], []] };
const element = {
  id: 'i1', kind: 'element',
  element: { selector: '#a', tagName: 'DIV', id: null, classes: ['x', 1], rect: { x: 0, y: 1, width: 2, height: 3 }, computedStyles: {}, outerHTML: '<div>', ancestors: [], extra: true },
};
const annotation = (changes: object = {}) => ({ id: 'a0', note: 'note "quoted" \u2028', url: 'http://localhost:5173/', items: [drawing, element], captureId: null, ...changes });
const draft = (annotations: unknown, changes: object = {}) => ({ version: 1, annotations, activeId: 'a0', ...changes });
const without = (from: object, member: string) => Object.fromEntries(Object.entries(from).filter(([key]) => key !== member));
const withElement = (changes: object) => annotation({ items: [{ ...element, element: { ...element.element, ...changes } }] });

export default {
  'browser-url-store': {
    call: walk(browserUrlStore),
    inputs: [
      [[['read'], ['get', 'task-1'], ['clear', 'task-1'], ['prune', ['task-1']]]],
      [[['set', 'task-1', 'https://one.example.com/é'], ['set', 'task-2', 'https://two.example.com'], ['get', 'task-1'], ['set', 'task-1', 'https://new.example.com'], ['read']]],
      [[['set', 'task-1', 'https://one.example.com'], ['clear', 'task-1'], ['read']]],
      [[['set', 'task-2', 'b'], ['set', 'task-1', 'a'], ['set', 'task-3', 'c'], ['prune', ['task-1', 'task-3']], ['read']]],
      [[['set', 'task-1', ''], ['read'], ['get', 'task-1']]],
    ] as [Step[]][],
    files: {},
  },
  'browser-url-store-file': {
    call: (text: string) => walk(browserUrlStore)([['read'], ['clear', 'gone'], ['set', 'task-9', 'nine'], ['read']]),
    inputs: ['{not valid json]', '[1,2,3]', 'null', '"text"', '{"task-1":42,"task-2":"https://valid.com","task-3":"","task-4":null}', '\u{FEFF}{"task-1":"a"}', ''].map((text) => [text] as [string]),
    files: urlFile,
  },
  'to-command-terminal-state': {
    call: toCommandTerminalBrowserState,
    inputs: [
      { open: true, ratio: 0.6 }, { ratio: 0.6, open: false, more: 1 }, { open: false }, null, 'open', { open: 'yes' }, { open: true, ratio: '0.5' },
      { open: true, ratio: 5 }, { open: true, ratio: 0 }, { open: true, ratio: 1 }, { open: true, ratio: -0.3 }, { open: true, ratio: null }, [], [true], {},
    ].map((value) => [value] as [unknown]),
  },
  'command-terminal-store': {
    call: (_text: string, steps: Step[]) => walk(commandTerminalBrowserStore)(steps),
    inputs: [
      ['', [['set', 'slot-1', { open: true, ratio: 0.4 }], ['set', 'slot-2', { open: false }], ['get', 'slot-1'], ['clear', 'slot-1'], ['get', 'slot-1'], ['get', 'slot-2']]],
      ['{ not json', [['get', 'slot-1'], ['clear', 'slot-1']]],
      ['[]', [['get', 'slot-1'], ['set', 'slot-1', { open: true }]]],
      ['{"slot-1":{"open":"yes"},"slot-2":{"open":true,"ratio":7,"more":1}}', [['get', 'slot-1'], ['get', 'slot-2'], ['clear', 'toString'], ['set', 'slot-3', { open: true, ratio: 0.5 }]]],
    ] as [string, Step[]][],
    files: terminalFile,
  },
  'annotation-owner-segment': {
    call: annotationOwnerSegment,
    inputs: ['task-1', 'command-terminal::proj::slot-2', '../escape', 'a/b', 'a\\b', '', 'a..b', 'a.b', 'é', 'x'.repeat(200), 'x'.repeat(201)].map((owner) => [owner] as [string]),
  },
  'annotation-capture-path': {
    platform: 'linux',
    call: (owner: string, id: string) => annotationCapturePath(PROJECT, owner, id),
    inputs: [['task-1', '0123456789abcdef'], ['task-1', '../x'], ['task-1', '0123456789ABCDEF'], ['a/b', '0123456789abcdef'], ['a/b', 'x']] as [string, string][],
  },
  'normalize-annotation-draft': {
    call: normalizeAnnotationDraft,
    inputs: [
      draft([annotation()]), draft([annotation()], { version: 2 }), draft([annotation()], { version: '1' }), draft([]), draft('x'), draft(null), null, [], 'draft',
      draft([{ id: 'x' }, annotation(), annotation({ id: 'a1', more: [1] })], { activeId: 'gone', more: true }),
      draft([annotation({ id: 'a1' })], { activeId: 'a1' }), draft([annotation()], { activeId: 7 }), draft([annotation()], { activeId: undefined }),
      ...['id', 'note', 'url', 'items', 'captureId'].map((member) => draft([without(annotation(), member)])),
      ...['0123456789abcdef', '0123456789abcde', '0123456789abcdeg', 5].map((captureId) => draft([annotation({ captureId })])),
      ...[[], [null], [{ kind: 'drawing', strokes: [] }], [{ id: 'i', kind: 'other' }], [{ id: 'i', kind: 'drawing' }], [{ id: 'i', kind: 'drawing', strokes: [[{ x: 1 }]] }], [{ id: 'i', kind: 'drawing', strokes: [{}] }], [{ id: 'i', kind: 'drawing', strokes: [[[1, 2]]] }], [{ id: 'i', kind: 'element' }]].map((items) => draft([annotation({ items })])),
      ...[{ selector: 1 }, { tagName: null }, { classes: {} }, { ancestors: null }, { computedStyles: [] }, { outerHTML: undefined }, { rect: null }, { rect: { x: 0, y: 0, width: 1 } }].map((changes) => draft([withElement(changes)])),
    ].map((value) => [value] as [unknown]),
  },
  'parse-annotation-draft': { call: parseAnnotationDraft, inputs: [['{not json'], [''], [JSON.stringify({ version: 2, annotations: [] })], [JSON.stringify(draft([annotation()]))]] },
  'save-annotation-draft': {
    call: (value: unknown) => saveAnnotationDraft(PROJECT, 'command-terminal::p::slot-1', value),
    inputs: [[draft([annotation({ more: 1.0, big: 1e21 })])], [draft([])]],
    files: {},
  },
  'refuse-annotation-capture': {
    call: (owner: string, value: string) => saveAnnotationCapture(PROJECT, owner, value),
    inputs: [['task-1', ''], ['task-1', Buffer.from('this is plainly not a png image').toString('base64')], ['task-1', 'iVBORw0KGg'], ['a/b', 'iVBORw0KGgo='], ['a/b', 'x']] as [string, string][],
    files: {},
  },
  'pane-reason': {
    call: (reason: string) => {
      clearAllBrowserPaneReasons();
      setBrowserPaneReason('task-1', { purpose: 'for-user', reason, sessionId: null });
      return getBrowserPaneReason('task-1')?.reason;
    },
    inputs: ['  measuring\n canvas   heights ', 'plain', '', ' \u{A0}\u{FEFF}\t', 'a\u{2003}b\u{200B}c'].map((reason) => [reason] as [string]),
  },
  'guest-busy': {
    call: (waited: number, bodyStarted: boolean) => new GuestBusyError(waited, bodyStarted).message,
    inputs: [[30_001, false], [30_001, true], [1500, false], [1499, true]] as [number, boolean][],
  },
};
