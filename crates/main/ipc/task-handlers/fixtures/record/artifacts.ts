// The Artifacts view of a task.
import { announceArtifactsChanged } from '../../../../../../src/main/artifacts/artifact-linking';
import { designAgentPublishing, designAgentSessionFor, registerDesignAgentLifecycle, warmDesignAgent } from '../../../../../../src/main/artifacts/design-agent';
import { registerDesignGuideDelivery } from '../../../../../../src/main/artifacts/design-guide-delivery';
import { removeArtifactParts, servedViewerUrl } from '../../../../../../src/main/artifacts/local/artifact-actions';
import { sendArtifactMessage } from '../../../../../../src/main/artifacts/local/artifact-delivery';
import { originalFromAnyLink, originalFromFile, originalFromPath } from '../../../../../../src/main/artifacts/local/artifact-originals';
import { activeArtifactPublisher } from '../../../../../../src/main/artifacts/local/artifact-publish';
import { artifactPicture, artifactStill } from '../../../../../../src/main/artifacts/local/artifact-still';
import { imagePng } from '../../../../../../src/main/artifacts/local/image-png';
import { forgetLiveLinkGuest, isLiveLinkGuest } from '../../../../../../src/main/artifacts/local/live-link-guests';
import { artifactPlaceFor, artifactStoreFor, drawingsFsFor, localArtifactEvents, refreshLocalArtifactIndex } from '../../../../../../src/main/artifacts/local/local-artifact-service';
import { publishButtonsShown } from '../../../../../../src/main/artifacts/local/publish-buttons-shown';
import { buildPublish } from '../../../../../../src/main/artifacts/local/publish-build';
import { projectDbs } from '../../../../../../src/main/db/database';
import * as handlers from '../../../../../../src/main/ipc/handlers/local-artifacts';
import { withTaskLock } from '../../../../../../src/main/ipc/task-lifecycle-lock';
import { broadcast } from '../../../../../../src/main/pop-out/window-broadcast';
import type { LocalArtifact } from '../../../../../../src/shared/types';
import { contextOf, Fake, openDatabases, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { task } from '../../../../db/repositories/fixtures/record/harness';
import { Messages, provideElectron, type Page } from './messages';

interface Transfer { stop: AbortSignal; onProgress?: (sent: number, total: number) => void }
interface Named { path: string }
type Original = { files: Named[] } & Record<string, unknown>;

/** The files of an answer are their names. */
const withFiles = (original: Record<string, unknown>): Original => ({ ...original, files: (original.files as string[]).map((path) => ({ path })) });
const namesOf = (files: Named[]) => files.map(({ path }) => path);

const GUESTS = [7, 8];

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  const context = contextOf(fake);
  const store = {
    list: (taskId: string) => fake.later('list', taskId),
    get: (taskId: string, id: string) => fake.later('get', id, taskId),
    saveVersion: async ({ taskId, name, files }: { taskId: string; name: string; files: Named[] }) => ({ artifact: await fake.later('save-version', taskId, name, namesOf(files)) }),
    stageOriginal: async ({ taskId, files, ...original }: Original) => { await fake.later('stage', taskId, { ...original, files: namesOf(files), provisional: original.provisional ?? false }); return 'staged'; },
    commitOriginal: () => fake.later('commit'),
    discardOriginal: () => fake.later('discard'),
    retakeOriginal: (taskId: string, id: string, files: Named[], name: string, provisional: boolean) => fake.later('retake', id, taskId, namesOf(files), name, provisional),
  };
  // The large files that were asked for, in their order.
  const transfers: Transfer[] = [];
  const restore = replace({
    registerDesignAgentLifecycle: () => {},
    registerDesignGuideDelivery: () => {},
    artifactPlaceFor: (projectPath: string) => ({ projectPath }),
    artifactStoreFor: ({ projectPath }: { projectPath: string }) => { fake.ask('store', projectPath); return store; },
    refreshLocalArtifactIndex: (_store: unknown, _tasks: unknown, taskId: string) => fake.later('refresh', taskId),
    announceArtifactsChanged: (_context: unknown, projectId: string, taskId: string) => { fake.ask('announce', projectId, taskId); },
    broadcast: (_window: unknown, channel: string, ...values: unknown[]) => { fake.ask('broadcast', channel, ...values); },
    withTaskLock: async (taskId: string, work: () => Promise<unknown>) => {
      await fake.later('lock', taskId);
      try {
        return await work();
      } finally {
        log(['unlock', taskId]);
      }
    },
    removeArtifactParts: async (_scope: unknown, _store: unknown, id: string, removal: object, after: () => Promise<void>) => { await fake.later('remove', id, removal); await after(); },
    servedViewerUrl: async (_scope: unknown, id: string) => { const url = await fake.later('serve', id); return (query: object) => `${url}?${Object.keys(query).join('&')}`; },
    artifactStill: (_key: string, { id }: LocalArtifact, _url: unknown, version?: unknown) => fake.later('still', id, version ?? null),
    artifactPicture: async ({ id }: LocalArtifact, _url: unknown, version: unknown, board: number, _purpose: string, crop?: object) => {
      const size = await fake.later('picture', id, version, board, crop ?? null) as { width: number } | null;
      return size && { image: { isEmpty: () => size.width === 0 } };
    },
    imagePng: async () => Buffer.from(String(await fake.later('png'))),
    sendArtifactMessage: async (_context: unknown, scope: { designAgentSession: () => Promise<string | null>; drawingFolder: () => string | null }, input: unknown) => {
      const answer = await fake.later('send', input) as object;
      const sessionId = await scope.designAgentSession();
      log(['folder', scope.drawingFolder()]);
      return { ...answer, sessionId };
    },
    designAgentSessionFor: (_context: unknown, projectId: string, taskId: string) => fake.later('design-session', projectId, taskId),
    designAgentPublishing: (_context: unknown, projectId: string) => fake.ask('can-publish', projectId) || null,
    warmDesignAgent: (_context: unknown, projectId: string, taskId: string) => { fake.ask('warm', projectId, taskId); },
    activeArtifactPublisher: () => ({
      publishing: (projectId: string, taskId: string) => fake.ask('publishing', projectId, taskId),
      publish: async ({ taskId, artifactId, version, build, designAgentSession }: { taskId: string; artifactId: string; version: number; build: ((artifact: unknown, unfinished: unknown) => Promise<unknown>) | null; designAgentSession: () => Promise<unknown> }) => {
        const { artifact, unfinished } = await fake.later('publish', taskId, artifactId, version, build !== null) as { artifact: LocalArtifact; unfinished?: object };
        log(['session', await designAgentSession()]);
        if (build) await build(artifact, unfinished ?? null);
      },
    }),
    drawingsFsFor: (_place: unknown, folder: string) => folder,
    buildPublish: ({ artifact, version, drawings, unfinished }: { artifact: LocalArtifact; version: number; drawings: string; unfinished: unknown }) => fake.later('build', artifact.id, version, drawings, unfinished),
    originalFromAnyLink: async ({ projectId, taskId, url, kind }: { projectId: string; taskId: string; url: URL; kind: string }) => {
      const copy = await fake.later('open-link', url.href, kind, projectId, taskId) as { outcome: string; original: Record<string, unknown> };
      return copy.outcome === 'unopened' ? copy : { ...copy, original: withFiles(copy.original) };
    },
    originalFromFile: async (name: string, data: string) => withFiles(await fake.later('read-file', name, data) as Record<string, unknown>),
    originalFromPath: async (name: string, path: string, transfer: Transfer) => {
      transfers.push(transfer);
      const original = await fake.later('read-path', name, path) as Record<string, unknown>;
      if (transfer.stop.aborted && original.stops) throw transfer.stop.reason;
      delete original.stops;
      return withFiles(original);
    },
  }, () => ({
    registerDesignAgentLifecycle, registerDesignGuideDelivery, artifactPlaceFor, artifactStoreFor, refreshLocalArtifactIndex, announceArtifactsChanged, broadcast, withTaskLock, removeArtifactParts, servedViewerUrl,
    artifactStill, artifactPicture, imagePng, sendArtifactMessage, designAgentSessionFor, designAgentPublishing, warmDesignAgent, activeArtifactPublisher, drawingsFsFor, buildPublish, originalFromAnyLink, originalFromFile,
    originalFromPath,
  }));
  localArtifactEvents.removeAllListeners('changed');
  (handlers as unknown as { watchedPublishButtonWindows: Set<number> }).watchedPublishButtonWindows.clear();
  const messages = new Messages(() => handlers.registerLocalArtifactHandlers(context));
  const closed = new Set<number>();
  for (const id of [1, 2]) {
    Object.assign(messages.page(id), {
      isDestroyed: () => closed.has(id),
      send: (channel: string, ...values: unknown[]) => { fake.ask('page-send', id, channel, ...values); },
    });
  }
  Object.assign(context.mainWindow, {
    isMinimized: () => fake.quiet('minimized') ?? false,
    restore: () => { fake.ask('restore'); },
    focus: () => { fake.ask('focus-window'); },
  });
  provideElectron({
    webContents: {
      fromId: (id: number) => {
        const host = fake.quiet('host-of', String(id));
        return host ? { isDestroyed: () => false, getType: () => 'webview', hostWebContents: messages.page(Number(host)), mainFrame: { framesInSubtree: [] } } : undefined;
      },
    },
    clipboard: { write: ([{ size }]: Array<{ size: number }>) => fake.later('clipboard', size) },
    ClipboardItem: class {
      size: number;
      constructor(payloads: Record<string, Blob>) { this.size = payloads['image/png'].size; }
    },
  });
  return {
    end: () => {
      restore();
      localArtifactEvents.removeAllListeners('changed');
      GUESTS.forEach(forgetLiveLinkGuest);
      for (const id of [1, 2]) publishButtonsShown.sync(id, []);
    },
    send: (page: Page, channel: string, ...values: unknown[]) => messages.send(page, `artifacts:${channel}`, ...values),
    leave: (pageId: number, event: string, details?: object) => messages.leave(pageId, event, details),
    closes: (pageId: number) => { closed.add(pageId); },
    execute: (statement: string) => { projectDbs.get('p')!.exec(statement); },
    sent: (index: number, bytes: number, total: number) => { transfers[index].onProgress?.(bytes, total); },
    watched: (index: number) => transfers[index].onProgress !== undefined,
    'live-guests': () => GUESTS.filter(isLiveLinkGuest),
    showing: (key: string) => publishButtonsShown.windowsShowing(key),
  };
}

