// The walks through the Artifacts view of a task's window: the overview, an open artifact on its canvas, a link that
// opens, and the agent under them. The cases are those of `tests/ui/artifacts-view.spec.ts` and of
// `tests/ui/artifacts-image-message-outcomes.spec.ts`. `guest.ts` is the page in each `<webview>`.
import type { Answers, State, Step, Walk } from '../../../../../../scripts/port-walk';
import type { LocalArtifact, LocalArtifactVersion, TaskArtifact } from '../../../../../../src/shared/types';
import { artifact, link, original, project } from '../../fixtures/record/samples';
import type { GuestAnswers, GuestSays } from './guest';

const day = (number: number) => `2026-12-0${number}T09:00:00.000Z`;
const figma = 'https://www.figma.com/design/k1/Login-flow';
const other = 'https://wiki.example.com/spec';
const claude = 'https://claude.ai/public/artifacts/0b1c2d3e-4f50-6172-8394-a5b6c7d8e9f0';
const PICTURE = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
const PNG = { name: 'shot.png', type: 'image/png', base64: PICTURE.slice(PICTURE.indexOf(',') + 1) };
const LIVE = 'artifact-live-link-webview';

const page = (versions: number[], more: Partial<LocalArtifact> = {}) => artifact(versions, { taskId: 't1', ...more });
/** Versions an agent saved, each on its day. */
const saved = (prompts: (Partial<LocalArtifactVersion> | null)[]): Partial<LocalArtifact> => ({
  versions: prompts.map((more, index) => ({ number: index + 1, savedAt: day(Math.min(9, index + 1)), bytes: (index + 1) * 1000, ...more })) as LocalArtifactVersion[],
  nextVersion: prompts.length + 1,
});
const fromLink = (id: string, url: string, more: Partial<LocalArtifact> = {}) => page([], { id, name: `Copy ${id}`, original: original({ kind: 'web', url, file: undefined }), ...more });

const designer = { agentList: [{ name: 'claude', displayName: 'Claude Code', found: true, path: null, version: null, permissions: [], defaultPermission: 'default', publishesArtifacts: true }], artifacts: { designAgent: { agent: 'claude' } } };
const running = { id: 's', taskId: 't1', projectId: 'p1', pid: null, status: 'running', shell: 'bash', cwd: '/work', startedAt: day(1), exitCode: null, resuming: false, agentSessionId: null, accountId: null };
const usual: State = { sessionsHydrated: true, introSeen: true };

const view = (name: string, state: State, steps: Step[] = [], more: Omit<Partial<Walk>, 'props'> & { artifacts?: TaskArtifact[]; props?: Record<string, unknown> } = {}): Walk => {
  const { artifacts = [], props = {}, ...rest } = more;
  return { name: `view ${name}`, draw: 'view', width: 900, moves: true, props: { task: { id: 't1', artifacts }, ...props }, state: { ...usual, ...state }, steps, ...rest };
};
const wait: Step = { wait: 60 };
const longer: Step = { wait: 400 };
/** The browser needs its own time to read a picture, and more in a page that nobody looks at. */
const decoded: Step = { wait: 2500 };

// The overview.

const three = [
  page([1, 2], { id: 'one', updatedAt: day(4) }),
  page([1], { id: 'two', name: 'A page whose name is longer than its card can ever be, so that it is cut short', original: null, updatedAt: day(3) }),
  page([], { id: 'three', name: 'notes.pdf', original: original({ kind: 'pdf', file: 'notes.pdf' }) }),
];
const many = Array.from({ length: 14 }, (_, index) => page([1], { id: `many-${index}`, name: `Page ${index}` }));
const canvas = 'artifacts-overview-canvas';
const sending = { importId: 'i', fileName: 'recording.mp4', sentBytes: 5_000_000, totalBytes: 20_000_000, canceled: false };
const newCanvas = page([1], { id: 'new', name: 'Canvas' });
const added = (more: Answers = {}): Answers => ({ 'localArtifacts.importFile': { ok: page([], { id: 'dropped', name: 'site.zip' }) }, ...more });
const zip = { name: 'site.zip', type: 'application/zip', base64: 'UEs=' };

