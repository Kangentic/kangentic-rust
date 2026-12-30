// Records what every board uses: src/main/boards/shared.
import crypto from 'node:crypto';
import { formatCommentsSection } from '../../../../../src/main/boards/shared/comments-section';
import { mediaTypeFromFilename, redirectKeepsSignIn } from '../../../../../src/main/boards/shared/download-file';
import { convertHtmlToMarkdown } from '../../../../../src/main/boards/shared/html-to-markdown';
import { extractInlineImageUrls } from '../../../../../src/main/boards/shared/mapping';
import { isNoAnswerStatus } from '../../../../../src/main/boards/shared/network-error';
import { createPkcePair } from '../../../../../src/main/boards/shared/pkce';
import { retryAfterMsFrom } from '../../../../../src/main/boards/shared/rate-limit';
import {
  JIRA_SEAL_INFO,
  SealedPayloadError,
  TRELLO_SEAL_INFO,
  createSealedSignInKeys,
  decodeBase64Url,
  // @ts-expect-error The recorder exports it.
  openSealedPayload,
} from '../../../../../src/main/boards/shared/sealed-token';
import { isSignInRenewalDue } from '../../../../../src/main/boards/shared/sign-in-renewal';

const texts = (values: string[]): [string][] => values.map((value) => [value]);

const html = [
  // The inputs of azure-devops-html-converter.test.ts.
  '', '<p>Hello world</p>', '<strong>bold</strong>', '<b>bold</b>', '<em>italic</em>', '<i>italic</i>',
  '<a href="https://example.com">link text</a>', '<img src="https://example.com/img.png" />',
  '<img src="https://example.com/img.png" alt="screenshot" />',
  '<h1>Title</h1>', '<h2>Subtitle</h2>', '<h3>Section</h3>', '<h4>Subsection</h4>', '<h5>Minor</h5>', '<h6>Smallest</h6>',
  '<ul><li>Item 1</li><li>Item 2</li></ul>', '<ol><li>First</li><li>Second</li><li>Third</li></ol>',
  '<code>foo()</code>', '<pre><code>const x = 1;</code></pre>', 'line1<br/>line2', 'line1<br>line2', 'above<hr/>below',
  '&amp; &lt; &gt; &quot; &#39; &nbsp;', 'a &amp; b', '&bogus;', '&#169;', '&#x27;', '&amp;lt;', '&#38;amp;', '&amp;#39;',
  '&amp;amp;', 'write &amp;nbsp; for a hard space', '&#128512;', '&#x1F600;', '&#99999999;', '&#x7FFFFFFF;',
  '<scr<x>ipt>alert(1)</scr<x>ipt>', '<img src=">" onerror=alert(1)>', '<div><span>text</span></div>',
  '<span class="custom">text</span>', '<p><strong>bold <em>and italic</em></strong></p>', '<p>A</p><p></p><p></p><p>B</p>',
  `<div>The following ticket:<br>
<ul><li><a href="https://dev.azure.com/ACME/_workitems/edit/1001">Bug 1001</a>: Legacy records have missing fields</li></ul>
Does <strong>NOT</strong> appear in the release notes.</div>`,
  // Tags in another case, with attributes and over several lines.
  '<P CLASS="a">One\ntwo</P><BR />three<HR>', '<H2 id="x">A <b>b</b>\n c</H2>after', '<A  title="t"\n HREF=\'/x\' target=_blank>go</A>',
  '<img alt="first" src="a.png">', '<img src="a.png" alt="">', '<IMG\u00a0src="b.png">', '<br\u00a0/>', '<br\ufeff>',
  // A tag that only starts like another, and a letter JavaScript does not take for an s.
  '<body>text</body>', '<blockquote>quoted</b>', '<iframe>x</iframe>', '<item>x</i>', '<\u017ftrong>x</strong>', '<link>x</li>',
  // Nested and broken lists.
  '<ul><li>a<ul><li>b</li></ul></li><li>c</li></ul>', '<ol start="4"><li> a </li>\n<li><p>b</p></li></ol><ol><li>c</li></ol>', '<ul>no items</ul>',
  '<li>alone</li>', '<ul><li>open',
  // Code keeps its tags or loses them, by how it is wrapped.
  '<pre>a <i>b</i> &lt;c&gt;</pre>', '<pre class="x"><code class="y">a <i>b</i> &lt;c&gt;</code></pre>', '<code>a &amp;&amp; <b>b</b></code>',
  // Text that means something to a replacement.
  '<b>$1 $& $$</b>', '<h1>$1</h1>', '<p>$2</p>', '<a href="$2">$1</a>',
  // Entities at the edges of what a number can say, half an emoji, and a name every object has.
  '&#0;', '&#xD83D;&#xDE00;', '&#xD800;x', '&#x10FFFF;', '&#x110000;', '&#00000000000000000000065;', '&AMP;&Lt;&NBSP;x', '&#X41;', '&constructor;',
  '&lt;b&gt;not bold&lt;/b&gt;', '&;', '&#;', '&#x;',
  'a\n\n\n\n\nb', '\u00a0 x \ufeff', '< not a tag >', '1 < 2 and 3 > 2', '<>', '<p>unclosed', 'caf\u00e9 \ud83d\ude00',
];

