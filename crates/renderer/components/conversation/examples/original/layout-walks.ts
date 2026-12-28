/**
 * What is around the board, from the cases of `tests/ui/` for the rail, the toasts, the announcements, the welcome
 * screen, the status bar and the restart of a development build. The layout itself is not here: it is all of these and
 * whole screens of other crates, and `fixtures/record/layout-effects.ts` plays what it does.
 */
import rest from '@kangentic/branding/assets/mascot/overseer.svg';
import blink from '@kangentic/branding/assets/mascot/overseer-blink.svg';
import wave from '@kangentic/branding/assets/mascot/overseer-wave.svg';
import type { Step, Walk } from '../../../../../../scripts/port-walk';
import { agent, before, git, LANES, missing, news, NO_GIT, project, session, signedOut, task, update, workflow } from '../../fixtures/layout-data';
import type { LayoutState, ToastGiven } from '../../fixtures/layout-state';

const NOW = '2026-11-02T09:05:00.000Z';
const PAGE = 'css:[data-walk]';
const P = project();

/** Shows the tip of an element, and takes the pointer away again. */
const tip = (name: string): Step[] => [{ moveOn: name }, { wait: 500 }, { moveOn: PAGE }, { wait: 300 }];
const walk = (draw: string, name: string, state: LayoutState, steps: Step[], more: Partial<Walk> = {}): Walk => ({
  name: `${draw}: ${name}`, draw, state: { ...state }, steps, width: 900, ...more,
});
const put = (state: LayoutState): Step => ({ set: { state } });

// The rail.
const RAIL = [
  'app-rail-projects', 'open-search-button', 'app-rail-command-terminal', 'agent-monitor-button', 'knowledge-graph-button', 'usage-stats-button',
  'app-rail-workflows', 'update-available-button', 'announcements-button', 'settings-button',
];
const PAGE_BUTTONS = RAIL.slice(3, 9);
const rail = (name: string, state: LayoutState, steps: Step[], props: object = {}) => walk('rail', name, state, steps, { width: 200, props: { height: 760, projectsOpen: true, ...props } });
const terminal = (id: string) => session({ id, taskId: id, transient: true, commandTerminalSlot: 'slot-1' });
const RAILS: Walk[] = [
  rail('its tips', { project: P }, RAIL.flatMap(tip)),
  rail('other tips', {
    project: P, settingsOpen: true, poppedOut: ['stats', 'monitor', 'knowledge-graph', 'workflows'], updateStatus: update('ready', { version: '0.75.0' }),
    news: [news('a', 'One', null), news('b', 'Two', null)], sessions: [terminal('t')], sessionActivity: { t: 'thinking' },
  }, RAIL.flatMap(tip), { commandTerminalOpen: true }),
  rail('every item clicked', { project: P }, RAIL.map((click) => ({ click }))),
  rail('every item clicked twice', { project: P }, RAIL.flatMap((click) => [{ click }, { click }])),
  rail('every item with the settings open', { project: P }, RAIL.flatMap((click): Step[] => [put({ settingsOpen: true }), { click }])),
  rail('each page and back to the board', { project: P }, PAGE_BUTTONS.flatMap((click) => [{ click }, { click: 'app-rail-projects' }])),
  rail('a page under the settings', { project: P }, PAGE_BUTTONS.flatMap((click): Step[] => [{ click }, { click: 'settings-button' }, { click }, { click: 'settings-button' }, { click: 'app-rail-projects' }])),
  rail('windows of their own', { project: P, poppedOut: ['stats', 'monitor', 'knowledge-graph', 'workflows'] }, [
    ...PAGE_BUTTONS.slice(0, 4).map((click) => ({ click })), put({ monitorOpen: true, settingsOpen: true }), { click: 'agent-monitor-button' }, put({ poppedOut: [] }), { click: 'agent-monitor-button' },
  ]),
  rail('no project', {}, [
    ...tip('app-rail-projects'), { click: 'app-rail-projects' }, { click: 'announcements-button' }, { click: 'app-rail-projects' }, { click: 'settings-button' }, { click: 'settings-button' }, { click: 'settings-button' }, { click: 'app-rail-projects' },
  ], { projectsAvailable: false, projectsOpen: false }),
  rail('things happen', { project: P }, [
    put({ sessions: [terminal('t')], sessionActivity: { t: 'thinking' } }), put({ sessionActivity: { t: 'idle' } }), put({ commandBarOpening: true }), put({ commandBarOpening: false, sessions: [] }),
    ...(['checking', 'downloading', 'ready', 'waiting', 'blocked', 'up-to-date'] as const).map((phase) => put({ updateStatus: update(phase, { version: '0.75.0' }) })),
    put({ workflows: [workflow('a', 'running')] }), put({ workflows: [workflow('a', 'running', true)] }), put({ workflows: [] }),
    put({ news: [news('a', 'One', null)] }), put({ news: Array.from({ length: 12 }, (_, place) => news(`n${place}`, 'Many', null)) }), put({ news: [news('a', 'One', NOW)] }),
    { set: { props: { searchOpen: true, projectsOpen: false } } }, { set: { props: { searchOpen: false, commandTerminalOpen: true } } },
  ]),
  rail('a low window', { project: P }, [{ scroll: ['app-rail', 400] }], { height: 300 }),
  rail('with the keyboard', { project: P }, RAIL.slice(0, 3).flatMap((focus): Step[] => [{ key: 'Tab' }, { focus }, { wait: 500 }, { key: 'Enter' }])),
];

