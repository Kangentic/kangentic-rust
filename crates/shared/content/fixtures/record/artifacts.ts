import { badgeBoxes, markBox, movedPastSlop, shapeBoxes, strokesBox } from '../../../../../src/shared/artifacts/artifact-marks';
import {
  ARTIFACT_VIEWER_PARTITION,
  MOUSE_BACK_BUTTON,
  MOUSE_FORWARD_BUTTON,
  VIEWER_GLOBAL,
  VIEWER_MAX_STROKES,
  VIEWER_MAX_STROKE_POINTS,
  VIEWER_PRESSED_TOOLS,
  VIEWER_SHOW_FAILURES,
  VIEWER_TOOLS,
  VIEWER_ZOOM_KEYS,
  isViewerPdfFile,
} from '../../../../../src/shared/artifacts/artifact-viewer-protocol';
import type {
  ViewerEvent,
  ViewerMark,
  ViewerMarkPlaces,
  ViewerShowRequest,
  ViewerShowResult,
  ViewerTheme,
  ViewerThemeColors,
  ViewerToolKeys,
  ViewerViewState,
} from '../../../../../src/shared/artifacts/artifact-viewer-protocol';
import * as canvas from '../../../../../src/shared/artifacts/canvas-manifest';
import { designAgentChoice, designAgentPermission } from '../../../../../src/shared/artifacts/design-agent-choice';
import { HARNESS_STYLE_ATTRIBUTE } from '../../../../../src/shared/artifacts/harness-marker';
import * as local from '../../../../../src/shared/artifacts/local-artifacts';
import * as zoom from '../../../../../src/shared/artifacts/view-zoom';
import type { LocalArtifact, LocalArtifactSummary } from '../../../../../src/shared/types';
import { constant, each, samples } from './shared';

const at = (x: number, y: number) => ({ x, y });
const box = (x: number, y: number, width: number, height: number) => ({ x, y, width, height });

const marks: Partial<ViewerMark>[] = [
  {},
  { rects: [], strokes: [] },
  { strokes: [[]] },
  { strokes: [[at(5, 6)]] },
  { strokes: [[at(0, 50), at(100, 50)], [at(90, 40), at(100, 50), at(90, 60)]] },
  { strokes: [[at(0, 0), at(40, 0), at(40, 30), at(0, 30)], [at(0, 200), at(40, 200), at(40, 230), at(0, 230)]] },
  { strokes: [[at(0, 0), at(20, 0)], [at(0, 100), at(20, 100)], [at(10, 0), at(10, 100)]] },
  { strokes: [[at(0, 0), at(10, 10)], [at(-10, 35), at(-5, 40)]] },
  { strokes: [[at(0, 0), at(10, 10)], [at(-10, 35), at(-5, 40)], [at(20, 20), at(30, 30)]] },
  { strokes: [[at(0, 0)], [at(12, 0)], [at(24.1, 0)]] },
  { rects: [box(10, 10, 80, 20), box(10.5, 110.25, 80, 20)], strokes: [[at(150, 60), at(190, 80)], [at(150, 300), at(190, 320)]] },
  { rects: [box(10, 10, 80, 20)] },
  { strokes: [[at(100, 100)], [at(0, 100)]] },
  { strokes: [[at(100, 100)], [at(100, 0)]] },
];

