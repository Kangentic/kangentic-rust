// Records how the app talks to Trello: src/main/boards/adapters/trello/*.
import { TrelloAdapter } from '../../../../../../src/main/boards/adapters/trello/adapter';
import { TrelloClient, credentialFieldFromRefusal, isDeadCredentialRefusal } from '../../../../../../src/main/boards/adapters/trello/client';
import { buildAuthorizeUrl, isTrelloAuthedDownloadUrl, trelloAuthorizationHeader } from '../../../../../../src/main/boards/adapters/trello/constants';
// @ts-expect-error The recorder can import a name its file does not export.
import { parseCredential, type TrelloCredential } from '../../../../../../src/main/boards/adapters/trello/credential-store';
// @ts-expect-error The recorder can import a name its file does not export.
import { describeTrelloSignInError, sealedToken } from '../../../../../../src/main/boards/adapters/trello/oauth';
import { buildTrelloLabel, parseTrelloUrl } from '../../../../../../src/main/boards/adapters/trello/url-parser';
import board from '../../../../../../tests/fixtures/trello-board.json';
import { inOrder, outcomeOf, withAnswers, type Answer } from '../../../shared/fixtures/fake-fetch';

type Step = [method: string, ...given: unknown[]];

const NOW = '2026-11-17T12:00:00.000Z';
const credential: TrelloCredential = { kind: 'own-key', apiKey: 'key"1,', token: 'ATTA token', savedAt: NOW };

