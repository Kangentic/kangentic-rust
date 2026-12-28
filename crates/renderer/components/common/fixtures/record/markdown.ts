// Markdown as react-markdown reads it for MarkdownRenderer, before the plugins of a document and before it is
// drawn.
import type { Root } from 'hast';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import ReactMarkdown, { defaultUrlTransform } from 'react-markdown';
import remarkGfm from 'remark-gfm';
import remarkParse from 'remark-parse';
import remarkRehype from 'remark-rehype';
import { unified } from 'unified';
import { DOCUMENT_REHYPE_PLUGINS } from '../../../../../../src/renderer/utils/markdown-document-pipeline';

/** The nodes without their positions. The port leaves those out. */
function plain(node: unknown): unknown {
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
  'http://local_host/x http://localhost_ http://-a/b http:///c',
  'https://build-box/a) HTTPS://BOX/B!',
  '**http://localhost:8080** `http://localhost`',
  'http://localhost/\nb',
  'http://localhost<b>c</b>',
  '```\n    a',
];

export const markdownInputs = [...texts, ...addresses].flatMap((text): [string, boolean][] => (text.includes('[^') ? [[text, false], [text, true]] : [[text, false]]));

export const urlTransform = (url: string): string => defaultUrlTransform(url);
export const urlInputs = ['', 'a', '/a:b', '?a:b', '#a:b', 'https://a', 'HTTP://a', 'irc:a', 'ircs:a', 'mailto:a', 'xmpp:a', 'javascript:a', 'JavaScript:a', 'data:image/png;base64,A', 'file:///a', 'c:/a', ':a', 'a:', 'httpsx:a', ' https:a', 'tel:1']
  .map((url): [string] => [url]);

/**
 * What react-markdown draws, without the components of MarkdownRenderer.tsx: Lingui's macros keep those from
 * running here. The cases hold nothing that one of them draws in another way, but for a table. The element around
 * that one stands here as MarkdownRenderer.tsx has it.
 */
const table = ({ node: _node, ...rest }: { node?: unknown }) => createElement('div', { className: 'md-table-scroll' }, createElement('table', rest));
export const markdownMarkup = (content: string, isDocument: boolean): string => renderToStaticMarkup(
  createElement(ReactMarkdown, {
    remarkPlugins: [remarkGfm],
    components: { table },
    ...(isDocument ? { rehypePlugins: DOCUMENT_REHYPE_PLUGINS, remarkRehypeOptions: { clobberPrefix: '' } } : {}),
    children: content,
  }),
) // The server renderer asks for the pictures ahead of time. The app draws in the browser, which does not.
  .replace(/<link [^>]*>/g, '')
  .replace(/ [a-zA-Z-]+="/g, (name) => name.toLowerCase());

const drawnHere = [
  '# One\n\ntext *a* **b** ~~c~~ `d`  \nnext\n\n---\n\n> quote',
  '- a\n- b\n  1. c\n\n3. d\n4. e',
  '- [x] done\n- [ ] open',
  '<b>bold</b> <script>x</script>\n\n<div>\nblock\n</div>',
  'a[^1] b[^1] c[^two]\n\n[^1]: One\n[^two]: Two',
  '| a | b | c | d |\n|:--|:-:|--:|---|\n| 1 | *2* | 3 | 4 |',
];
const drawnAsText = [
  '```ts\nconst a = 1;\n```',
  '![alt](https://a.example/b.png "Title") ![](javascript:x) ![c](d.png)',
  '<https://a.example> [b](javascript:x) [c](#d) [e](f.md "g") h@i.example',
];
const drawnAsDocument = [
  '<p align="center" id="a" class="b" style="c" title="d" lang="en" hidden>e</p>',
  '<ol start="3" reversed type="a" compact><li value="4">a</li></ol>\n\n<ol start="x"><li>b</li></ol>',
  '<details open><summary aria-label="a">b</summary>c</details>\n\n<details><summary>d</summary></details>',
  '<q cite="https://a.example">a</q> <del cite="javascript:x">b</del> <ins cite="c.md">d</ins> <q cite="">e</q>',
  '<ruby>a<rp>(</rp><rt>b</rt></ruby> <kbd>c</kbd> <samp>d</samp> <tt>e</tt> <var>f</var> <strike>g</strike> <s>h</s>',
  '<dl aria-describedby="a b" aria-labelledby="c"><dt>d</dt><dd>e</dd></dl>',
  '<input type="text" value="a" checked> <input type="checkbox" disabled size="0" maxlength="3">',
  '<hr noshade width="50%" size="2" color="red">\n\n<br clear="all">',
  '<span tabindex="0" accesskey="a b" dir="rtl" name="c" data-x="d" itemprop="e f">g</span>',
  '<h2 class="sr-only other">a</h2>\n\n## b\n\n## b',
  '<i>a</i><em>b</em><sub>c</sub><sup>d</sup><b>e</b><strong>f</strong><unknown>g</unknown>',
];
export const markupInputs = [
  ...drawnHere.flatMap((text): [string, boolean][] => [[text, false], [text, true]]),
  ...drawnAsText.map((text): [string, boolean] => [text, false]),
  ...drawnAsDocument.map((text): [string, boolean] => [text, true]),
];