const overviews: Walk[] = [
  view('empty', { listed: [] }, [
    { hover: 'artifacts-view-new-canvas' }, { focus: 'artifacts-view-link-input' }, { type: figma }, { type: ' ' }, { key: 'Enter' }, { drag: 'over', on: 'artifacts-view-empty' }, { drag: 'leave', on: 'artifacts-view-empty' },
  ]),
  view('not read yet', { listed: null }),
  view('that could not be read', { listed: null, listFailed: true }),
  view('new canvas', { listed: [] }, [{ click: 'artifacts-view-new-canvas' }, { wait: 200 }], { answers: { 'localArtifacts.newCanvas': { ok: newCanvas, after: 100 } } }),
  view('no new canvas', { listed: three }, [{ click: 'artifacts-view-new-canvas' }, { wait: 200 }], { answers: { 'localArtifacts.newCanvas': { error: 'the disk is full', after: 100 } } }),
  view('empty while a file is sent', { listed: [], imports: { 'p1:t1': sending } }, [{ set: { imports: { 'p1:t1': { ...sending, sentBytes: 12_500_000 } } } }, { set: { imports: { 'p1:t1': { ...sending, canceled: true } } } }]),
  view('while a file is sent', { listed: three, imports: { 'p1:t1': sending } }, [{ click: 'artifacts-view-import-cancel' }], { answers: { 'localArtifacts.cancelImport': { ok: null } } }),
  view('while a file of unknown size is sent', { listed: three, imports: { 'p1:t1': { ...sending, totalBytes: null } } }),
  view('a dropped file', { listed: [], paths: { 'site.zip': '/work/site.zip' } }, [{ drop: [zip], on: 'artifacts-view-empty' }, wait], { answers: added() }),
  view('a dropped file with no place', { listed: [] }, [{ drop: [zip], on: 'artifacts-view-empty' }, longer], { answers: added() }),
  view('several dropped files', { listed: three, paths: { 'site.zip': '/work/site.zip', 'b.zip': '/work/b.zip' } }, [{ drop: [zip, { ...zip, name: 'b.zip' }], on: 'artifacts-view-overview' }, wait], { answers: added() }),
  view('a dropped file that fails', { listed: three, paths: { 'site.zip': '/work/site.zip' } }, [{ drop: [zip], on: 'artifacts-view-overview' }, wait], { answers: { 'localArtifacts.importFile': { error: 'This file is too large.' } } }),
  view('a pasted file', { listed: three, paths: { 'site.zip': '/work/site.zip' } }, [{ paste: [zip] }, wait], { answers: added() }),
  view('a pasted link', { listed: three }, [{ paste: 'no link' }, { paste: ` ${figma} ` }, wait]),
  view('a pasted link that is not of a tool', { listed: three }, [{ paste: other }]),
  view('a file pasted into its field', { listed: [] }, [{ focus: 'artifacts-view-link-input' }, { paste: figma }]),
  view('cards', { listed: three, stills: { 'p1:t1:one': PICTURE } }, [{ hover: 'artifacts-view-card' }, { click: 'artifacts-view-card' }, wait]),
  view('cards that are drawn', { listed: three }, [wait, { set: { listed: [page([1, 2, 3], { id: 'one', updatedAt: day(5) }), ...three.slice(1)] } }, wait], { answers: { 'localArtifacts.still': { ok: PICTURE } } }),
  view('cards that are not drawn', { listed: three }, [wait], { answers: { 'localArtifacts.still': { error: 'no window' } } }),
  view('links', { listed: [fromLink('copy', other, { versions: [], original: original({ kind: 'web', url: other, file: undefined, captured: true } as never) })] }, [
    { hover: 'artifacts-view-link-card' }, { wait: 700 }, { click: 'artifacts-view-link-card' }, wait,
  ], { artifacts: [link(other), link(figma), link(claude, { name: 'Checkout', source: 'publish' })] }),
  view('a link opens', { listed: three }, [{ click: 'artifacts-view-link-card' }, wait], { artifacts: [link(figma)] }),
  view('a link that is copied now', { listed: three, linkCopies: { [`p1:t1:${figma}`]: { status: 'copying', showsLive: false } } }, [], { artifacts: [link(figma)] }),
  view('a link that never copies', { listed: [fromLink('live', figma, { original: original({ kind: 'figma', url: figma, file: undefined }) })] }, [{ click: 'artifacts-view-card' }, wait]),
  view('copies that are taken again', { listed: [fromLink('a', other), fromLink('b', `${other}/b`), page([1], { id: 'c' })] }, [
    { wait: 200 }, { set: { listed: [fromLink('d', `${other}/d`)] } }, { wait: 200 },
  ], { answers: { 'localArtifacts.retakeOriginal': { ok: null, after: 50 } } }),
  view('a card that is taken again', { listed: [page([1], { id: 'c' })], retaking: { 'p1:t1:c': true } }),
  view('hidden', { listed: [fromLink('a', other)] }, [{ paste: figma }], { props: { showing: false } }),
  view('that comes', { listed: three }, [], { props: { motion: 'enter' } }),
  view('that goes', { listed: three }, [], { props: { motion: 'exit' } }),
  // With no answer yet about the introduction, nobody can say whether it was seen, so it is not shown.
  { ...view('while the settings are read', { listed: three }), state: { sessionsHydrated: true, listed: three } },
  view('with its introduction', { listed: three, introSeen: false }, [{ hover: 'artifacts-intro-dismiss' }, { key: 'Escape' }, wait]),
  view('with its introduction, dismissed', { listed: three, introSeen: false }, [{ click: 'artifacts-intro-dismiss' }, wait], { answers: { 'config.set': { ok: { persisted: true } } } }),
  view('back and forward by the mouse', { listed: [page([1, 2])], artifactsSelected: { t1: 'art-1' } }, [
    { release: 'artifacts-view', button: 3 }, wait, { release: 'artifacts-view', button: 3 }, { release: 'artifacts-view', button: 4 }, wait, { release: 'artifacts-view', button: 4 },
  ]),
];

