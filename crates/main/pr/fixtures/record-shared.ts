import { stripLogTimestamp, tailRawLog, tailToLastError } from '../../../../src/main/pr/shared/ci-log-tail';
import { forkRepositoryOf, type PRConnector, type ResolvedPR } from '../../../../src/main/pr/shared/pr-connector';
import { disambiguatePRCandidates, type DisambiguationCandidate } from '../../../../src/main/pr/shared/pr-disambiguate';
import { dispatchResolve, selectOwningConnectors, type ResolveKind } from '../../../../src/main/pr/shared/pr-dispatch';
import {
  PRResolverTransientError,
  PRResolverUnavailableError,
  PRSignInRequiredError,
} from '../../../../src/main/pr/shared/pr-errors';
import { RefusedSignIns } from '../../../../src/main/pr/shared/refused-sign-ins';
import { remoteUrlWithRepository, remoteUrlWithSegments, splitRemoteUrl } from '../../../../src/main/pr/shared/remote-url-path';
import { prReadinessNote } from '../../../../src/main/pr/pr-readiness-note';

type RecordedConnector = { name: string; owns: string[]; answer: [string, string] | null };
type RecordedCandidate = DisambiguationCandidate & { id: number; open?: boolean };

function connectorsOf(recorded: RecordedConnector[], asked: string[]): PRConnector[] {
  return recorded.map(({ name, owns, answer }) => {
    const lookup = async (): Promise<ResolvedPR | null> => {
      asked.push(name);
      const [kind, text] = answer as [string, string];
      if (kind === 'miss') return null;
      if (kind === 'found') return { url: text, number: 7, state: 'open' };
      if (kind === 'unavailable') throw new PRResolverUnavailableError(text);
      if (kind === 'sign-in') throw new PRSignInRequiredError(text);
      if (kind === 'transient') throw new PRResolverTransientError(text);
      throw new Error(text);
    };
    const connector: PRConnector = {
      name,
      matchesRemote: (urls) => urls.some((url) => owns.includes(url)),
      matchesCommand: () => false,
      extract: () => null,
    };
    if (answer) Object.assign(connector, { resolveForBranch: lookup, resolveByNumber: lookup, resolveByCommit: lookup });
    return connector;
  });
}

async function dispatch(recorded: RecordedConnector[], remoteUrls: string[] | null, kind: ResolveKind) {
  const asked: string[] = [];
  try {
    const found = await dispatchResolve({
      connectors: connectorsOf(recorded, asked),
      remoteUrls,
      repoCwd: '/repo',
      kind,
      invoke: (connector) => connector.resolveForBranch!('/repo', 'work'),
    });
    return { found: found?.url ?? null, error: null, asked };
  } catch (error) {
    return { found: null, error: [(error as Error).name, (error as Error).message], asked };
  }
}

function refusals(events: [string, string?, string?, (number | null)?][]): boolean[] {
  const refused = new RefusedSignIns();
  const answers: boolean[] = [];
  for (const [kind, site = '', savedAt = '', status = null] of events) {
    if (kind === 'note') refused.noteAnswer({ site, savedAt }, status);
    else if (kind === 'clear') refused.clear();
    else answers.push(refused.wasRefused({ site, savedAt }));
  }
  return answers;
}

const owner = (name: string, answer: [string, string] | null, owns = ['r1']): RecordedConnector => ({ name, owns, answer });
const line = (count: number, text = 'x') => text.repeat(count);
const REMOTES = [
  '', '   ', 'https://github.com/acme/app.git', 'https://github.com/acme/app', ' https://github.com/acme/app.GIT/ ',
  'https://user:secret@host.example:8443/group/sub/app.git//', 'ssh://git@github.com:22/acme/app.git', 'SSH://git@host/acme/app',
  'git@github.com:acme/app.git', 'git@github.com:/acme/app.git', 'github.com:acme/app', 'C:/repos/app', 'C:\\repos\\app',
  'host:\\share', '/srv/git/app.git', 'https://github.com/', 'https://github.com', 'https://github.com/.git', 'https://host/a b/c',
  'https://host/acme//app.git', 'git@host:.git', 'git@ssh.dev.azure.com:v3/org/project/repo', 'https://dev.azure.com/org/my%20project/_git/repo',
  'file:///srv/app.git', 'https://host/\u00e9quipe/\u{1F600}.git', '\uFEFFhttps://host/a/b', 'https://host/a/b.git.git', 'https://host///',
  'us er@host:acme/app', 'a@b@host:acme/app',
];

