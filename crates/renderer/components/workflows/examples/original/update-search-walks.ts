/** The walks of the Updates page and of the search palette, from the cases of their `tests/ui/` specs. */
import type { Answers, State, Step, Walk } from '../../../../../../scripts/port-walk';
import type { ReleaseHistoryEntry, SearchHit, UpdateStatus } from '../../../../../../src/shared/types';
import { HOME, at, boards, config, part } from './part-walks';

const APP = '0.1.0';
const FIXES = Array.from({ length: 8 }, (_, index) => `- Fix number ${index + 1}.`).join('\n');
const PENDING_NOTES = `## Breaking changes\n- A source is removed.\n## Features\n- A new page. ([#965](https://example.invalid/pull/965))\n## Fixes\n${FIXES}\n## Other\n- Docs caught up.`;
const READY: UpdateStatus = {
  phase: 'ready', version: '0.2.0', releaseNotes: PENDING_NOTES, releaseDate: '2025-12-30T12:00:00Z', passwordRequired: false, supported: true,
};
const UP_TO_DATE: UpdateStatus = { phase: 'up-to-date', passwordRequired: false, supported: true };
const release = (version: string, day: number, body: string): ReleaseHistoryEntry => ({ version, publishedAt: `2025-12-${String(day).padStart(2, '0')}T12:00:00Z`, body });
const releases = [
  release('0.2.0', 30, PENDING_NOTES),
  release('0.1.1', 27, "## What's New\n- Older feature.\n## Bug Fixes\n- Older fix."),
  release('0.1.0', 25, '## Features\n- Running version feature.'),
  release('0.0.9', 22, '## Fixes\n- Ancient fix.'),
];
const many = [releases[0], ...Array.from({ length: 12 }, (_, index) => release(`0.1.${12 - index}`, 20 - index, '## Fixes\n- An older fix.'))];
const list = (of: ReleaseHistoryEntry[]): Answers => ({ 'updater.getReleaseHistory': { ok: { ok: true, releases: of } } });

const updates = (name: string, status: UpdateStatus, steps: Step[] = [], more: { answers?: Answers; updater?: object; state?: State } = {}): Walk => (
  part('UpdatesPage')(name, {}, [{ wait: 50 }, ...steps], {
    answers: { ...list(releases), ...more.answers }, state: { appVersion: APP, updater: { pageOpen: true, status, ...more.updater }, ...more.state },
  })
);
const now = (status: UpdateStatus): Step => ({ set: { updater: { status } } });
const blocked = (what: object): UpdateStatus => ({ ...READY, phase: 'blocked', blocked: { message: 'No graphical password prompt, such as pkexec, is installed.', ...what } });
const COMMAND = 'sudo apt install /home/dev/.cache/kangentic-updater/pending/kangentic_0.2.0_amd64.deb';
const done = { ok: null };