const canvases: Walk[] = [
  view('canvas wheel', { listed: many }, [
    { wheel: [0, 120], on: canvas }, { wheel: [0, -120], on: canvas, mod: true }, { wheel: [0, -120], on: canvas, mod: true }, { wheel: [60, 60], on: canvas }, { wheel: [-9000, -9000], on: canvas }, { wheel: [0, 400], on: canvas, mod: true },
  ]),
  view('canvas drag', { listed: many }, [
    { wheel: [0, -240], on: canvas, mod: true }, { down: canvas, button: 0 }, { moveTo: [2, 2], on: canvas }, { moveTo: [-60, -80], on: canvas }, { moveTo: [-90, -40], on: canvas }, { up: true, on: canvas },
    { down: canvas, button: 1 }, { moveTo: [50, 50], on: canvas }, { moveTo: [60, 60], on: canvas, isFree: true }, { moveTo: [90, 90], on: canvas },
  ]),
  view('canvas drag between pixels', { listed: many }, [
    { wheel: [0, -240], on: canvas, mod: true }, { down: canvas, button: 0 }, { moveTo: [-60.4, -80.6], on: canvas }, { moveTo: [-61.2, -81.3], on: canvas }, { moveTo: [-62.9, -82.7], on: canvas }, { up: true, on: canvas },
  ]),
  view('canvas buttons', { listed: many }, [{ click: 'artifact-zoom-percent' }, longer, { click: 'artifact-fit-view' }, longer]),
  view('canvas keys', { listed: many }, [
    { key: '3' }, longer, { key: '5' }, longer, { key: '5' }, longer, { key: 'Mod+=' }, { key: 'Mod+-' }, { key: 'Mod+-' }, { key: 'Mod+0' }, longer, { key: '5', repeats: true }, longer,
  ]),
  view('canvas keys of another', { listed: many }, [{ key: '3' }, { key: 'Mod+=' }, longer], { props: { ownsKeys: false } }),
  view('canvas low', { listed: many }, [longer], { props: { height: 240 } }),
  view('canvas narrow', { listed: three }, [longer], { width: 420 }),
  view('canvas goes to the card that Tab reaches', { listed: many }, [{ tabTo: 'artifacts-view-card@13' }, longer, { tabTo: 'artifacts-view-card' }, longer], { props: { height: 240 } }),
  view('canvas gets more', { listed: three }, [{ set: { listed: many } }, longer]),
];

// An open artifact.

const urls: Answers = { 'localArtifacts.urls': { ok: { viewerUrl: 'http://127.0.0.1:9/viewer/k/index.html', rawBaseUrl: 'http://127.0.0.1:9/raw/k/' } } };
const says = (...said: GuestSays[]): Step => ({ set: { guestSays: said } });
const tells = (...events: Record<string, unknown>[]): Step => says(...events.map((viewer) => ({ viewer })));
const ready = says({ event: 'dom-ready' });
const loaded = tells({ type: 'loaded', version: 2, kind: 'page', boards: 1 });
const opened: Step[] = [wait, ready, wait, loaded, wait];
const detail = (name: string, held: LocalArtifact, steps: Step[], more: Partial<Walk> & { with?: State; guest?: GuestAnswers; props?: Record<string, unknown>; artifacts?: TaskArtifact[] } = {}): Walk => {
  const { with: state = {}, guest, answers = {}, ...rest } = more;
  const guestAnswers = guest ? { guestAnswers: guest } : {};
  return view(name, { ...designer, listed: [held], artifactsSelected: { t1: 'art-1' }, ...guestAnswers, ...state }, [...opened, ...steps], { answers: { ...urls, ...answers }, ...rest });
};
const two = page([1, 2]);

const frames: Walk[] = [
  detail('open', two, [tells({ type: 'view', x: 12, y: 30, zoom: 0.5, fit: 'width' }), wait, tells({ type: 'moving' }, { type: 'view', x: 4, y: 3, zoom: 1.25 }), wait, tells({ type: 'back' }), wait]),
  detail('open on its place', two, [ready, wait], { with: { artifactsPlace: { t1: { artifactId: 'art-1', x: 5, y: 6, zoom: 0.75, fit: 'view' } } } }),
  view('open with no address', { ...designer, listed: [two], artifactsSelected: { t1: 'art-1' } }, [wait], { answers: { 'localArtifacts.urls': { error: 'no server' } } }),
  view('open with a wrong address', { ...designer, listed: [two], artifactsSelected: { t1: 'art-1' } }, [wait], { answers: { 'localArtifacts.urls': { ok: { viewerUrl: 'no address', rawBaseUrl: '' } } } }),
  ...(['not_found', 'bad_manifest', 'no_token', 'load_failed'] as const).map((reason) => detail(`open fails with ${reason}`, two, [
    loaded, wait, tells({ type: 'failed', version: 2, reason, detail: null }), wait,
  ], { guest: { show: { ok: false, reason, detail: 'line 3' } } })),
  detail('open throws', two, [], { guest: { show: { error: 'gone' } } }),
  detail('open throws on another page', two, [], { guest: { show: { error: 'gone' }, presence: 'other_page' } }),
  detail('open throws with no script', two, [], { guest: { show: { error: 'gone' }, presence: 'missing' } }),
  detail('page fails to load', two, [
    says({ event: 'did-fail-load', with: { errorCode: -3, isMainFrame: true } }), says({ event: 'did-fail-load', with: { errorCode: -105, isMainFrame: false } }), says({ event: 'did-fail-load', with: { errorCode: -105, isMainFrame: true } }),
  ]),
  detail('page loads again', two, [tells({ type: 'view', x: 1, y: 2, zoom: 2 }), wait, ready, wait]),
  detail('new version', two, [{ set: { listed: [page([1, 2, 3])] } }, wait, { set: { artifactsShowVersion: { t1: { artifactId: 'art-1', version: 1 } } } }, wait, { set: { listed: [page([1, 2, 3, 4])] } }, wait]),
  detail('asked for one that is gone', two, [{ set: { artifactsShowVersion: { t1: { artifactId: 'art-1', version: 7 } } } }, wait, { set: { artifactsShowVersion: { t1: { artifactId: 'art-1', version: 'original' } } } }, wait]),
  detail('is deleted meanwhile', two, [{ set: { listed: [] } }, wait]),
  view('no version left', { ...designer, listed: [page([], { original: null })], artifactsSelected: { t1: 'art-1' } }, [wait], { answers: urls }),
  detail('pdf', page([], { name: 'notes.pdf', original: original({ kind: 'pdf', file: 'notes.pdf' }) }), [{ key: '1' }, { key: '3' }]),
  detail('only its original', page([]), [{ click: 'artifacts-view-edit' }, wait], { answers: { 'localArtifacts.send': { ok: { outcome: 'sent', sessionId: 's' }, after: 100 } } }),
  detail('edit fails', page([]), [{ click: 'artifacts-view-edit' }, wait], { answers: { 'localArtifacts.send': { error: 'no agent is there', after: 30 } } }),
  detail('edit is held', page([]), [{ click: 'artifacts-view-edit' }, wait], { answers: { 'localArtifacts.send': { ok: { outcome: 'held', sessionId: null }, after: 30 } } }),
  detail('first version is built', page([]), [{ set: { listed: [page([1])] } }, wait, { set: { building: {} } }, wait], {
    with: { sessions: [running], building: { 'p1:t1': { sessionId: 's', artifactId: 'art-1', latestAtSend: null, startedAt: Date.parse(day(5)) } } },
  }),
  detail('next version is built', two, [{ hover: 'artifact-version-chip' }, { wait: 700 }], {
    with: { sessions: [running], building: { 'p1:t1': { sessionId: 's', artifactId: 'art-1', latestAtSend: 2, startedAt: Date.parse(day(5)) } } },
  }),
  detail('build whose agent ended', two, [], {
    with: { sessions: [{ ...running, status: 'exited' }], building: { 'p1:t1': { sessionId: 's', artifactId: 'art-1', latestAtSend: 2, startedAt: Date.parse(day(5)) } } },
  }),
  detail('no agent', two, [{ click: 'artifact-choose-agent' }], { with: { artifacts: {} } }),
  detail('open with the agent of the task', two, [], { with: { artifacts: {}, sessions: [running], projects: [project('p1')] } }),
  view('open but hidden', { ...designer, listed: [two], artifactsSelected: { t1: 'art-1' } }, [wait], { answers: urls, props: { showing: false } }),
  detail('narrow', two, [], { width: 520 }),
  detail('tools', two, [
    { click: 'artifact-tool-select' }, { click: 'artifact-tool-select' }, { key: '1' }, { key: '1' }, { key: '2' }, { key: '2', repeats: true }, tells({ type: 'tool', tool: 'draw' }), wait, tells({ type: 'live', board: 0 }), wait, tells({ type: 'live', board: null }), wait,
  ]),
  detail('zoom', two, [
    { click: 'artifact-fit-width' }, wait, { click: 'artifact-fit-view' }, wait, { click: 'artifact-zoom-percent' }, wait, { key: '4' }, wait, { key: '4' }, wait, { key: '5' }, wait, { key: '3' }, wait, { key: 'Mod+0' }, wait,
    tells({ type: 'zoomKey', zoom: 'view' }), wait, tells({ type: 'zoomKey', zoom: 'view' }), wait,
  ]),
  detail('keys set by hand', two, [], { with: { hotkeyOverrides: { 'artifacts.toolDraw': 'Mod+D', 'artifacts.fitWidth': 'W' } } }),
  detail('put away from its canvas', two, [tells({ type: 'toggleView' }), wait]),
];

