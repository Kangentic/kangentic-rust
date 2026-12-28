import {
  MAX_ARTIFACT_URL_LENGTH,
  MAX_DISMISSED_ARTIFACTS,
  MAX_TASK_ARTIFACTS,
  applyArtifactChanges,
  artifactNamesByKey,
  borrowArtifactNames,
  foldArtifacts,
  hasArtifactChanges,
  listArtifacts,
  parseStoredArtifacts,
} from '../../../../../src/shared/artifacts/task-artifacts';
import type { ArtifactState } from '../../../../../src/shared/artifacts/task-artifacts';
import type { TaskArtifact, TaskArtifactChanges } from '../../../../../src/shared/types';
import { constant, each } from './shared';

const NOW = '2026-01-02T03:04:05.000Z';
const FIGMA = 'https://www.figma.com/design/AbC123xyz/My-File';
const MIRO = 'https://miro.com/app/board/uXjVabc123=/';
const CANVAS = 'https://claude.ai/artifact/WpdicMm97cV1F6AUGU3RFA';
const OLD_CANVAS = 'https://claude.ai/artifact/Old0canvasAaaaaaaaaaaa';
const NEW_CANVAS = 'https://claude.ai/artifact/New0canvasBbbbbbbbbbbb';
const EMPTY: ArtifactState = { artifacts: [], dismissed: [] };
const TITLE = 'Review';
const EARLIER = '2026-11-29T17:08:20.000Z';
const LATER = '2026-11-29T17:12:16.000Z';

const row = (url: string, overrides: Partial<TaskArtifact> = {}): TaskArtifact => ({
  url,
  name: null,
  source: 'user',
  added_at: NOW,
  ...overrides,
});
const publish = (url: string, account: string, addedAt: string, name = TITLE) =>
  row(url, { name, name_from: 'publish', source: 'publish', added_at: addedAt, account_id: account });

// The Rust struct holds `name_from` after the name.
const inOrder = ({ url, name, name_from, source, added_at, account_id }: TaskArtifact): TaskArtifact => ({
  url,
  name,
  name_from,
  source,
  added_at,
  account_id,
});

const holding = (...artifacts: TaskArtifact[]): ArtifactState => ({ artifacts: artifacts.map(inOrder), dismissed: [] });

function applyAll(state: ArtifactState, steps: TaskArtifactChanges[], now: string) {
  let current = state;
  return steps.map((changes) => {
    const result = applyArtifactChanges(current, changes, now);
    current = result;
    const { artifacts, dismissed, changed, added } = result;
    return [
      hasArtifactChanges(changes),
      { artifacts: artifacts.map(inOrder), dismissed, changed, added: added.map(inOrder) },
    ];
  });
}