const events: ViewerEvent[] = [
  { type: 'loaded', version: 3, kind: 'canvas', boards: 2 },
  { type: 'loaded', version: 'original', kind: 'page', boards: 1 },
  { type: 'back' },
  { type: 'send' },
  { type: 'failed', version: null, reason: 'no_token', detail: null },
  { type: 'failed', version: 2, reason: 'bad_manifest', detail: 'canvas.json is not valid JSON.' },
  { type: 'view', x: -10.5, y: 0, zoom: 0.25 },
  { type: 'view', x: 1, y: 2, zoom: 1, fit: 'width' },
  { type: 'moving' },
  { type: 'mark', number: 4 },
  { type: 'live', board: null },
  { type: 'live', board: 0 },
  { type: 'stroke', board: 1, boardTitle: 'A', points: [at(1, 2.5)], boardWidth: 1440, boardHeight: 900 },
  { type: 'pick', pickId: 7, board: 1, boardTitle: 'A', x: 1, y: 2, frameUrl: 'http://127.0.0.1:4000/a/token/v1/a.html' },
  { type: 'pickWithdrawn', pickId: 7 },
  { type: 'box', board: 1, boardTitle: 'A', rect: box(1, 2, 3, 4), frameUrl: 'http://127.0.0.1:4000/a.html' },
  { type: 'tool', tool: 'draw' },
  { type: 'zoomKey', zoom: 'reset' },
  { type: 'toggleView' },
  { type: 'copyBoard', board: 2 },
  { type: 'pickMissed' },
  { type: 'viewClick' },
  { type: 'viewKey', key: 'escape' },
  { type: 'boardMenu', board: 1, mark: 2, x: 3, y: 4 },
  { type: 'boardMenuDismiss' },
  { type: 'tool', tool: 'select' },
  ...(['width', 'view'] as const).map((fit): ViewerEvent => ({ type: 'zoomKey', zoom: fit })),
  ...(['left', 'right', 'enter'] as const).map((key): ViewerEvent => ({ type: 'viewKey', key })),
];

const requests: ViewerShowRequest[] = [
  { version: 'original' },
  {
    version: 3,
    kind: 'canvas',
    view: { x: 1, y: -2.5, zoom: 0.5, fit: 'view' },
    labels: { play: 'Play', live: 'Live', original: 'Original', copy: 'Copy', wireframe: 'Wireframe', open: 'Open', resolved: 'Resolved', playTip: 'Tip' },
    pdf: 'a.pdf',
    revision: 'lx1',
    beside: 'original',
    insets: { top: 40, bottom: 60 },
    reduceMotion: true,
  },
  { version: 1, labels: { play: 'Play' } },
];

const board = (overrides: Record<string, unknown> = {}) => ({ file: 'a.html', title: 'A', width: 800, ...overrides });
const manifest = (...boards: unknown[]) => JSON.stringify({ boards });
const withOptions = (...options: unknown[]) => manifest(board({ options }));
const manifests = [
  '', 'x', '[]', '{}', 'null', '{"boards":{}}', '{"boards":[]}',
  manifest(...Array.from({ length: 61 }, (_, index) => board({ file: `${index}.html` }))),
  manifest(...Array.from({ length: 60 }, (_, index) => board({ file: `${index}.html` }))),
  `\ufeff${manifest(board())}`,
  `\ufeff\ufeff${manifest(board())}`,
  manifest(board(), board({ file: 'b/c.HTM', title: '  B  ', width: 240 }), board({ file: 'c.html', width: 3840 })),
  manifest(null), manifest([]), manifest('a.html'),
  manifest(board({ file: 5 })), manifest(board({ file: 'a.txt' })), manifest(board({ file: '../a.html' })), manifest(board({ file: undefined })),
  manifest(board(), board({ file: 'A.HTML' })),
  manifest(board({ title: ' ' })), manifest(board({ title: 5 })), manifest(board({ title: 'a'.repeat(120) })), manifest(board({ title: 'a'.repeat(121) })),
  manifest(board({ title: `${'a'.repeat(119)} ` })), manifest(board({ title: `${'a'.repeat(120)} ` })), manifest(board({ title: '\u{1f600}'.repeat(61) })),
  manifest(board({ width: 239 })), manifest(board({ width: 3841 })), manifest(board({ width: 800.5 })), manifest(board({ width: '800' })),
  '{"boards":[{"file":"a.html","title":"A","width":8e2,"extra":1}]}',
  '{"boards":[{"file":"a.html","title":"A","width":800.0}]}',
  '{"boards":[{"file":"a.html","title":"cut \\ud83d","width":800}]}',
  manifest(board({ options: {} })), manifest(board({ options: null })), withOptions(...Array.from({ length: 13 }, () => ({ label: 'x' }))),
  withOptions(), withOptions(null), withOptions([]), withOptions({ label: ' ' }), withOptions({ label: 4 }),
  withOptions({ label: ' One ', recommended: true }, { label: 'Two', picked: true, note: 'x' }, { label: 'Three', recommended: false, picked: false }),
  withOptions({ label: 'One', recommended: 1 }), withOptions({ label: 'One', picked: null }),
  withOptions({ label: 'One', recommended: true }, { label: 'Two', recommended: true }),
  withOptions({ label: 'One', picked: true }, { label: 'Two', picked: true }),
  manifest(board({ fidelity: 'wireframe' })), manifest(board({ fidelity: 'real' })), manifest(board({ fidelity: 'sketch' })), manifest(board({ fidelity: null })),
  withOptions(...Array.from({ length: 12 }, () => ({ label: 'x' }))), withOptions({ label: 'One' }, { label: ' ' }),
  manifest(board({ file: '\u00c9.html' }), board({ file: '\u00e9.html' })), manifest(board({ title: '\ufeff' })), manifest(board({ title: '\u0085' })),
  // Numbers no double holds, which JSON.parse reads as Infinity, and texts that only look like one.
  ...['"width":1e999', '"width":800,"extra":-1e999', '"width":800,"options":1e999', '"width":800,"options":[{"label":"1e999 \\" 1e999"}]', '"width":01e999', `"width":8${'0'.repeat(400)}`]
    .map((fields) => `{"boards":[{"file":"a.html","title":"A",${fields}}]}`),
];