const main: Page = { id: 1 };
const send = (channel: string, ...values: unknown[]): Call => ['send', main, channel, ...values];
const [A, B, C] = ['a', 'b', 'c'].map((letter) => letter.repeat(12));
const LINK = 'https://www.figma.com/design/abc123/Screens';
const OTHER = 'https://example.com/page';
const version = (number: number) => ({ number, savedAt: 't', bytes: 10 });
const artifact = (id: string, changes: object = {}) => ({ id, taskId: 't', name: 'Page', kind: 'page', original: null, versions: [version(1), version(2)], nextVersion: 3, createdAt: '2026-12-01T00:00:00.000Z', updatedAt: 't', ...changes });
const copyOf = (id: string, url: string, changes: object = {}, original: object = {}) => artifact(id, { original: { kind: 'web', url, bytes: 10, savedAt: 't', ...original }, versions: [], nextVersion: 1, ...changes });
const LINKS = JSON.stringify([{ url: LINK, name: ' The  screens ', source: 'user', added_at: 't' }]);
const TASKS = [task('t', { display_id: 1, artifacts: LINKS }), task('w', { display_id: 2, position: 1, worktree_path: '/w' })];
const refreshed = (changed: boolean) => ({ artifacts: [], changed });
const at = (answers: Record<string, unknown> = {}): World => ({ projects: [{ id: 'p', path: '/p' }], sql: { p: TASKS }, answers: { refresh: refreshed(true), ...answers } });
const WHOLE = { x: 0, y: 0, width: 10, height: 10 };

