// Markdown as react-markdown reads it, before the plugins of a document and before it is drawn, and the attributes React
// writes for what it read.
import type { Element, Root } from 'hast';
import { toJsxRuntime } from 'hast-util-to-jsx-runtime';
import { h } from 'hastscript';
import { renderToStaticMarkup } from 'react-dom/server';
import { Fragment, jsx, jsxs } from 'react/jsx-runtime';
import rehypeSanitize from 'rehype-sanitize';
import remarkGfm from 'remark-gfm';
import remarkParse from 'remark-parse';
import remarkRehype from 'remark-rehype';
import { unified } from 'unified';
import { DOCUMENT_SANITIZE_SCHEMA } from '../../../../../src/renderer/utils/markdown-document-pipeline';
import { randomTexts, type Random } from './random';

/** The nodes without their positions. The port leaves those out. */
export function plain(node: unknown): unknown {
  if (Array.isArray(node)) return node.map(plain);
  const { position: _position, data: _data, ...rest } = node as Record<string, unknown>;
  if (Array.isArray(rest.children)) rest.children = rest.children.map(plain);
  return rest;
}

export function markdownNodes(markdown: string, isDocument: boolean): unknown {
  const processor = unified().use(remarkParse).use(remarkGfm)
    .use(remarkRehype, { ...(isDocument ? { clobberPrefix: '' } : {}), allowDangerousHtml: true });
  return plain((processor.runSync(processor.parse(markdown)) as Root).children);
}

