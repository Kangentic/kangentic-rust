/** Scenarios for the local artifacts. */
import type { Data, Part, Scenario, Step } from './stage';
import { useLocalArtifactsStore } from '../../../../../../src/renderer/stores/local-artifacts-store';

export const artifactStores: Record<string, Part> = { localArtifacts: { store: useLocalArtifactsStore, ordered: ['byKey', 'publishing'] } };

const FIRST = '2026-01-01T00:00:00.000Z';
const SECOND = '2026-01-02T00:00:00.000Z';
const THIRD = '2026-01-03T00:00:00.000Z';
const version = (number: number, savedAt = FIRST): Data => ({ number, savedAt, bytes: 1 });
const artifact = (id: string, more: Data = {}): Data => ({
  id, taskId: 't1', name: `Page ${id}`, kind: 'canvas', original: null, versions: [version(1), version(3)], nextVersion: 4, createdAt: FIRST, updatedAt: FIRST, ...more,
});
const LINK = 'https://example.test/pricing';
const original = (savedAt = FIRST): Data => ({ kind: 'web', url: LINK, file: 'index.html', bytes: 1, savedAt });

const act = (action: string, ...given: unknown[]): Step => ({ do: `localArtifacts.${action}`, with: given });
/** The same, on the task most scenarios are about. */
const on = (action: string, ...given: unknown[]): Step => act(action, 'alpha', 't1', ...given);
const answer = (method: string, value?: unknown, nth?: number): Step => ({ answer: `localArtifacts.${method}`, value, nth });
const fail = (method: string, message?: string): Step => ({ fail: `localArtifacts.${method}`, message });
const listed = (...given: unknown[]): Step[] => [answer('publishing', []), answer('list', given)];
const filled = [on('fetchTask'), ...listed(artifact('a', { updatedAt: SECOND }), artifact('b'))];
const changed = (projectId: string, taskId: string): Data => ({ projectId, taskId, artifactId: 'a', version: 1 });