const VIEW: Array<[World, Call[]]> = [
  [at(), [send('list', 'no task', 'p'), send('list', 't', 'gone'), send('list', 'u', 'p'), send('list', 't', 'broken'), send('list', 't', 'p')]],
  [at({ store: { $throws: 'The host is not connected' } }), [send('list', 't', 'p')]],
  [at({ refresh: { $each: [{ artifacts: [artifact(A)], changed: false }, { $throws: 'The folder cannot be read' }] }, serve: 'http://127.0.0.1/viewer' }), [
    send('list', 't', 'p'), send('list', 't', 'p'), send('urls', 't', A, 'p'), send('urls', 't', 'A', 'p'), send('urls', 'u', 'A', 'p'),
  ]],
  [at({ get: { $by: { [A]: artifact(A) } }, still: { $each: ['data:1', 'data:2', null, { $throws: 'The page did not load' }] } }), [
    send('still', 't', A, 'p'), send('still', 't', A, 'p', 'original'), send('still', 't', A, 'p', 2), send('still', 't', A, 'p', 9), send('still', 't', B, 'p'), send('still', 'u', 'A', 'p', 0), send('still', 'u', 'A', 'p', 1.5), send('still', 'u', 'A', 'p'),
  ]],
  [at({ get: { $by: { [A]: artifact(A) } }, picture: { $each: [null, { width: 0, height: 0 }, { width: 5, height: 5 }] }, png: { $each: ['png', 'png', { $throws: 'No memory' }] }, clipboard: { $each: [null, { $throws: 'Another app has it' }] } }), [
    send('copy-picture', 't', A, 'p', 1, 0), send('copy-picture', 't', A, 'p', 'original', 3), send('copy-picture', 't', A, 'p', 2, 0, WHOLE), send('copy-picture', 't', A, 'p', 1, 0), send('copy-picture', 't', A, 'p', 1, 0, null),
    send('copy-picture', 't', A, 'p', 3, 0), send('copy-picture', 't', B, 'p', 1, 0), send('copy-picture', 'u', 'A', 'p', 0, -1, { ...WHOLE, x: -1 }), send('copy-picture', 'u', 'A', 'p', 1, -1, { ...WHOLE, x: -1 }),
    send('copy-picture', 'u', 'A', 'p', 1, 0.5), send('copy-picture', 'u', 'A', 'p', 1, 0, { ...WHOLE, x: -1 }), send('copy-picture', 'u', 'A', 'p', 1, 0, { ...WHOLE, y: -1 }), send('copy-picture', 't', A, 'p', 1, 0, { ...WHOLE, width: 0 }),
    send('copy-picture', 't', A, 'p', 1, 0, { ...WHOLE, height: 0 }), send('copy-picture', 'u', 'A', 'p', 1, 0), send('copy-picture', 't', 'A', 'p', 1, 0),
  ]],
];

