/** What the Artifacts view tells an agent, and the notes it accepts. */
import * as messages from '../../../../src/main/artifacts/local/artifact-messages';
import { checkedNotes } from '../../../../src/main/artifacts/local/artifact-note-input';
import type { ArtifactNoteInput, LocalArtifact, LocalArtifactOriginal } from '../../../../src/shared/types';

type Notes = ArtifactNoteInput[];
type About = messages.ArtifactMessageBrief;
type Images = messages.ArtifactMessageImage[];
type Version = number | 'original' | null;

const saved = (number: number) => ({ number, savedAt: '2026-01-01T00:00:00.000Z', bytes: 4 });
const artifact = (overrides: Partial<LocalArtifact> = {}): LocalArtifact => ({
  id: 'art000000001', taskId: 'task-1', name: 'Checkout & "co"', kind: 'canvas', original: null, versions: [saved(1), saved(2)], nextVersion: 3,
  createdAt: '2026-01-01T00:00:00.000Z', updatedAt: '2026-01-01T00:00:00.000Z', ...overrides,
});
const BLANK = artifact({ versions: [], nextVersion: 1 });
const original = (overrides: Partial<LocalArtifactOriginal>): LocalArtifact => artifact({ versions: [], nextVersion: 1, original: { kind: 'web', bytes: 1, savedAt: '2026-01-01T00:00:00.000Z', ...overrides } as LocalArtifactOriginal });

const note = (overrides: Partial<ArtifactNoteInput> = {}): ArtifactNoteInput => ({ number: 1, text: ' Make it wider. ', board: null, ...overrides });
const onBoard = (overrides: Partial<ArtifactNoteInput> = {}): ArtifactNoteInput => note({ number: 2, text: 'Blue', board: 1, boardTitle: 'Pay', ...overrides });
const rect = (x: number, y: number, width: number, height: number) => ({ x, y, width, height });

const FILES = { folder: '.kangentic/artifacts/task-1/art000000001/v2', boardFiles: ['boards/cart.html', 'boards/pay.html'] };
const FULL: About = {
  brief: 'Only draw.', guide: 'Two options.\nNo more.', files: FILES, drawingFolder: '.kangentic/drawings/task-1', callsRunInOrder: true, originalBoards: 3,
  wireframeBoards: [{ index: 0, title: 'Cart' }, { index: 1, title: 'Pay' }, { index: 27, title: '' }], designKit: 'This project has a design kit.', relayedByTaskAgent: true, noteIds: ['n-1', 'n-2'],
};
const IMAGE: Images = [{ number: 1, path: '/tmp/a b.png' }];
const IMAGES: Images = [...IMAGE, { number: 3, path: 'C:\\b.png' }];

const NOTE_LINES: [ArtifactNoteInput, string[]?][] = [
  [note()], [onBoard()], [onBoard(), FILES.boardFiles], [onBoard({ board: 5, boardTitle: '' }), FILES.boardFiles], [onBoard({ version: 1 }), FILES.boardFiles], [onBoard({ version: 'original', boardTitle: undefined })], [onBoard({ board: 0 }), ['']],
  [onBoard({ selector: 'main > p' })], [onBoard({ selector: 'p', elementText: 'Total "due"' })], [onBoard({ selector: '', elementText: 'x', rect: rect(1.5, 2.5, 3.49, -0.5) })], [onBoard({ selector: 'p', rect: rect(1, 2, 3, 4) })],
  [onBoard({ drawn: [rect(-10.4, -0.4, 820.5, 610)], boardSize: { width: 800, height: 600 }, rect: rect(1, 2, 3, 4) })], [onBoard({ drawn: [rect(-10.5, -30, 900, 700), rect(5, 5, 5, 5)], boardSize: { width: 800, height: 600 } })],
  [onBoard({ drawn: [rect(-10, -10, 9000, 9000)], selector: 'p' })], [onBoard({ drawn: [], rect: rect(1, 2, 3, 4) })], [note({ version: 3, rect: rect(-1.5, 0, 10, 10), number: 12, text: '\u00a0\ufeffx\n y\u2003' })],
];

const NOTES: [LocalArtifact, Version, Notes, string | null, About?, Images?][] = [
  [artifact(), 2, [note()], null], [artifact(), 2, [onBoard()], null], [artifact(), 2, [onBoard(), onBoard({ number: 3 })], '/tmp/view.png'], [artifact(), 2, [note(), onBoard()], '/tmp/view.png', FULL, IMAGES],
  [artifact(), 2, [note()], '/tmp/view.png', FULL, IMAGE], [artifact(), 2, [onBoard(), note()], '', { ...FULL, noteIds: ['one'] }], [artifact(), 2, [note(), note({ number: 2, text: 'And taller' })], null, FULL],
  [artifact(), 1, [note({ version: 1 }), note({ version: 'original' }), note({ version: 1 }), note()], null], [artifact(), 'original', [onBoard()], null, { relayedByTaskAgent: true }], [artifact(), null, [note()], null, { relayedByTaskAgent: true }],
  [artifact(), 2, [], null, FULL, IMAGE], [artifact(), 2, [], null, {}, IMAGES], [BLANK, null, [note()], null], [BLANK, null, [onBoard()], null, { drawingFolder: 'here' }], [original({}), 'original', [note()], null], [original({}), 'original', [onBoard()], null, { files: FILES }],
  ...['/clear now', '!ls', '#tag', '&amp', ' /x', '\u00a0/x', 'x /y', '$x', '@x'].map((text): [LocalArtifact, Version, Notes, null, About] => [artifact(), 2, [note({ text }), onBoard()], null, { noteIds: ['a', 'b'] }]),
  [artifact(), 2, [onBoard()], null, { brief: '', guide: '', designKit: '', drawingFolder: '', wireframeBoards: [], noteIds: [], files: null }], [artifact(), 2, [note()], null, { files: FILES }], [artifact(), 2, [note()], null, { guide: 'a </design-guide> b' }],
];