const updatesPage: Walk[] = [
  updates('an update that is ready', READY, [
    { click: 'release-section-show-more' }, { click: 'css:[data-testid="updates-hero"] a' }, { click: 'release-full-notes-link' }, { hover: 'updates-restart' }, { wait: 500 },
    { click: 'updates-restart' },
  ], { answers: { 'updater.installUpdate': { ok: 'restarting' }, 'shell.openExternal': done } }),
  updates('earlier releases open and fold', READY, [
    { hover: 'earlier-release-toggle' }, { click: 'earlier-release-toggle' }, { click: 'earlier-release-toggle@2' }, { click: 'release-full-notes-link@1' }, { click: 'earlier-release-toggle' },
    { scroll: ['updates-scroll', 9999] }, { answers: { 'shell.openExternal': { ok: null } } }, { click: 'older-releases-link' },
  ], { answers: { 'shell.openExternal': { error: 'No browser' } } }),
  updates('one button through every phase', { ...READY, phase: 'up-to-date' }, [
    { focus: 'updates-check' }, now({ ...READY, phase: 'checking' }), now(READY), now({ ...READY, phase: 'waiting', waitingAgentCount: 1 }), now({ ...READY, passwordRequired: true }), now(READY),
  ]),
  updates('an update that waits for agents', { ...READY, phase: 'waiting', waitingAgentCount: 2 }, [
    { hover: 'updates-cancel-restart' }, { click: 'updates-cancel-restart' }, now({ ...READY, phase: 'waiting', waitingAgentCount: 1 }), now({ ...READY, phase: 'waiting' }), now(READY),
  ], { answers: { 'updater.cancelInstall': { error: 'It is too late' } } }),
  updates('an update that asks for a password', { ...READY, passwordRequired: true }, [{ moveOn: 'updates-restart' }, { wait: 500 }, { click: 'updates-restart' }, { wait: 50 }], {
    answers: { 'updater.installUpdate': { error: 'The password was wrong' } },
  }),
  updates('an install that is blocked, with a command', blocked({ installCommand: COMMAND }), [{ hover: 'updates-copy-command' }, { click: 'updates-copy-command' }, { wait: 50 }]),
  updates('a command that cannot be copied', blocked({ installCommand: COMMAND, downloadUrl: 'https://example.invalid/kangentic.deb' }), [
    { click: 'updates-copy-command' }, { wait: 50 }, { click: 'updates-download-link' },
  ], { answers: { 'clipboard.writeText': { error: 'No access' } } }),
  updates('an install that is blocked and says only why', blocked({})),
  updates('up to date', UP_TO_DATE, [{ hover: 'updates-check' }, { click: 'updates-check' }, { wait: 200 }], { answers: { 'updater.checkForUpdate': { ok: null, after: 150 } } }),
  updates('a check that fails', UP_TO_DATE, [{ click: 'updates-check' }, { wait: 50 }], { answers: { 'updater.checkForUpdate': { error: 'No network' } } }),
  updates('the switch of automatic updates', UP_TO_DATE, [{ click: 'updates-auto-update-switch' }, { wait: 50 }, { focus: 'updates-auto-update-switch' }, { key: 'Space' }, { wait: 50 }], {
    answers: { 'config.set': { ok: { persisted: true } } },
  }),
  updates('the switch that cannot be saved', UP_TO_DATE, [{ click: 'updates-auto-update-switch' }, { wait: 50 }], { answers: { 'config.set': { error: 'The disk is full' } } }),
  updates('the switch is off', UP_TO_DATE, [], { state: { config: config({ autoUpdate: false, statusBarVisible: false }) } }),
  updates('Escape closes the page', READY, [{ press: 'page' }, { key: 'Escape' }]),
  updates('Escape is for the settings first', READY, [{ press: 'page' }, { key: 'Escape' }, { set: { settingsOpen: false } }, { key: 'Escape' }], { state: { settingsOpen: true } }),
  updates('ten of the twelve releases before', READY, [{ scroll: ['updates-scroll', 9999] }], { answers: list(many) }),
  updates('the releases load', READY, [{ wait: 200 }], { answers: { 'updater.getReleaseHistory': { ok: { ok: true, releases }, after: 200 } } }),
  updates('the releases cannot be loaded', READY, [{ click: 'older-releases-link' }], { answers: { 'updater.getReleaseHistory': { ok: { ok: false } } } }),
  updates('the question for the releases fails', READY, [], { answers: { 'updater.getReleaseHistory': { error: 'No network' } } }),
  updates('the first start of a new version', { phase: 'idle', passwordRequired: false, supported: true }, [now({ ...UP_TO_DATE, phase: 'checking' }), now(UP_TO_DATE)], {
    updater: { landing: true, previousVersion: '0.0.8', expandedVersions: ['0.0.9'] },
  }),
  updates('the notes that came with a version with no list', { phase: 'idle', passwordRequired: false, supported: true }, [], { answers: { 'updater.getReleaseHistory': { ok: { ok: false } } } }),
  updates('a version that nothing is known of', UP_TO_DATE, [], { state: { appVersion: null } }),
  updates('a version that is on its way', { ...READY, phase: 'downloading' }, [now({ phase: 'downloading', version: '0.1.1', passwordRequired: false, supported: true }), now({ phase: 'checking', passwordRequired: false, supported: true })]),
  updates('a build with no updates', { phase: 'idle', passwordRequired: false, supported: false }),
  updates('a release with no notes', { ...READY, version: '0.3.0', releaseNotes: '', releaseDate: undefined }),
  updates('notes with headings of their own', { ...READY, releaseNotes: 'Before any heading.\n## Speed\n- Faster `start`.\n- **Bold** word.\n## Fixes\n- One.' }),
];

