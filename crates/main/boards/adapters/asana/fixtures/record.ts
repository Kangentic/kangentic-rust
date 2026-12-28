// Records how the app talks to Asana: src/main/boards/adapters/asana/*.
import { AsanaAdapter } from '../../../../../../src/main/boards/adapters/asana/adapter';
import { AsanaClient } from '../../../../../../src/main/boards/adapters/asana/client';
import { isAsanaAuthedDownloadHost } from '../../../../../../src/main/boards/adapters/asana/constants';
// @ts-expect-error The recorder can import a name its file does not export.
import { parseCredential, type AsanaCredential } from '../../../../../../src/main/boards/adapters/asana/credential-store';
import { buildAsanaLabel, parseAsanaUrl } from '../../../../../../src/main/boards/adapters/asana/url-parser';
import fixture from '../../../../../../tests/fixtures/asana-tasks.json';
import { inOrder, outcomeOf, withAnswers, type Answer } from '../../../shared/fixtures/fake-fetch';

type Step = [method: string, ...given: unknown[]];

const NOW = '2026-11-17T12:00:00.000Z';
const credential: AsanaCredential = { accessToken: '1/12345:token', userEmail: 'dana@example.com', savedAt: NOW };

function call(steps: Step[], answers: Answer[]): Promise<unknown> {
  const client = new AsanaClient(credential);
  const adapter = new AsanaAdapter(client);
  const run = ([method, ...given]: Step): unknown => {
    switch (method) {
      case 'fetch': return adapter.fetch(given[0] as never, () => new Set(given[1] as string[])).then(inOrder);
      case 'check': return adapter.checkCli();
      case 'label': return adapter.resolveLabel(given[0] as string);
      case 'validate': return client.validateToken(given[0] as string).then((user) => user.email ?? '');
      default: throw new Error(method);
    }
  };
  return withAnswers(answers, async () => {
    const outcomes: unknown[] = [];
    for (const step of steps) outcomes.push(await outcomeOf(() => run(step)));
    return outcomes;
  });
}

const json = (value: unknown, status = 200): Answer => [status, JSON.stringify(value)];
const input = (more: object = {}): object => JSON.parse(JSON.stringify({ source: 'asana', repository: '1199', page: 1, perPage: 50, ...more }));
const fetch = (more: object = {}): Step => ['fetch', input(more), ['102']];
const tasks = (list: unknown, offset?: unknown): Answer => json({ data: list, next_page: offset === undefined ? null : { offset } });
const project = json({ data: { gid: '1199', name: ' Launch Prep ', workspace: { gid: '77' } } });
const one = (answer: Answer): [Step[], Answer[]] => [[fetch()], [answer]];

const field = (more: object): object => ({ name: 'F', ...more });
const list = [
  { gid: '101' },
  {
    gid: '102', name: '', notes: '\ufeff Notes caf\u00e9 \u{1f680} \n', html_notes: '<body><img src="https://app.asana.com/a.png"/><img src="https://x.example/b.png"></body>', completed: true, permalink_url: '', due_on: '', num_attachments: 0,
    created_at: '2026-01-05T12:34:56.789Z', assignee: { name: '' }, tags: [{ name: ' a ' }, { name: '' }, { name: null }, {}], memberships: [{}, { section: null }, { section: { name: '' } }, { section: { name: ' Doing ' } }, { section: { name: 'Done' } }],
    custom_fields: [
      field({ display_value: ' ' }), field({ display_value: '', text_value: 'text' }), field({ number_value: 0 }), field({ number_value: 0.1 }), field({ number_value: 1e21 }), field({ number_value: -2.5 }), field({ enum_value: { name: 'E' } }), field({ enum_value: { name: '' }, multi_enum_values: [{ name: 'x' }, {}, { name: '' }, { name: 'y' }] }),
      field({ enum_value: null, multi_enum_values: [{ name: '' }], date_value: { date: '2026-06-30' } }), field({ multi_enum_values: [], date_value: null }), field({}), { name: ' ', display_value: 'v' }, { name: null, display_value: 'v' }, { display_value: 'v' }, { name: ' P ', display_value: 'v' },
    ],
  },
  { gid: '103', name: null, due_on: '2026-02-01', completed: false, assignee: null, custom_fields: [field({})], modified_at: '2026-01-06T00:00:00.000Z' },
  { gid: '104', notes: 'n', due_on: '2026-02-01', tags: [], memberships: [], custom_fields: [field({ display_value: 'v' })] },
];
const file = { gid: 'a1', name: 'shot.png', size: 12, download_url: 'https://app.asana.com/d/1' };
const withFiles = ['1', '2', '3', '4', '5', '6', '7'].map((gid) => ({ gid, num_attachments: 1 }));