const sources = ['user', 'agent', 'publish', 'detected'] as const;
const steps: [ArtifactState, TaskArtifactChanges[]][] = [
  [EMPTY, [{}, { add: [], remove: [], rename: [] }]],
  [EMPTY, [{ add: [{ url: FIGMA }, { url: MIRO, name: 'Flow' }], source: 'agent' }]],
  [EMPTY, [{ add: [{ url: FIGMA }, { url: 'https://figma.com/design/AbC123xyz/My-File/' }] }]],
  [EMPTY, [{ add: [{ url: 'ftp://example.org/x' }, { url: 'javascript:alert(1)' }, { url: 'nonsense' }, { url: 'https://example.com/x\n- a' }, { url: 'https://example.com/x\x1b[0m' }] }]],
  [EMPTY, [{ add: [{ url: `https://example.org/${'a'.repeat(MAX_ARTIFACT_URL_LENGTH - 20)}` }, { url: `https://example.org/${'b'.repeat(MAX_ARTIFACT_URL_LENGTH - 19)}` }] }]],
  [EMPTY, [{ add: [{ url: `  ${FIGMA} `, name: '  Home   page ' }, { url: MIRO, name: '   ', nameFrom: 'link' }, { url: CANVAS, name: `${'a'.repeat(198)} \u{1f600}` }] }]],
  [EMPTY, [{ add: Array.from({ length: MAX_TASK_ARTIFACTS + 5 }, (_, place) => ({ url: `https://example.org/${place}` })) }]],
  ...sources.map((source): [ArtifactState, TaskArtifactChanges[]] => [
    holding(row(FIGMA), row(MIRO, { name: 'Chosen' }), row(CANVAS, { name: 'Title', name_from: 'publish' })),
    [
      { add: [{ url: FIGMA, name: 'New' }, { url: MIRO, name: 'New' }, { url: CANVAS, name: 'New' }], source },
      { add: [{ url: FIGMA }, { url: CANVAS, name: 'New', nameFrom: 'borrowed' }, { url: OLD_CANVAS, name: 'Old', nameFrom: 'link' }], source },
    ],
  ]),
  [holding(row(FIGMA), row(MIRO)), [
    { remove: ['https://example.org/other'] },
    { remove: ['https://figma.com/design/AbC123xyz/My-File/'] },
    { add: [{ url: FIGMA }], source: 'detected' },
    { add: [{ url: FIGMA, name: 'Again' }], source: 'agent' },
    { remove: [MIRO], add: [{ url: MIRO, name: 'Again' }], rename: [{ url: FIGMA, name: 'x' }] },
  ]],
  [holding(row(FIGMA, { name: 'Title', name_from: 'publish' })), [
    { rename: [{ url: MIRO, name: 'X' }] },
    { rename: [{ url: FIGMA, name: 'Title' }] },
    { rename: [{ url: FIGMA, name: 'Title' }] },
    { add: [{ url: FIGMA, name: 'Other' }], source: 'publish' },
    { rename: [{ url: FIGMA, name: ' New ' }] },
    { rename: [{ url: FIGMA, name: null }] },
  ]],
  [{ artifacts: [], dismissed: [`${CANVAS}#page-1`, 'https://miro.com/app/board/uXjVabc123='] }, [
    { add: [{ url: CANVAS }], source: 'detected' },
    { add: [{ url: CANVAS }], source: 'user' },
    { add: [{ url: `${CANVAS}#page-2` }], source: 'detected' },
  ]],
  [{ artifacts: [row(CANVAS)], dismissed: [`${CANVAS}#page-1`] }, [{ remove: [CANVAS] }]],
  [{ artifacts: [row(FIGMA)], dismissed: Array.from({ length: MAX_DISMISSED_ARTIFACTS }, (_, place) => `https://example.org/${place}`) }, [{ remove: [FIGMA] }]],
  [EMPTY, [
    { add: [{ url: NEW_CANVAS }], source: 'detected' },
    { add: [{ url: NEW_CANVAS, name: TITLE, accountId: 'account-b' }], source: 'publish' },
    { add: [{ url: NEW_CANVAS, name: TITLE, accountId: 'account-a' }], source: 'publish' },
    { add: [{ url: FIGMA, accountId: '' }] },
  ]],
  // A full task still takes a name for a row it has.
  [EMPTY, [
    { add: Array.from({ length: MAX_TASK_ARTIFACTS }, (_, place) => ({ url: `https://example.org/${place}` })) },
    { add: [{ url: 'https://example.org/0', name: 'Late' }] },
  ]],
  [holding(row(CANVAS), row(`${CANVAS}#page-1`), row(FIGMA)), [{ remove: [CANVAS] }]],
  [EMPTY, [{ add: [{ url: `https://example.org/${'\u00e9'.repeat(8000)}` }] }]],
  [EMPTY, [{ add: [{ url: FIGMA, name: 'x', nameFrom: '' as never }] }, { add: [{ url: FIGMA, name: 'x', nameFrom: '' as never }] }]],
];

const accounts = { 'account-a': 'dev@example.com', 'account-b': 'dev.second@example.com', 'account-c': '' };
const lists: [TaskArtifact[], Record<string, string> | null][] = [
  [[], null],
  [[row(`${FIGMA}?node-id=1-2`), row(`${FIGMA}?node-id=3-4`), row(`${FIGMA}?a=1&node-id=5%3A6+7`), row(`${FIGMA}?node-id=`)], null],
  [[row(FIGMA), row('https://www.figma.com/design/ZzZ999/My-File'), row('https://www.figma.com/design/Qq1Abc777/My-File')], null],
  [[row('https://www.wiki.example.com/spec'), row(MIRO), row(FIGMA, { name: 'Mine' }), row('not a link')], null],
  [[publish(OLD_CANVAS, 'account-a', EARLIER), row(FIGMA), publish(NEW_CANVAS, 'account-b', LATER)], accounts],
  [[publish(OLD_CANVAS, 'account-a', EARLIER), publish(NEW_CANVAS, 'account-b', LATER)], null],
  [[publish(OLD_CANVAS, 'account-a', EARLIER), publish(NEW_CANVAS, 'account-a', LATER)], accounts],
  [[publish(OLD_CANVAS, 'account-a', EARLIER), publish(NEW_CANVAS, 'account-a', LATER), publish(FIGMA, 'account-b', LATER, 'Wireframes')], accounts],
  [[row(OLD_CANVAS, { name: TITLE, source: 'publish', added_at: EARLIER, account_id: 'account-a' }), publish(NEW_CANVAS, 'account-b', LATER)], accounts],
  [[publish(OLD_CANVAS, 'account-gone', EARLIER), publish(NEW_CANVAS, 'account-b', LATER), publish(CANVAS, 'account-c', LATER), publish(MIRO, '', LATER)], accounts],
  [[publish(MIRO, 'account-a', EARLIER, 'A'), publish(FIGMA, 'account-a', EARLIER, 'B'), publish(NEW_CANVAS, 'account-b', LATER, 'A'), publish(OLD_CANVAS, 'account-b', LATER, 'B'), publish(CANVAS, 'account-a', LATER, 'A')], accounts],
];