const texts = [
  // Many beside each other, a text that starts with a space behind a break, and brackets around addresses and behind them.
  '*a* '.repeat(210), 'a  \n&#32;b', 'a\\\n&#32; b *c*', 'a  \n&#9;b',
  '"https://a.example/(x)."', '"https://a.example/(x.)', '"https://a.example/x(y).)', '"https://a.example/(a(b.).)', '"https://a.example/(x).)', '"https://a.example/x.)', 'https://a.example/(x.) https://a.example/(x). https://a.example/((x)) https://a.example/((x).) www.a.example/(x.)', '["https://a.example/(x.) https://a.example/x(y).)',
  '[a] "mailto:x@y.example"', '[a] "xmpp:x@y.example/b"', '[a] [mailto:x@y.example', '[a]] [xmpp:x@y.example', 'a] mailto:x@y.example xmpp:x@y.example', 'a] [mailto:x@y.example]', '[a] _mailto:x@y.example',
  '', ' ', '\n\n', 'plain', 'one\ntwo  \nthree\\\nfour', 'a   \n   b\t\n\tc', '  lead and trail  ', 'a\r\nb\r\n\r\nc', 'a  \n *b* c', 'a  \n  `b`',
  // Headings and rules.
  '# One\n## Two ##\n### Three *it*\n#### 4\n##### 5\n###### 6\n####### 7', 'Set\n===\n\nSub\n---', '#no', '# ', '---\n***\n___', '- - -',
  // Emphasis.
  '*a* _b_ **c** __d__ ***e*** ~~f~~ ~g~', 'a*b*c a_b_c 2*3*4', '**a *b* c** *a **b***', '**\u4e2d\u6587**\u5b57', '~~~~a~~~~', '~~a\n\nb~~', '*a', '** a **', '*a**b*', 'snake_case_name',
  // Code.
  '`a` ``b ` c`` ` d ` `` ` ``', '`a\nb`', '`a  b`', '```\nplain\n```', '```ts\nconst a = 1;\n\nb\n```', '```rust,ignore title="x"\na\n```', '~~~ js  extra\na\n~~~',
  '```\n```', '```\n\n```', '```\n\n\n```', '```ts\nunclosed', '    indented\n\n      more\n', '\ttab', '```a&#x20;b\nx\n```', '  ```\n  a\n b\n  ```', '- ```\n  a\n  ```',
  // Links and images.
  '[a](https://a.example) [b](<x y> "Title") [c](/p?q=1&r=2#h) [d]()', '[a](b "")', '[a *b* `c`](d)', '[a][ref] [ref] [Ref][] [none] [none][] [a][none]\n\n[ref]: https://a.example \'T\'',
  '![alt](a.png) ![a *b* `c` ![d](e)](f.png "T") ![r]\n\n[r]: g.png', '![a\nb](c)', '[![b](c.svg)](d)', '[\u00fc](https://a.example/\u00fc?\u4e2d=%20%zz%4) [s](a\\_b) [e](a&amp;b)', '[x](javascript:alert(1)) [y](mailto:a@b.example)',
  '[a](b\\)c) [a](b(c)d) [a](b c)', '[a]: x\n[a]', '\\[a](b) \\*c\\* \\d &amp; &copy; &#35; &nope; &#0;',
  // Addresses without brackets.
  '<https://a.example/?a=b&c> <a@b.example> <x:y>', 'https://a.example/x?y=z&amp; (https://a.example/a_(b)) www.a.example. http://a.example,', 'a@b.example, a.b-c_d@e.example.org. x@y', 'mailto:a@b.example xmpp:a@b.example/c',
  'https://a.example*b* **https://a.example**', 'See https://a.example/path.\nNext www.b.example/x!', 'http://localhost:3000/x https://a_b.example www.a', 'HTTPS://A.EXAMPLE x.https://a.example', '`https://a.example` [https://a.example](b)',
  '"https://a.example" \'www.a.example\' <b>https://a.example</b>', 'git@github.example:a/b.git', 'https://a.example/\u4e2d\u6587\u3002 www.a.example/~x_y_', 'a+b@c.example', '_https://a.example/a_b_', 'https://a.example/a[b]c|d',
  // Lists.
  '- a\n- b\n- c', '* a\n\n* b', '1. a\n2. b', '3) a\n4) b', '0. a', '1. a\n1. b\n\n\n1. c', '- a\n  - b\n    - c\n  - d\n- e', '- a\n\n  b\n- c', '- a\n  b\nc', '-\n- a\n-', '- a\n- b\n\ntext', '- a\n* b',
  '- # a\n- > b\n- ---', '1. a\n\n   ```\n   b\n   ```\n2. c', '- a\n\n  - b\n  - c\n- d', '- a\n  - b\n\n  - c\n- d', '10. a\n11. b', '- a\n\n\n  b', 'a\n- b', 'a\n2. b', 'a\n1. b', '- [a]: b\n- c\n\n[a]',
  // Tasks.
  '- [ ] a\n- [x] b\n- [X] c\n- d', '1. [x] a\n2. [ ]', '- [ ] a\n\n- [x] b', '- [ ]\n- [x]a\n- [y] b', '- [x] a\n  - [ ] b\n    more', '- [ ] # h\n- [ ] `a`', '[ ] a', '- [x] **a** b\n\n  c', '- [ ]   a', '- [ ]\n  a',
  // Quotes.
  '> a\n> b', '> a\nb', '> a\n\n> b', '> # a\n>\n> - b\n>   - c', '> > a\n> b', '>', '> ```\n> a\n> ```\n> [!NOTE]', '- > a\n  > b',
  // Tables.
  '| a | b |\n|---|---|\n| 1 | 2 |', 'a | b\n:-- | :-:\n1 | 2 | 3\n4', '| a |\n| --: |', '| a \\| b | `c \\| d` |\n|---|---|\n| *x* | [l](m) |', 'text\n| a | b |\n|---|---|\n| 1 | 2 |\nafter', '| a | b |\n|---|', '| a |\n|---|\n\nb', '- | a |\n  |---|\n  | b |',
  '| a | b |\n|:-:|---|\n|  | x |\n| <b>y</b> | z<br>w |', '|a|\n|-|\n|`b`|\n> c',
  // HTML.
  '<b>a</b> <!-- c --> <br/>', '<div>\n*a*\n</div>\n\n*b*', '<div>\n\n*a*\n\n</div>', '<!-- a\n\nb -->\nc', '<script>\na\n\nb\n</script>', '<a href="x">\nb', 'a <b', 'a\n<div>b</div>', '<p align="center">\n  <img src="a.png">\n</p>', '<details>\n<summary>a</summary>\n\nb\n\n</details>', '<x-y z>a</x-y>', '</div>\na', '<?a?> <!B> <![CDATA[c]]>',
  // Footnotes.
  'A[^1] b[^1] c[^b]\n\n[^1]: One\n[^b]: Two\n\n    more', '[^none] a', 'a[^A b]', 'a[^x]\n\n[^X]: c\n[^x]: d', '[^1]: alone', 'a[^1]\n\n[^1]: b[^2]\n[^2]: c[^1]', 'a[^1]\n\n[^1]: - b\n    - c', 'a[^1]\n\n[^1]:\n    ```\n    b\n    ```', 'a[^\u00fc]\n\n[^\u00fc]: b', 'a[^1]\n\n[^1]: b\nc\n\nd', '# h[^1]\n\n| a[^1] |\n|---|\n\n[^1]: `b`', 'a[^1]\n\n[^1]:',
  // What agents write.
  '## Summary\n\n1. **Fixed** the `parse()` bug in [`src/a.ts`](src/a.ts):\n   - before: `null`\n   - after: `[]`\n2. Ran `npm test`.\n\n> Note: nothing else changed.\n\n```diff\n- a\n+ b\n```\n\n| File | Lines |\n|:--|--:|\n| `a.ts` | 12 |',
  'Line one\\\nLine two\n\n* * *\n\nEmail dev@example.com or see https://example.com/docs#top.', '\u{1f600} emoji **\u{1f680}**\u00a0nbsp \u2014 dash', 'a\u2028b\u000bc\u000cd', 'a\u0000b', '\ufeff# bom',
];