const scenarios: Scenario[] = [
  {
    about: 'the artifacts of a task are listed',
    steps: [
      on('fetchTask'), answer('publishing', []), answer('list', [artifact('b'), artifact('a', { updatedAt: SECOND }), artifact('c')]),
      on('fetchTask'), fail('list'), answer('publishing', [{ artifactId: 'a', version: 3 }]),
      on('fetchTask'), fail('publishing'), answer('list', []),
      on('fetchTask'), fail('list', 'Error: gone'), fail('publishing', 'Error: gone'),
    ],
  },
  {
    about: 'only the newest list counts',
    steps: [
      on('fetchTask'), on('fetchTask'), answer('publishing', [], 1), answer('list', [artifact('new')], 1), ...listed(artifact('old')),
      on('fetchTask'), on('forgetTask'), on('forgetTask'), ...listed(artifact('old')),
      on('fetchTask'), on('forgetTask'), on('fetchTask'), answer('publishing', [], 1), answer('list', [artifact('new')], 1), ...listed(artifact('old')),
    ],
  },
  {
    about: 'a change lists only a task that is shown',
    before: [...filled, act('fetchTask', 'beta', 't2'), ...listed()],
    steps: [
      act('applyChanged', changed('beta', 't1')), act('applyChanged', changed('alpha', 't1')), ...listed(artifact('b')),
      act('applyChanged', { projectId: 'beta', taskId: 't2', artifactId: null, version: null }), ...listed(),
      act('loadKnownTasks'), ...listed(artifact('b')), ...listed(),
    ],
  },
  { about: 'no task is shown', steps: [act('loadKnownTasks')] },
  {
    about: 'something is deleted',
    before: filled,
    steps: [
      on('deleteVersion', 'a', 3), answer('deleteVersion'), on('deletePreviousVersions', 'a', 3), answer('deletePreviousVersions'), on('deleteArtifact', 'a'), answer('delete'),
      on('deleteVersion', 'a', 3), fail('deleteVersion', 'Error: busy'), on('deletePreviousVersions', 'a', 3), fail('deletePreviousVersions', 'Error: busy'), on('deleteArtifact', 'a'), fail('delete', 'Error: busy'),
    ],
  },
  {
    about: 'a new canvas is listed at once',
    steps: [
      on('newCanvas'), answer('newCanvas', artifact('early')), ...filled,
      on('fetchTask'), on('newCanvas'), answer('newCanvas', artifact('new', { updatedAt: THIRD })), ...listed(), ...listed(artifact('new')), on('newCanvas'), fail('newCanvas', 'Error: full'),
    ],
  },
  {
    about: 'a picture is drawn once for each save',
    steps: [
      act('loadStill', 'alpha', artifact('a')), answer('still', 'data:one'), act('loadStill', 'alpha', artifact('a')),
      act('loadStill', 'alpha', artifact('a', { versions: [version(1), version(3, SECOND)] })), fail('still'), act('loadStill', 'alpha', artifact('a', { versions: [version(1), version(3, SECOND)] })),
      act('loadStill', 'alpha', artifact('a'), 1), answer('still', null), act('loadStill', 'alpha', artifact('a'), 9), answer('still', null),
      act('loadStill', 'alpha', artifact('b', { versions: [], original: original() })), answer('still', 'data:two'), act('loadStill', 'alpha', artifact('b', { versions: [], original: original(SECOND) }), 'original'), answer('still', 'data:three'),
      act('loadStill', 'alpha', artifact('c', { versions: [] })), answer('still', null),
    ],
  },
  {
    about: 'notes go to the agent',
    before: filled,
    steps: (() => {
      const input = (artifactId: string): Data => ({ kind: 'notes', artifactId, version: 3, notes: [{ number: 1, text: 'Bigger', board: null }] });
      const ended = (artifactId: string, sessionId: string): Step => act('applyBuildEnded', { projectId: 'alpha', taskId: 't1', artifactId, sessionId });
      const sent = (sessionId: string | null): Step => answer('send', { outcome: 'sent', sessionId });
      return [
        on('send', input('a')), { wait: 1000 }, sent('s1'), ended('a', 's2'), ended('b', 's1'), ended('a', 's1'),
        on('send', input('gone')), sent('s1'), on('endBuilding'), on('endBuilding'),
        on('send', input('a')), sent(null), on('send', input('a')), sent(''), on('send', input('a')), answer('send', { outcome: 'held', sessionId: 's1' }), on('send', input('a')), fail('send', 'Error: no agent'),
        on('send', input('a')), ended('a', 's1'), sent('s1'),
        ended('a', 's1'), on('send', input('a')), ended('a', 's2'), sent('s1'), on('send', input('b')), ended('a', 's1'), sent('s1'),
      ];
    })(),
  },
  {
    about: 'the marks of a send stay until its picture is taken',
    steps: (() => {
      const mark = { board: 0, boardTitle: 'One', picks: [{ rect: { x: 1, y: 2, width: 3, height: 4 }, selector: '#a', elementText: 'A' }], strokes: [[{ x: 1.5, y: 2 }]], boardSize: { width: 10, height: 20 } };
      const notes = [{ id: 'n1', text: 'Bigger', version: 3, mark }, { id: 'n2', text: '', image: { path: 'one.png', thumbnail: 'data:image/png;base64,A', width: 1, height: 2 }, version: 'original', mark: null }];
      return [
        act('beginSend', 'k1', { id: 's1', noteIds: ['n1', 'n2'], picturing: { notes, pending: mark } }), act('beginSend', 'k1', { id: 's2', noteIds: [], picturing: null }),
        act('endSendPicture', 'k1', 's1'), act('endSendPicture', 'k2', 's1'), act('endSend', 'k1', 's1'), act('endSend', 'k1', 's9'), act('endSend', 'k1', 's2'), act('endSend', 'k2', 's1'), act('endSend', 'k3', 's1'),
      ];
    })(),
  },
  {
    about: 'a file comes in',
    before: filled,
    steps: (() => {
      const file = { fileName: 'brief.pdf', sourcePath: 'C:\\Users\\dev\\brief.pdf' };
      const at = (importId: string, sentBytes: number): Step => ({ push: 'localArtifacts.onImportProgress', with: [{ importId, sentBytes, totalBytes: 100 }] });
      return [
        on('importFile', { fileName: 'note.txt', dataBase64: 'AAAA' }), answer('importFile', artifact('note', { updatedAt: THIRD })), ...listed(),
        on('importFile', file), at('other', 99), at('id-1', 40), answer('importFile', artifact('file')), ...listed(), at('id-1', 100),
        on('importFile', { ...file, importId: 'mine' }), on('cancelImport'), on('cancelImport'), at('id-2', 50), fail('importFile', 'Error: aborted'), answer('cancelImport'), on('cancelImport'),
        on('importFile', file), fail('importFile', 'Error: disk full'), on('importFile', { fileName: 'note.txt', dataBase64: 'AAAA' }), fail('importFile', 'Error: too large'),
        on('importFile', file), on('cancelImport'), fail('cancelImport', 'Error: gone'), answer('importFile', artifact('late')), ...listed(),
        on('importFile', file), on('importFile', { ...file, fileName: 'second.pdf' }), at('id-5', 10), at('id-6', 20), on('cancelImport'), fail('importFile', 'Error: first'), fail('importFile', 'Error: second'),
      ];
    })(),
  },
  {
    about: 'a link is copied',
    before: filled,
    steps: [
      on('fetchTask'), on('copyLink', LINK, true), answer('snapshotOriginal', { outcome: 'saved', artifact: artifact('copy', { versions: [], original: original(), updatedAt: THIRD }) }), ...listed(), ...listed(artifact('copy')),
      on('copyLink', 'https://example.test', false), on('copyLink', 'https://example.test/', false), on('copyLink', 'https://example.test/', true), on('copyLink', 'https://example.test/', true), on('copyLink', LINK, false),
      answer('snapshotOriginal', { outcome: 'unopened' }), answer('snapshotOriginal', { outcome: 'unopened' }), on('copyLink', LINK, false), fail('snapshotOriginal', 'Error: offline'),
      act('copyLink', 'beta', 't9', LINK, true), answer('snapshotOriginal', { outcome: 'saved', artifact: artifact('other') }),
    ],
  },
  {
    about: 'an original is read again',
    steps: [
      on('retakeOriginal', 'a'), on('retakeOriginal', 'a'), on('retakeOriginal', 'a'), on('retakeOriginal', 'b'), answer('retakeOriginal'), fail('retakeOriginal'), fail('retakeOriginal'),
      on('retakeOriginal', 'a'), answer('retakeOriginal'),
    ],
  },
  {
    about: 'a version is published',
    steps: (() => {
      const ended = (artifactId: string, number: number): Step => act('applyPublishEnded', { projectId: 'alpha', taskId: 't1', artifactId, version: number, artifactName: 'Page', taskTitle: null, buttonShown: true, outcome: 'published', url: LINK });
      return [
        on('publish', 'a', 2), answer('publish'), ended('a', 1), ended('b', 2), ended('a', 2), ended('a', 2), on('publish', 'a', 3), fail('publish', 'Error: The Design agent is already publishing.'),
        on('publish', 'a', 3), on('publish', 'a', 4), fail('publish', 'Error: late'), answer('publish'), act('publish', 'alpha', 't2', 'c', 1), answer('publish'),
        on('fetchTask'), answer('publishing', [{ artifactId: 'b', version: 7 }]), answer('list', []), on('fetchTask'), answer('publishing', []), fail('list', 'Error: gone'),
      ];
    })(),
  },
  {
    about: 'a new canvas is made while a first list is read',
    steps: [on('fetchTask'), on('newCanvas'), answer('newCanvas', artifact('early')), ...listed(), ...listed(artifact('early'))],
  },
];

export const artifactScenarios = { 'local-artifacts': scenarios };
