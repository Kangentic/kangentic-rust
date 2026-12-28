// The plain functions of the artifact views. tests/logic.rs asks the port the same.
import {
  draftAddArtifact, draftNameOf, draftRemoveArtifact, draftRenameArtifact, linksToAdd, previewArtifacts,
} from '../../../../../../src/renderer/components/artifacts/artifact-draft';
import {
  EMPTY_NOTES_DRAFT, addImageNote, addNote, addStroke, canAddNote, canSend, clearPending, imageNumbers, imagesToSend, isNotesDraftEmpty,
  notePick, notesToSend, notesVersion, placePick, readNotesDraft, removeNote, updateNote, viewerMarks, withoutNotes,
} from '../../../../../../src/renderer/components/artifacts/view/artifact-notes-model';
import type { ArtifactNotesDraft } from '../../../../../../src/renderer/components/artifacts/view/artifact-notes-model';
import {
  artifactBytes, artifactCardKind, buildingVersionOf, linkName, pairLinksWithLocalCopies, shownVersion, versionsBytes, versionsNewestFirst,
} from '../../../../../../src/renderer/components/artifacts/view/artifacts-view-model';
import { placeNoteField } from '../../../../../../src/renderer/components/artifacts/view/mark-note-place';
import type { PlaceBox } from '../../../../../../src/renderer/components/artifacts/view/mark-note-place';
import { fitLayout, fullSizeLayout, heldOverview, roomUnder, shiftIntoView } from '../../../../../../src/renderer/components/artifacts/view/overview-layout';
import { publishButtonState } from '../../../../../../src/renderer/components/artifacts/view/publish-button-state';
import { dotShows, firstShownCard, stopAt, stopsToDraw, tickAt, timelineLayout, timelineStops } from '../../../../../../src/renderer/components/artifacts/view/timeline-model';
import type { LocalArtifact, TaskArtifact, TaskArtifactChanges } from '../../../../../../src/shared/types';
import { artifact, link, original, sorted } from './samples';

type Version = 'original' | number;
type Step = [name: string, ...values: unknown[]];

const rect = (x: number, y: number, width: number, height: number) => ({ x, y, width, height });
const button = { selector: 'button.primary', text: 'Buy now', rect: rect(10, 20, 100, 30) };
const heading = { selector: 'h1', text: '', rect: rect(0, 0, 40, 10) };
const box = (x: number, y: number, width: number, height: number) => ({ selector: '', text: '', rect: rect(x, y, width, height) });
const size = { width: 800, height: 600 };
const image = (name: string) => ({ path: `/pasted/${name}.png`, thumbnail: 'data:image/png;base64,AA==', width: 40, height: 30 });

const take = (draft: ArtifactNotesDraft, [name, ...values]: Step): ArtifactNotesDraft => {
  const [first, second, third, fourth] = values as never[];
  switch (name) {
    case 'stroke': return addStroke(draft, first, second, third, fourth);
    case 'pick': return placePick(draft, first, second, notePick(third), fourth);
    case 'note': return addNote(draft, first, second, third);
    case 'image': return addImageNote(draft, first, second, third);
    case 'update': return updateNote(draft, first, second);
    case 'remove': return removeNote(draft, first);
    case 'without': return withoutNotes(draft, first);
    case 'clear': return clearPending(draft);
    default: throw new Error(name);
  }
};

// `same` says whether the step gave the draft it was given, which decides what is saved and told again.
const readings = (draft: ArtifactNotesDraft, same: boolean) => ({
  same,
  draft,
  empty: isNotesDraftEmpty(draft),
  can: ['', ' ', 'x'].map((text) => [canAddNote(draft, text), canSend(draft, text)]),
  numbers: [...imageNumbers(draft.notes)],
  images: imagesToSend(draft),
  notes: notesToSend(draft),
  version: notesVersion(draft, 7),
  marks: (['original', 1, 2] as const).map((version) => viewerMarks(draft, version)),
});

const steps = (count: number, step: (index: number) => Step): Step[] => Array.from({ length: count }, (_, index) => step(index));
const pick = (element: object, board = 0, version: Version = 'original'): Step => ['pick', board, `Board ${board}`, element, version];
const stroke = (points: [number, number][], board = 0, boardSize?: object): Step => ['stroke', board, `Board ${board}`, points.map(([x, y]) => ({ x, y })), ...(boardSize ? [boardSize] : [])];
const note = (text: string, version: Version, id: string): Step => ['note', text, version, id];