const addresses = [
  '[see https://a.example]',
  '[https://a.example/x_(y)]',
  'see [www.a.example].',
  '- [ ] \n  a',
  'ftp://a.example/b',
  '(mailto:a@b.example)',
  '🎉https://a.example 中https://a.example',
  'a\r\nb  \r\nc\\\r\nd',
  'https://a.example.\nb',
  '`https://a.example` *https://b.example*',
  'a_b@c.example, -d@e.example',
  'mailto:f@g.example.',
  'https://a.example/?b=(c)&d=e;',
  // A host with no full stop.
  'http://localhost',
  'See http://localhost:3000.',
  '(http://localhost:5173/a_b?c=d#e)',
  '[http://localhost:1] [http://localhost:1](x) [a] http://localhost:2',
  'xhttp://localhost 1http://localhost',
  '"http://localhost:3000"',
  'http://local_host/x http://-a/b http:///c',
  'https://build-box/a) Https://box.example/B!',
  '**http://localhost:8080** `http://localhost`',
  'http://localhost/\nb',
  'http://localhost<b>c</b>',
  '```\n    a',
  'a [b mailto:c@d.example',
  // Backticks that nothing closes, and code behind them.
  'Use ``` and `a` or `b`, *`c`*\n`d` **`` e ``** `` f `` `',
  '# ``` `a` `b`\n\n- [ ] ```x `a` `b`\n> - \u4e2d ``` `a`\n>   `b` _`c`_\n\n| ``` `a` `b` | `` `c` `d` |\n|---|---|\n| ``` `a` | `b` `c` |',
  '[^2]: \na[^2]',
  // An address behind which stands one more @, which comrak leaves alone.
  'a@b.example@c', 'a@b.example1@c a@b-@c', 'xmpp:a@b.example@c', 'xmpp:a@b.example/c.d.@ xmpp:a@b.example/1@ xmpp:a@b.example/x@ xmpp:a@b.c1@d', 'mailto:a@b.example@c mailto:a@b.c1@d xmailto:a@b.example@c',
  '(a@b.example@c) 1+a@b.example@c 中 a@b.example@', '"https://_a.example" "https://a._b" "www._" "https://a.example/(b)" "https://a.example/(b))."',
  // What comes right behind the box of a task.
  '- [x]*a* b', '- [ ]**a**\n- [X]`b`', '- [ ]\n  *a*', '- [ ] *a*', '- [x]<b>c</b>', '- [x]&amp; b', '- [x]\\* b', '- [ ]![a](b)', '- [x]\u00a0a', '- [ ]\n\n  a', '- [x]\n  # a', '- [x]\n\n  *a*\n- [ ] b',
  'xhttps://a.example 1www.a.example wwwa.example 中www.a.example', '- [x] <!-- a -->', '- [x]\n  # a\n\n  b',
  // More mail addresses in a line than comrak is asked for.
  `${'a@b.example '.repeat(202)}<a@b.example> [a@b.example](c@d) \`a@b\` mailto:a@b.example\na@b.example`,
  // In brackets the protocol is part of the link.
  '[xmpp:a@b.example]', '[xmpp:a@b.example/c.d. xmpp:a@b.example/1 xmpp:a@b.example/x@ xmpp:a@b.c1 xmpp:a@b.example/x]', '[mailto:a@b.example]', '[mailto:a@b.c1 mailto:a@b.example a@b.example xmailto:a@b.example @mailto:a@b.example]',
  'www.a.examplemailto:b@c.example',
  // An address that ends in a line.
  'a@b.c-', 'a@b.c_ x', '[mailto:a@b.c-]', '[xmpp:a@b.c_]',
  // A bracket that opened before other markup, and one that closed there.
  '[*a* mailto:x@y.example', '[*a* xmpp:x@y.example/b', '[a *b* c] mailto:x@y.example', '*[a* mailto:x@y.example\n\nmailto:x@y.example', '[*a* http://localhost', '[`a` "mailto:x@y.example"',
  // A host with no full stop that ends in marks, or has a protocol in capitals.
  'HTTPS://BOX/a', 'Http://localhost:3000', '__http://localhost__', 'http://localhost_', '*HTTP://BOX*',
  // Backticks that nothing closes, in an address and in HTML.
  'https://a.example/x``` `a` `b`', '<b title="```">x ``` `a` `b`', '[a](b```c) ``` `a` `b`', '![`a`](```) [b](<```> "```")\n<i title="\n```"> ``` `a` `b`', 'http://box``` `a` `b` \\`',
  // Characters beside those that ours sets in, and what the text may have in their place.
  '![Done.*\u{1f389}*](a.png) Done.*\u{1f389}*', 'http://localhost %EE%80%80 &#xE002; &#57347; [a](b/%EE%80%80.%ee%80%81)', 'http://localhost/\ue000 .\ue001',
];

