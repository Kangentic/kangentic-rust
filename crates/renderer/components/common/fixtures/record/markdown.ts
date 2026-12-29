// Markdown as MarkdownRenderer draws it. How it is read is recorded in crates/libraries/markdown, and asked for here once
// more, because the screens reach the reader through this crate.
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import ReactMarkdown, { defaultUrlTransform } from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { DOCUMENT_REHYPE_PLUGINS } from '../../../../../../src/renderer/utils/markdown-document-pipeline';

export { markdownInputs, markdownNodes } from '../../../../../libraries/markdown/fixtures/record/markdown-nodes';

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