const CHANGES: Array<[World, Call[]]> = [
  [at({ lock: { $after: 10 }, 'save-version': artifact(A) }), [send('newCanvas', 't', 'p'), ['tick', 10], send('newCanvas', 'u', 'p')]],
  [at({ refresh: refreshed(false), 'save-version': { $each: [artifact(A), { $throws: 'The disk is full' }] } }), [send('newCanvas', 't', 'p'), send('newCanvas', 't', 'p')]],
  [at({ remove: { $each: [null, null, null, { $throws: 'That version is gone.' }] } }), [
    send('deleteVersion', 't', A, 1, 'p'), send('deletePreviousVersions', 't', A, 2, 'p'), send('delete', 't', A, 'p'), send('deleteVersion', 't', A, 1, 'p'),
    send('deleteVersion', 'u', 'A', 0, 'p'), send('deleteVersion', 't', 'A', 0, 'p'), send('deleteVersion', 't', A, 0, 'p'), send('deletePreviousVersions', 't', 'A', 0, 'p'), send('deletePreviousVersions', 't', A, 1.5, 'p'), send('delete', 't', 'A', 'p'),
  ]],
  [at({ refresh: { $throws: 'The folder cannot be read' } }), [send('delete', 't', A, 'p')]],
];

const NOTES = { kind: 'notes', artifactId: A, notes: [] };
const UNFINISHED = { url: 'https://claude.ai/x', form: 'page', files: ['index.html'] };
const DESIGNER: Array<[World, Call[]]> = [
  [at({ send: { outcome: 'sent' }, 'design-session': { $each: ['s', null, { $throws: 'The Design agent did not start' }] } }), [
    send('send', 't', NOTES, 'p'), send('send', 'w', NOTES, 'p'), send('send', 't', NOTES, 'p'), send('send', 'u', NOTES, 'p'),
  ]],
  [at({ send: { $after: 10, $value: { outcome: 'held' } }, 'design-session': null }), [send('send', 't', NOTES, 'p'), ['execute', "DELETE FROM tasks WHERE id = 't'"], ['tick', 10]]],
  [at({ 'can-publish': { $each: [true, true, false] }, publish: { $each: [{ artifact: artifact(A) }, { artifact: artifact(A), unfinished: UNFINISHED }] }, 'design-session': 's' }), [
    send('publish', 't', A, 2, 'p'), send('publish', 'w', A, 1, 'p'), send('publish', 't', A, 1, 'p'), send('publish', 'u', 'A', 0, 'p'), send('publish', 't', 'A', 0, 'p'), send('publish', 't', A, 0, 'p'),
  ]],
  // One waits for the start of the agent of another, and a task that goes meanwhile is not published.
  [at({ 'can-publish': true, publish: { artifact: artifact(A) }, 'design-session': { $each: [{ $after: 20, $value: 's' }, { $after: 5, $value: 's' }] } }), [
    send('publish', 't', A, 1, 'p'), send('publish', 't', A, 2, 'p'), send('publish', 'w', A, 1, 'p'), ['tick', 5], ['execute', "DELETE FROM tasks WHERE id = 't'"], ['tick', 15], ['tick', 5],
  ]],
  [at({ 'can-publish': { $throws: 'The settings cannot be read' }, publishing: [{ artifactId: A, version: 1 }], warm: { $each: [null, { $throws: 'The task cannot be read' }] } }), [
    send('publish', 't', A, 1, 'p'), send('publishing', 't', 'p'), send('publishing', 'u', 'p'), send('warmAgent', 't', 'p'), send('warmAgent', 't', 'p'), send('warmAgent', 'u', 'p'),
  ]],
];