// The bars.
const BARS: Walk[] = [
  walk('title', 'the window buttons', { project: P }, [
    ...['Minimize', 'Maximize', 'Close'].flatMap((name): Step[] => [...tip(`css:[aria-label="${name}"]`), { click: `css:[aria-label="${name}"]` }]),
    ...tip('css:[data-testid="titlebar-project-name"] span'), put({ project: null }), put({ project: project({ name: 'Other', path: 'C:\\Users\\dev\\sample\\.kangentic\\worktrees\\7' }) }),
    { set: { props: { showProjectContext: false } } },
  ]),
  walk('title', 'a long name in a narrow window', { project: project({ name: 'A project with a name that is far too long for a bar this narrow' }) }, [], { width: 420 }),
  walk('title', 'a preview', { project: P }, tip('css:[data-tooltip-trigger], .rounded-full'), { props: { previewTaskTitle: 'Port the title bar' } }),
  walk('status', 'its counts', { project: P, appVersion: '0.74.0', sessions: [session()], tasks: [task()], swimlanes: LANES }, [
    ...tip('status-bar-version-pill'), put({ sessions: [session(), session({ id: 'b', taskId: 'b', status: 'queued' })] }), put({ sessions: [], tasks: [] }), put({ project: null }),
  ]),
  walk('status', 'the release notes', { project: P, appVersion: '0.74.0' }, [
    { click: 'status-bar-version-pill' }, { click: 'status-bar-version-pill' }, put({ settingsOpen: true }), { click: 'status-bar-version-pill' }, put({ settingsOpen: true, updatesOpen: false }), { click: 'status-bar-version-pill' },
  ]),
  walk('status', 'an agent that is missing', { project: project({ default_agent: 'codex' }), agentList: [missing('claude', 'Claude Code'), agent('codex', 'Codex CLI')] }, [
    put({ agentList: [missing('codex', 'Codex CLI')] }), put({ agentList: [agent('codex', 'Codex CLI')] }),
  ]),
];