const files = [
  'a.html', 'a/b/c.css', '', '/a', 'a/', 'a//b', '.', '..', 'a/../b', '.hidden', 'a.', 'a ', ' a', 'a\\b', 'C:/a', 'a<b', 'a>b', 'a"b', 'a|b', 'a?b', 'a*b',
  'a\u0000b', 'a\nb', 'a\u007fb', 'a\u0085b', 'con', 'CON.txt', 'con.a.b', 'console', 'aux', 'NUL', 'prn', 'com1', 'com0.x', 'com10', 'lpt9', 'x/lpt1.html', '\u00e9/\u{1f600}.html',
  'a'.repeat(240), 'a'.repeat(241), '\u{1f600}'.repeat(121), 'a./b.html', 'a /b.html', 'con/a.html',
];

const views: ViewerViewState[] = [{ x: 0, y: 0, zoom: 1 }, { x: -120.5, y: 40, zoom: 0.37, fit: 'width' }];

const published = { url: 'https://claude.ai/artifact/a', version: 2, form: 'canvas', files: ['a.html', 5], accountId: 'account-a', publishedAt: '2026-01-02T03:04:05.000Z' };
const records = [
  null, 5, 'text', [], {}, 0, 1, -1, 1.5, 9999999, 10000000, 1e21, '1', true,
  { files: {} }, { files: { 'a.html': 'abc', 'b.html': null } }, { files: { 'a.html': 5 } }, { files: [] }, { files: null },
  published,
  { url: 'HTTP://example.org', version: 1 },
  { ...published, form: 'other', files: 'x', accountId: '', publishedAt: 5 },
  { ...published, url: 'ftp://example.org' }, { ...published, url: 5 }, { ...published, version: 0 }, { ...published, version: undefined }, { ...published, url: 'https:/' },
  { ...published, form: 'page' },
];

const summary = (id: string, overrides: Partial<LocalArtifactSummary> = {}): LocalArtifactSummary => ({
  id,
  name: 'A',
  kind: 'canvas',
  latestVersion: 2,
  originalKind: 'web',
  originalUrl: 'https://example.org/a',
  published: null,
  createdAt: '2026-01-02T03:04:05.000Z',
  updatedAt: '2026-01-03T03:04:05.000Z',
  ...overrides,
});
const id = (letter: string) => letter.repeat(12);