const noteScenes: Step[][] = [
  [],
  [pick(button), note('  Make this green \u{feff}', 2, 'a')],
  [note('Tighter spacing', 1, 'a'), note('   ', 1, 'b'), note('Größer 😀', 2, 'c')],
  [stroke([]), stroke([[1, 1]]), stroke([[5, 9]], 0, size), stroke([[2, 2]], 1), note('line', 1, 'a')],
  [stroke([[1, 1]]), pick(button), pick(heading), pick(button), note('both', 1, 'a')],
  [note('one', 1, 'a'), ['update', 'a', ' two '], ['update', 'a', '  '], ['update', 'x', 'three'], ['remove', 'x'], ['remove', 'a']],
  [...steps(51, (index) => note(`n${index}`, 1, `id-${index}`)), ['without', ['id-0', 'id-50', 'gone']], ['without', []]],
  [stroke([[10.4, 20.6], [60.5, 80.5], [-2.5, 3]], 0, size), note('drawn', 1, 'a'), stroke([[1, 1], [4, 4]]), note('second', 2, 'b'), ['remove', 'a']],
  [pick(button), stroke([[-20, 30], [300, 700]], 0, size), stroke([[500, 500], [520, 520]], 0), note('x', 1, 'a')],
  [pick(button), note('o', 'original', 'a'), pick(heading), note('v1', 1, 'b'), pick(heading, 2)],
  [pick(button), ['clear'], ['clear']],
  [...steps(42, (index) => stroke([[index, index]])), note('many', 1, 'a')],
  [...steps(14, (index) => pick({ selector: `p${index}`, text: `t${index}`, rect: rect(index * 100, 0, 50, 50) })), pick({ selector: 'p3', text: 'again', rect: rect(9000, 0, 5, 5) }), pick({ selector: 'big', text: '', rect: rect(0, 0, 450, 60) })],
  [['image', image('one'), 1, 'i1'], note('text', 2, 'a'), ['image', image('two'), 2, 'i2'], pick(button), note('marked', 'original', 'b')],
  [pick(button), ['image', image('one'), 3, 'i1'], ['remove', 'i1']],
  [...steps(12, (index) => ['image', image(`p${index}`), 1, `i${index}`]), note('t', 1, 'a')],
  // Boxes that nest: in the waiting mark, in a written note, around two notes, and with what waits.
  [pick(button), pick(box(20, 25, 10, 10)), pick(box(0, 0, 400, 400)), pick(box(-2, -2, 400, 404))],
  [pick(button, 0, 1), note('buy', 1, 'a'), pick(box(20, 25, 10, 10), 0, 1), pick(box(20, 25, 10, 10), 0, 2), pick(box(20, 25, 10, 10), 1, 1)],
  [pick(button, 0, 1), stroke([[1, 1]]), note('one', 1, 'a'), pick(box(300, 300, 20, 20), 0, 1), stroke([[9, 9]], 0, size), note('two', 1, 'b'), note('far', 1, 'c'), pick(heading, 0, 1), pick(box(-5, -5, 500, 500), 0, 1)],
  [pick(box(300, 300, 20, 20), 0, 1), stroke([[9, 9]], 0, size), note('two', 1, 'b'), pick(button, 0, 1), stroke([[7, 7]]), pick(box(0, 0, 500, 500), 0, 1)],
  [pick(button, 0, 1), note('a', 1, 'a'), stroke([[7, 7]]), pick(box(20, 25, 10, 10), 0, 1)],
  [...steps(12, (index) => pick({ selector: `p${index}`, text: '', rect: rect(index * 100, 0, 50, 50) }, 0, 1)), note('full', 1, 'a'), pick({ selector: 'in', text: '', rect: rect(10, 10, 5, 5) }, 0, 1), ...steps(3, (index) => pick({ selector: `q${index}`, text: '', rect: rect(5000 + index * 100, 0, 50, 50) }, 0, 1)), note('more', 1, 'b'), pick(box(0, -1, 9000, 80), 0, 1)],
  // Two marks that join are cut at the most picks and strokes one can have.
  [pick(heading, 0, 1), pick(box(5000, 0, 50, 50), 0, 1), note('two', 1, 'a'), ...steps(12, (index) => pick(box(100 + index * 200, 0, 50, 50), 0, 1)), pick(box(-5, -5, 200, 100), 0, 1)],
  [pick(heading, 0, 1), ...steps(30, (index) => stroke([[index, 1]])), note('drawn', 1, 'a'), pick(box(100, 0, 50, 50), 0, 1), ...steps(30, (index) => stroke([[index, 2]])), pick(box(-5, -5, 200, 100), 0, 1)],
  // A full draft takes no picture, and the text a note had already makes a new draft.
  [...steps(50, (index) => note(`n${index}`, 1, `id-${index}`)), ['image', image('late'), 1, 'late'], ['update', 'id-3', 'n3'], ['without', ['gone']]],
];