export const markdownInputs = [...texts, ...addresses].flatMap((text): [string, boolean][] => (text.includes('[^') ? [[text, false], [text, true]] : [[text, false]]));

/** Read in another way by ours. The README has the reasons. The second argument is what the original reads. */
const differs = [
  '\\[a mailto:x@y.example', '    code\n\n3) a', 'a\n- - \n\n', 'a\n> - \n', '[n]: <b>', '    a\n      \n', 'https://a.example/b"[c][d]**e**', '- [ ]&#32;', 'www.a.b@c.example*d',
];

const words = ['a', 'word', 'x_y', '\u4e2d', '\u{1f600}', '1', '-', '#', '+', '(', ')', '[', ']', '!', '|', '\\', '&amp;', '&lt', '"', ':', '.', ',', '~', '_', '*', '/'];
const inline = ['*a*', '**b**', '_c_', '`d`', '``e`f``', '~~g~~', '[h](i "j")', '![k](l)', '[m][n]', '<b>', '</b>', '<https://o.example>', 'https://p.example/q', 'www.r.example', 's@t.example', 'http://box:1/u',
  'mailto:v@w.example', '[^1]', '[^2]', '[x]', '[ ]', '<br>'];
const starts = ['', '', '', '', '# ', '## ', '- ', '- ', '* ', '1. ', '3) ', '- [ ] ', '- [x] ', '> ', '> ', '  ', '    ', '\t', '| ', '[^1]: ', '[^2]: ', '[n]: ', '```', '```ts', '~~~', '---', '===', '|-|-|', '|:-|-:|', '<div>', '</div>'];
const ends = ['\n', '\n', '\n', '\n\n', '\n\n', '  \n', '\\\n', '\r\n', '|\n', ''];