const localArtifacts: LocalArtifact[] = [
  { id: id('a'), taskId: 't', name: 'Only an Original', kind: 'page', original: { kind: 'pdf', file: 'a.pdf', bytes: 5, savedAt: 'x' }, versions: [], nextVersion: 1, createdAt: 'c', updatedAt: 'u' },
  { id: id('b'), taskId: 't', name: 'Stand-in', kind: 'page', original: { kind: 'web', url: 'https://example.org', file: 'index.html', standIn: true, bytes: 5, savedAt: 'x' }, versions: [], nextVersion: 1, createdAt: 'c', updatedAt: 'u' },
  { id: id('c'), taskId: 't', name: 'Stand-in with no link', kind: 'page', original: { kind: 'pdf', standIn: true, bytes: 5, savedAt: 'x' }, versions: [], nextVersion: 1, createdAt: 'c', updatedAt: 'u' },
  {
    id: id('d'), taskId: 't', name: 'Versions', kind: 'canvas', original: { kind: 'web', url: 'https://example.org', file: 'x.pdf', standIn: true, bytes: 5, savedAt: 'x' },
    versions: [{ number: 3, savedAt: 'x', bytes: 1 }, { number: 1, savedAt: 'x', bytes: 1 }, { number: 5, savedAt: 'x', bytes: 1, pdf: 'v.pdf' }],
    nextVersion: 6, published: { url: 'https://claude.ai/artifact/a', version: 3, form: 'canvas', files: ['a.html'], accountId: 'account-a', publishedAt: 'p' }, createdAt: 'c', updatedAt: 'u',
  },
  { id: id('e'), taskId: 't', name: 'Nothing', kind: 'page', original: null, versions: [], nextVersion: 1, createdAt: 'c', updatedAt: 'u' },
  { id: id('f'), taskId: 't', name: 'A real copy', kind: 'page', original: { kind: 'web', url: 'https://example.org', file: 'index.html', bytes: 5, savedAt: 'x' }, versions: [], nextVersion: 1, createdAt: 'c', updatedAt: 'u' },
  {
    id: id('g'), taskId: 't', name: 'The last is not the highest', kind: 'page', original: null,
    versions: [{ number: 3, savedAt: 'x', bytes: 1 }, { number: 5, savedAt: 'x', bytes: 1 }, { number: 1, savedAt: 'x', bytes: 1 }], nextVersion: 6, createdAt: 'c', updatedAt: 'u',
  },
];

const pathNames = [
  'abc123def456', 'ABC123def456', 'abc123def45', 'abc123def4567', '', 'v1', 'v0', 'v01', 'v12', 'v9999999', 'v10000000', 'v', '3', 'V3', 'v3 ', 'v\u0663',
  'v3.r1a2b', 'v3.r', 'v3.rABC', 'v3.r123456789012', 'v3.r1234567890123', 'v0.r1', 'v3.r1.r2', 'original', 'web', 'figma', 'pdf', 'document', 'file', 'Web',
  'a-b-1', '-', 'a_b', 'a'.repeat(64), 'a'.repeat(65), 'caf\u00e9',
  'https://EXAMPLE.org', ' https://example.org/a b ', 'not a link', 'mailto:Dev@example.com',
  '  One\n\ttwo\u0000\u0007 three\u00a0 ', '\u0000', 'a'.repeat(121), `${'a'.repeat(119)} b`, `${'a'.repeat(118)} \u{1f600}\u{1f600}`, '\ufeffx\u0085y',
  'claude', 'image', 'video', 'audio', 'text',
];