// The search.
const TASK = 'task-search-1';
const found = (from: number, to: number, snippet: string) => ({ projectId: HOME, projectName: 'sample', snippet, matchStart: from, matchEnd: to });
const taskHit = (more: object = {}): SearchHit => ({
  kind: 'task', ...found(10, 14, 'Task with auth in title'), taskId: TASK, displayId: 7, taskTitle: 'Task with auth in title', archived: false, snippetField: 'title', ...more,
});
const conversation = (more: object = {}): SearchHit => ({
  kind: 'conversation', ...found(20, 24, 'We reworked the auth flow to refresh tokens'), taskId: TASK, taskTitle: 'Task with auth in title', sessionId: 'sess-search-1', agentName: 'Claude Code',
  chunkId: 42, turnUuid: 'turn-uuid-abc', turnKind: 'assistant', turnTs: Date.parse(at(3)), score: 0.9, matchKind: 'lexical', sessionActive: false, matchCount: 1, ...more,
} as SearchHit);
const event: SearchHit = {
  kind: 'session_event', ...found(10, 14, 'Read: src/auth/login.ts'), taskId: TASK, taskTitle: 'Task with auth in title', sessionId: 'sess-search-1', agentName: 'Claude Code',
  eventTs: Date.parse(at(2)), eventKey: 'sess-search-1-1', eventType: 'tool_start',
};
const backlogHit: SearchHit = { kind: 'backlog', ...found(12, 16, 'Investigate auth flow'), backlogId: 'backlog-1', backlogTitle: 'Investigate auth flow', snippetField: 'title' };
const projectHit: SearchHit = { kind: 'project', ...found(0, 6, 'sample'), projectPath: 'C:\\Users\\dev\\sample', location: 'local' };
const hits = [event, conversation(), projectHit, taskHit(), backlogHit];
const says = (of: SearchHit[], after?: number): Answers => ({ 'search.everything': { ok: of, after } });

/** The graph's store keeps a read that never ends from one walk to the next, so main answers it. */
const GRAPH: Answers = { 'knowledgeGraph.graphSnapshot': { ok: null }, 'knowledgeGraph.graphProjects': { ok: [] } };
const search = (name: string, steps: Step[], answers: Answers = says(hits), state: State = {}): Walk => part('SearchPalette')(name, {}, [{ wait: 200 }, ...steps], { answers: { ...GRAPH, ...answers }, state });
const type = (text: string): Step[] => [{ type: text }, { wait: 260 }];
const GONE = { wait: 300 };
const row = (kind: string, place = 0) => `css:[data-result-kind="${kind}"]@${place}`;
const words = ['user', 'tool_result', 'system', 'mixed'];

