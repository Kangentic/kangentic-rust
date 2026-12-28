import {
  ACCOUNT_PROBLEM_LEVELS,
  classifyFailureDetail,
  COUNT_REASON_MESSAGES,
  REASON_LEVELS,
  reasonOf,
  scrubFailureDetail,
  sendableFacts,
  sendableTags,
} from '../../../../../src/main/accounts/account-report';

// The report itself goes through Sentry, which the recorder has not. So this records what is made for it.
const details = [
  'Weekly usage limit reached', 'Please log in again', 'Please login', 'Sign in', 'getaddrinfo ENOTFOUND host', 'Service unavailable',
  'Request denied by policy', '   ', '', '\u00a0\ufeff', 'Something odd happened', '429 Too Many Requests', '1429', 'token expired, network down',
  'HTTP 503', '5030', 'error 401', 'timed out', 'time out', 'timeout', 'was refused', 'not found', 'QUOTA', 'rate  limit',
  'Acme Corp workspace hit its usage limit', '\u{1f600} 502 \u{1f600}', 'unauthorised', 'unauthorized', 'socket hang up', 'K\u212a token',
];

const texts = [
  'Encrypted content organization_id did not match for dev@example.com at C:\\Users\\dev\\repo using org-AbCdEfGhIjKlMnOpQrStUvWxYz0123',
  `first\n${'word '.repeat(200)}`, 'a\n\n  b', '  a\u00a0\u2028b  ', '',
  'open C:\\Work\\acme\\file.txt failed', 'open /var/lib/acme/file failed', 'POST https://api.example.com/v1/billing returned 402',
  'at /Users/dev/.agent/state.json for dev@example.com', '/home/dev', '/home/dev/x y', 'C:/Users/dev/repo', '"C:\\Users\\dev\\a" \'/home/dev\'',
  'a.b+c-d@e-f.g.h', 'no@domain', '\u00e9@example.com', 'x'.repeat(23), 'x'.repeat(24), `${'x'.repeat(24)}\u00e9`,
  `${'\u{1f600}'.repeat(120)}`, '</a/b>', 'see /a/b and /c', 'a/b/c', '<path>/x/y', 'word:/a/b', '//server/share/x',
];

export default {
  'account-problem-levels': { call: () => ACCOUNT_PROBLEM_LEVELS, inputs: [[]] },
  'account-reason-levels': { call: () => REASON_LEVELS, inputs: [[]] },
  'account-count-messages': { call: () => COUNT_REASON_MESSAGES, inputs: [[]] },
  'account-problem-reason': {
    call: (facts: Parameters<typeof reasonOf>[0]) => reasonOf(facts),
    inputs: ['run-failed', 'all-signed-out', 'Acme Corp said no at 10:41', 'a', '', 'A', 'a1', 'a_b', `a${'b'.repeat(31)}`, `a${'b'.repeat(32)}`, 'ab\n', 5, null]
      .map((reason): [Parameters<typeof reasonOf>[0]] => [{ reason }]),
  },
  'account-sendable-facts': {
    call: sendableFacts,
    inputs: [
      [{ entry: 'projects', blocksAccount: true, accounts: 2, reason: null }], [{ detail: 5, a: 1 }], [{ detail: null }],
      ...details.map((detail): [Parameters<typeof sendableFacts>[0]] => [{ a: 1, detail, b: 'x' }]),
    ],
  },
  'account-sendable-tags': {
    call: sendableTags,
    inputs: [[{
      run_failure: 'timeout', agent_cli_version: '2.1.319', run_exit: 'C:\\Users\\dev\\claude exited 1', 'Acme Corp': 'x', agentName: 'x', a1: 'x',
      [`a${'b'.repeat(31)}`]: 'x', [`a${'b'.repeat(32)}`]: 'x', long: 'x'.repeat(48), longer: 'x'.repeat(49), plus: 'a+b-c_d.e', dot: '.a', empty: '', line: 'a\n',
    }], ...['0', '<100', '<10k', '10k+', '<101', 'timeout', ''].map((bucket): [Record<string, string>] => [{ output_length: bucket, output_shape: bucket }])],
  },
  'classify-failure-detail': { call: classifyFailureDetail, inputs: details.map((detail): [string] => [detail]) },
  'scrub-failure-detail': { call: scrubFailureDetail, inputs: texts.map((text): [string] => [text]) },
};
