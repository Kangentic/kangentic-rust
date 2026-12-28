/** What a user does with the hooks of the app, from the cases of `tests/ui/`. `scripts/port-walk.ts` plays them. */
import type { Answers, State, Step, Walk } from '../../../../../scripts/port-walk';

type Answer = Answers[string];
const act = (name: string, value: unknown = null): Step => ({ set: { act: [name, value] } });
const print = (text: string, session = 's1'): Step => ({ set: { prints: [[session, text]] } });
const read = act('read');

// ---- a menu that stands at the end of the page ----

const menus: Walk[] = [
  { name: 'menu: opens and closes by its button', draw: 'menu', steps: [{ click: 'trigger' }, { wait: 300 }, { click: 'inside-trigger' }, { wait: 300 }] },
  { name: 'menu: a press outside closes it', draw: 'menu', steps: [{ click: 'trigger' }, { wait: 300 }, { press: 'outside' }, { wait: 300 }, { press: 'outside' }] },
  { name: 'menu: a press on the page closes it', draw: 'menu', steps: [{ click: 'trigger' }, { wait: 300 }, { press: 'page' }, { wait: 300 }] },
  { name: 'menu: a press on a row leaves it open', draw: 'menu', steps: [{ click: 'trigger' }, { wait: 300 }, { click: 'row' }, { wait: 300 }] },
  { name: 'menu: Escape closes it and goes no further', draw: 'menu', steps: [{ key: 'Escape' }, { click: 'trigger' }, { wait: 300 }, { focus: 'row' }, { key: 'Escape' }, { wait: 300 }, { key: 'Escape' }] },
  { name: 'menu: another key goes on', draw: 'menu', steps: [{ click: 'trigger' }, { wait: 300 }, { focus: 'row' }, { key: 'ArrowDown' }, { key: 'a' }] },
];

// ---- where a popover opens ----

const opens: Step[] = [{ click: 'trigger' }, { wait: 300 }];
const placed = (name: string, props: Record<string, unknown>, steps = opens): Walk => ({ name: `popover: ${name}`, draw: 'popover', props, steps });
const fixed = { mode: 'dropdown', strategy: 'fixed' };
const popovers: Walk[] = [
  placed('below, from the left', { at: [40, 40], size: [200, 120], ...fixed }),
  placed('above at the foot of the window', { at: [40, 540], size: [200, 160], ...fixed }),
  placed('from the right at the right edge', { at: [820, 40], size: [300, 120], ...fixed }),
  placed('above and from the right', { at: [820, 540], size: [300, 160], ...fixed }),
  placed('fits on neither side', { at: [40, 300], size: [200, 900], ...fixed }),
  placed('as wide as its button', { at: [40, 40], size: [20, 60], triggerWidth: 260, matchTriggerWidth: true, ...fixed }),
  placed('right when it has a choice', { at: [400, 40], size: [200, 60], preferRight: true, ...fixed }),
  placed('left when it has a choice', { at: [400, 40], size: [200, 60], preferRight: false, ...fixed }),
  placed('by itself', { at: [400, 40], size: [200, 60], preferRight: 'auto', ...fixed }),
  placed('above when it has a choice', { at: [40, 300], size: [200, 60], preferVertical: 'above', ...fixed }),
  placed('above does not fit', { at: [40, 20], size: [200, 160], preferVertical: 'above', ...fixed }),
  placed('a wide edge of the window', { at: [40, 400], size: [200, 120], viewportPadding: 120, ...fixed }),
  placed('beside its parent', { at: [40, 40], size: [200, 120], mode: 'dropdown' }),
  placed('beside its parent, above', { at: [40, 560], size: [200, 160], mode: 'dropdown' }),
  placed('a flyout to the right', { at: [40, 40], size: [200, 120], mode: 'flyout' }),
  placed('a flyout to the left', { at: [820, 40], size: [300, 120], mode: 'flyout' }),
  placed('a flyout from below', { at: [40, 560], size: [200, 200], mode: 'flyout' }),
  placed('opens a second time', { at: [820, 540], size: [300, 160], ...fixed }, [...opens, ...opens, ...opens]),
];

// ---- a field with suggestions ----