export const taskArtifacts = {
  // The longest name is not exported: 200 characters, which a name cut in the recording below shows.
  'task-artifact-limits': constant([MAX_TASK_ARTIFACTS, MAX_ARTIFACT_URL_LENGTH, MAX_DISMISSED_ARTIFACTS]),
  'apply-artifact-changes': {
    call: applyAll,
    inputs: steps.map(([state, changes]) => [state, changes, '2026-02-03T04:05:06.007Z']),
  },
  'has-artifact-changes': { call: hasArtifactChanges, inputs: each([null, {}, { rename: [{ url: FIGMA, name: null }] }]) },
  'fold-artifacts': {
    call: (state: ArtifactState) => {
      const { artifacts, dismissed, changed } = foldArtifacts(state);
      return { artifacts: artifacts.map(inOrder), dismissed, changed };
    },
    inputs: each([
      EMPTY,
      holding(row(CANVAS), row(FIGMA), row(`${CANVAS}#page-1`, { name: 'Canvas', name_from: 'publish' }), row(`${CANVAS}#artboard-2`, { name: 'Later' })),
      holding(row(`${CANVAS}#page-1`, { name: 'First' }), row(CANVAS, { name: 'Second' })),
      { artifacts: [], dismissed: [`${CANVAS}#page-1`, 'https://figma.com/design/AbC123xyz/My-File', `${CANVAS}#page-2`] },
      { artifacts: [], dismissed: Array.from({ length: MAX_DISMISSED_ARTIFACTS + 5 }, (_, place) => `https://example.org/gone-${place}`) },
      { artifacts: [row(CANVAS), row(FIGMA)], dismissed: ['https://miro.com/app/board/uXjVabc123='] },
      { artifacts: [], dismissed: [MIRO] },
    ]),
  },
  'borrow-artifact-names': {
    call: (named: TaskArtifact[][], keys: string[], rows: TaskArtifact[]) => {
      const names = artifactNamesByKey(named, new Set(keys));
      const borrowed = borrowArtifactNames(rows, names);
      return { names: Object.fromEntries(names), rows: borrowed.map(inOrder), borrowed: borrowed !== rows };
    },
    inputs: [
      [[[row(CANVAS)], [row(`${CANVAS}#page-1`, { name: 'Import design' })], [row(CANVAS, { name: 'Later name' })]], [CANVAS, 'https://figma.com/design/AbC123xyz/My-File'], [row(CANVAS), row(FIGMA, { name: 'Own' })]],
      [[[row(FIGMA, { name: 'A' }), row(CANVAS, { name: 'B' })], [row(MIRO, { name: 'C' })]], [CANVAS], [row(FIGMA), row(MIRO)]],
      [[], [], [row(FIGMA)]],
    ],
  },
  // The text the original stores, which is what the port has to write.
  'parse-stored-artifacts': {
    call: (raw: string | null) => JSON.stringify(parseStoredArtifacts(raw)),
    inputs: each([
      null,
      '',
      'not json',
      '{"url":"https://example.org"}',
      '"text"',
      '42',
      '[]',
      JSON.stringify([
        { url: FIGMA, name: 'A', source: 'agent', added_at: NOW },
        null,
        'text',
        { name: 'no url' },
        { url: 42 },
        { url: 'ftp://example.org/x' },
        { url: MIRO, name: 'Title', name_from: 'publish', source: 'publish', added_at: NOW, account_id: 'account-b', more: 1 },
        { url: MIRO, name: null, name_from: 'borrowed', source: 'detected', added_at: NOW },
        { url: MIRO, name: '', source: 'robot', name_from: 'link' },
        { url: MIRO, name: 7, source: 'detected', added_at: 5, account_id: '' },
        { url: ` ${MIRO}`, name: ' x ', name_from: 'robot' },
        { url: MIRO, name: '\u00e9"\\\u2028\u0001' },
        { url: MIRO, name: 'T', name_from: 'link' },
        { url: MIRO, name: 'T', name_from: 'borrowed' },
      ]),
    ]),
  },
  'list-artifacts': {
    call: (rows: TaskArtifact[], names: Record<string, string> | null) =>
      listArtifacts(rows, names ? (account: string) => names[account] ?? null : undefined).map(
        ({ artifact, name, platformId, tool, account }) => ({ artifact: inOrder(artifact), name, platformId, tool, account }),
      ),
    inputs: lists,
  },
};