const ORIGINALS: LocalArtifact[] = [
  artifact({ versions: [], original: null }), original({}), original({ url: 'https://a.test/?a=1&b' }), original({ kind: 'claude', url: 'https://claude.ai/x' }), original({ kind: 'document', file: 'plan.docx', readable: 'readable.md' }), original({ kind: 'document', file: 'plan.docx' }), original({ kind: 'document' }),
  original({ kind: 'figma', url: 'https://figma.com/x' }), original({ kind: 'figma' }), original({ kind: 'image', file: 'a.png' }), original({ kind: 'pdf', file: 'a.pdf' }), original({ kind: 'pdf', file: 'a.pdf', readable: 'readable.md' }), original({ kind: 'video' as never, file: 'a.mp4' }),
];
const EDITS: [LocalArtifact, Notes, string | null, About?, Images?][] = [
  ...ORIGINALS.flatMap((held): [LocalArtifact, Notes, null, About][] => [[held, [], null, {}], [held, [], null, { originalBoards: 2 }], [held, [], null, { originalBoards: 1 }]]),
  [original({}), [note()], '/tmp/view.png', FULL, IMAGE], [original({}), [onBoard()], '/tmp/view.png', { noteIds: ['a'], files: FILES }], [original({}), [note(), onBoard(), note({ text: 'x' })], null, { noteIds: ['a', 'b', 'c'] }, IMAGES],
  [original({}), [], '/tmp/view.png', {}, IMAGE], [original({}), [], null, {}, IMAGES], [original({}), [note({ text: '/x' }), onBoard({ drawn: [rect(1, 2, 3, 4)] })], ''],
];

const RAW: unknown[] = [
  undefined, null, 'x', {}, [], [null, 5, 'x', [], {}], [{ text: 'a' }, { text: 5, number: 1 }, { text: ' \u00a0', number: 1 }, { text: 'a', number: '1' }, { text: 'a', number: 1.9 }, { text: 'a', number: -1.5, more: 1 }],
  [{ text: `${'x'.repeat(3999)}yz`, number: 1, boardTitle: 'b'.repeat(201), selector: 's'.repeat(301), elementText: 'e'.repeat(121) }],
  [0, -1, 2.7, '1', null, -0.5].map((board) => ({ text: 'a', number: 1, board })), ['original', 'Original', 0, 0.9, 1, 2.9, -1, null, '2'].map((version) => ({ text: 'a', number: 1, version })),
  [{ x: 1, y: 2, width: 3, height: 4, z: 5 }, { x: 1, y: 2, width: 3 }, { x: '1', y: 2, width: 3, height: 4 }, null, [], 'x'].map((held) => ({ text: 'a', number: 1, rect: held, drawn: [held, { x: 0, y: 0, width: 1.5, height: -1 }] })),
  [{ width: 5, height: 5 }, { width: 0, height: 5 }, { width: 5 }, { width: 5, height: -1 }, null].flatMap((boardSize) => [{ text: 'a', number: 1, boardSize, drawn: [rect(1, 2, 3, 4)] }, { text: 'a', number: 1, boardSize }, { text: 'a', number: 1, boardSize, drawn: 'x' }]),
  [{ text: `${'x'.repeat(3999)}\u{1F3A8}z`, number: 1, boardTitle: `${'b'.repeat(199)}\u{1F3A8}`, selector: `${'s'.repeat(299)}\u{1F3A8}`, elementText: `${'e'.repeat(119)}\u{1F3A8}` }],
  [{ text: 'a', number: 1, boardTitle: 5, selector: null, elementText: ['x'] }, { text: 'a', number: 1, boardTitle: '', selector: '', elementText: '' }],
  Array.from({ length: 52 }, (_, index) => ({ text: 'a', number: index })), [{ text: 'a', number: 1, drawn: Array.from({ length: 300 }, (_, index) => rect(index, 0, 1, 1)) }],
];

export const artifactMessages = {
  'note-lines': { call: messages.formatNote, inputs: NOTE_LINES },
  'wireframe-lines': { call: messages.wireframeLine, inputs: [[[]], ...[1, 2, 3].map((count) => [FULL.wireframeBoards?.slice(0, count)])] },
  'publish-messages': { call: messages.buildPublishMessage, inputs: [[artifact(), 2, ['1. Call it.', '2. Again.']], [artifact(), 1, [], 'Only draw.'], [artifact(), 1, ['x'], '']] },
  'checked-notes': { call: (value: unknown) => checkedNotes(value), inputs: RAW.map((value) => [value]) },
};

/** Recorded below `newer/`: what goes with a note changed after 0.74.0. */
export const newerMessages = {
  'brief-messages': { call: messages.buildBriefMessage, inputs: [['Draw it.'], ['Draw it.', FULL], ['', { designKit: 'Kit.' }], ['x', { guide: 'Rule.' }], ['x', { brief: '', guide: null }]] },
  'notes-messages': { call: messages.buildNotesMessage, inputs: NOTES },
  'edit-messages': { call: messages.buildEditMessage, inputs: EDITS },
};