// The toasts.
const toast = (more: Partial<ToastGiven> = {}): ToastGiven => ({ title: 'Task moved', message: '"Fix login redirect" is now in Code Review.', durationMs: 4000, ...more });
const kept: ToastGiven = { title: 'Automation failed', message: 'The script ended with 1.', variant: 'warning', persistent: true, since: before(NOW, 0.1), action: { label: 'Run again', icon: 'retry' } };
const toasts = (name: string, given: ToastGiven[], steps: Step[], more: object = {}) => walk('toasts', name, { toasts: given }, steps, { props: more });
const TOASTS: Walk[] = [
  toasts('one that leaves by itself', [toast()], [{ wait: 3700 }, { wait: 200 }, { wait: 900 }, { wait: 200 }]),
  toasts('one with no time', [toast({ durationMs: 0 })], [{ wait: 900 }, { wait: 300 }]),
  toasts('each kind', (['info', 'success', 'warning', 'error'] as const).map((variant) => toast({ variant, reported: true, title: variant })), []),
  toasts('kept', [kept, { ...kept, action: undefined, title: 'No button' }], [{ wait: 6000 }, { click: 'toast-action' }, { click: 'toast-action' }, { click: 'toast-body' }, { click: 'toast-dismiss' }, { click: 'toast-dismiss' }, { wait: 1100 }]),
  toasts('the pointer holds it', [toast(), toast({ title: 'Other', durationMs: 12000 })], [
    { moveOn: 'toast' }, { wait: 6000 }, { moveOn: 'toast@1' }, { moveOn: PAGE }, { wait: 3900 }, { wait: 300 }, { wait: 1100 }, { wait: 1100 },
  ]),
  toasts('one under the pointer goes', [toast({ durationMs: 1000 }), toast({ title: 'Other' })], [{ moveOn: 'toast@1' }, { click: 'toast-dismiss' }, { wait: 1100 }, { wait: 5200 }, { moveOn: PAGE }, { wait: 4100 }, { wait: 1100 }]),
  toasts('it goes while the pointer is on it', [toast()], [{ moveOn: 'toast' }, { set: { props: { gone: true } } }, { set: { props: { gone: false } } }, { wait: 4100 }, { wait: 1100 }]),
  toasts('a card that opens something', [toast({ opens: true })], [{ click: 'toast-title' }, { click: 'toast-title' }, { wait: 1100 }]),
  toasts('a card that opens something, and a button', [{ ...kept, opens: true }], [{ click: 'toast-title' }, { click: 'toast-action' }, { wait: 1100 }, { click: 'toast-dismiss' }, { wait: 1100 }]),
  toasts('closed and not opened', [toast({ opens: true })], [{ click: 'toast-dismiss' }, { wait: 1100 }]),
  toasts('an error is copied', [toast({ variant: 'error', title: "Couldn't resume session", titleTag: 'v4', reported: true, durationMs: 60000 }), { ...kept, variant: 'error' }], [
    ...tip('toast-copy@1'), { click: 'toast-copy@1' }, ...tip('toast-copy'), { wait: 1000 },
  ]),
  toasts('under a dialog', [toast({ opens: true }), kept], [{ set: { props: { overlay: true } } }, { click: 'toast-title' }, { click: 'toast-dismiss' }, { set: { props: { overlay: false } } }, { click: 'under' }], { overlay: false }),
  toasts('one after the other', [], [put({ toasts: [toast()] }), { wait: 1000 }, put({ toasts: [toast({ title: 'Two' })] }), put({ toasts: [toast({ title: 'Three' }), toast({ title: 'Four' }), toast({ title: 'Five' }), toast({ title: 'Six' })] }), { wait: 3000 }, { wait: 1100 }]),
  toasts('in a window of its own', [toast({ title: 'A title that is so long that it needs a second line in a card that is this wide' })], [], { bottomOffsetPx: 12 }),
];

// The announcements.
const long = 'A line that says a lot. '.repeat(12);
const NEWS = [
  news('a', 'The latest', null, {
    publishedAt: before(NOW, 2), links: [{ label: 'Notes', url: 'https://example.com/notes' }, { label: 'Play', url: 'https://example.com/play' }],
    sections: [{ heading: 'One', body: 'Text *here*', links: [{ label: 'More', url: 'https://example.com/more' }] }, { heading: 'Only a heading' }, { body: 'Only text' }],
  }),
  news('b', 'Unread', null, { body: `${long}\nsecond line\n\nanother paragraph` }, before(NOW, 9)),
  news('c', 'Read', '2026-10-02T09:00:00.000Z', { body: '# Title\n**bold** _under_ `code` [text](https://example.com) and [open]' }, before(NOW, 0.01)),
];
const PAGES: Walk[] = [
  walk('news', 'read and opened', { news: NEWS, newsOpen: true }, [
    { click: 'announcement-link' }, { click: 'announcement-link@2' }, { click: 'announcement-card-toggle' }, { click: 'announcement-card-toggle@1' }, { click: 'announcement-card-toggle' }, { click: 'announcement-card-toggle' }, { scroll: ['announcements-scroll', 200] },
  ]),
  walk('news', 'one more comes', { news: NEWS.slice(1), newsOpen: true }, [put({ news: NEWS }), put({ news: [] }), put({ config: { statusBarVisible: false } })]),
  walk('news', 'Escape', { news: NEWS, newsOpen: true, settingsOpen: true }, [{ key: 'Escape' }, put({ settingsOpen: false }), { key: 'a' }, { key: 'Escape' }]),
  walk('news', 'none', { newsOpen: true }, []),
];