const wholeNote = { id: 'a', text: 'Hi', version: 2, mark: { board: 1, boardTitle: 'B', picks: [{ rect: button.rect, selector: 'b', elementText: 'x', more: 1 }], strokes: [[{ x: 1, y: 2, z: 3 }]], boardSize: size } };
const drafts: unknown[] = [
  null, undefined, 'text', 4, [], {}, { notes: 'x', pending: 3 }, { notes: [null, 1, 'x', [], {}] },
  { notes: [wholeNote], pending: wholeNote.mark, more: true },
  { notes: [{ ...wholeNote, version: 0 }, { ...wholeNote, version: 1.5 }, { ...wholeNote, version: 'v1' }, { ...wholeNote, version: 'original' }, { ...wholeNote, id: 3 }, { ...wholeNote, text: ' ' }, { ...wholeNote, text: ' kept ' }, { ...wholeNote, text: 2 }] },
  { notes: Array.from({ length: 53 }, (_, index) => ({ id: `${index}`, text: 'n', version: 1 })) },
  { notes: [{ id: 'i', text: 'dropped', version: 1, image: image('a'), mark: wholeNote.mark }, { id: 'j', text: '', version: 1, image: { ...image('a'), thumbnail: 'https://x' } }, { id: 'k', text: 'kept', version: 1, image: { ...image('a'), width: 0 } }, { id: 'l', text: 'kept', version: 1, image: { ...image('a'), path: 3 } }, { id: 'm', text: 'kept', version: 1, image: 'x' }] },
  ...[
    { board: -1, strokes: [[]] }, { board: 1.5, strokes: [[]] }, { board: '1', strokes: [[]] }, { board: 0 }, { board: 0, strokes: [] }, { board: 0, strokes: [[]] },
    { board: 0, boardTitle: 3, strokes: ['x', [{ x: 1 }, null, 'p', { x: 1, y: '2' }, { x: 1, y: 2 }]] },
    { board: 0, strokes: Array.from({ length: 43 }, () => [{ x: 1, y: 1 }]) }, { board: 0, strokes: ['x', ...Array.from({ length: 41 }, () => [{ x: 1, y: 1 }])] },
    { board: 0, picks: [] }, { board: 0, picks: [null, { selector: 'x' }, { rect: button.rect }, { rect: { ...button.rect, x: null }, selector: 'x' }, { rect: button.rect, selector: '', elementText: 4 }] },
    { board: 0, picks: Array.from({ length: 14 }, (_, index) => ({ rect: button.rect, selector: `${index}` })) },
    { board: 0, strokes: [[]], boardSize: { width: 0, height: 4 } }, { board: 0, strokes: [[]], boardSize: { width: 3 } }, { board: 0, strokes: [[]], boardSize: size },
  ].map((pending) => ({ pending })),
];

const kinds = ['web', 'claude', 'figma', 'pdf', 'image', 'video', 'audio', 'text', 'document', 'file', 'hologram'];
const files = [undefined, 'notes', 'notes.MD', 'a.b.markdown', 'plan.xlsx', 'letter.docm', 'talk.pptx', 'data.CSV', 'dot.', '.hidden', 'İ.İX'];
const versionless = kinds.flatMap((kind) => files.map((file) => artifact([], { original: original({ kind: kind as never, file }) })));
const bare = artifact([], { original: null });
const records = [artifact([1, 3, 2]), artifact([2, 1], { original: null }), artifact([]), bare, artifact([4], { nextVersion: 9 })];