const comments = [
  [{ author: 'Dana', createdAt: '2026-03-05T10:07:00.000Z', html: '<p>First</p>' }],
  [
    { author: '  Sam  ', createdAt: '2026-03-05T22:30:00.123+0100', html: 'one<br>two' },
    { author: null, createdAt: '2026-12-31T23:59:59Z', html: '' },
    { author: '   ', createdAt: '', html: '<b>x</b>' },
    { author: 'Kim', createdAt: ' yesterday ', html: 'y' },
  ],
  [
    { author: 'Noon', createdAt: '2026-07-01T12:00:00Z', html: 'n' },
    { author: 'Midnight', createdAt: '2026-07-01T00:00:00Z', html: 'm' },
    { author: 'Date only', createdAt: '2026-07-01', html: 'd' },
    { author: 'No zone', createdAt: '2026-07-01T09:05', html: 'z' },
    { author: 'Overflow', createdAt: '2026-02-30T09:05:00Z', html: 'o' },
    { author: 'No such month', createdAt: '2026-13-01T09:05:00Z', html: 'o' },
    { author: 'Seven digits', createdAt: '2026-02-03T09:05:00.1234567Z', html: 'o' },
    { author: 'Header form', createdAt: 'Wed, 21 Oct 2026 07:28:00 GMT', html: 'o' },
  ],
  [],
].map((list) => [list] as [typeof list]);

const markdown = [
  // The inputs of boards-mapping.test.ts.
  '![my screenshot](https://example.com/image.png)', '<img src="https://cdn.example.com/photo.jpg" alt="photo">',
  '![logo](https://example.com/logo.png)\n<img src="https://example.com/banner.gif">',
  '![first](https://example.com/shared.png)\n<img src="https://example.com/shared.png">',
  '![a](https://example.com/dup.png) and again ![b](https://example.com/dup.png)',
  '![inline](data:image/png;base64,abc123)', '![relative](/images/local.png)', '![file](file:///home/user/image.png)',
  '![insecure](http://example.com/pic.jpg)', '', '# Heading\n\nSome paragraph text with a [link](https://example.com).',
  '![my diagram](https://example.com/api/image/42)', '![photo](https://example.com/uploads/photo.jpg)',
  // Names that need decoding, cannot be decoded, or are too short or too long.
  '![x](https://example.com/a%20b%C3%A9.png?size=2#top)', '![bad name](https://example.com/a%E9.png)', '![x](https://example.com/a.b)',
  '![x](https://example.com/a.abcdef)', '![](https://example.com/plain)', '![x](https://example.com/file.png/)',
  '![](https://example.com)', '![x y](https://[bad/a.png)', '![x](https://example.com/caf\u00e9.png)',
  `![${'a'.repeat(79)}](https://example.com/79)`, `![${'a'.repeat(80)}](https://example.com/80)`,
  `![\ud83d\ude00 caf\u00e9](https://example.com/emoji)`, `![${'\ud83d\ude00'.repeat(40)}](https://example.com/emoji-80)`,
  '![title](https://example.com/a.png "A title")', '![multi\nline](https://example.com/a)', '<IMG\nclass="x" SRC=\'https://example.com/q\'>',
  '<img src="HTTPS://example.com/a.png">', '<img data-src="https://example.com/lazy.png">',
];