/** A line, as somebody writes one. */
function line(random: Random): string {
  const nested = random.below(4) === 0 ? random.pick(starts) : '';
  const parts = Array.from({ length: random.below(5) }, () => random.pick(random.below(3) === 0 ? inline : words));
  return random.pick(starts) + nested + parts.join(random.below(3) === 0 ? '' : ' ') + random.pick(ends);
}
/**
 * Where ours is known to differ, as the README says: a list right behind indented code, a list that begins inside the
 * first line of another one, and a mail address behind a bracket with a backslash. Texts at random are full of them.
 */
const corners = [/^[>\s]*(?: {4}|\t).*\n(?:[>\s]*\n)*[>\s]*(?:[-+*]|\d+[.)])(?:\s|$)/m, /(?:[-+*]|\d[.)]) +(?:[-+*]|\d[.)])(?:\s|$)/, /\\[[\]][^]*mailto:/];
const samples = Number(process.env.PORT_SAMPLES ?? 200);

/** What React writes on the tag of an element, by the names a browser knows them by. */
export function attributes(node: Element): string[] {
  const html = renderToStaticMarkup(toJsxRuntime(node, { Fragment, jsx, jsxs } as Parameters<typeof toJsxRuntime>[1]))
    .replace(/<link [^>]*>/, ''); // The server asks for a picture ahead of time, which a browser does not.
  const tag = /^<[a-z0-9]+((?: [a-zA-Z-]+="[^"]*")*)\/?>/.exec(html);
  if (tag === null) throw new Error(`No tag in ${html}`);
  return [...tag[1].matchAll(/ ([a-zA-Z-]+)="([^"]*)"/g)]
    .map(([, name, value]) => {
      const text = value.replace(/&(quot|#x27|lt|gt|amp);/g, (entity) => ({ '&quot;': '"', '&#x27;': "'", '&lt;': '<', '&gt;': '>', '&amp;': '&' })[entity] ?? entity);
      return name === 'style' ? text.replace(':', '=') : `${name.toLowerCase()}=${text}`;
    })
    .sort();
}

/** Every attribute a document may keep, on an element that may have it, with what somebody could write there. */
function kept(): [Element][] {
  const seen = new Map<string, Element>();
  for (const [tagName, definitions] of Object.entries(DOCUMENT_SANITIZE_SCHEMA.attributes ?? {})) {
    for (const definition of definitions ?? []) {
      const [property, ...allowed] = typeof definition === 'string' ? [definition] : definition;
      const values = [...allowed.filter((value) => typeof value === 'string'), '', property.toLowerCase(), '5', '0', ' -1.5', 'a  b', '1, a,"&', 'https://a.example', 'true'];
      for (const value of values) {
        const element = h(tagName === '*' ? 'p' : tagName, { [property]: value });
        const [node] = unified().use(rehypeSanitize, DOCUMENT_SANITIZE_SCHEMA).runSync({ type: 'root', children: [element] } as Root).children;
        if (node.type === 'element') seen.set(JSON.stringify(node), { ...node, children: [] });
      }
    }
  }
  return [...seen.values()].map((node) => [plain(node) as Element]);
}

/** Properties no document has. The nodes of a caller could. */
const made = ([
  ['input', { checked: false }], ['input', { checked: '' }], ['input', { checked: 'x' }], ['ol', { start: true }], ['p', { align: true, id: 7 }], ['p', { dataFootnotes: false }],
  ['p', { onClick: 'x', id: 'y' }], ['td', { align: 'right' }], ['th', { align: 'center' }], ['p', { className: [] }], ['p', { className: ['a', 'b'], coords: [1, 2.5], accept: ['a', 'b'] }], ['td', { rowSpan: 0, colSpan: 0 }],
] as [string, Element['properties']][]).map(([tagName, properties]): [Element] => [{ type: 'element', tagName, properties, children: [] }]);

export default {
  'markdown-nodes': { call: markdownNodes, inputs: markdownInputs },
  'markdown-nodes-random': { call: (markdown: string) => markdownNodes(markdown, false), inputs: randomTexts(77, samples, 10, line).filter((markdown) => !corners.some((corner) => corner.test(markdown))).map((markdown) => [markdown]) },
  'markdown-nodes-differ': { call: () => null, inputs: differs.map((markdown) => [markdown, markdownNodes(markdown, false)]) },
  'markdown-attributes': { call: attributes, inputs: [...kept(), ...made] },
};