const claude = 'https://claude.ai/public/artifacts/0a1b2c3d-0000-4000-8000-000000000001';
const figma = 'https://www.figma.com/design/AbCdEf123/Checkout-flow';
const copyOf = (id: string, url: string, createdAt: string, name = `Copy ${id}`) => artifact([], { id, name, createdAt, original: original({ kind: 'web', url, file: undefined }) });
const copies = [copyOf('c1', claude, '2026-12-01T10:00:00.000Z'), copyOf('c2', `${claude}/`, '2026-12-02T10:00:00.000Z'), copyOf('c3', 'https://example.com/a/', '2026-12-01T10:00:00.000Z'), artifact([1], { id: 'own', original: null })];
const links = [link(claude, { name: 'Pricing' }), link(figma)];

const published = { url: 'https://claude.ai/x', version: 2, publishedAt: '2026-12-01T10:00:00.000Z' };
const boxes: PlaceBox[] = [rect(100, 200, 80, 30), rect(780, 200, 80, 30), rect(0, 100, 900, 40), rect(0, 460, 900, 60), rect(400, 200, 60, 30), rect(0, 0, 900, 600), rect(-200, -100, 50, 50), rect(1200, 900, 50, 50), rect(300, 20, 10.5, 10.5)];
const other = [rect(500, 190, 100, 60), rect(480, 0, 200, 600)];

const changes: TaskArtifactChanges[] = [
  {}, { add: [{ url: figma }] }, { add: [{ url: figma, name: 'Flow ' }], rename: [{ url: claude, name: 'New' }] }, { remove: [claude] }, { remove: [`${claude}/`], rename: [] },
  { add: [{ url: claude, name: null }], remove: [figma], rename: [{ url: figma, name: null }, { url: 'https://example.com/a', name: 'A' }] },
];
const urls = [claude, figma, `${claude}/`, figma.replace('www.', ''), 'https://example.com/a', 'not a link'];
const everyChange = <Rest extends unknown[]>(rest: Rest[]) => changes.flatMap((change) => urls.flatMap((url) => rest.map((more): [TaskArtifactChanges, string, ...Rest] => [change, url, ...more])));
const saved: TaskArtifact[][] = [[], links];

const stopCounts = [1, 2, 4, 5, 6, 20, 26, 40];
const widths = [0, 40, 111.5, 250, 600, 987.25];