// The menus of the name and of the versions.

const five = page([1, 2, 3, 4, 5], { published: { url: 'https://claude.ai/code/artifact/a1', version: 4, publishedAt: day(4) } as never });
const chip = 'artifact-version-chip';
const confirms = 'artifact-delete-confirm-confirm';
const removed: Answers = { 'localArtifacts.deleteVersion': { ok: null }, 'localArtifacts.deletePreviousVersions': { ok: null }, 'localArtifacts.delete': { ok: null } };
const menus: Walk[] = [
  detail('versions', five, [{ click: chip }, wait, { hover: 'artifact-version-delete' }, { wait: 700 }, { key: 'Escape' }, wait, { click: chip }, wait, { press: 'page' }, wait]),
  detail('versions pick', five, [{ click: chip }, wait, { click: 'css:[data-testid="artifact-version-row"] [role="menuitem"]@2' }, wait, { click: chip }, wait, { click: 'artifact-version-original' }, wait, { click: chip }, wait]),
  detail('version deleted', five, [{ click: chip }, wait, { click: 'artifact-version-delete@1' }, wait, { key: 'Escape' }, wait, { click: 'artifact-version-delete@1' }, wait, { click: confirms }, wait], { answers: removed }),
  detail('version not deleted', five, [{ click: chip }, wait, { click: 'artifact-version-delete' }, wait, { click: confirms }, wait], { answers: { 'localArtifacts.deleteVersion': { error: 'the file is open' } } }),
  detail('previous versions deleted', five, [{ click: chip }, wait, { click: 'artifact-delete-previous' }, wait, { click: confirms }, wait], { answers: removed }),
  detail('the one previous version deleted', two, [{ click: chip }, wait, { click: 'artifact-delete-previous' }, wait, { click: 'artifact-delete-confirm-cancel' }, wait]),
  detail('name', two, [{ click: 'artifacts-view-name' }, wait, { key: 'Escape' }, wait, { click: 'artifacts-view-name' }, wait, { click: 'artifact-open-in-browser' }, wait], { answers: { 'shell.openExternal': { ok: null } } }),
  detail('long name', page([1], { name: 'A page whose name is longer than its pill can ever be, so that it has to be cut short somewhere in the middle of it' }), [{ hover: 'artifacts-view-name' }, { wait: 700 }], { width: 620 }),
  detail('not opened in the browser', two, [{ click: 'artifacts-view-name' }, wait, { click: 'artifact-open-in-browser' }, wait], { answers: { 'shell.openExternal': { error: 'no browser' } } }),
  detail('deleted', two, [{ click: 'artifacts-view-name' }, wait, { click: 'artifact-delete' }, wait, { click: confirms }, wait], { answers: removed }),
  detail('deleted with no original', page([1], { original: null }), [{ click: 'artifacts-view-name' }, wait, { click: 'artifact-delete' }, wait]),
  detail('publish', two, [{ click: 'artifact-publish' }, wait], { answers: { 'localArtifacts.publish': { ok: null, after: 100 } } }),
];