function call(steps: Step[], answers: Answer[]): Promise<unknown> {
  const client = new TrelloClient(credential);
  const adapter = new TrelloAdapter(client);
  const run = ([method, ...given]: Step): unknown => {
    switch (method) {
      case 'fetch': return adapter.fetch(given[0] as never, () => new Set(given[1] as string[])).then(inOrder);
      case 'check': return adapter.checkCli();
      case 'label': return adapter.resolveLabel(given[0] as string);
      case 'boards': return client.listBoards();
      case 'validate': return client.validate(given[0] as string, given[1] as string);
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
const input = (more: object = {}): object => JSON.parse(JSON.stringify({ source: 'trello', repository: 'AbC123xy', page: 1, perPage: 50, state: 'all', ...more }));
const fetches = (lists: unknown[], cards: unknown[], ...inputs: object[]): [Step[], Answer[]] =>
  [(inputs.length > 0 ? inputs : [input()]).map((one): Step => ['fetch', one, ['6731f2a00000000000000104']]), [json(lists), json(cards)]];
// Every later first page reads the board again.
const again = (inputs: object[]): [Step[], Answer[]] =>
  [inputs.map((one): Step => ['fetch', one, []]), inputs.flatMap(() => [json(board.lists), json(board.cards)])];

const id = '6731f2a00000000000000101';
const upload = { id: 'a1', name: ' log.txt ', url: 'https://trello.com/1/cards/ab/attachments/cd/download/log.txt', bytes: 12, isUpload: true };
const image = 'https://trello.com/1/cards/ab/attachments/ce/download/shot.png';
const lists = [
  { id: 'right', name: ' Right ', pos: 2.5 }, { id: 'left', name: 'Left', pos: -1, closed: false }, { id: 'none', name: ' ' }, { id: 'old', name: 'Old', pos: 9, closed: true },
  { id: 'same', name: 'Same', pos: 9 }, { id: 'twice', name: 'One', pos: 20 }, { id: 'twice', name: 'Two', pos: 21 },
];
const cards = [
  { id },
  { id: '6731f2a00000000000000102', name: ' Full ', desc: ` Text ![shot](${image})\n`, idList: 'right', idShort: 138, shortUrl: 'https://trello.com/c/abc', due: '2026-11-28T17:00:00.000Z', start: '2026-11-01T00:00:00.000Z', dueComplete: true,
    dateLastActivity: '2026-11-15T09:00:00.000Z', labels: [{ id: 'l1', name: ' bug ' }, { id: 'l2', name: '', color: 'green' }, { id: 'l3', color: 'green' }, { id: 'l4' }, { id: 'l5', name: null, color: ' ' }],
    members: [{ id: 'm1', fullName: ' Sam Lee ', username: 'sam' }, { id: 'm2', username: 'dana' }, { id: 'm3' }],
    attachments: [upload, { ...upload, id: 'a2', url: image }, { ...upload, id: 'a3', name: ' ' }, { ...upload, id: 'a4', bytes: null }, { ...upload, id: 'a5', url: ' ' }, { id: 'a6', url: 'https://example.com/a' }, { id: 'a7', url: ' https://example.com/b ', isUpload: false }, { id: 'a8' }],
    checklists: [
      { id: 'c1', name: 'Second', pos: 2, checkItems: [{ id: 'i1', name: ' b ', state: 'complete', pos: 2 }, { id: 'i2', name: 'a', state: 'incomplete', pos: 1 }, { id: 'i3', name: ' ' }] },
      { id: 'c2', name: ' ', pos: 1, checkItems: [{ id: 'i4', name: 'c' }] }, { id: 'c3', name: 'Empty', pos: 0, checkItems: [] }, { id: 'c4', name: 'Missing' },
    ] },
  { id: '6731f2a00000000000000103', name: 'Archived', closed: true, idList: 'left', shortUrl: '', idShort: null, members: [{ id: 'm1', username: '' }], due: '', dateLastActivity: '2026-11-15T09:00:00.000Z' },
  { id: '6731f2a00000000000000104', name: 'On an archived list', idList: 'old', dateLastActivity: '2026-11-16T09:00:00.000Z' }, { id: '6731f2a00000000000000105', idList: 'none', name: null, desc: null, labels: [] },
  { id: 'short', idList: 'same' }, { id: 'zzzzzzzzzz', idList: 'gone' }, { id: '12zzzzzzzz', idList: 'twice' }, { id: 'ffffffff00', idList: 'right' }, { id, name: 'The same card again' },
];
const boards = [
  { id: 'b1', name: 'Sprint', shortLink: 'AbC123xy', url: 'https://trello.com/b/AbC123xy/sprint', organization: { id: 'o1', displayName: ' Acme ' } }, { id: 'b2', name: 'No link', shortLink: '' }, { id: 'b3', shortLink: 'Zz9Yy8xW' },
  { id: 'b4', name: '  Padded  ', shortLink: 'Pad00001', url: '', organization: null }, { id: 'b5', name: ' ', shortLink: 'x', url: null, organization: { id: 'o', displayName: ' ' } }, { id: 'b6', shortLink: null }, { id: 'b7', shortLink: 5 },
];
const fails = (...answers: Answer[]): [Step[], Answer[]] => [[['boards']], answers];
const path = '/1/cards/6731f2a00000000000000101/attachments/6730f0000000000000000001/download/a.png';

export default {
  'trello-requests': {
    call,
    now: NOW,
    inputs: [
      fetches(lists, cards), fetches([], []),
      fetches(
        [{ id: 'twice', name: 'Sent first', pos: 5 }, { id: 'between', name: 'Between', pos: 3 }, { id: 'twice', name: 'Sent last', pos: 1 }],
        ['-731f2a000', '+731f2a000', ' 731f2a00', '0x731f2a0', '0X731f2a0', '-0x31f2a0', '0xzzzzzzz', '--31f2a00', '-', ' 0x1'].map((cardId, index) => ({ id: cardId, idList: index % 2 === 0 ? 'twice' : 'between' })),
      ), fetches(lists, cards, input({ state: 'closed' }), input({ state: 'open', page: 2, perPage: 3 }), input({ state: undefined, page: 2, perPage: 0 }), input({ page: 3, perPage: 4 }), input({ page: 9 })),
      ...['', '  ', '#138', ' OUTLOOK ', 'green', 'backlog', 'sam', 'sam green', 'none-of-them'].map((searchQuery) => again([input({ searchQuery })])),
      again([input({ perPage: 2 }), input({ perPage: 2, page: 0 }), input({ repository: 'a b/c?', perPage: 0, page: -3 })]),
      [[['check'], ['boards']], [json([]), json(boards)]], [[['check'], ['check']], [[401, 'x'], json([])]],
      [[['label', 'a b/c'], ['label', 'a b/c'], ['label', 'other'], ['label', 'other'], ['label', 'x'], ['label', 'y']], [json({ name: ' Sprint ' }), json({ name: ' ' }), json({}), [404, 'no'], json(null)]],
      ...[json({}), json(null), [200, 'hello'] as Answer, [200, ''] as Answer, [404, ' not found '] as Answer, [403, 'x'.repeat(350)] as Answer, [401, ' unauthorized permission requested '] as Answer, [401, ''] as Answer, json([null])].map((answer) => fails(answer)),
      fails([429, 'rate limit'], json([])), fails([503, ''], [500, 'boom'], [599, ' last ']), fails([503, ''], [404, 'gone']),
      [[['fetch', input(), []]], [[404, 'no board'], json([])]], [[['fetch', input(), []]], [json([]), json({})]], [[['fetch', input(), []]], [json([]), json([null])]],
      [[['validate', 'k', 't'], ['validate', 'k 1', 't"'], ['validate', 'k', 't'], ['validate', 'k', 't'], ['validate', 'k', 't']], [json([]), [401, 'invalid key'], [401, ' '], [500, 'y'.repeat(250)], [302, '']]],
    ] as Array<[Step[], Answer[]]>,
  },
  'trello-refusals': {
    call: (text: string) => [credentialFieldFromRefusal(text), isDeadCredentialRefusal(text)],
    inputs: [
      'invalid key', 'Invalid Token', 'expired token', 'expired key', 'invalid key or token', 'invalid keys', 'xinvalid token', 'invalid  token', 'unauthorized permission requested', 'KEY', 'a key_1', 'invalid to\u212Aen', 'invalid \u212Aey', '\u00e9invalid key\u00e9', '',
    ].map((text) => [text]),
  },
  'trello-download-url': {
    call: isTrelloAuthedDownloadUrl,
    inputs: [
      `https://trello.com${path}`, `https://api.trello.com${path}`, `HTTPS://TRELLO.COM${path.toUpperCase()}`, `http://trello.com${path}`, `https://trello.com.example.com${path}`, `https://trello.com:8443${path}`, `https://trello.com:443${path}`,
      `https://user@trello.com${path}`, `https://www.trello.com${path}`, 'https://trello.com/b/AbC123xy/sprint-board', 'https://api.trello.com/1/members/me', 'https://trello.com/1/cards/x/attachments/1/download/a', `https://trello.com/a/..${path}`, 'not a url',
    ].map((url) => [url]),
  },
  'trello-authorize': {
    call: (apiKey: string, token: string, returnState?: string) => [buildAuthorizeUrl(apiKey, { returnState }), trelloAuthorizationHeader(apiKey, token)],
    inputs: [['key-1', 'tok'], ['a"b,c', 'tok en'], ['k', 't', 'abc_-123'], ['k', 't', 'a+b/c= &'], ['k', 't', '']],
  },
  'trello-credential': {
    call: (plaintext: string) => {
      const parsed = parseCredential(plaintext);
      return { saved: parsed && JSON.stringify(parsed) };
    },
    inputs: [
      credential, { ...credential, kind: 'kangentic-key' }, { ...credential, kind: 'other' }, { ...credential, kind: undefined }, { ...credential, apiKey: '' }, { ...credential, apiKey: undefined }, { ...credential, token: '' }, { ...credential, token: 5 },
      { ...credential, savedAt: undefined }, { ...credential, savedAt: 5, extra: true }, null, [], 'text',
    ].map((stored) => [JSON.stringify(stored)]),
  },
  'trello-sealed-token': {
    call: sealedToken,
    inputs: ['{"token":"ATTA1"}', '{"token":"has space"}', '{"token":"line\\n"}', '{"token":""}', '{"token":5}', '{}', 'null', '[]', '"text"', 'not json at all', ''].map((plaintext) => [plaintext]),
  },
  'trello-sign-in-error': {
    call: describeTrelloSignInError,
    inputs: [['access_denied', 'Token request rejected'], ['access_denied', ' '], ['access_denied', null], ['invalid_request', null], ['server_error', ''], ['odd_code', null], ['', null], ['x', ' spaced ']],
  },
  'trello-url': {
    call: (url: string) => buildTrelloLabel(parseTrelloUrl(url).repository),
    inputs: [
      'https://trello.com/b/AbC123xy', 'https://trello.com/b/AbC123xy/sprint-board?filter=member:dana', 'https://www.trello.com/b/AbC123xy/', '  https://trello.com/b/AbC123xy/sprint-board\n', 'http://trello.com/b/AbC123xy#comments',
      'https://trello.com/b/AbC-123', 'https://trello.com/b/', 'https://trello.com/c/Xk92LmQa/138-invite-emails', 'https://trello.com/w/acme-product', 'https://example.com/b/AbC123xy', 'HTTPS://trello.com/b/AbC123xy', 'not a url',
    ].map((url) => [url]),
  },
};