const headers: Array<[string | null, number]> = [
  null, '', '0', '30', ' 5 ', '1.5', '1e2', '0x10', '1,5', '-5', 'soon', 'Infinity', 'NaN',
  'Wed, 21 Oct 2026 07:28:00 GMT', 'Wed, 21 Oct 2015 07:28:00 GMT', '2026-10-21T07:28:00Z',
].map((header) => [header, Date.UTC(2026, 9, 21, 7, 27, 0)]);

const headersWithNoZone: Array<[string, number]> = [
  '2026-10-21T07:28:00', 'Wed, 21 Oct 2026 07:28:00', 'Wed, 21 Oct 2026 07:28:00 GMT', '2026-10-21',
].map((header) => [header, Date.UTC(2026, 9, 21, 7, 27, 0)]);

const savedAt = Date.UTC(2026, 10, 1);
const week = 7 * 24 * 60 * 60_000;

// What the website does with a state, with keys that do not change.
const APP_KEY = Buffer.alloc(32, 7);
const NONCE = Buffer.alloc(32, 9);
const encoded = (bytes: Uint8Array): string => Buffer.from(bytes).toString('base64url');

function ecdhOf(privateKey: Buffer): crypto.ECDH {
  const ecdh = crypto.createECDH('prime256v1');
  ecdh.setPrivateKey(privateKey);
  return ecdh;
}

function seal(plaintext: string, info: string, salt = NONCE): Buffer {
  const theirs = ecdhOf(Buffer.alloc(32, 5));
  const iv = Buffer.alloc(12, 3);
  const key = Buffer.from(crypto.hkdfSync('sha256', theirs.computeSecret(ecdhOf(APP_KEY).getPublicKey()), salt, Buffer.from(info, 'utf8'), 32));
  const cipher = crypto.createCipheriv('aes-256-gcm', key, iv);
  return Buffer.concat([theirs.getPublicKey(), iv, cipher.update(plaintext, 'utf8'), cipher.final(), cipher.getAuthTag()]);
}

const good = seal('{"access_token":"atlassian-access","note":"caf\u00e9 \ud83d\ude00"}', JIRA_SEAL_INFO);
const changedAt = (index: number): Buffer => {
  const bytes = Buffer.from(good);
  bytes[index] ^= 1;
  return bytes;
};
const payloads: Array<[string, string]> = [
  [encoded(good), JIRA_SEAL_INFO],
  [`${encoded(good)}=`, JIRA_SEAL_INFO],
  [encoded(seal('', TRELLO_SEAL_INFO)), TRELLO_SEAL_INFO],
  [encoded(good), TRELLO_SEAL_INFO],
  [encoded(seal('x', JIRA_SEAL_INFO, Buffer.alloc(32, 1))), JIRA_SEAL_INFO],
  [encoded(changedAt(0)), JIRA_SEAL_INFO],
  [encoded(changedAt(20)), JIRA_SEAL_INFO],
  [encoded(changedAt(70)), JIRA_SEAL_INFO],
  [encoded(changedAt(80)), JIRA_SEAL_INFO],
  [encoded(changedAt(good.length - 1)), JIRA_SEAL_INFO],
  [encoded(good.subarray(0, 92)), JIRA_SEAL_INFO],
  [encoded(good.subarray(0, 93)), JIRA_SEAL_INFO],
  ['AAAA', JIRA_SEAL_INFO],
  ['not base64url!', JIRA_SEAL_INFO],
  ['', JIRA_SEAL_INFO],
];

function openWith(privateKey: string, nonce: string, payload: string, info: string): string | null {
  try {
    return openSealedPayload(payload, ecdhOf(Buffer.from(privateKey, 'base64url')), Buffer.from(nonce, 'base64url'), info) as string;
  } catch (error) {
    if (error instanceof SealedPayloadError) return null;
    throw error;
  }
}

function stateWith(privateKey: string, nonce: string, port: number): string {
  const { createECDH, randomBytes } = crypto;
  const ecdh = ecdhOf(Buffer.from(privateKey, 'base64url'));
  const fixed = { generateKeys: () => ecdh.getPublicKey() };
  Object.assign(crypto, { createECDH: () => fixed, randomBytes: () => Buffer.from(nonce, 'base64url') });
  try {
    return createSealedSignInKeys().stateFor(port);
  } finally {
    Object.assign(crypto, { createECDH, randomBytes });
  }
}

