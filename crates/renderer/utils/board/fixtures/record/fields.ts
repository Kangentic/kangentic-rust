/** The originals that read and write the page's fields. */
import type { CrashNotice } from '../../../../../../src/shared/types';
import { formatClockTime } from '../../../../../../src/renderer/lib/datetime';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { applyAgentPaneOpen } from '../../../../../../src/renderer/utils/agent-pane-open';
import { crashNoticeToast, showWaitingCrashNotice } from '../../../../../../src/renderer/utils/crash-notice';
import * as anchor from '../../../../../../src/renderer/utils/dictation-anchor';
import * as diff from '../../../../../../src/renderer/utils/diff-clipboard';
import { escapeOwnedElsewhere } from '../../../../../../src/renderer/utils/escape-ownership';
import * as guest from '../../../../../../src/renderer/utils/guest-text-target';
import { registerTerminalAnchor } from '../../../../../../src/renderer/utils/terminal-anchor-registry';
import * as text from '../../../../../../src/renderer/utils/text-target';
import { onPage, type FakeNode, type FakePage } from './fake-page';
import { each, pairs, seeded } from './helpers';
import { withMain } from './page';

const next = seeded(41);
const idOf = (element: unknown) => (element as { node?: FakeNode } | null)?.node?.id ?? null;

// ---- Which elements take text ----

const DENY = `[${text.TEXT_TARGET_DENY_ATTRIBUTE}]`;
const FORM_FIELDS = 'textarea, input:not([type=checkbox]):not([type=radio]):not([type=button]):not([type=submit]):not([type=reset]):not([type=hidden]):not([type=file])';
const form = (id: string, fields: number): FakeNode[] => [
  { id, tag: 'FORM', matches: ['form'] },
  ...Array.from({ length: fields }, (_, index): FakeNode => ({ id: `${id}-${index}`, tag: 'INPUT', parent: id, matches: [FORM_FIELDS] })),
];
const targets: FakeNode[] = [
  ...['', 'text', 'search', 'url', 'email', 'tel', 'textarea', 'password', 'PassWord', 'TEXT', 'number', 'date', 'checkbox'].map((type): FakeNode => ({ id: `input-${type}`, tag: 'INPUT', type })),
  { id: 'textarea', tag: 'TEXTAREA', type: 'textarea' }, { id: 'lower', tag: 'textarea' }, { id: 'lower-password', tag: 'input', type: 'password' }, { id: 'button', tag: 'BUTTON', type: 'text' }, { id: 'div', tag: 'DIV' },
  { id: 'disabled', tag: 'INPUT', disabled: true }, { id: 'read-only', tag: 'TEXTAREA', readOnly: true }, { id: 'xterm', tag: 'TEXTAREA', classes: ['a', 'xterm-helper-textarea'] },
  { id: 'denied', tag: 'DIV', matches: [DENY] }, { id: 'denied-input', tag: 'INPUT', parent: 'denied' }, { id: 'denied-editor', tag: 'DIV', editable: true, parent: 'denied' }, { id: 'denied-itself', tag: 'INPUT', matches: [DENY] },
  { id: 'editor', tag: 'DIV', editable: true }, { id: 'editor-input', tag: 'INPUT', type: 'number', editable: true }, { id: 'icon', tag: 'svg', svg: true },
  ...form('form-one', 1), ...form('form-two', 2), { id: 'form-none', tag: 'FORM', matches: ['form'] }, { id: 'form-none-input', tag: 'INPUT', parent: 'form-none' },
];
const targetPage: FakePage = { nodes: targets };

// ---- Writing ----

const field = (value: string, selection: [number, number] | null, more: Partial<FakeNode> = {}): FakePage => ({ nodes: [{ id: 'field', tag: 'INPUT', value, selection, ...more }] });
const fields: FakePage[] = [field('hello', [2, 2]), field('hello', [1, 4]), field('hello', [0, 0]), field('hello', null), field('', [0, 0]), field('é🚀x', [3, 3]), field('🚀🚀', [2, 4]), field('gone', [1, 1], { connected: false }), field('area', [4, 4], { tag: 'TEXTAREA' })];
const bytes = ['', 'a', ' ', '~', '\x7f', '\b', '\r', '\t', '\x1b', '\x1b[A', 'ab', 'é', '🚀', '\u00a0', '\ud7ff', '\x1f', '\x80'];
const editors: FakePage[] = [{}, { noSelection: true }, { refusesText: true }].map((page) => ({ ...page, nodes: [{ id: 'editor', tag: 'DIV', editable: true }, { id: 'gone', tag: 'DIV', editable: true, connected: false }] }));