// Notes and marks.

const board = { board: 0, boardTitle: 'Home' };
const stroke = (x: number) => ({ type: 'stroke', ...board, points: [{ x, y: 10 }, { x: x + 40, y: 50 }], boardWidth: 800, boardHeight: 600 });
const pick = (pickId: number, x = 40) => ({ type: 'pick', pickId, ...board, x, y: 20, frameUrl: 'http://127.0.0.1:9/raw/k/index.html' });
const element = (selector: string, x: number) => ({ selector, text: `Text of ${selector}`, rect: { x, y: 10, width: 80, height: 30 } });
const picks = (selector: string, x = 30, after?: number): Answers => ({ 'localArtifacts.pickElement': { ok: element(selector, x), ...(after ? { after } : {}) } });
const input = 'artifact-notes-input';
const sent = (more: Record<string, unknown> = {}, after = 100): Answers => ({ 'localArtifacts.send': { ok: { outcome: 'sent', sessionId: 's', ...more }, after } });
const noted = (id: string, text: string, more: Record<string, unknown> = {}) => ({ id, text, version: 2, mark: null, ...more });
const marked = (id: string, text: string, x: number, more: Record<string, unknown> = {}) => noted(id, text, { mark: { ...board, picks: [{ rect: { x, y: 10, width: 80, height: 30 }, selector: `#${id}`, elementText: text }] }, ...more });
const pictured = (id: string) => noted(id, '', { image: { path: `/pasted/${id}.png`, thumbnail: PICTURE, width: 1200, height: 800 } });
const draft = (...notes: object[]): State => ({ artifactsNotes: { t1: { 'art-1': { notes, pending: null } } } });