const dates = [
  '2026-11-20', '2026-11', '2026', '2026-11-20T10:00', '2026-11-20T10:00:00', '2026-11-20T10:00:00.5', '2026-11-20T10:00:00.123456Z', '2026-11-20T10:00:00+02:00', '2026-11-20T10:00:00+0200', '2026-11-20T10:00+0530', '2026-11-20T24:00', '2026-11-20T24:01', '2026-11-20T25:00', '2026-11-20T10', '2026-11-20T1:00', '2026-11-20Z',
  '2026-11-20 10:00:00 +0200', '2026-11-20 10:00:00', '2026-11-20 10:00', '2026-11-20 10:00:00Z', '2026-11-20 10:00:00.25', '2026-11-20 10:00:00.123456', '2026-11-20 10:00:00.1234567890', '2026-11-20 10:00:00.', '2026-11-20 10:00:00-05:30', '2026-11-20 24:00', '2026-11-20 10:60', '2026-11-20 10:00:60', '2026-02-31', '2026-02-31 00:00', '2026-13-01', '2026-00-10', '2026-1-5', '2026-1-5 7:05',
  'Fri Nov 20 10:00:00 2026 +0200', 'Fri Nov 20 10:00:00 2026', 'Fri, 20 Nov 2026 10:00:00 GMT', 'Fri, 20 Nov 2026 10:00:00 +0200', 'Fri, 20 Nov 26 10:00 EST', '20 Nov 2026', '20-Nov-2026', 'Nov 20, 2026', 'November 20, 2026 5:30 PM', 'Nov 2026', '2026 Nov 20', 'Nov 20', 'Nov', '20 November 2026 at 10:00', 'Novembre 20 2026', 'nov20 2026', 'Nov 32 2026', 'Nov 0 2026',
  '11/20/2026', '11/20/26', '11/20/50', '11/20/49', '11/20', '20/11/2026', '2026/11/20', '2026/11/20 10:00', '11-20-2026', '11/20/2026 5 pm', '11/20/2026 5:00 pm', '11/20/2026 12:00 am', '11/20/2026 12:30 pm', '11/20/2026 13:00 pm', '11/20/2026 0:15 pm', '11/20/2026 5::', '11/20/2026 5::30', '11.20.2026', '20.11.2026', '1 2 3 4', '1 2 3', '1', '32', '0', '100', '1764000000000', '1764000000',
  '11/20/2026 10:00 PST', '11/20/2026 10:00 PDT', '11/20/2026 10:00 mst', '11/20/2026 10:00 UTC+3', '11/20/2026 10:00 GMT-8', '11/20/2026 10:00 GMT+0530', '11/20/2026 10:00 GMT+5:30', '11/20/2026 10:00 +12345', '11/20/2026 10:00 +', '11/20/2026 10:00 + 02', '11/20/2026 UTC', '11/20/2026 UTC+2', '11/20/2026 +2', '11/20/2026 10:00 CET', '11/20/2026 10:00 (CET)', '11/20/2026 (a (b) c) 10:00', '11/20/2026 10:00)', '(note 11/20/2026', '11/20/2026 10:00 Z', '11/20/2026 10:00x',
  '11/20/2026 10:00:00,5', '11/20/2026 10:00:00 AM', '11/20/2026 10:00:00AM', '11/20/2026 am', 'on 11/20/2026', 'on11/20/2026', '-11/20/2026', ') 11/20/2026', '  11/20/2026  ', '2026-11-20 ', ' 2026-11-20', '+002026-11-20', '11/20/02026', '011/020/2026', '11/20/20260', '11/20/2026 010:00', '11/20/2026 10:00:00:00', '11/20/2026 10:', '11/20/2026 :10', '\u00e911/20/2026', '\u00e9 11/20/2026', '11/20/2026\u00a010:00', 'yesterday-ish', 'now', '', ' ', '--', 'T10:00', '10:00', '10:00 11/20/2026', 'Sat, 01 Jan 2000 00:00:00 UT', '+002026-11-20T10:00', '+002026-11-20T10:00+0200', '+002026-11-20 10:00', '+012026-11-20', '+010000-01-01T00:00', '-000001-01-01', '-000000-01-01', '-000400-02-29T12:00Z', '+275760-09-13', '+275760-09-14', '-271821-04-20', '-271821-04-19', '11/20/275760', '9/12/275760', '11/20/9999', '12/31/9999 23:59', '11/20/0099', '11/20/100', '3/8/2026 2:30', '11/1/2026 1:30', '2026-03-08T02:30', '2026-11-01T01:30', '7/4/2026 12:00',
  '-5', '1,5', '275760', '275761', '584565200', '999999999', '1/1/275761', '1/1/999999999', '1/1/9999999999999',
  '11/20/2026 10:00:00.5', '11/20/2026 10:00:00.123', '11/20/2026 10:00 5::',
];
const readDate = (text: string): number => Date.parse(text);