// The welcome screen.
const CLAUDE = agent('claude', 'Claude Code', { version: '2.1.0', authenticated: true });
const REST = ['goose', 'gemini', 'aider', 'codex', 'kimi'].map((name) => missing(name, name));
const ready: LayoutState = { appVersion: '0.74.0', agentListLoaded: true, gitInfo: git(), agentList: [CLAUDE, ...REST] };
const TOGGLE = 'welcome-setup-toggle';
const FRAMES = [['rest', rest], ['blink', blink], ['wave', wave]];
const welcome = (name: string, state: LayoutState, steps: Step[], more: Partial<Walk> = {}) => walk('welcome', name, state, steps, { props: { height: 940, mascotFrames: FRAMES }, ...more });
const agents = (after: number, list = [CLAUDE]) => ({ 'git.detect': { ok: git({ version: '2.48.0' }), after }, 'agents.list': { ok: list, after } });
const WELCOME: Walk[] = [
  welcome('the setup by hand', ready, [{ click: TOGGLE }, { click: 'text:Show all 6 agents' }, { click: 'text:Install' }, { click: TOGGLE }, { click: TOGGLE }]),
  welcome('its links', ready, [...tip('welcome-setup-guide'), { click: 'welcome-setup-guide' }, ...tip('welcome-pair-phone'), { click: 'welcome-pair-phone' }]),
  welcome('looks once more', ready, [{ click: TOGGLE }, ...tip('welcome-refresh'), { click: 'welcome-refresh' }, { wait: 500 }, { wait: 400 }], { answers: agents(100) }),
  welcome('looks once more, for longer', ready, [{ click: TOGGLE }, { click: 'welcome-refresh' }, { wait: 900 }, { wait: 700 }], { answers: agents(1500) }),
  welcome('a look that fails', ready, [{ click: TOGGLE }, { click: 'welcome-refresh' }, { wait: 900 }], { answers: { ...agents(100), 'git.detect': { error: 'No git' } } }),
  welcome('an answer comes', { appVersion: '0.74.0' }, [{ click: TOGGLE }, { click: 'welcome-open-project' }, put({ gitInfo: git() }), put(ready)]),
  welcome('nothing is there', { ...ready, gitInfo: NO_GIT, agentList: REST }, [{ click: TOGGLE }, { click: TOGGLE }, { click: 'text:Install' }, { click: 'text:Install@1' }, put({ gitInfo: git() }), put(ready)]),
  welcome('one to sign in to', { ...ready, agentList: [...REST, signedOut('kimi', 'Kimi Code')] }, [{ click: 'welcome-agent-kimi-copy-login' }, { wait: 1000 }, { click: 'welcome-agent-kimi-copy-login' }, { wait: 1500 }, { wait: 600 }]),
  welcome('one signed in and one not', { ...ready, agentList: [CLAUDE, signedOut('kimi', 'Kimi Code')] }, [
    { click: TOGGLE }, ...tip('welcome-agent-kimi-copy-login'), { moveOn: 'welcome-agent-kimi-copy-login' }, { wait: 500 }, { click: 'welcome-agent-kimi-copy-login' }, { wait: 2100 },
  ]),
  welcome('an old git', { ...ready, gitInfo: git({ version: '2.10.0', meetsMinimum: false }) }, [{ click: TOGGLE }]),
  welcome('opens a project', ready, [{ click: 'welcome-open-project' }]),
];

// A restart of a development build, and a part that fails.
const RESTART = 'dev-restart-confirm';
const working: LayoutState = { project: P, sessions: [session()], sessionActivity: { 'session-1': 'thinking' } };
const REST_OF_IT: Walk[] = [
  walk('restart', 'nobody works', { project: P }, [{ key: 'Mod+Shift+F5' }], { answers: { 'app.restart': { ok: null } } }),
  walk('restart', 'an agent works', working, [{ key: 'Mod+Shift+F5' }, { key: 'Mod+Shift+F5' }, { click: 'text:Cancel' }, { wait: 400 }, { key: 'Mod+Shift+F5' }, { click: 'text:Restart' }, { wait: 400 }], { answers: { 'app.restart': { ok: null } } }),
  walk('restart', 'two work, and Escape', { ...working, sessions: [session(), session({ id: 'b', taskId: 'b' })], sessionActivity: { 'session-1': 'thinking', b: 'thinking' } }, [{ key: 'Mod+Shift+F5' }, { key: 'Escape' }, { wait: 400 }]),
  walk('restart', 'one that waits for the user', { ...working, sessionActivity: { 'session-1': 'idle' } }, [{ key: 'Mod+Shift+F5' }, { set: { props: { gone: true } } }, { key: 'Mod+Shift+F5' }], { answers: { 'app.restart': { ok: null } } }),
  ...['sidebar', 'title-bar', 'search'].map((surface) => walk('surface', surface, {}, [
    { set: { props: { breaks: true } } }, { click: 'panel-error-retry' }, ...(surface === 'search' ? [{ click: 'panel-error-dismiss' }] : []), { set: { props: { breaks: false } } }, { click: 'panel-error-retry' },
  ], { props: { surface } })),
];

export const LAYOUT_WALKS: Walk[] = [...RAILS, ...BARS, ...TOASTS, ...PAGES, ...WELCOME, ...REST_OF_IT];