const FILE = { name: 'Plan', kind: 'pdf', files: ['plan.pdf'], readable: 'readable.md' };
const [FIRST, SECOND] = ['11111111-aaaa', '22222222-bbbb'];
const bring = (importId?: string, page: Page = main): Call => ['send', page, 'importFile', 't', { fileName: 'plan.pdf', sourcePath: '/home/plan.pdf', importId }, 'p'];
const IMPORTS: Array<[World, Call[]]> = [
  [at({ 'read-file': { $each: [FILE, { $throws: 'That file is empty.' }] }, commit: artifact(A) }), [
    send('importFile', 't', { fileName: 'plan.pdf', dataBase64: 'cGxhbg==' }, 'p'), send('importFile', 't', { fileName: 'plan.pdf', dataBase64: '' }, 'p'), send('importFile', 'u', { fileName: 'plan.pdf', dataBase64: '' }, 'p'),
  ]],
  [at({ 'read-path': { $after: 1000, $value: FILE }, commit: artifact(A) }), [
    bring(FIRST), ['sent', 0, 1, 10], ['sent', 0, 2, 10], ['tick', 249], ['sent', 0, 3, 10], ['tick', 1], ['sent', 0, 4, 10], ['sent', 0, 10, 10], ['tick', 750], bring(), ['watched', 1], ['tick', 10], bring('short'), ['watched', 2], ['tick', 990], ['tick', 10],
    bring(FIRST, { id: 2 }), ['sent', 3, 1, 10], ['closes', 2], ['tick', 250], ['sent', 3, 2, 10], ['sent', 3, 10, 10], ['tick', 750],
  ]],
  // Called off while it is copied, after the last piece, for another project, and when it is over.
  [at({ 'read-path': { $after: 100, $value: { ...FILE, stops: true } }, stage: { $after: 100 }, commit: artifact(A) }), [
    bring(FIRST), send('cancelImport', FIRST, 'q'), send('cancelImport', SECOND, 'p'), send('cancelImport', FIRST, 'p'), send('cancelImport', FIRST, 'p'), ['tick', 100],
    bring(FIRST), ['tick', 100], send('cancelImport', FIRST, 'p'), ['tick', 100], bring(FIRST), ['tick', 100], ['tick', 100], send('cancelImport', FIRST, 'p'),
  ]],
  // Ids that are none, and a second import under the id of one that runs.
  [at({ 'read-path': { $after: 100, $value: FILE }, commit: artifact(A) }), [
    bring('x'.repeat(64)), ['tick', 10], bring('x'.repeat(65)), ['tick', 10], bring('not an id'), ['tick', 10], bring('a/b-c-d-e'), send('cancelImport', 'x'.repeat(65), 'p'), send('cancelImport', 'not an id', 'p'), ['tick', 70], ['tick', 10], ['tick', 10], ['tick', 10],
    bring(FIRST), ['tick', 50], bring(FIRST), ['tick', 50], send('cancelImport', FIRST, 'p'), ['tick', 50],
  ]],
  [at({ 'read-path': { $throws: 'That file could not be read.' } }), [bring(FIRST), send('cancelImport', FIRST, 'p')]],
  [at({ 'read-path': FILE, stage: { $each: [{ $throws: 'The disk is full' }, null] }, commit: { $throws: 'The folder is there already' } }), [bring(FIRST), bring(FIRST)]],
];