export default {
  dates: { call: readDate, inputs: texts(dates) },
  'dates-new-york': { call: readDate, timeZone: 'America/New_York', inputs: texts(dates) },
  'html-to-markdown': { call: convertHtmlToMarkdown, inputs: texts(html) },
  'comments-section': { call: formatCommentsSection, inputs: comments },
  'comments-section-new-york': { call: formatCommentsSection, inputs: comments, timeZone: 'America/New_York' },
  'inline-images': { call: extractInlineImageUrls, inputs: texts(markdown), now: '2026-01-01T00:00:00.000Z' },
  'no-answer-status': { call: isNoAnswerStatus, inputs: [200, 304, 400, 401, 403, 404, 407, 408, 409, 428, 429, 430, 499, 500, 503, 599].map((status) => [status]) },
  'pkce-pair': { call: createPkcePair, inputs: [[]], now: '2026-01-01T00:00:00.000Z' },
  'retry-after': { call: retryAfterMsFrom, inputs: headers },
  'retry-after-new-york': { call: retryAfterMsFrom, inputs: headersWithNoZone, timeZone: 'America/New_York' },
  'sign-in-renewal': {
    call: isSignInRenewalDue,
    inputs: [
      ['2026-11-01T00:00:00.000Z', savedAt], ['2026-11-01T00:00:00.000Z', savedAt + week - 1], ['2026-11-01T00:00:00.000Z', savedAt + week],
      ['', savedAt], ['not a date', savedAt], ['2026-12-01T00:00:00.000Z', savedAt],
    ],
  },
  'media-type': {
    call: mediaTypeFromFilename,
    inputs: texts(['a.png', 'a.JPG', 'a.jpeg', 'a.gif', 'a.webp', 'a.svg', 'a.bmp', 'a.ico', 'a.pdf', 'a.txt', 'a.png.txt', 'png', 'none', '', 'a.', '.png']),
  },
  'redirect-keeps-sign-in': {
    call: redirectKeepsSignIn,
    inputs: [
      ['https://acme.atlassian.net/a.png', 'https://acme.atlassian.net/b.png'], ['https://acme.atlassian.net/a.png', 'https://media.example.com/a.png'],
      ['https://jira.example.com/a.png', 'http://jira.example.com/a.png'], ['https://jira.example.com/a.png', '/relative/a.png'],
      ['https://jira.example.com/a.png', 'https://JIRA.example.com:443/b'], ['https://jira.example.com/a.png', 'https://jira.example.com:8443/b'],
      ['https://user:pass@jira.example.com/a', 'https://jira.example.com/a'], ['not a url', 'not a url'],
    ],
  },
  base64url: { call: (text: string) => { const bytes = decodeBase64Url(text); return bytes && [...bytes]; }, inputs: texts(['', '=', 'AA', 'AA==', 'AA=', 'AA===', 'AAA', 'AAAA', 'AAAAA', 'AB', '-_-_', '+/+/', 'A A', 'AAAA\n']) },
  'sealed-payloads': { call: openWith, inputs: payloads.map(([payload, info]) => [encoded(APP_KEY), encoded(NONCE), payload, info]) },
  'sealed-state': { call: stateWith, inputs: [80, 1023, 1024, 51234, 65535].map((port) => [encoded(APP_KEY), encoded(NONCE), port]) },
};