export const logic = {
  'notes-scenes': {
    call: (scene: Step[]) => {
      let draft = EMPTY_NOTES_DRAFT;
      return sorted([readings(draft, true), ...scene.map((step) => {
        const before = draft;
        draft = take(before, step);
        return readings(draft, draft === before);
      }).slice(-6)]);
    },
    inputs: noteScenes.map((scene): [Step[]] => [scene]),
  },
  'notes-read': { call: readNotesDraft, inputs: drafts.map((draft): [unknown] => [draft]) },
  'artifact-record': {
    call: (record: LocalArtifact) => ({
      kind: artifactCardKind(record),
      bytes: [artifactBytes(record), versionsBytes(record.versions)],
      newest: versionsNewestFirst(record).map((version) => version.number),
      shown: ([null, 'original', 1, 2, 9] as const).map((picked) => shownVersion(record, picked)),
      building: [null, 0, 1, 3, 4].map((latest) => buildingVersionOf(record, latest)),
      stops: timelineStops(record),
    }),
    inputs: [...records, ...versionless].map((record): [LocalArtifact] => [record]),
  },
  'link-names': {
    call: (url: string, onTask: TaskArtifact[], local: LocalArtifact[]) => linkName(url, onTask, local),
    inputs: [...urls, 'https://example.com/a?b=c#d'].flatMap((url) => saved.flatMap((onTask) => [[], copies].map((local): [string, TaskArtifact[], LocalArtifact[]] => [url, onTask, local]))),
  },
  'link-copies': {
    call: (from: string[], local: LocalArtifact[]) => {
      const { copyByLink, ownCards } = pairLinksWithLocalCopies(from, local);
      return { copies: [...copyByLink].map(([url, copy]) => [url, copy.id]), own: ownCards.map((card) => card.id) };
    },
    inputs: [[], [claude], [`${claude}/`, 'https://example.com/a'], [figma]].map((from): [string[], LocalArtifact[]] => [from, copies]),
  },
  'timeline-places': {
    call: (count: number, width: number) => {
      const layout = timelineLayout(count, width);
      const stops = timelineStops(artifact(Array.from({ length: count }, (_, index) => index + 1), { original: null }));
      return {
        layout: [layout.shownCards, layout.cardWidth, layout.pitch],
        ticks: stops.map((_, index) => tickAt(layout, count, width, index)),
        hits: [-500, 0, 1, width / 3, width / 2, width, width + 500].map((x) => stopAt(layout, count, width, x)),
        first: stops.map((_, index) => firstShownCard(layout, count, index)),
        dots: stops.map((_, index) => dotShows(count, index)),
        drawn: stops.map((_, index) => stopsToDraw(layout, stops, index).map((stop) => stop.version)),
      };
    },
    inputs: stopCounts.flatMap((count) => widths.map((width): [number, number] => [count, width])),
  },
  'overview-layout': {
    call: (width: number, height: number, cards: number) => {
      const plain = ({ columns, width: across, zoom }: ReturnType<typeof fullSizeLayout>) => [columns, across, zoom];
      const fit = fitLayout({ width, height }, cards, 170);
      return [plain(fullSizeLayout(width)), plain(fit), roomUnder(cards, fit.columns)];
    },
    inputs: [[200, 400], [700, 500], [1448, 780], [2400, 1200], [10, 10]].flatMap(([width, height]) => [0, 1, 3, 6, 12, 22, 47, 80].map((cards): [number, number, number] => [width, height, cards])),
  },
  'overview-held': {
    call: (x: number, y: number, zoom: number, height: number, under: number) => heldOverview({ x, y, zoom }, { width: 976, height }, { width: 1001, height: 600 }, under),
    inputs: [[-400, 300], [500, 500], [-9000, -9000], [-100, -50]].flatMap(([x, y]) => [0.5, 1, 2].flatMap((zoom) => [500, 536, 900].flatMap((height) => [12, 52].map((under): [number, number, number, number, number] => [x, y, zoom, height, under])))),
  },
  'shift-into-view': { call: shiftIntoView, inputs: [[20, 100, 12, 500], [-30, 50, 12, 500], [450, 530, 12, 500], [100, 900, 12, 500], [12, 500, 12, 500]] as [number, number, number, number][] },
  'publish-button': {
    call: publishButtonState,
    inputs: [true, false].flatMap((canPublish) => ([null, 'original', 1, 2] as const).flatMap((shown) => [true, false].flatMap((pdf) => [undefined, published].flatMap((page) => [undefined, 0, 5].map((publishingVersion): Parameters<typeof publishButtonState> => [{ canPublish, shown, pdf, published: page, publishingVersion }]))))),
  },
  'note-field-place': {
    call: placeNoteField,
    inputs: boxes.flatMap((mark) => [{ width: 900, height: 600 }, { width: 200, height: 90 }].flatMap((view) => [[], other].map((others): Parameters<typeof placeNoteField> => [mark, { width: 280, height: 60 }, view, { top: 56, bottom: 72 }, others]))),
  },
  'draft-add': { call: (change: TaskArtifactChanges, url: string) => sorted(draftAddArtifact(change, url)), inputs: everyChange([[]]) },
  'draft-remove': { call: (change: TaskArtifactChanges, url: string, onTask: TaskArtifact[]) => sorted(draftRemoveArtifact(change, url, onTask)), inputs: everyChange(saved.map((links): [TaskArtifact[]] => [links])) },
  'draft-rename': {
    call: (change: TaskArtifactChanges, url: string, onTask: TaskArtifact[], name: string) => sorted(draftRenameArtifact(change, onTask, url, name)),
    inputs: everyChange(saved.flatMap((onTask) => ['', ' ', 'Pricing', 'Two '].map((name): [TaskArtifact[], string] => [onTask, name]))),
  },
  'draft-name': {
    call: (change: TaskArtifactChanges, url: string, name: string | null) => draftNameOf(change, { url, name }),
    inputs: everyChange([[null], ['Saved']]),
  },
  'draft-preview': { call: previewArtifacts, inputs: changes.flatMap((change) => saved.map((onTask): [TaskArtifact[], TaskArtifactChanges] => [onTask, change])) },
  'links-to-add': {
    call: linksToAdd,
    inputs: ['', '  ', claude, ` ${claude}#part `, `see ${claude} and ${figma}, ok`, 'no link here', 'example.com', 'https://example.com/a\nhttps://example.com/b', 'https://example.com/ü', 'https://example.com/a,', '(https://example.com/a).'].map((text): [string] => [text]),
  },
};