const opened = (changes: object = {}) => ({ outcome: 'opened', original: { name: 'Its own title', kind: 'web', url: OTHER, files: ['index.html'], ...changes } });
const snapshot = (url: string, taskId = 't') => send('snapshotOriginal', taskId, url, 'p');
const retake = (id: string) => send('retakeOriginal', 't', id, 'p');
const LINKS_COPIED: Array<[World, Call[]]> = [
  // The newest copy that is there.
  [at({ list: [copyOf(A, OTHER), copyOf(B, OTHER, { createdAt: '2026-12-03T00:00:00.000Z' }), copyOf(C, OTHER, { createdAt: '2026-12-03T00:00:00.000Z' }), artifact(A), copyOf(A, LINK, { createdAt: '2026-12-09T00:00:00.000Z' })] }), [
    snapshot(` ${OTHER} `), snapshot('page'), snapshot('ftp://example.com'), snapshot(OTHER, 'u'),
  ]],
  // New copies, and one that several wait for.
  [at({ list: [], 'open-link': { $by: { [OTHER]: { $after: 50, $value: opened() }, [LINK]: opened({ kind: 'figma', provisional: true }), 'https://claude.ai/a': { outcome: 'unopened' } } }, commit: artifact(A) }), [
    snapshot(OTHER), snapshot(OTHER), ['tick', 10], snapshot(OTHER, 'w'), ['tick', 40], ['tick', 10], snapshot(LINK), snapshot(LINK, 'w'), snapshot('https://claude.ai/a'), snapshot(OTHER), ['tick', 50],
  ]],
  [at({ list: [], 'open-link': { $each: [{ $after: 50, $value: { $throws: 'The page did not load' } }, opened()] }, commit: artifact(A) }), [snapshot(OTHER), snapshot(OTHER), ['tick', 50], snapshot(OTHER)]],
  // A page that only stands in for the link is taken over, unless it went meanwhile.
  [at({ list: { $each: [[copyOf(A, OTHER, {}, { standIn: true })], [copyOf(A, OTHER, {}, { standIn: true })], [copyOf(A, OTHER, {}, { standIn: true })], []] }, 'open-link': opened(), commit: artifact(B), retake: { artifact: artifact(A), retaken: true, renamed: true } }), [
    snapshot(OTHER), snapshot(OTHER),
  ]],
  [at({ list: [copyOf(A, OTHER, { versions: [version(1)] }, { standIn: true })] }), [snapshot(OTHER)]],
  // Taken again.
  [at({
    get: { $by: { [A]: copyOf(A, OTHER), [B]: { $each: [artifact(B), copyOf(B, OTHER, { versions: [version(1)] }), copyOf(B, OTHER, {}, { captured: true }), copyOf(B, ''), copyOf(B, 'page'), copyOf(B, LINK)] } } },
    'open-link': { $by: { [OTHER]: { $each: [opened(), opened({ provisional: true }), opened(), { outcome: 'unopened' }] }, [LINK]: opened() } },
    retake: { $each: [{ artifact: artifact(A), retaken: true, renamed: true }, { artifact: artifact(A), retaken: true, renamed: false }, { artifact: artifact(A), retaken: false, renamed: false }, { $throws: 'The disk is full' }] },
  }), [retake(A), retake(A), retake(A), retake(A), retake(B), retake(B), retake(B), retake(B), retake(B), retake(B), retake(C), retake('A')]],
];