const notes: Walk[] = [
  detail('stroke', two, [tells(stroke(10)), wait, tells(stroke(90)), wait, { type: 'Bluer' }, { key: 'Enter' }, wait, tells(stroke(200)), wait, { key: 'Escape' }, wait]),
  detail('stroke on another board', two, [tells(stroke(10)), wait, { type: 'Bluer' }, tells({ ...stroke(20), board: 1, boardTitle: 'Cart' }), wait]),
  detail('pick', two, [tells(pick(1)), wait, { type: 'Bigger' }, { key: 'Enter' }, wait, tells({ type: 'mark', number: 1 }), wait, { type: 'Smaller' }, { key: 'Enter' }, wait], { answers: picks('#a') }),
  detail('pick of nothing', two, [tells(pick(1)), wait, { answers: { 'localArtifacts.pickElement': { ok: null } } }, tells(pick(2)), wait], { answers: picks('#a') }),
  detail('pick withdrawn', two, [tells(pick(1)), wait, tells({ type: 'pickWithdrawn', pickId: 1 }), wait], { answers: picks('#a') }),
  detail('pick withdrawn early', two, [tells(pick(1)), tells({ type: 'pickWithdrawn', pickId: 1 }), { wait: 200 }], { answers: picks('#a', 30, 100) }),
  detail('pick missed', two, [tells(stroke(10)), wait, tells({ type: 'pickMissed' }), wait, tells(stroke(10)), wait, { type: 'Stays' }, tells({ type: 'pickMissed' }), wait]),
  detail('pick fails', two, [tells(pick(1)), wait], { answers: { 'localArtifacts.pickElement': { error: 'gone' } } }),
  detail('box', two, [tells({ type: 'box', ...board, rect: { x: 5, y: 6, width: 200, height: 100 }, frameUrl: 'http://127.0.0.1:9/raw/k/index.html' }), wait], { answers: { 'localArtifacts.pickElement': { ok: null } } }),
  detail('pick around two notes', two, [tells({ type: 'box', ...board, rect: { x: 0, y: 0, width: 400, height: 100 }, frameUrl: '' }), wait], {
    with: draft(marked('n1', 'Bluer', 10), marked('n2', 'Rounder', 120)), answers: { 'localArtifacts.pickElement': { ok: { selector: '#all', text: '', rect: { x: 0, y: 0, width: 400, height: 100 } } } },
  }),
  detail('mark while another waits', two, [tells(stroke(10)), wait, { type: 'New' }, tells({ type: 'mark', number: 1 }), wait, { type: ' ' }, { key: 'Enter' }, { key: 'Escape' }, wait], { with: draft(marked('n1', 'Bluer', 10)) }),
  detail('mark field moves', two, [tells(stroke(10)), wait, tells({ type: 'moving' }), wait, tells({ type: 'view', x: 3, y: 4, zoom: 1.5 }), wait]),
  detail('tool drops an empty mark', two, [tells(stroke(10)), wait, { click: 'artifact-tool-select' }, wait]),
  detail('mark changed to the same', two, [tells({ type: 'mark', number: 1 }), wait, { key: 'Enter' }, wait, tells({ type: 'mark', number: 1 }), wait, { key: 'Escape' }, wait], { with: draft(marked('n1', 'Bluer', 10)) }),
  detail('deleted with its notes', two, [{ click: 'artifacts-view-name' }, wait, { click: 'artifact-delete' }, wait, { click: confirms }, wait], { with: draft(marked('n1', 'Bluer', 10), noted('n2', 'Rounder')), answers: removed }),
  detail('version lands while a note is typed', two, [tells(stroke(10)), wait, { type: 'Half a' }, { set: { listed: [page([1, 2, 3])] } }, wait]),
  detail('notes', two, [
    { click: 'artifact-note-glide' }, wait, { click: 'artifact-note-glide@1' }, wait, { hover: 'css:[data-testid="artifact-note"] span.truncate' }, { wait: 700 }, { click: 'artifact-note-remove' }, wait,
  ], { with: draft(marked('n1', 'Bluer', 10), noted('n2', 'About the first', { version: 1 }), noted('n3', 'About the original', { version: 'original' }), noted('n4', 'Third'), noted('n5', 'Fourth'), pictured('n6')) }),
  detail('whole image', two, [{ hover: 'artifact-note-image' }, { wait: 700 }], { with: draft(pictured('n1')), answers: { 'clipboard.readSavedImage': { ok: PICTURE } } }),
  detail('whole image that is gone', two, [{ hover: 'artifact-note-image' }, { wait: 700 }], { with: draft(pictured('n1')), answers: { 'clipboard.readSavedImage': { error: 'gone' } } }),
  detail('message', two, [{ click: input }, { type: 'Make it\nbluer' }, { key: 'Shift+Enter' }, { key: 'Escape' }, { type: 'Rounder' }, { key: 'Enter' }, wait, { wait: 200 }], { answers: sent() }),
  detail('message kept', two, [tells({ type: 'back' }), wait, { set: { artifactsSelected: { t1: 'art-1' } } }, wait], { with: { artifactsTyped: { t1: { 'art-1': { message: 'Half a', markText: '', editing: null } } } } }),
  detail('note kept half changed', two, [], { with: { ...draft(marked('n1', 'Bluer', 10)), artifactsTyped: { t1: { 'art-1': { message: '', markText: '', editing: { noteId: 'n1', text: 'Blu' } } } } } }),
  detail('send all', two, [tells(stroke(400)), wait, { type: 'And this' }, { click: 'artifact-notes-send' }, wait, { wait: 200 }], { with: draft(marked('n1', 'Bluer', 10), noted('n2', 'Rounder')), answers: sent() }),
  detail('send by the keys', two, [{ key: 'Mod+Enter' }, wait, { wait: 200 }], { with: draft(noted('n1', 'Rounder')), answers: sent() }),
  detail('send from the canvas', two, [tells({ type: 'send' }), wait, { wait: 200 }], { with: draft(noted('n1', 'Rounder')), answers: sent() }),
  detail('send with no picture', two, [{ click: 'artifact-notes-send' }, wait, { wait: 200 }], { with: draft(noted('n1', 'Rounder')), guest: { capturePage: '', showMarks: false }, answers: sent() }),
  detail('send while one is sent', two, [{ click: 'artifact-notes-send' }, wait, { focus: input }, { type: 'One more' }, { key: 'Enter' }, wait, { wait: 400 }], { with: draft(noted('n1', 'Rounder')), answers: sent({}, 200) }),
  detail('send fails', two, [{ click: 'artifact-notes-send' }, wait, { wait: 200 }], { with: draft(noted('n1', 'Rounder'), marked('n2', 'Bluer', 10)), answers: { 'localArtifacts.send': { error: 'no agent is there', after: 100 } } }),
  detail('send is held', two, [{ click: 'artifact-notes-send' }, wait, { wait: 200 }], { with: draft(noted('n1', 'Rounder')), answers: sent({ outcome: 'held', sessionId: null }) }),
  detail('send is held with images', two, [{ click: 'artifact-notes-send' }, wait, { wait: 200 }], { with: draft(noted('n1', 'Rounder'), pictured('n2'), pictured('n3')), answers: sent({ outcome: 'held', sessionId: null, imagesNotSent: [1, 2] }) }),
  detail('send leaves an image', two, [{ click: 'artifact-notes-send' }, wait, { wait: 200 }], { with: draft(pictured('n1'), noted('n2', 'Rounder'), pictured('n3')), answers: sent({ imagesNotSent: [2] }) }),
  detail('image pasted', two, [{ click: input }, { paste: [PNG] }, decoded], { answers: { 'clipboard.saveImage': { ok: '/pasted/a.png' } } }),
  detail('image not saved', two, [{ click: input }, { paste: [PNG, PNG] }, decoded], { answers: { 'clipboard.saveImage': { error: 'the disk is full' } } }),
  detail('image that is none', two, [{ click: input }, { paste: [{ ...PNG, base64: 'UEs=' }] }, decoded]),
  detail('text pasted', two, [{ click: input }, { paste: 'words' }]),
  detail('image dropped', two, [
    { drag: 'over', on: 'artifact-notes', carries: [PNG] }, { drag: 'leave', on: 'artifact-notes' }, { drag: 'over', on: 'artifact-notes', carries: [zip] }, { drag: 'over', on: 'artifact-notes', carries: [PNG] }, { drop: [PNG], on: 'artifact-notes' }, decoded,
  ], { answers: { 'clipboard.saveImage': { ok: '/pasted/a.png' } } }),
  detail('menu of a mark', two, [
    tells({ type: 'boardMenu', board: 0, mark: 1, x: 120, y: 90 }), wait, { click: 'artifact-picture-menu-copy' }, wait, tells({ type: 'boardMenu', board: 0, mark: 1, x: 120, y: 90 }), wait, tells({ type: 'boardMenuDismiss' }), wait, tells({ type: 'boardMenu', board: 0, mark: 7, x: 1, y: 1 }), wait,
  ], { with: draft(marked('n1', 'Bluer', 10)), answers: { 'localArtifacts.copyPicture': { ok: true } } }),
  detail('board copied', two, [tells({ type: 'copyBoard', board: 1 }), wait], { answers: { 'localArtifacts.copyPicture': { ok: true } } }),
];

// The timeline.