const items = ['Alpha', 'Beta', 'Gamma'];
const suggested = (name: string, steps: Step[], props: Record<string, unknown> = { items }): Walk => ({
  name: `suggestions: ${name}`, draw: 'suggestions', props, steps: [{ focus: 'field' }, ...steps],
});
const suggestions: Walk[] = [
  suggested('arrows go round', [{ type: 'a' }, { wait: 300 }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowUp' }]),
  suggested('up from none is the last', [{ type: 'a' }, { wait: 300 }, { key: 'ArrowUp' }]),
  suggested('Enter takes the marked one', [{ type: 'a' }, { wait: 300 }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'Enter' }, { wait: 300 }]),
  suggested('Enter with none marked is the form\'s', [{ type: 'a' }, { wait: 300 }, { key: 'Enter' }]),
  suggested('Tab', [{ type: 'a' }, { wait: 300 }, { key: 'Tab' }, { key: 'ArrowDown' }, { key: 'Tab' }, { wait: 300 }]),
  suggested('Escape closes, the next one is the form\'s', [{ type: 'a' }, { wait: 300 }, { key: 'Escape' }, { wait: 300 }, { key: 'Escape' }]),
  suggested('an arrow opens it again', [{ type: 'a' }, { key: 'Escape' }, { wait: 300 }, { key: 'ArrowDown' }, { wait: 300 }, { key: 'ArrowDown' }]),
  suggested('the mouse marks', [{ type: 'a' }, { wait: 300 }, { hover: 'text:Beta' }, { key: 'ArrowDown' }, { key: 'Enter' }, { wait: 300 }]),
  suggested('Home and End', [{ type: 'a' }, { wait: 300 }, { key: 'End' }, { key: 'Home' }]),
  suggested('with nothing to offer', [{ type: 'a' }, { wait: 300 }, { key: 'ArrowDown' }, { key: 'Enter' }], { items: [] }),
];

// ---- the two dividers ----

const sidebar = (name: string, steps: Step[], state: State = { sidebar: { width: 300 }, sidebarVisible: true }): Walk => ({
  name: `sidebar: ${name}`, draw: 'sidebar', state, steps, moves: true,
});
/** The place of a split is saved a while after it was let go. */
const saved: Step = { wait: 700 };
const dividers: Walk[] = [
  sidebar('is ready after a frame', [{ wait: 50 }]),
  sidebar('a click does nothing', [{ down: 'divider' }, { up: true }, { wait: 50 }]),
  sidebar('four pixels are a click', [{ down: 'divider' }, { moveTo: [4, 0] }, { up: true }, { wait: 50 }]),
  sidebar('wider, up to its widest', [{ down: 'divider' }, { moveTo: [40, 0] }, { moveTo: [400, 0] }, { up: true }, { wait: 50 }]),
  sidebar('narrower, held at its narrowest', [{ down: 'divider' }, { moveTo: [-60, 0] }, { moveTo: [-150, 0] }, { up: true }, { wait: 50 }]),
  sidebar('folds past half, and opens at its widest', [{ down: 'divider' }, { moveTo: [-260, 0] }, { up: true }, { wait: 50 }, { click: 'toggle' }]),
  sidebar('folds and comes back in one drag', [{ down: 'divider' }, { moveTo: [-260, 0] }, { moveTo: [-50, 0] }, { up: true }, { wait: 50 }]),
  sidebar('opens from closed by a drag', [{ down: 'divider' }, { moveTo: [60, 0] }, { moveTo: [250, 0] }, { up: true }, { wait: 50 }], { sidebar: { width: 300 }, sidebarVisible: false }),
  sidebar('the button keeps the width', [{ click: 'toggle' }, { click: 'toggle' }, { wait: 50 }]),
  sidebar('takes a new saved width, and no wrong one', [{ set: { sidebar: { width: 220 } } }, { set: { sidebar: { width: 900 } } }, { wait: 50 }]),
  ...([['starts in the middle', {}], ['starts where it was', { dividerRatio: { task: 0.6 } }]] as const).map(([name, state]): Walk => ({
    name: `split: ${name}`, draw: 'split', width: 600, state, moves: true,
    steps: [{ down: 'divider' }, { moveTo: [100, 0] }, { moveTo: [33, 5] }, { up: true }, { wait: 50 }, saved],
  })),
  { name: 'split: stops at both ends', draw: 'split', width: 600, moves: true, steps: [{ down: 'divider' }, { moveTo: [580, 0] }, { moveTo: [-300, 0] }, { up: true }, { wait: 50 }, saved] },
  { name: 'split: a click', draw: 'split', width: 600, moves: true, steps: [{ down: 'divider' }, { up: true }, { wait: 50 }, { set: { dividerRatio: { task: 0.3 } } }, saved] },
];

// ---- the search palette ----

const palette = (name: string, steps: Step[], props = {}, state: State = {}): Walk => ({ name: `palette: ${name}`, draw: 'palette', props, state, steps });
const palettes: Walk[] = [
  palette('opens and closes by its keys', [{ key: 'Mod+Shift+F' }, { key: 'Mod+Shift+F' }, { click: 'button' }, { click: 'close' }]),
  palette('opens over the settings', [{ key: 'Mod+Shift+F' }], {}, { settingsOpen: true }),
  palette('opens from a field', [{ focus: 'field' }, { key: 'Mod+Shift+F' }]),
  ...[true, false, undefined].map((claims) => palette(`the plain key, claimed ${claims}`, [
    { key: 'Mod+F' }, { click: 'close' }, { focus: 'field' }, { key: 'Mod+F' }, { focus: 'area' }, { key: 'Mod+F' },
    { focus: 'select' }, { key: 'Mod+F' }, { focus: 'editable' }, { key: 'Mod+F' }, { focus: 'button' }, { key: 'Mod+F' },
  ].filter((step) => claims !== true || !('click' in step)) as Step[], claims === undefined ? {} : { claims })),
];

// ---- a project's folder moves ----

const project = {
  id: 'p1', name: 'Alpha', path: 'C:\\work\\alpha', github_url: null, default_agent: 'claude', default_model: null,
  default_effort: null, group_id: null, position: 0,
  last_opened: '2026-11-01T00:00:00.000Z', created_at: '2026-10-01T00:00:00.000Z',
};
const session = (id: string, more: Record<string, unknown> = {}) => ({
  id, taskId: 'task0001-long', projectId: 'p1', pid: 1, status: 'running', shell: 'pwsh', cwd: 'C:\\work\\alpha',
  startedAt: '2026-11-02T08:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null, ...more,
});
const folder = { 'dialog.selectFolder': { ok: 'D:\\new\\' } };
const moved = { project: { ...project, path: 'D:\\new\\alpha' }, warnings: [] };
const relocate = (name: string, walk: Partial<Walk>): Walk => ({ name: `relocate: ${name}`, draw: 'relocate', props: { project }, ...walk });
const confirm: Step[] = [{ click: 'move' }, { wait: 300 }, { click: 'text:Move Folder' }, { wait: 300 }];
const relocations: Walk[] = [
  relocate('no folder is picked', { answers: { 'dialog.selectFolder': { ok: null } }, steps: [{ click: 'move' }, { wait: 300 }] }),
  relocate('is called off', { answers: folder, steps: [{ click: 'move' }, { wait: 300 }, { click: 'text:Cancel' }, { wait: 300 }] }),
  relocate('names the agents that stop', {
    answers: folder,
    state: { sessions: [session('s1'), session('s2', { status: 'queued', transient: true }), session('s3', { status: 'exited' }), session('s4', { projectId: 'p2' })] },
    steps: [{ click: 'move' }, { wait: 300 }],
  }),
  relocate('moves, and says how far it is', {
    answers: { ...folder, 'projects.relocate': { ok: moved, after: 1000 } },
    steps: [
      ...confirm,
      { set: { push: ['projects.onMoveProgress', [{ projectId: 'p1', phase: 'copying', copiedEntries: 3, totalEntries: 12 }]] } },
      { set: { push: ['projects.onMoveProgress', [{ projectId: 'p2', phase: 'copying', copiedEntries: 9, totalEntries: 9 }]] } },
      { wait: 1000 },
    ],
  }),
  relocate('leaves the old folder', { answers: { ...folder, 'projects.relocate': { ok: { ...moved, warnings: ['source-delete-failed'] } } }, steps: confirm }),
  relocate('fails', { answers: { ...folder, 'projects.relocate': { error: 'The folder is in use' } }, steps: confirm }),
];

// ---- a file on a terminal ----

const png = { name: 'shot.png', type: 'image/png', base64: 'aGk=' };
const text = { name: 'my notes.txt', type: 'text/plain', base64: 'aGk=' };
const drop = (name: string, steps: Step[], props = {}, onHost: Answer = { ok: null }): Walk => ({
  name: `drop: ${name}`, draw: 'drop', props: { sessionId: 's1', shellName: 'pwsh', ...props }, steps, answers: { 'sessions.copyFileToHost': onHost },
});
const window_ = (type: string): Step => ({ set: { fire: { kind: 'DragEvent', type, init: { bubbles: true, cancelable: true }, file: 'a.txt' } } });
const drops: Walk[] = [
  drop('a file comes over the window and goes', [window_('dragenter'), window_('dragover'), window_('dragleave'), { wait: 300 }]),
  drop('hovers and leaves', [window_('dragenter'), { drag: 'over', on: 'overlay', carries: [png] }, { drag: 'leave', on: 'overlay' }, { wait: 300 }]),
  drop('a picture', [window_('dragenter'), { drag: 'over', on: 'overlay', carries: [png] }, { drop: [png], on: 'overlay' }, { wait: 300 }]),
  drop('two files, one with a space', [{ drop: [png, text], on: 'overlay' }, { wait: 300 }]),
  drop('in bash', [{ drop: [text], on: 'overlay' }, { wait: 300 }], { shellName: 'bash' }),
  drop('an agent that reads pictures', [{ drop: [png], on: 'overlay' }, { wait: 300 }], { capability: { pastedImageNativeExtensions: ['.png'] } }),
  drop('an agent with a way to name them', [{ drop: [png, text], on: 'overlay' }, { wait: 300 }], { capability: { pastedImageReferenceTemplate: '@{path}' } }),
  drop('the terminal takes nothing', [{ drop: [png], on: 'overlay' }, { wait: 300 }], { takes: false }),
  drop('on another computer', [{ drop: [png, text], on: 'overlay' }, { wait: 300 }], {}, { ok: { path: '/srv/up loads/file', shellName: 'bash' } }),
  drop('a computer that is not reached', [{ drop: [png], on: 'overlay' }, { wait: 300 }], {}, { error: 'No way to the host' }),
];

// ---- a terminal in its pane ----

const helper = '.xterm-helper-textarea';
const key = (keyName: string, keyCode: number, init: Record<string, unknown> = {}): Step => ({
  set: { fire: { kind: 'KeyboardEvent', type: 'keydown', on: helper, init: { key: keyName, keyCode, bubbles: true, cancelable: true, ...init } } },
});
const history = Array.from({ length: 60 }, (_, line) => `line ${line + 1} of the history`).join('\r\n');
const inTerminal: NonNullable<Walk['answers']> = {
  'sessions.getScrollback': { ok: `${history}\r\nready> ` },
  'sessions.resize': { ok: { colsChanged: false } },
  'clipboard.writeText': { ok: null },
};
const settled: Step[] = [{ wait: 100 }, { wait: 500 }, { wait: 1000 }];
const terminal = (name: string, steps: Step[], { props = {}, answers = {}, state = {} }: Partial<Walk> = {}): Walk => ({
  name: `terminal: ${name}`, draw: 'terminal', props: { sessionId: 's1', size: [720, 400], ...props },
  answers: { ...inTerminal, ...answers }, state: { sessions: [session('s1')], ...state }, moves: true, steps: [...settled, ...steps],
});
const terminals: Walk[] = [
  terminal('comes with its history', [read, act('reach')]),
  terminal('is empty', [read], { answers: { 'sessions.getScrollback': { ok: '' } } }),
  terminal('has no session', [read], { props: { sessionId: undefined } }),
  terminal('its history does not come', [{ wait: 5000 }, read], { answers: { 'sessions.getScrollback': { error: 'gone' } } }),
  terminal('its history comes too late', [{ wait: 5000 }, read, { wait: 6000 }, read], { answers: { 'sessions.getScrollback': { ok: 'late', after: 9000 } } }),
  terminal('its size is refused', [read, act('size', [600, 300]), { wait: 500 }, read], { answers: { 'sessions.resize': { ok: { colsChanged: false, refused: true } } } }),
  terminal('its columns change', [read, act('size', [600, 300]), { wait: 500 }, { wait: 1000 }, read], { answers: { 'sessions.resize': { ok: { colsChanged: true } } } }),
  terminal('its grid is held', [read, { wait: 500 }, read], { answers: { 'sessions.resize': { ok: { colsChanged: false, held: { cols: 120, rows: 30 } } } } }),
  terminal('may not take the keyboard', [read, act('focus'), read], { props: { mayFocus: false } }),
  terminal('prints', [print('hello\r\n'), { wait: 100 }, print('not mine', 's2'), { wait: 100 }, print('\x1b[31mred\x1b[0m \u4f60\u597d'), { wait: 300 }, read]),
  terminal('is held back while it is covered', [act('suppress', true), print('hidden'), { wait: 300 }, read, act('suppress', false), print('shown'), { wait: 300 }, read, act('reload'), { wait: 1000 }, read]),
  terminal('typing', [
    act('focus'), key('Enter', 13), key('Backspace', 8), key('Backspace', 8, { ctrlKey: true }), key('ArrowUp', 38), key('Tab', 9), key('Escape', 27),
    key('c', 67, { ctrlKey: true }), key('Enter', 13, { shiftKey: true }), key('Enter', 13, { ctrlKey: true }), { wait: 300 },
  ]),
  terminal('pastes', [act('paste', 'one\ntwo'), { wait: 100 }, print('\x1b[?2004h'), { wait: 100 }, act('paste', 'three\nfour'), { wait: 300 }]),
  terminal('pastes by the keyboard', [act('focus'), { paste: 'from the clipboard' }, { wait: 300 }]),
  terminal('answers what a program asks', [print('\x1b[c\x1b[>c\x1b[>q\x1b[6n\x1b[?996n\x1b]10;?\x07\x1b]11;?\x07'), { wait: 500 }]),
  terminal('a program copies', [print('\x1b]52;c;aGVsbG8=\x07'), { wait: 300 }, print('\x1b]52;c;?\x07'), { wait: 300 }]),
  terminal('changes its size', [act('size', [500, 260]), { wait: 100 }, { wait: 300 }, read, act('size', [900, 500]), { wait: 500 }, read]),
  terminal('changes its size at the end', [act('size', [500, 260]), { wait: 100 }, { wait: 300 }, { wait: 500 }, read], { props: { defersResize: true } }),
  terminal('the panel changes its size', [act('size', [500, 260]), { set: { fire: { kind: 'Event', type: 'terminal-panel-resize' } } }, { wait: 300 }, read], { props: { immediateResize: true } }),
  ...['desktop', 'mobile', 'park', 'spawn'].map((origin) => terminal(`its program has another size, by ${origin}`, [
    { set: { push: ['sessions.onPtyResized', ['s1', 60, 20, origin]] } }, { wait: 500 }, read, { wait: 1000 }, read,
  ])),
  terminal('finds', [
    act('older', 'line 5'), { wait: 300 }, act('older', 'line 5'), { wait: 300 }, act('newer', 'line 5'), { wait: 300 }, read,
    act('older', 'nothing like it'), { wait: 300 }, act('clear'), { wait: 300 }, read,
  ]),
  terminal('the history of a program', [act('history', true), { wait: 500 }, read, act('history', false), { wait: 500 }, read], { answers: { 'sessions.openHistoryView': { ok: 'unsupported' }, 'sessions.closeHistoryView': { ok: null } } }),
  terminal('a full screen', [print('\x1b[?1049h\x1b[Htop left'), { wait: 300 }, read, act('reach'), print('\x1b[?1049l'), { wait: 300 }, read]),
  terminal('another font', [
    { set: { terminal: { shell: null, fontFamily: 'monospace', fontSize: 20, showPreview: true, panelHeight: 200, panelCollapsed: false, cursorStyle: 'bar', colors: {} } } },
    { wait: 500 }, read,
  ]),
];

// ---- links in a terminal ----

/** A place in the terminal, whose first row starts at 24, 120. */
const pointer = (type: string, [clientX, clientY]: [number, number], init: Record<string, unknown> = {}): Step => ({
  set: { fire: { kind: 'MouseEvent', type, on: '.xterm-screen', init: { clientX, clientY, bubbles: true, cancelable: true, ...init } } },
});
const onLink: [number, number] = [66, 127];
/** The terminal looks for a link when the pointer enters a cell. */
const pointAt: Step[] = [pointer('mousemove', [64, 127]), { wait: 50 }, pointer('mousemove', onLink), { wait: 200 }, { wait: 800 }];
const down = (init = {}) => pointer('mousedown', onLink, { button: 0, buttons: 1, detail: 1, ...init });
const up = (init = {}, place = onLink) => pointer('mouseup', place, { button: 0, detail: 1, ...init });
const URL_TEXT = 'https://example.com/docs';
const TRACKS_MOUSE = '\x1b[?1000h\x1b[?1006h';
const row = (text: string): Step[] => [print(`${TRACKS_MOUSE}\x1b[2J\x1b[1;1H${text}`), { wait: 300 }];
const named = (text: string) => `\x1b]8;;${URL_TEXT}\x1b\\${text}\x1b]8;;\x1b\\`;
const link = (name: string, steps: Step[], { state = {}, answers = {} }: Partial<Walk> = {}): Walk => terminal(`a link, ${name}`, steps, {
  state, answers: { 'shell.openExternal': { ok: null }, 'sessions.resolveLinkPaths': { ok: [true] }, 'sessions.revealLinkPath': { ok: true }, ...answers },
});
const links: Walk[] = [
  link('a click opens it', [...row(URL_TEXT), act('focus'), ...pointAt, down(), up(), { wait: 300 }]),
  link('Ctrl click opens it', [...row(URL_TEXT), ...pointAt, down({ ctrlKey: true }), up({ ctrlKey: true }), { wait: 300 }]),
  link('Shift click does not', [...row(URL_TEXT), act('focus'), ...pointAt, down({ shiftKey: true }), up({ shiftKey: true }), { wait: 300 }]),
  link('a drag from it does not', [
    ...row(URL_TEXT), act('focus'), ...pointAt, down(), pointer('mousemove', [90, 127], { buttons: 1 }), pointer('mousemove', [120, 127], { buttons: 1 }),
    up({}, [120, 127]), { wait: 300 },
  ]),
  link('a click without the keyboard does not', [...row(URL_TEXT), { focus: 'beside' }, ...pointAt, down(), up(), { wait: 300 }]),
  link('one with a name of its own', [...row(named('open the docs')), act('focus'), ...pointAt, down(), up(), { wait: 300 }]),
  link('one that is named by its address', [...row(named(URL_TEXT)), ...pointAt]),
  link('a path is shown in its folder', [...row('src/app.ts:42'), ...pointAt, down({ ctrlKey: true }), up({ ctrlKey: true }), { wait: 300 }]),
  link('a path that is gone', [...row('src/app.ts:42'), ...pointAt, down({ ctrlKey: true }), up({ ctrlKey: true }), { wait: 300 }], { answers: { 'sessions.revealLinkPath': { ok: false } } }),
  link('no such path', [...row('src/missing.ts'), ...pointAt, down({ ctrlKey: true }), up({ ctrlKey: true }), { wait: 300 }], { answers: { 'sessions.resolveLinkPaths': { ok: [false] } } }),
  link('the pointer leaves it', [...row(URL_TEXT), ...pointAt, pointer('mousemove', [400, 300]), { wait: 300 }]),
  link('its row is written again', [...row(URL_TEXT), ...pointAt, print(`\x1b[1;1H${URL_TEXT}`), { wait: 300 }, print(`\x1b[1;1H${URL_TEXT}`), { wait: 600 }]),
];

export const walks: Walk[] = [...menus, ...popovers, ...suggestions, ...dividers, ...palettes, ...relocations, ...drops, ...terminals, ...links];