const KEY = `p:t:${A}:1`;
const show = (page: Page, ...keys: string[]): Call => ['send', page, 'showPublishButtons', keys];
const RELOAD = { isMainFrame: true, isSameDocument: false };
const WINDOWS: Array<[World, Call[]]> = [
  [at({ 'host-of': { $by: { 7: 1, 8: 2 } } }), [
    send('liveLinkGuest', 7), send('liveLinkGuest', 8), send('liveLinkGuest', 9), ['live-guests'], send('pickElement', 7, 'http://127.0.0.1/board', 1, 2), send('pickElement', 8, 'http://127.0.0.1/board', 1, 2), send('pickElement', 7, null, 1, 2),
  ]],
  [at(), [
    show(main, KEY, 'other'), show({ id: 2 }, KEY), ['showing', KEY], show(main, 'other'), ['showing', KEY], ['showing', 'other'], show(main), ['showing', 'other'], show(main, KEY),
    ['leave', 1, 'did-start-navigation', { isMainFrame: false, isSameDocument: false }], ['leave', 1, 'did-start-navigation', { isMainFrame: true, isSameDocument: true }], ['showing', KEY], ['leave', 1, 'did-start-navigation', RELOAD], ['showing', KEY],
    ['leave', 2, 'render-process-gone'], ['showing', KEY], show({ id: 2 }, KEY), ['leave', 2, 'destroyed'], ['showing', KEY],
  ]],
  [at({ minimized: { $each: [false, true] } }), [send('openSettings'), send('openSettings')]],
  [{ ...at(), windowGone: true }, [send('openSettings')]],
];

export default {
  'artifact-view': scenarios(app, VIEW),
  'artifact-changes': scenarios(app, CHANGES),
  'artifact-designer': scenarios(app, DESIGNER),
  'artifact-imports': scenarios(app, IMPORTS),
  'artifact-links': scenarios(app, LINKS_COPIED),
  'artifact-windows': scenarios(app, WINDOWS),
};