export default {
  'strip-log-timestamp': {
    call: stripLogTimestamp,
    inputs: [
      [''], ['2026-01-02T03:04:05Z built'], ['2026-01-02T03:04:05.1234567Z built'], ['2026-01-02T03:04:05.1Z  two spaces'],
      ['\uFEFF2026-01-02T03:04:05Z first'], ['\uFEFFplain'], ['2026-01-02T03:04:05 no zone'], ['x 2026-01-02T03:04:05Z'],
      ['2026-01-02T03:04:05Z'], ['\uFEFF\uFEFF2026-01-02T03:04:05Z twice'], ['2026-01-02T03:04:05Z2026-01-02T03:04:05Z both'],
    ],
  },
  'tail-to-last-error': {
    call: tailToLastError,
    inputs: [
      [[], 100], [[''], 100], [['one', 'two'], 100], [['one', 'two', '', '  ', '\t'], 100],
      [['##[group]Run', 'one', '##[endgroup]', 'two'], 100], [['a ##[group]kept', '##[groups]kept'], 100],
      [['one', '##[error]first', 'two', '##[error]last', 'after'], 100], [['\u001b[31mred\u001b[0m  ', 'x\u0085'], 100],
      [['aaaa', 'bbbb', 'cccc'], 14], [['aaaa', 'bbbb', 'cccc'], 13], [['aaaa', 'bbbb', 'cccc'], 9],
      [[line(30), line(30), 'end'], 60], [[line(30), 'mid', 'end'], 30], [[line(30), 'mid', 'end'], 27], [[line(30), 'mid', 'end'], 26],
      [[line(30), 'mid', 'end'], 23], [[line(30), 'mid', 'end'], 22], [[line(50)], 40], [[line(50)], 20], [[line(50)], 21], [[line(50)], 0],
      [[line(50)], 50], [[line(50)], 49], [['', '', 'end'], 4], [['', '', 'end'], 24], [['caf\u00e9 \u{1F600}\u{1F600}\u{1F600}'], 11],
      [[line(30, '\u{1F600}')], 25], [[line(30, '\u{1F600}')], 26], [['##[error]'], 100], [['x', '##[error]' + line(60)], 40],
      [['first', '', '', '##[error]bad'], 34],
    ],
  },
  'tail-raw-log': {
    call: (pieces: [string, number][], maxChars: number) =>
      tailRawLog(pieces.map(([text, times]) => text.repeat(times)).join(''), stripLogTimestamp, maxChars),
    inputs: [
      [[['', 1]], 100], [[['2026-01-02T03:04:05Z one\r\n2026-01-02T03:04:05Z ##[error]two\r\nafter\r\n', 1]], 100],
      [[['a\rb\r\nc\r', 1]], 100], [[['a\n\n\n', 1]], 100],
      [[['0123456789\n', 100_000]], 60], [[['start\n', 1], ['0123456789\n', 100_000], ['##[error]bad\n', 1], ['later line\n', 100_000]], 60],
      [[['0123456789\n', 10], ['##[error]bad\n', 1], ['later line\n', 100_000]], 2_000],
      [[['##[error]early', 1], [' no break', 200_000]], 50], [[['x', 1_000_001]], 40], [[['x', 1_000_000]], 40],
      [[['\u{1F600}', 500_001]], 41], [[['\u{1F600}', 500_001], ['x', 1]], 41], [[['\u{1F600}', 500_001], ['\n##[error]end\nrest', 1]], 60],
      [[['x', 1_200_000], ['\nlast', 1]], 40], [[['x', 1_200_000], ['\n', 1]], 40], [[['ab\r\n', 300_000]], 45],
    ],
  },
  'fork-repository-of': {
    call: forkRepositoryOf,
    inputs: [[false, 'a/b'], [null, 'a/b'], [undefined, 'a/b'], [true, 'a/b'], [true, ''], [true, null], [true, undefined]],
  },
  'disambiguate-pr-candidates': {
    call: (items: RecordedCandidate[], baseBranch?: string | null, branchHint?: string | null) =>
      disambiguatePRCandidates(items, {
        isOpen: (item) => item.open === true,
        baseBranch: baseBranch ?? undefined,
        branchHint: branchHint ?? undefined,
      })?.id ?? null,
    inputs: [
      [[]], [[{ id: 1, open: true, isCrossRepository: true }]], [[{ id: 1, isCrossRepository: true }, { id: 2 }]], [[{ id: 1 }]],
      [[{ id: 1, updatedAt: '2026-05-01T00:00:00Z' }, { id: 2, open: true, updatedAt: '2020-01-01T00:00:00Z' }]],
      [[{ id: 1, baseRefName: 'main' }, { id: 2, open: true }], 'main'],
      [[{ id: 1, open: true }, { id: 2, open: true, baseRefName: 'main' }], 'main'],
      [[{ id: 1, baseRefName: '' }, { id: 2, updatedAt: '2026-01-01T00:00:00Z' }], ''],
      [[{ id: 1 }, { id: 2, updatedAt: '2026-01-01T00:00:00Z' }, { id: 3, updatedAt: '2026-01-02T00:00:00Z' }]],
      [[{ id: 1, updatedAt: '2026-01-01T00:00:00Z' }, { id: 2, updatedAt: '2026-01-01T00:00:00.123Z' }]],
      [[{ id: 1, updatedAt: '2026-01-01T00:00:00.123Z' }, { id: 2, updatedAt: '2026-01-01T00:00:00Z' }]],
      [[{ id: 1, updatedAt: '2026-01-01T00:00:00+00:00' }, { id: 2, updatedAt: '2026-01-01T00:00:00Z' }]],
      [[{ id: 1, updatedAt: '2026-01-01T00:00:00.123456+00:00' }, { id: 2, updatedAt: '2026-01-01T00:00:00.123+00:00' }]],
      [[{ id: 1, open: true }, { id: 2, open: true }]],
      [[{ id: 1, open: true, headRefName: 'other' }, { id: 2, headRefName: 'work' }], null, 'work'],
      [[{ id: 1, headRefName: 'other' }, { id: 2, headRefName: 'another' }], null, 'work'],
      [[{ id: 1, headRefName: 'other' }], null, 'work'], [[{ id: 1, headRefName: 'other' }, { id: 2 }], null, ''],
      [[{ id: 1, headRefName: 'work', isCrossRepository: true }, { id: 2, headRefName: 'other' }], null, 'work'],
      [[{ id: 1, headRefName: 'work' }, { id: 2, open: true, headRefName: 'work' }, { id: 3, open: true, headRefName: 'x' }], 'main', 'work'],
    ],
  },
  'dispatch-resolve': {
    call: dispatch,
    inputs: [
      [[owner('a', ['miss', ''])], null, 'resolveForBranch'], [[owner('a', ['miss', ''])], [], 'resolveForBranch'],
      [[owner('a', ['miss', ''])], ['r9', 'r8'], 'resolveForBranch'], [[owner('a', null), owner('b', null)], ['r1'], 'resolveByCommit'],
      [[owner('a', null), owner('b', ['miss', ''])], ['r1'], 'resolveForBranch'], [[owner('a', ['miss', ''])], ['r1'], 'resolveForBranch'],
      [[owner('a', ['found', 'u1']), owner('b', ['found', 'u2'])], ['r1'], 'resolveForBranch'],
      [[owner('a', ['unavailable', 'gone'])], ['r1'], 'resolveForBranch'], [[owner('a', ['sign-in', 'host.example'])], ['r1'], 'resolveForBranch'],
      [[owner('a', ['unavailable', 'gone']), owner('b', ['miss', ''])], ['r1'], 'resolveForBranch'],
      [[owner('a', ['unavailable', 'gone']), owner('b', ['found', 'u2'])], ['r1'], 'resolveForBranch'],
      [[owner('a', ['unavailable', 'gone']), owner('b', ['transient', 'busy'])], ['r1'], 'resolveForBranch'],
      [[owner('a', ['transient', 'busy']), owner('b', ['unavailable', 'gone'])], ['r1'], 'resolveForBranch'],
      [[owner('a', ['transient', 'one']), owner('b', ['transient', 'two'])], ['r1'], 'resolveForBranch'],
      [[owner('a', ['sign-in', 'one']), owner('b', ['unavailable', 'two'])], ['r1'], 'resolveForBranch'],
      [[owner('a', ['error', 'boom']), owner('b', ['found', 'u2'])], ['r1'], 'resolveForBranch'],
      [[owner('a', ['unavailable', 'gone']), owner('b', ['error', 'boom'])], ['r1'], 'resolveForBranch'],
      [[owner('a', ['found', 'u1'], ['r2'])], ['r1', 'r2'], 'resolveByNumber'],
      [[owner('a', ['found', 'u1'], ['r2'])], ['r1', 'r2'], 'resolveForBranch'], [[owner('a', ['found', 'u1'], ['r2'])], ['r1', 'r2'], 'resolveByCommit'],
      [[owner('a', ['found', 'u1'], ['r2']), owner('b', ['miss', ''])], ['r1', 'r2'], 'resolveForBranch'],
    ],
  },
  'select-owning-connectors': {
    call: (recorded: RecordedConnector[], remoteUrls: string[], allowSecondaryFallback?: boolean) =>
      selectOwningConnectors(connectorsOf(recorded, []), remoteUrls, { allowSecondaryFallback }).map((connector) => connector.name),
    inputs: [
      [[owner('a', null), owner('b', null, ['r2'])], ['r1', 'r2']], [[owner('b', null, ['r2']), owner('c', null, ['r3'])], ['r1', 'r3', 'r2']],
      [[owner('b', null, ['r2'])], ['r1', 'r2'], false], [[owner('b', null, ['r2'])], ['r1', 'r2'], true], [[owner('a', null)], []], [[owner('a', null)], ['r7']],
    ],
  },
  'refused-sign-ins': {
    call: refusals,
    inputs: [
      [[['ask', 's', '1']]], [[['note', 's', '1', 401], ['ask', 's', '1'], ['ask', 's', '2'], ['ask', 't', '1']]],
      ...[null, 200, 403, 404, 408, 429, 499, 500, 502, 503].map((status) => [[['note', 's', '1', 401], ['note', 's', '1', status], ['ask', 's', '1']]]),
      [[['note', 's', '1', 401], ['note', 's', '2', 401], ['ask', 's', '1'], ['ask', 's', '2']]],
      [[['note', 's', '1', 401], ['note', 't', '1', 401], ['clear'], ['ask', 's', '1'], ['ask', 't', '1']]],
    ],
  },
  'split-remote-url': { call: splitRemoteUrl, inputs: REMOTES.map((url) => [url]) },
  'remote-url-with-segments': {
    call: remoteUrlWithSegments,
    inputs: [
      ...REMOTES.map((url) => [url, 2, ['fork', 'app']]), ['https://host/a/b/c.git', 3, ['x']], ['https://host/a/b/c.git', 4, ['x']],
      ['https://host/a/b', 0, ['x']], ['https://host/a/b', 1, []],
      ...['', '.', '..', 'a b', 'a\tb', 'a\\b', 'a:b', 'a/b', '...', '\u00e9', 'a\u00a0b', 'a\u0085b'].map((segment) => ['https://host/a/b.git', 1, [segment]]),
    ],
  },
  'remote-url-with-repository': {
    call: remoteUrlWithRepository,
    inputs: [['git@github.com:acme/app.git', 2, 'fork/app'], ['https://host/g/s/app', 3, 'x/y/z'], ['https://host/a/b', 2, ''], ['https://host/a/b', 2, '/x'], ['https://host/a/b', 2, '../x']],
  },
  'pr-readiness-note': {
    call: prReadinessNote,
    inputs: [
      [null, null], [undefined, undefined], ['open', null], ['open', 'ready'], ['draft', 'blocked'], ['merged', 'ready'], ['closed', 'failing'],
      [null, 'unknown'], ['open', ''], ['later-state', 'later-word'],
    ],
  },
};