export const artifacts = {
  'harness-style-attribute': constant(HARNESS_STYLE_ATTRIBUTE),
  'design-agent-choice': {
    call: designAgentChoice,
    inputs: each([
      undefined,
      {},
      { designAgent: {} },
      { designAgent: null },
      { designAgent: { agent: 'claude', model: 'opus', effort: 'high', permissionMode: 'plan' } },
      { designAgent: { agent: null, model: null, effort: null, permissionMode: null } },
      { designAgent: { agent: '', permissionMode: 'from-a-newer-version' } },
    ]),
  },
  'design-agent-permission': {
    call: designAgentPermission,
    inputs: [
      [null, ['default', 'bypassPermissions'], 'default'],
      ['plan', ['plan', 'bypassPermissions'], 'default'],
      ['plan', ['default', 'bypassPermissions'], 'default'],
      ['plan', ['default'], 'acceptEdits'],
      [null, [], 'default'],
      ['', ['', 'default'], 'default'],
      ['from-a-newer-version', ['from-a-newer-version'], 'default'],
    ].map(([stored, modes, agentDefault]) => [stored, (modes as string[]).map((mode) => ({ mode, label: mode })), agentDefault]),
  },

  'moved-past-slop': {
    call: movedPastSlop,
    inputs: [[0, 0, 0, 0], [0, 0, 4, 0], [0, 0, 3.99, 0], [10, 10, 7, 7], [10, 10, 7.2, 7.2], [1, 1, -1, 4.5], [0, 0, 3.9999999999999996, 6e-8], [0, 0, 1e200, 1e200]],
  },
  'mark-boxes': {
    call: (mark: ViewerMark) => ({
      strokes: strokesBox(mark.strokes ?? []),
      shapes: shapeBoxes(mark.strokes ?? []),
      badges: badgeBoxes(mark),
      mark: markBox(mark),
    }),
    inputs: each(marks.map((mark, index) => ({ number: index, board: 0, ...mark }))),
  },

  'viewer-constants': constant({
    failures: VIEWER_SHOW_FAILURES,
    maxStrokes: VIEWER_MAX_STROKES,
    maxStrokePoints: VIEWER_MAX_STROKE_POINTS,
    back: MOUSE_BACK_BUTTON,
    forward: MOUSE_FORWARD_BUTTON,
    tools: VIEWER_TOOLS,
    pressedTools: VIEWER_PRESSED_TOOLS,
    zoomKeys: VIEWER_ZOOM_KEYS,
    partition: ARTIFACT_VIEWER_PARTITION,
    global: VIEWER_GLOBAL,
  }),
  'viewer-events': samples<ViewerEvent>(events),
  'viewer-marks': samples<ViewerMark>([
    { number: 1, board: 0 },
    { number: 2, board: 1, rects: [box(1, 2.5, 3, 4)], strokes: [[at(1, 2)], []], pending: true },
  ]),
  'viewer-themes': samples<ViewerTheme>(['dark', 'light']),
  'viewer-show-requests': samples<ViewerShowRequest>(requests),
  'viewer-show-results': samples<ViewerShowResult>([
    { ok: true, kind: 'canvas', boards: 3 },
    ...VIEWER_SHOW_FAILURES.map((reason): ViewerShowResult => ({ ok: false, reason, detail: null })),
    { ok: false, reason: 'load_failed', detail: 'x' },
  ]),
  'viewer-tool-keys': samples<ViewerToolKeys>([
    { combos: {}, isMac: false },
    { combos: { select: 'V', draw: 'D' }, zoom: { view: 'Shift+1', reset: 'Mod+0' }, toggleView: 'Mod+Shift+A', isMac: true },
  ]),
  'viewer-mark-places': samples<ViewerMarkPlaces>([
    { width: 1200, height: 800.5, marks: [{ number: 1, pending: true, x: 1, y: 2, width: 3, height: 4 }] },
  ]),
  'viewer-theme-colors': samples<ViewerThemeColors>([
    { background: '#000', dot: '#111' },
    { background: '#000', dot: '#111', muted: '#222', border: '#333' },
  ]),
  'is-viewer-pdf-file': {
    call: isViewerPdfFile,
    inputs: each(['a.pdf', 'A.PDF', '.pdf', 'pdf', 'a.pdf ', 'a/b.pdf', 'a\\b.pdf', '..', '', 'a.pdf\n', '\u00e9.pdf', '\u{1f600}df', `${'a'.repeat(196)}.pdf`, `${'a'.repeat(197)}.pdf`, `${'\u{1f600}'.repeat(98)}.pdf`, `${'\u{1f600}'.repeat(99)}.pdf`]),
  },

  'canvas-constants': constant([
    canvas.CANVAS_MANIFEST_FILE,
    canvas.PAGE_ENTRY_FILE,
    canvas.MAX_CANVAS_BOARDS,
    canvas.MIN_BOARD_WIDTH,
    canvas.MAX_BOARD_WIDTH,
    canvas.MAX_BOARD_TITLE_LENGTH,
    canvas.MAX_BOARD_OPTIONS,
  ]),
  'parse-canvas-manifest': {
    call: (text: string) => {
      const result = canvas.parseCanvasManifest(text);
      return 'manifest' in result
        ? { picked: result.manifest.boards.map((parsed) => canvas.pickedOption(parsed)), manifest: result.manifest }
        : { error: result.error };
    },
    inputs: each(manifests),
  },
  'option-code': {
    call: (boardIndex: number, optionIndex: number) => [canvas.boardLetter(boardIndex), canvas.optionCode(boardIndex, optionIndex)],
    inputs: [[0, 0], [1, 4], [25, 0], [26, 0], [27, 1], [51, 9], [52, 10], [701, 0], [702, 0], [18277, 0], [18278, 11]],
  },
  'is-safe-relative-file': { call: canvas.isSafeRelativeFile, inputs: each(files) },

  'local-artifact-constants': constant([
    local.ARTIFACTS_FOLDER,
    local.ARTIFACT_RECORD_FILE,
    local.ORIGINAL_FOLDER,
    local.MAX_ARTIFACT_FILES,
    local.MAX_ARTIFACT_FILE_BYTES,
    local.MAX_ARTIFACT_VERSION_BYTES,
    local.MAX_ARTIFACT_NAME_LENGTH,
    local.MAX_TASK_LOCAL_ARTIFACTS,
    local.VERSION_DIGEST_ROUTE,
    local.UNNAMED_ORIGINAL,
    local.MAX_MESSAGE_IMAGES,
  ]),
  'artifact-names-in-paths': {
    call: (text: string) => ({
      artifactId: local.isLocalArtifactId(text),
      taskId: local.isArtifactTaskId(text),
      folder: local.versionOfFolder(text),
      segment: local.versionOfUrlSegment(text),
      originalKind: local.isOriginalKind(text),
      linkKey: local.linkKey(text),
      name: local.cleanArtifactName(text),
    }),
    inputs: each(pathNames),
  },
  // Only the forms a saved time can have. Date.parse reads many more, and no caller sends one.
  'version-url-segment': {
    call: (number: number, savedAt: string) => {
      const revision = local.versionRevision(savedAt);
      return [revision, local.versionUrlSegment(number, revision)];
    },
    inputs: ['2026-01-02T03:04:05.000Z', '2026-12-21T10:00:00.123Z', '2026-12-21T10:00:00.1239Z', '2026-12-21T10:00:00Z', '2026-12-21T10:00:00+02:00', '2026-12-21', '1970-01-01T00:00:00.000Z', '1969-12-31T23:59:59.999Z', '', 'x', '2026-13-01'].map((savedAt, index) => [index + 1, savedAt]),
  },
  'artifact-record-parts': {
    call: (value: unknown) => ({
      digest: local.parseVersionDigest(value),
      published: local.parsePublished(value),
      isVersion: local.isVersionNumber(value),
    }),
    inputs: each(records),
  },
  'parse-local-artifact-summaries': {
    call: local.parseLocalArtifactSummaries,
    inputs: each([
      null, '', '[]', '{}', 'x',
      JSON.stringify([
        summary(id('a')), null, 5, [], summary('short'), { ...summary(id('b')), name: 5 }, { ...summary(id('c')), kind: 'other' },
        { id: id('d'), name: '', kind: 'page' },
        summary(id('e'), { latestVersion: 0, originalKind: 'other' as never, published: published as never }),
        summary(id('f'), { latestVersion: null, originalKind: null, originalUrl: null }),
      ]),
    ]),
  },
  'summarize-local-artifact': {
    call: (artifact: LocalArtifact, shown: number | 'original' | null) => ({
      summary: local.summarizeLocalArtifact(artifact),
      latest: local.latestVersion(artifact),
      pdf: local.shownPdf(artifact, shown),
      neverCopied: local.neverCopied(artifact),
      before: typeof shown === 'number' ? local.versionsBefore(artifact, shown).map((version) => version.number) : [],
      button: local.publishButtonKey('p', 't', artifact.id, artifact.nextVersion),
    }),
    inputs: localArtifacts.flatMap((artifact) => [null, 'original', 5, 4].map((shown) => [artifact, shown])),
  },
  'pair-links-with-copies': {
    call: (links: string[], copies: LocalArtifactSummary[]) => {
      const { copyByLink, ownCards } = local.pairLinksWithCopies(links, copies, (copy) => copy.originalUrl);
      return {
        copyByLink: Object.fromEntries([...copyByLink].map(([link, copy]) => [link, copy.id])),
        ownCards: ownCards.map((copy) => copy.id),
      };
    },
    inputs: [
      [[], []],
      [['https://EXAMPLE.org/a', ' https://example.org/a', 'https://example.org/b', 'not a link'], [
        summary(id('a')), summary(id('b'), { createdAt: '2026-01-05T03:04:05.000Z' }), summary(id('c'), { createdAt: '2026-01-05T03:04:05.000Z' }),
        summary(id('d'), { originalUrl: null }), summary(id('e'), { originalUrl: 'not a link ' }), summary(id('f'), { originalUrl: 'https://example.org/z' }),
      ]],
    ],
  },

  'view-zoom-constants': constant([zoom.MIN_ZOOM, zoom.MIN_FIT_VIEW_ZOOM, zoom.MAX_ZOOM, zoom.KEYBOARD_ZOOM_STEP, zoom.GLIDE_MS]),
  'zoom-at': {
    call: (view: ViewerViewState, next: number | null, x: number, y: number, floor: number | null) =>
      zoom.zoomAt(view, next ?? NaN, x, y, floor ?? undefined),
    inputs: views.flatMap((view) => [
      [view, 1.2, 100, 50, null], [view, 9, 0, 0, null], [view, 0.05, 333.3, 1, null], [view, 0.05, 333.3, 1, 0.01], [view, 0.001, 5, 5, 0.01], [view, null, 5, 5, null], [view, -1, 7, 7, null],
    ]),
  },
  'wheel': {
    call: (turn: Parameters<typeof zoom.wheelZoom>[0] & Parameters<typeof zoom.wheelPan>[0], pageHeight: number) => [
      zoom.wheelZoom(turn, pageHeight),
      zoom.wheelPan(turn, pageHeight),
    ],
    inputs: [
      ...[0, 1, 2].flatMap((deltaMode) => [[0, 100, false], [0, -3.5, true], [4, 7, true], [-12.25, 0, false], [0, 0, true]]
        .map(([deltaX, deltaY, shiftKey]) => [{ deltaMode, deltaX, deltaY, shiftKey }, 900])),
      ...Array.from({ length: 24 }, (_, index) => [{ deltaMode: 0, deltaX: 0, deltaY: (index - 12) * 53.17, shiftKey: false }, 900]),
      [{ deltaMode: 0, deltaX: 0, deltaY: -666.6666666666666, shiftKey: false }, 900],
    ],
  },
};
