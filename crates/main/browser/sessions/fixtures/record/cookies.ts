// Which cookies go from one jar to another, and how each is written there.
import type { Cookie, Session } from 'electron';
import { cookieDomainMatches, cookieToSetDetails, copyCookies, isLocalCookieDomain, type CookieCopyFilter } from '../../../../../../src/main/browser/cookie-seed';
import { enumerateProjectPartitions } from '../../../../../../src/main/browser/browser-partition-cleanup';

const NOW_SECONDS = 1_800_000_000;
const base: Cookie = {
  name: 'a', value: '1', domain: '.example.com', path: '/', secure: false, httpOnly: false, hostOnly: false, session: false, sameSite: 'lax', expirationDate: NOW_SECONDS + 10_000,
};
const without = (field: keyof Cookie, rest: Partial<Cookie> = {}): Cookie => {
  const copy = { ...base, ...rest };
  delete copy[field];
  return copy;
};

const cookies: Cookie[] = [
  base,
  { ...base, path: '/x', httpOnly: true },
  { ...base, domain: 'accounts.example.com', hostOnly: true },
  { ...base, domain: 'accounts.example.com' },
  { ...base, hostOnly: true },
  { ...base, domain: '' },
  { ...base, domain: '..example.com' },
  { ...base, path: '' },
  ...['__Host-x', '__Secure-x', '__host-x'].flatMap((name) => [false, true].map((secure) => ({ ...base, name, secure, path: '/sub' }))),
  ...(['unspecified', 'no_restriction', 'strict'] as const).flatMap((sameSite) => [false, true].map((secure) => ({ ...base, sameSite, secure }))),
  { ...base, expirationDate: NOW_SECONDS },
  { ...base, expirationDate: NOW_SECONDS - 0.5 },
  { ...base, expirationDate: NOW_SECONDS + 0.25 },
  without('domain'), without('path'), without('expirationDate', { session: true }),
];

async function copy(all: Cookie[], filter: CookieCopyFilter, refused: string[], flushFails: boolean): Promise<object> {
  const written: object[] = [];
  let flushes = 0;
  const source = { cookies: { get: async () => all } } as unknown as Session;
  const target = {
    cookies: {
      set: async (details: { name: string }) => {
        if (refused.includes(details.name)) throw new Error('Failed to set cookie');
        written.push(details);
      },
      flushStore: async () => {
        flushes += 1;
        if (flushFails) throw new Error('no store');
      },
    },
  } as unknown as Session;
  return { result: await copyCookies(source, target, filter), written, flushes };
}

const jar: Cookie[] = [
  { ...base, name: 'dev', domain: 'localhost' }, { ...base, name: 'login', domain: '.example.com' }, { ...base, name: 'other', domain: 'mail.example.org' },
  { ...base, name: 'old', expirationDate: 1 }, without('domain', { name: 'nowhere' }), { ...base, name: 'refused' },
];

const project = '11111111-1111-1111-1111-111111111111';
const own = '11111111111111111111111111111111';
const other = '99999999999999999999999999999999';
const files = Object.fromEntries([
  `kng-${own}-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa`, `kng-${own}-identity`, `kng-${own}-terminals`, `kng-${other}-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa`,
  // Another project whose id starts the same.
  `kng-${own.slice(0, 31)}2-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa`, `kng-${own.slice(0, 31)}2-identity`,
  `kng-${own}-short`, 'kngbrowser-abcd1234', 'kangentic-browser', 'some-other-consumer',
].map((folder) => [`/repo/Partitions/${folder}/Cookies`, '']));

export default {
  'cookie-is-local': {
    call: isLocalCookieDomain,
    inputs: [
      'localhost', '.localhost', 'app.localhost', '127.0.0.1', '.127.0.0.1', '::1', '[::1]', 'LOCALHOST', '.App.LocalHost', '127.255.255.254', '..localhost', '',
      '.example.com', 'notlocalhost.com', 'localhost.example.com', '127.0.0.1.example.com', '128.0.0.1', '0.0.0.0',
    ].map((domain) => [domain] as [string]),
  },
  'cookie-domain-matches': {
    call: cookieDomainMatches,
    inputs: [
      ['.example.com', ['example.com']], ['accounts.example.com', ['example.com']], ['example.com', ['.example.com']], ['Example.COM', ['other.org', '.EXAMPLE.com']],
      ['notexample.com', ['example.com']], ['.example.org', ['example.com']], ['.any.example', undefined], ['.any.example', []], ['example.com', ['']], ['a.', ['']], ['', ['']],
    ] as [string, string[] | undefined][],
  },
  'cookie-to-set-details': { call: cookieToSetDetails, inputs: cookies.map((cookie) => [cookie, NOW_SECONDS] as [Cookie, number]) },
  'copy-cookies': {
    call: copy,
    now: '2026-01-01T00:00:00.900Z',
    inputs: [
      [jar, {}, [], false], [jar, {}, ['refused'], true], [jar, { excludeLocal: false }, [], false], [jar, { includeDomains: ['example.com'] }, [], false], [[], {}, [], false],
    ] as [Cookie[], CookieCopyFilter, string[], boolean][],
  },
  'project-partitions': { call: enumerateProjectPartitions, files, inputs: [[project, '/repo'], [null, '/repo'], [project, '/repo/nowhere'], ['', '/repo']] as [string | null, string][] },
};