const history = (count: number) => page([], {
  original: original({ savedAt: day(1) }),
  ...saved(Array.from({ length: count }, (_, index) => (index === 1 ? { prompt: ['Make it bluer'], promptFrom: ['owner'] } : index === 2 ? { prompt: ['Rounder', 'And with a shadow\nunder it'], promptFrom: ['owner', 'task_agent'] } : null) as never)),
});
const TIMELINE = 'artifacts-view-timeline';
const SLIDER = 'artifact-timeline-slider';
const stills: State = { stills: Object.fromEntries(['original', 1, 2, 3, 4].map((version) => [`p1:t1:art-1:${version}`, PICTURE])) };
const timelines: Walk[] = [
  detail('timeline', history(4), [
    { click: TIMELINE }, longer, { key: 'ArrowLeft' }, longer, { key: 'ArrowLeft' }, longer, { key: 'ArrowLeft', repeats: true }, longer, { key: 'ArrowRight' }, longer, { key: 'Enter' }, longer,
  ]),
  detail('timeline left', history(4), [{ click: TIMELINE }, longer, { key: 'ArrowLeft' }, longer, { key: 'Escape' }, longer]),
  detail('timeline cards', history(4), [{ click: TIMELINE }, longer, { click: 'artifact-timeline-card@1' }, longer, { rightClick: 'artifact-timeline-card@1' }, longer, { click: TIMELINE }, longer], { answers: { 'localArtifacts.still': { ok: PICTURE } } }),
  detail('timeline prompt', history(4), [{ click: TIMELINE }, longer, { click: 'artifact-timeline-card@3' }, longer, { click: 'artifact-timeline-prompt-toggle' }, longer, { click: 'artifact-timeline-card@2' }, longer, { click: 'artifact-timeline-card' }, longer, { click: 'artifact-timeline-prompt-toggle' }, longer]),
  detail('timeline prompt closed by Escape', history(4), [{ click: TIMELINE }, longer, { click: 'artifact-timeline-card@3' }, longer, { click: 'artifact-timeline-prompt-toggle' }, longer, { key: 'Escape' }, longer, { key: 'Escape' }, longer]),
  detail('timeline card by Enter', history(4), [{ click: TIMELINE }, longer, { tabTo: 'artifact-timeline-card@1' }, { key: 'Enter' }, longer]),
  detail('timeline slider', history(4), [{ click: TIMELINE }, longer, { down: SLIDER, button: 0 }, wait, { moveTo: [120, 0], on: SLIDER }, wait, { moveTo: [-900, 0], on: SLIDER }, longer, { up: true, on: SLIDER }]),
  detail('timeline of many', history(40), [{ click: TIMELINE }, longer, { key: 'ArrowLeft' }, longer]),
  detail('timeline low', history(4), [{ click: TIMELINE }, longer], { props: { height: 260 } }),
  detail('timeline from the canvas', history(4), [
    { click: TIMELINE }, longer, tells({ type: 'viewKey', key: 'left' }), longer, tells({ type: 'viewClick' }), longer, { click: TIMELINE }, longer, tells({ type: 'viewKey', key: 'escape' }), longer,
  ]),
  detail('timeline with pictures', history(4), [{ click: TIMELINE }, longer, { keys: ['ArrowLeft', 'ArrowLeft'] }, longer], { with: stills }),
  detail('timeline by the menu', history(4), [{ click: TIMELINE }, longer, { click: chip }, wait, { click: 'css:[data-testid="artifact-version-row"] [role="menuitem"]@2' }, longer]),
  detail('timeline when a version lands', history(3), [{ click: TIMELINE }, longer, { set: { listed: [history(4)] } }, longer]),
];

// Links, and the live page of one.

const copyOf = (status: string, more: Record<string, unknown> = {}): State => ({ artifactsLink: { t1: other }, linkCopies: { [`p1:t1:${other}`]: { status, ...more } } });
const jar: Answers = { 'browser.ensureJar': { ok: null }, 'localArtifacts.markLiveLinkGuest': { ok: null } };
const live = (event: string, more: Record<string, unknown> = {}): Step => says({ event, on: LIVE, with: more });
const linkOf = (name: string, state: State, steps: Step[], answers: Answers = {}, props: Record<string, unknown> = {}): Walk =>
  view(`link ${name}`, { ...designer, listed: [], ...state }, [wait, ...steps], { artifacts: [link(other, { name: 'The spec' })], answers: { ...jar, ...answers }, props });
const unopened = copyOf('unopened', { showsLive: true });
const uncovered: Step[] = [live('dom-ready'), wait, live('did-navigate'), live('did-stop-loading'), wait];
const again: Answers = { 'localArtifacts.snapshotOriginal': { ok: { outcome: 'saved', artifact: fromLink('copied', other) } } };