const palette: Walk[] = [
  search('the palette opens and Escape closes it', [{ hover: 'search-palette-close' }, { key: 'Escape' }, GONE]),
  search('the palette closes by its button', [{ click: 'search-palette-close' }, GONE]),
  search('a press beside the palette closes it', [{ click: 'search-palette' }, GONE]),
  search('a press that starts in the palette keeps it', [{ down: 'search-palette-input' }, { up: true, on: 'search-palette' }, GONE]),
  search('hits of every kind', [...type('auth'), { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowUp' }]),
  search('the pointer picks a hit', [...type('auth'), { hover: row('backlog') }, { hover: 'search-palette-ask' }]),
  search('the number of a ticket', type('  #42 '), says([taskHit({ displayId: 42, archived: true })])),
  search('Enter opens a task', [...type('auth'), { key: 'ArrowDown' }, { key: 'Enter' }, GONE]),
  search('Enter on the project that is open', [...type('auth'), { key: 'Enter' }, GONE], says(hits), { updater: { pageOpen: true } }),
  search('a hit in the backlog', [...type('auth'), { click: row('backlog') }, GONE]),
  search('a hit in what an agent did', [...type('auth'), { click: row('session_event') }, GONE]),
  search('a hit in a conversation that ended', [...type('auth'), { click: row('conversation') }, GONE]),
  search('a hit in a conversation that runs', [...type('auth'), { click: row('conversation') }, GONE], says([conversation({ sessionActive: true })])),
  search('conversations of every sort', type('auth'), says([
    conversation({ matchKind: 'semantic', matchStart: 0, matchEnd: 0 }), conversation({ matchKind: 'hybrid', matchCount: 4 }), conversation({ taskId: null, turnUuid: null, turnTs: null }),
    ...words.map((turnKind) => conversation({ turnKind, matchCount: 2 })),
  ])),
  search('what a mark of a conversation says', [...type('auth'), { hover: 'css:[aria-label="Matched by meaning"]' }, { wait: 500 }], says([conversation({ matchKind: 'semantic', matchStart: 0, matchEnd: 0 })])),
  search('nothing is found', [...type('how many adapters did we add'), { click: 'text:All projects' }, { wait: 50 }, { key: 'Enter' }, GONE], says([])),
  search('the question goes to the graph', [...type('auth'), { click: 'search-palette-ask' }, GONE], says(hits), { updater: { pageOpen: true } }),
  search('the question before its search', [{ type: 'why' }, { key: 'Enter' }, GONE]),
  search('the graph is in a window of its own', [...type('auth'), { click: 'search-palette-ask' }, GONE], says(hits), { popOut: { openInstanceKeys: { 'knowledge-graph': true } } }),
  search('an answer that takes its time', [...type('auth'), { wait: 300 }, { key: 'ArrowDown' }, ...type(' flow'), { wait: 300 }, { key: 'Mod+a' }, { type: '' }, { wait: 260 }], says(hits, 300)),
  search('an answer to a question before', [...type('auth'), { answers: says([backlogHit], 20) }, { type: ' flow' }, { wait: 260 }, { wait: 300 }], says(hits, 500)),
  search('a search that fails', [...type('auth'), { answers: { 'search.everything': { error: 'The index is locked' } } }, ...type(' flow'), { wait: 50 }]),
  search('a search that fails at first', [...type('auth'), { wait: 50 }], { 'search.everything': { error: 'The index is locked' } }),
  search('no project is open', [...type('auth'), { key: 'Enter' }, GONE], says(hits), { projects: { projects: [], currentProject: null } }),
  search('letters of two units', type('auth'), says([taskHit({ snippet: '\u{1F512} auth \u{1F511} flow', matchStart: 3, matchEnd: 7 })])),
];

// Hits of another project, which opens first.
const there = (hit: SearchHit): SearchHit => ({ ...hit, projectId: boards[1].id, projectName: boards[1].name });
const opens: Answers = { 'projects.open': { ok: null, after: 100 } };
const fails: Answers = { 'projects.open': { error: 'The folder is locked' } };
const gone: Answers = { 'projects.open': { error: `Error invoking remote method 'project:open': Error: PROJECT_NOT_FOUND:${boards[1].id}` }, 'projects.list': { ok: [boards[0]] }, 'projects.getCurrent': { ok: boards[0] } };
const far = (name: string, hit: SearchHit, answers: Answers): Walk => search(name, [...type('auth'), { click: 'search-palette-result' }, { wait: 50 }, GONE], { ...says([there(hit)]), ...answers }, { updater: { pageOpen: true } });
const elsewhere: Walk[] = [
  far('a task of another project', taskHit(), opens),
  far('a task of a project that does not open', taskHit(), fails),
  far('a task of a project that is gone', taskHit(), gone),
  far('what an agent did in another project', event, opens),
  far('what an agent did in a project that does not open', event, fails),
  far('a conversation of another project', conversation(), opens),
  far('a conversation of a project that does not open', conversation(), fails),
  far('a running conversation of another project', conversation({ sessionActive: true }), opens),
  far('a running conversation of a project that does not open', conversation({ sessionActive: true }), fails),
  far('the backlog of another project', backlogHit, opens),
  far('the backlog of a project that does not open', backlogHit, fails),
  far('another project', projectHit, opens),
  far('a project that does not open', projectHit, fails),
];

export const updateSearchWalks: Walk[] = [...updatesPage, ...palette, ...elsewhere];