// ---- Guests ----

const box = { left: 1, top: 2.5, width: 30, height: 4 };
const guestPage = (answer: unknown): FakePage => ({ nodes: [{ id: 'guest', tag: 'WEBVIEW', answer }] });
const answers = [
  { eligible: true, reason: 'ok', richText: false, value: 'typed', selectionStart: 1, selectionEnd: 5, rect: box }, { eligible: true, reason: 'ok', richText: true, value: '', selectionStart: 0, selectionEnd: 0, rect: box },
  { eligible: false, reason: 'none' }, { eligible: false, reason: 'password', rect: box }, { eligible: false, reason: 'not-text', rect: box }, undefined, null,
];

// ---- Anchors ----

const BOUNDS = `[${anchor.ANCHOR_BOUNDS_ATTRIBUTE}]`;
const anchorPage: FakePage = {
  viewport: [900, 700],
  nodes: [
    { id: 'panel', tag: 'DIV', matches: [BOUNDS], rect: [100, 50, 400, 300] }, { id: 'in-panel', tag: 'INPUT', parent: 'panel', rect: [120, 60, 100, 20.5] },
    { id: 'flat-panel', tag: 'DIV', matches: [BOUNDS], rect: [100, 50, 400, 0] }, { id: 'in-flat', tag: 'INPUT', parent: 'flat-panel', rect: [120, 60, 100, 20] }, { id: 'free', tag: 'INPUT', rect: [5, 5, 50, 10] },
    { id: 'hidden', tag: 'INPUT', rect: [5, 5, 0, 10] }, { id: 'gone', tag: 'INPUT', rect: [5, 5, 50, 10], connected: false },
    { id: 'guest', tag: 'WEBVIEW', rect: [200, 100, 500, 400], zoom: 1.5 }, { id: 'guest-zero', tag: 'WEBVIEW', rect: [200, 100, 500, 400], zoom: 0 }, { id: 'guest-early', tag: 'WEBVIEW', rect: [200, 100, 500, 400], zoom: null },
    { id: 'guest-gone', tag: 'WEBVIEW', rect: [200, 100, 500, 400], connected: false }, { id: 'guest-hidden', tag: 'WEBVIEW', rect: [200, 100, 500, 0] },
    { id: 'tall', tag: 'DIV', rect: [10, 20, 300, 400] }, { id: 'short', tag: 'DIV', rect: [10, 20, 300, 60] },
  ],
};
type Target = { kind: string; id: string } | null;
const anchorTargets: Target[] = [
  null, ...['in-panel', 'in-flat', 'free', 'hidden', 'gone'].map((id) => ({ kind: 'input', id })), ...['guest', 'guest-zero', 'guest-early', 'guest-gone', 'guest-hidden'].map((id) => ({ kind: 'guest', id })),
  ...['tall', 'short', 'hidden'].map((id) => ({ kind: 'terminal', id })), { kind: 'terminal', id: '' },
];
const rect = (left: number, top: number, width: number, height: number) => ({ left, top, right: left + width, bottom: top + height, width, height });
const placed = (own: anchor.AnchorRect, bounds: anchor.AnchorRect, width: number, height: number, viewport = { width: 1000, height: 800 }): [anchor.ChipPlacementInput] => [
  { anchor: { rect: own, centerX: (own.left + own.right) / 2, bounds }, chipWidth: width, chipHeight: height, viewport, gap: 8 },
];
const anyRect = () => rect(next(1200) - 100, next(900) - 50, next(400), next(300));

// ---- Escape ----

const escapePage = (active: string | null, layer: boolean): FakePage => ({
  active,
  nodes: [
    { id: 'body', tag: 'BODY' }, { id: 'input', tag: 'INPUT' }, { id: 'textarea', tag: 'TEXTAREA' }, { id: 'editor', tag: 'DIV', editable: true }, { id: 'button', tag: 'BUTTON' }, { id: 'svg-input', tag: 'INPUT', svg: true },
    { id: 'terminal', tag: 'DIV', matches: ['.xterm, .find-widget'] }, { id: 'in-terminal', tag: 'SPAN', parent: 'terminal' }, { id: 'svg-in-terminal', tag: 'svg', svg: true, parent: 'terminal' },
    ...(layer ? [{ id: 'layer', tag: 'DIV', matches: ['[data-dismissable-layer]'] }] : []),
  ],
});

// ---- Diff ----

type Side = { focus: boolean; text: string | null };
const editor = ({ focus, text: selected }: Side) => ({
  hasTextFocus: () => focus,
  getSelection: () => (selected === null ? null : { isEmpty: () => selected === '' }),
  getModel: () => ({ getValueInRange: () => selected }),
}) as never;
const sides: Side[] = [{ focus: false, text: null }, { focus: false, text: '' }, { focus: false, text: 'x' }, { focus: true, text: '' }, { focus: true, text: 'y' }];