export default {
  'asana-requests': {
    call,
    now: NOW,
    files: {},
    inputs: [
      [[fetch({ state: 'all' })], [json(fixture), json({ data: [file, { ...file, gid: 'a2', name: null, size: null }, { ...file, gid: 'a3', name: '' }, { ...file, download_url: null }, { ...file, download_url: '' }] }), json({ data: null })]],
      one(tasks(list)), one(tasks(null)), one(json({})), one(json(null)), one(tasks([null])), ...[[null], [{ gid: '1', completed: true }, null]].map((given): [Step[], Answer[]] => [[fetch({ state: 'closed' })], [tasks(given)]]), one([200, 'hello']),
      [[fetch({ state: 'open' }), fetch({ state: 'open', page: 2 }), fetch({ state: 'open', page: 3 }), fetch({ state: 'open', page: 1 }), fetch({ state: 'open', page: 2 }), fetch({ page: 2 })], [tasks([], 'next=1&2'), tasks([], 'last'), tasks([]), tasks([])]],
      [[fetch({ state: 'closed', perPage: 10 }), fetch({ page: 0 }), fetch({ page: 1 }), fetch({ page: 2 }), fetch({ page: -1 })], [tasks(list), tasks([], 'one'), tasks([], ''), tasks([])]],
      [[fetch({ searchQuery: ' login bug & more ' }), fetch({ searchQuery: 'x', state: 'open' }), fetch({ searchQuery: 'x', state: 'closed' }), fetch({ searchQuery: 'login bug & more', page: 2 }), fetch({ searchQuery: '  ' }), ['label', '1199']], [project, tasks([], 'more'), tasks([]), tasks(list), tasks([]), tasks([])]],
      ...[{ data: null }, { data: {} }, { data: { workspace: null } }, { data: { workspace: { gid: '' } } }].map((answer): [Step[], Answer[]] => [[fetch({ searchQuery: 'x' })], [json(answer)]]),
      [[fetch({ searchQuery: 'x' })], [[404, 'gone']]],
      [[fetch()], [tasks(withFiles), ...withFiles.map(({ gid }): Answer => (gid === '3' ? [404, 'no'] : json({ data: [{ ...file, gid }] })))]],
      [[['check'], ['check'], ['check']], [json({ data: { gid: '1' } }), json(null), [403, 'x'.repeat(600)]]],
      [[['label', '1'], ['label', '1'], ['label', '2'], ['label', '2'], ['label', '3'], ['label', '4'], ['label', '5']], [project, json({ data: null }), json({ data: { name: ' ' } }), json({ data: {} }), [404, 'no'], json(null)]],
      [[['validate', 't 1'], ['validate', 't'], ['validate', 't'], ['validate', 't']], [json({ data: { email: 'a@b.example' } }), json({ data: {} }), [401, ` ${'y'.repeat(600)}`], json({})]],
      [[['check'], fetch()], [[401, 'z'.repeat(250)]]], [[fetch()], [[429, 'slow'], [500, ''], tasks([])]], [[fetch()], [[503, ''], [502, ''], [599, 'last']]], [[fetch()], [[503, ''], [404, 'gone']]],
    ] as Array<[Step[], Answer[]]>,
  },
  'asana-credential': {
    call: (plaintext: string) => {
      const { accessToken, userEmail } = parseCredential(plaintext) ?? {};
      return [accessToken ?? null, userEmail || null];
    },
    inputs: [credential, { ...credential, refreshToken: 'old', expiresAt: NOW }, { ...credential, userEmail: undefined }, { ...credential, accessToken: '' }, { ...credential, accessToken: 5 }, { token: 'abc' }, null, [], 'text'].map((stored) => [JSON.stringify(stored)]),
  },
  'asana-download-host': {
    call: isAsanaAuthedDownloadHost,
    inputs: ['app.asana.com', 's3.amazonaws.com', 'app.asana.com.evil.com', 'app.asana.com:8443', 'cdn.example.com', ''].map((host) => [host]),
  },
  'asana-url': {
    call: (url: string) => buildAsanaLabel(parseAsanaUrl(url).repository),
    inputs: [
      'https://app.asana.com/0/1234567890', 'https://app.asana.com/0/1234567890/list?focus=true', 'http://app.asana.com/0/12/34', 'https://app.asana.com/0/12?x', 'https://app.asana.com/1/42/project/99', 'https://app.asana.com/1/42/project/99/list', 'see https://app.asana.com/0/12/list for more',
      'https://app.asana.com/0/12#top', 'https://app.asana.com/0/12\n', ' https://app.asana.com/0/12', 'https://app.asana.com/0/\u0661\u0662', 'HTTPS://app.asana.com/0/12', 'https://app.asana.com/', 'https://app.asana.com/0/not-a-gid/list', 'https://app.asana.com/1/x/project/9', 'https://github.com/owner/repo', '',
    ].map((url) => [url]),
  },
};