const links: Walk[] = [
  linkOf('is copied', copyOf('copying', { showsLive: true }), [{ hover: 'artifacts-view-back' }, { click: 'artifacts-view-back' }, wait]),
  linkOf('is copied, back by the mouse', copyOf('copying', { showsLive: true }), [{ release: 'artifacts-view', button: 3 }, wait]),
  linkOf('is saved', copyOf('saved', { artifactId: 'copied' }), [{ set: { listed: [fromLink('copied', other)] } }, wait]),
  linkOf('is saved and not there', { ...copyOf('saved', { artifactId: 'nowhere' }), listed: [two] }, []),
  linkOf('did not open and is not shown', copyOf('unopened', { showsLive: false }), []),
  linkOf('fails', { listed: [], artifactsLink: {} }, [{ click: 'artifacts-view-link-card' }, { wait: 200 }, { click: 'artifact-link-retry' }, { wait: 200 }, { click: 'artifacts-view-back' }, wait], { 'localArtifacts.snapshotOriginal': { error: 'The page did not answer.', after: 50 } }),
  linkOf('fails after it is left', { listed: [], artifactsLink: {} }, [{ click: 'artifacts-view-link-card' }, { click: 'artifacts-view-back' }, { wait: 200 }], { 'localArtifacts.snapshotOriginal': { error: 'The page did not answer.', after: 150 } }),
  linkOf('does not open', { listed: [], artifactsLink: {} }, [{ click: 'artifacts-view-link-card' }, { wait: 200 }], { 'localArtifacts.snapshotOriginal': { ok: { outcome: 'unopened' }, after: 50 } }),
  linkOf('opens', { listed: [], artifactsLink: {} }, [{ click: 'artifacts-view-link-card' }, { set: { listed: [fromLink('copied', other)] } }, { wait: 200 }], { 'localArtifacts.snapshotOriginal': { ok: { outcome: 'saved', artifact: fromLink('copied', other) }, after: 150 } }),
  linkOf('live', unopened, [...uncovered, { hover: 'artifact-live-link-chip' }, { wait: 700 }, { click: 'artifact-live-link-chip' }, wait]),
  linkOf('live, left by Escape', unopened, [...uncovered, { key: 'Escape' }, wait]),
  linkOf('live, left by Escape in its page', unopened, [...uncovered, { set: { liveLinkEscape: 12 } }, wait, { set: { liveLinkEscape: 11 } }, wait]),
  linkOf('live, left by a press', unopened, [...uncovered, { press: 'artifacts-view-back' }, wait]),
  linkOf('live, left after a move', unopened, [...uncovered, live('did-navigate'), { key: 'Escape' }, wait, { wait: 200 }], again),
  linkOf('live, left after a move in its page', unopened, [...uncovered, live('did-navigate-in-page', { isMainFrame: true }), { key: 'Escape' }, wait], again),
  linkOf('live, left after a move in a frame', unopened, [...uncovered, live('did-frame-navigate', { isMainFrame: false }), { key: 'Escape' }, wait], again),
  linkOf('live, covered until it is late', unopened, [live('dom-ready'), wait, { wait: 3100 }]),
  linkOf('live, whose jar is late', unopened, [{ wait: 3100 }], { 'browser.ensureJar': { ok: null, after: 9000 } }),
  detail('live page', fromLink('art-1', other), [tells({ type: 'live', board: 0 }), wait, ...uncovered, { set: { listed: [fromLink('art-1', other, { original: original({ kind: 'web', url: other, file: undefined, savedAt: day(5), captured: true } as never) })] } }, wait, { click: 'artifact-live-link-chip' }, wait], { answers: { ...jar, 'localArtifacts.retakeOriginal': { ok: null } } }),
];

// The agent under the view.

const design = { ...running, designAgentFor: 't1', designAgentName: 'claude', hasUserInput: true };
const HANDLE = 'artifact-agent-drawer-handle';
const agentUnder = (name: string, state: State, steps: Step[] = [], more: Partial<Walk> & { props?: Record<string, unknown> } = {}) => view(`agent ${name}`, { ...designer, listed: three, sessionActivity: { s: 'thinking' }, ...state }, steps, more);
const usage = { model: { id: 'claude-opus', displayName: 'Opus', effort: 'high' }, contextWindow: { usedPercentage: 10, usedTokens: 1, cacheTokens: 0, totalInputTokens: 1, totalOutputTokens: 1, contextWindowSize: 200_000 }, cost: { totalCostUsd: 0, totalDurationMs: 0 } };
const agents: Walk[] = [
  agentUnder('that nobody wrote to', { sessions: [{ ...design, hasUserInput: false }] }),
  agentUnder('that waits for a yes', { sessions: [{ ...design, hasUserInput: false }], sessionActivity: { s: 'permission' } }),
  agentUnder('at work', { sessions: [{ ...design, designAgentTurnStartedAt: day(5), permissionMode: 'default' }] }, [{ hover: 'artifact-agent-drawer-turn-time' }, { wait: 700 }, { click: HANDLE }, longer, { click: HANDLE }, { wait: 500 }]),
  agentUnder('at rest', { sessions: [{ ...design, designAgentLastTurnMs: 83_000 }], sessionActivity: { s: 'idle' } }, [{ hover: 'artifact-agent-drawer-turn-time' }, { wait: 700 }]),
  agentUnder('with its model', { sessions: [design], sessionUsage: { s: usage } }),
  agentUnder('with a chosen model', { sessions: [design], artifacts: { designAgent: { agent: 'claude', model: 'opus', effort: 'max' } } }),
  agentUnder('of the task', { sessions: [running], artifacts: {}, projects: [project('p1')] }, [{ click: HANDLE }, longer]),
  agentUnder('resized', { sessions: [design] }, [
    { click: HANDLE }, longer, { down: 'artifact-agent-drawer-resize' }, { moveTo: [0, -60] }, { moveTo: [0, -900] }, { up: true }, wait, { down: 'artifact-agent-drawer-resize' }, { moveTo: [0, 900] }, { up: true }, wait,
  ], { answers: { 'config.set': { ok: { persisted: true } } } }),
  agentUnder('at a kept height', { sessions: [design], artifacts: { designAgent: { agent: 'claude' }, drawerHeight: 180 } }, [{ click: HANDLE }, longer]),
  agentUnder('that is another one now', { sessions: [design] }, [{ click: HANDLE }, longer, { set: { sessions: [{ ...design, id: 'next' }] } }, longer]),
  agentUnder('that ends', { sessions: [design] }, [{ click: HANDLE }, longer, { set: { sessions: [] } }, wait]),
];

export const walksOfViews: Walk[] = [...overviews, ...canvases, ...frames, ...menus, ...notes, ...timelines, ...links, ...agents];