// ---- Crash ----

const crashes: [CrashNotice, string][] = [
  [{ kind: 'window', crashedAt: '2026-11-23T15:42:00.000Z' }, '2026-11-23T16:00:00.000Z'], [{ kind: 'app', crashedAt: null }, '2026-11-23T16:00:00.000Z'],
  ...['2026-11-23T15:42:00.000Z', '2026-11-22T18:20:00.000Z', '2026-11-23T04:59:59.999Z', '2026-11-23T05:00:00.000Z', '2026-11-22T15:00:00.000Z', '2026-11-22T14:59:59.000Z', '2025-11-23T15:42:00.000Z', 'not a time', '']
    .map((crashedAt): [CrashNotice, string] => [{ kind: 'app', crashedAt }, '2026-11-23T14:00:00.000Z']),
];
/** The clock text is another task's, so it stands here as `CLOCK`. */
function crashToast(notice: CrashNotice, now: string) {
  const toast = crashNoticeToast(notice, new Date(now));
  const clock = notice.crashedAt ? formatClockTime(notice.crashedAt, new Date(now)) : '';
  return { ...toast, message: clock ? toast.message?.replace(clock, 'CLOCK') : toast.message };
}

export default {
  'text-targets': {
    call: (page: FakePage, id: string | null) => onPage(page, (open) => {
      const element = open.maybe(id);
      return [
        text.isPasswordField(element), text.isContentEditableTarget(element), text.isTextTarget(element), text.mayAutoSubmit(element),
        idOf(text.resolveFocusedTextTarget(element)), idOf(text.resolveFocusedContentEditable(element)),
      ];
    }),
    inputs: [null, ...targets.map((node) => node.id)].map((id): [FakePage, string | null] => [targetPage, id]),
  },
  'decode-bytes': { call: text.decodeBytesForTextTarget, inputs: each(bytes) },
  'apply-bytes': {
    call: (page: FakePage, typed: string) => onPage(page, (open) => [text.applyBytesToTextTarget(open.maybe('field'), typed), open.log]),
    // Not the case that cuts an emoji in half, which JSON cannot hold.
    inputs: pairs(fields, ['a', '\x7f', '\b', '\r', 'ab']).filter(([page, typed]) => !(page === fields[5] && (typed === '\x7f' || typed === '\b')))
      // Two halves that meet are one emoji again.
      .concat([[field('🚀🚀', [1, 3]), '\x7f']]),
  },
  'write-text-target': { call: (page: FakePage, value: string, caret: number) => onPage(page, (open) => [text.writeTextTarget(open.maybe('field'), value, caret), text.submitTextTarget(open.maybe('field')), open.log]), inputs: fields.flatMap((page): [FakePage, string, number][] => [[page, '🚀b', 2], [page, 'b', 9]]) },
  'compose-text-target-value': {
    call: text.composeTextTargetValue,
    inputs: each([['hello world', 6, 11, 'there'], ['', 0, 0, 'x'], ['abc', 9, 12, 'x'], ['abc', 2, 1, 'x'], ['🚀🚀', 2, 2, '🚀'], ['abc', 0, 3, ''], ['🚀', 1, 1, ''], ['🚀🚀', 1, 3, '']].map(([baseValue, anchorStart, anchorEnd, typed]) => ({ baseValue, anchorStart, anchorEnd, text: typed }) as text.ComposeTextTargetInput)),
  },
  'write-content-editable': {
    call: (page: FakePage, id: string, typed: string, previousLength: number) => onPage(page, (open) => [text.writeContentEditable(open.maybe(id), typed, previousLength), open.log]),
    inputs: pairs(editors, ['editor', 'gone']).flatMap(([page, id]): [FakePage, string, string, number][] => [[page, id, 'new', 0], [page, id, 'new', 3], [page, id, '', 2], [page, id, '', 0]]),
  },

  'probe-guest-field': { call: (page: FakePage) => onPage(page, async (open) => [await guest.probeGuestField(open.maybe('guest')), open.log]), inputs: each(answers.map(guestPage)) },
  'write-guest-field': {
    call: (page: FakePage, value: string, caret: number, previousLength: number | undefined) => onPage(page, async (open) => [await guest.writeGuestField(open.maybe('guest'), value, caret, previousLength), open.log]),
    inputs: [[guestPage(true), 'hello', 5, 0], [guestPage(false), '', 0, 3], [guestPage(undefined), 'x', 1, 0], [guestPage(true), '"\\\'`${x}\n\r\t\b\f\u0001\u007f\u2028é🚀</script>', 9, 0]],
  },

  'resolve-dictation-anchor': {
    call: (page: FakePage, target: Target) => onPage(page, (open) => {
      const release = registerTerminalAnchor('session', open.maybe(target?.kind === 'terminal' ? target.id : null));
      const asked = target && ({ input: { kind: 'input', element: open.maybe(target.id) }, guest: { kind: 'guest', webview: open.maybe(target.id), rect: { left: 10, top: 20, width: 30, height: 5 } }, terminal: { kind: 'terminal', sessionId: 'session' } }[target.kind] as never);
      const answer = anchor.resolveDictationAnchor(asked);
      release();
      return answer;
    }),
    inputs: anchorTargets.map((target): [FakePage, Target] => [anchorPage, target]),
  },
  'place-dictation-chip': {
    call: anchor.placeDictationChip,
    inputs: [
      placed(rect(100, 100, 200, 30), rect(0, 0, 1000, 800), 150, 40), placed(rect(100, 740, 200, 30), rect(0, 0, 1000, 800), 150, 40), placed(rect(100, 100, 200, 30), rect(100, 50, 200, 120), 150, 40), placed(rect(0, 0, 10, 10), rect(0, 0, 10, 10), 150, 40),
      placed(rect(100, 100, 200, 30), rect(0, 0, 1000, 800), 2000, 900), ...Array.from({ length: 60 }, () => placed(anyRect(), anyRect(), next(400), next(100), { width: next(1200), height: next(900) })),
    ],
  },

  'escape-owned-elsewhere': {
    call: (page: FakePage, defaultPrevented: boolean, target: string | null) => onPage(page, (open) => escapeOwnedElsewhere({ defaultPrevented, target: open.maybe(target) } as never)),
    inputs: [
      ...[null, 'body', 'input', 'textarea', 'editor', 'button', 'svg-input'].map((active): [FakePage, boolean, string | null] => [escapePage(active, false), false, 'body']),
      ...['terminal', 'in-terminal', 'svg-in-terminal', 'button', null].map((target): [FakePage, boolean, string | null] => [escapePage('body', false), false, target]),
      [escapePage('body', true), false, 'body'], [escapePage('body', false), true, 'body'],
    ],
  },

  'diff-selection': {
    call: async (modified: Side, original: Side, preferred: Side | null) => {
      const copied: string[] = [];
      const source = { getModifiedEditor: () => editor(modified), getOriginalEditor: () => editor(original) };
      await withMain({ clipboard: { writeText: async (value: string) => void copied.push(value) } }, () => diff.copyDiffSelection(source, preferred ? editor(preferred) : undefined));
      return [diff.getDiffSelectionText(source, preferred ? editor(preferred) : undefined), copied];
    },
    inputs: pairs(sides, sides).flatMap(([modified, original]) => [null, ...sides].map((preferred): [Side, Side, Side | null] => [modified, original, preferred])),
  },

  'crash-notice-toast': { call: crashToast, inputs: crashes, timeZone: 'America/New_York' },
  'crash-notice-toast-tokyo': { call: crashToast, inputs: crashes, timeZone: 'Asia/Tokyo' },
  'show-waiting-crash-notice': {
    call: async (answer: CrashNotice | null | string) => {
      const shown: unknown[] = [];
      const store = useToastStore.getState();
      const { addToast } = store;
      const { warn } = console;
      console.warn = () => {};
      Object.assign(store, { addToast: (toast: { title: string }) => { shown.push(toast.title); return 'toast'; } });
      await withMain({ crashNotice: { take: async () => { if (typeof answer === 'string') throw new Error(answer); return answer; } } }, showWaitingCrashNotice);
      Object.assign(store, { addToast });
      console.warn = warn;
      return shown;
    },
    inputs: each([null, { kind: 'window', crashedAt: null } as CrashNotice, 'channel gone']),
  },

  'agent-pane-open': {
    call: (isOpen: boolean, purpose: 'own-work' | 'for-user' | undefined) => {
      const calls: unknown[] = [];
      const before = useSessionStore.getState();
      useSessionStore.setState({ browserOpenTasks: new Set(isOpen ? ['task'] : []), setBrowserOpen: (key: string, open: boolean, options?: { hold?: boolean }) => void calls.push([key, open, options?.hold ?? false]) });
      applyAgentPaneOpen('task', purpose);
      useSessionStore.setState(before, true);
      return calls;
    },
    inputs: pairs([true, false], ['own-work', 'for-user', undefined] as const),
  },
};
