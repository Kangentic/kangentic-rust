import type { Root } from 'hast';
import { html } from 'property-information';
import { unified } from 'unified';
import { isMarkdownAlertKind, MARKDOWN_ALERT_KINDS } from '../../../../../src/renderer/utils/markdown-alert-kinds';
import { DOCUMENT_REHYPE_PLUGINS } from '../../../../../src/renderer/utils/markdown-document-pipeline';
import { markdownNodes, plain } from './markdown-nodes';
import { droppedFromSlugs, propertyTable } from './markdown-tables';
import { randomTexts, type Random } from './random';

/** What react-markdown hands the rehype plugins for a document. */
const toNodes = (markdown: string) => markdownNodes(markdown, true);

function documentNodes(children: Root['children']): unknown {
  const tree = unified().use(DOCUMENT_REHYPE_PLUGINS).runSync({ type: 'root', children } as never) as unknown as Root;
  return plain(tree.children);
}

const written = [
  // From tests/unit/markdown-document-render.test.ts and markdown-document-sources.test.ts.
  '<p align="center"><img src="docs/logo.png" width="96" height="96" alt="Logo"></p>',
  '<picture>\n<source media="(prefers-color-scheme: dark)" srcset="dark.png 2x, light.png">\n<img src="light.png">\n</picture>',
  '# Getting Started\n\n## Getting Started\n\n### Root & *more* `code`\n\n# Getting started-1\n\n# Getting Started',
  '<h1 id="mine">Mine</h1>\n\n<h2 id="">Empty id</h2>\n\n<h3 align="center">Üñí çödé 日本語 😀 ΑΣ</h3>',
  '> [!NOTE]\n> Useful.', '> [!warning]  \n> **Bold** text', '> [!TIP]\n>\n> Next paragraph', '> [!CAUTION]',
  '> [!OTHER]\n> text', '> [!NOTE] same line', '> > [!IMPORTANT]\n> > nested', '> - [!NOTE]\n', '> [!NOTE]**bold**',
  '<blockquote>\n\n[!NOTE]\nIn raw HTML\n\n</blockquote>', '<blockquote>text <p>[!NOTE]</p></blockquote>',
  '<blockquote><!-- c --> <p>[!NOTE]\nx</p></blockquote>', '<div data-alert="note">Fake</div>',
  '> [!NOTE]\n> text\n>\n> > [!TIP]\n> > inside',
  '<script>alert(1)</script>\n\n<style>p{}</style>\n\n<iframe src="https://a.example"></iframe>after',
  'a@b.example_ c@d.example- e@f.example1', 'a@b.c-', 'a@b.c_ x', '(a@b.c-)', '\\a@b.c_ x, *a@b.c-*',
  '[bad](javascript:alert(1)) [ok](./docs/a.md) [mail](mailto:a@b.example) [x](a/b:c) [q](?a:b) [h](#a:b) [i](irc://x)',
  '<a href="JAVASCRIPT:x">a</a> <a href="vbscript:x" title="t">b</a> <img src="data:image/png;base64,AA" longdesc="ftp://x">',
  'A note[^1] and again[^1], and[^b].\n\n[^1]: The note.\n[^b]: Another\n\n    with a paragraph',
  '- [ ] open\n- [x] done\n- plain\n\n1. one\n2. two\n\n5. five', '| a | b |\n|:--|--:|\n| 1 | `x` |\n| <b>2</b> | 3 |',
  '```ts\nconst a = 1;\n```\n\n```\nplain\n```\n\n    indented', '~~gone~~ **bold** _it_ `code` https://a.example <br> x  \ny',
  '<details open><summary aria-label="s">More</summary>\n\nHidden *text*\n\n</details>',
  '<kbd>Ctrl</kbd>+<kbd>K</kbd> <sub>1</sub><sup>2</sup> &amp; &copy; &notit; &#x41; &#0; &unknown;',
  // Tags left open or closed too often.
  '<b>open\n\nnext **bold**\n\n</b> after </i>', '<div>\n\n# Heading\n\n<p>para\n\n<p>two', 'a <em>b\n\nc</em> d',
  '<table><tr><td>cell</table>after', '<table><b>foster</b><tr><td>x</td></tr></table>', '<tr><td>loose</td></tr>',
  '<td>a</td>\n\n<table><tbody><tr><th colspan="2" rowspan="x">h</th></tr></tbody></table>',
  '<p.note#top class="wide small">selector</p.note>', '<a.b.c>dots</a.b.c>', '<div class="">none</div>',
  '<a class="btn data-footnote-backref" href="x">c</a> <code class="language-ts hljs">x</code> <code class="language-">y</code>',
  '<input type="text" value="5" checked disabled="false"> <input type="checkbox">', '<img width="50%" height="0x10" hspace=" 7 ">',
  '<ol start="007" compact class="contains-task-list x"><li value="3" class="task-list-item">x</ol>',
  '<td headers="a  b" accept="a, ,b," coords="1, 2,x">x</td>', '<p accept="a, ,b," coords="1, 2,x" headers="a  b" tabindex="-1">x</p>',
  '<a id="x" name="y" aria-labelledby="a b" aria-describedby="c">n</a>', '<ul aria-labelledby="a b" data-x="1">\n<li>x\n</ul>',
  '<q cite="https://a.example">q</q><del cite="ftp://a">d</del> <section data-footnotes class="footnotes z">s</section>',
  // Text that is not markup, and the elements after it.
  '<textarea>\n\n**bold** <b>x</b>\n\n</textarea>\n\nafter', '<title>\n\nA *b*  \nc\n\n</title>\n\nd', '<textarea>a  \nb</textarea> c',
  '<xmp>\n\n# Heading\n\n</xmp>\n\n*after*', '<plaintext>\n\n# All *plain* now\n\n</plaintext>', 'a <b>b <plaintext> c *d* </b>',
  '<noscript><b>shown</b></noscript>', '<template><b>gone</b></template>after\n\n# Next', '<template>\n\n# Hidden\n\n</template>\n\n# Seen',
  // Parts parse5 and html5ever read differently.
  '<select><option>One<b>bold</b><option>Two</select>after', '<select>\n\n**bold** text\n\n</select>\n\nafter',
  '<table><tr><td><select><option>a<tr><td>b</table>', '<select><p>a</p><textarea>b</textarea>', '<select><input value="1">c</select>d',
  '<select><optgroup label="g"><option>a</optgroup><hr><option>b</select>', '<select><template><p>x</p></template>y</select>',
  '<svg><title>t</title><a xlink:href="x" width="5" href="y">s</a></svg>', '<svg><desc>\n\n*x*  \ny\n\n</desc></svg>',
  '<div><math><mi>x</mi><annotation-xml encoding="text/html"><p>h</p></annotation-xml></math></div>', '<svg><![CDATA[<b>x</b>]]></svg><![CDATA[y]]>',
  '<svg><p>out</p></svg>', '<svg>\n\n*x*  \ny\n\n</svg>', '<math><annotation-xml><svg><b>x</b></svg></annotation-xml></math>',
  '<!-- comment --> text <!-- two -->', '<!doctype html>\n<html><head><title>T</title></head><body class="x">Body</body></html>',
  '<?xml version="1.0"?>\n\ntext', '<div', '<a href="x', 'a <b', '</p>', '</br>', '<image src="a.png">', '<p/>x', '<br/><hr/>',
  '<a href="1">a<a href="2">b</a>', '<ruby>a<rt>b<rp>c</ruby>', '<button><button>x</button>', '<h1>a<h2>b</h1>', '<li>a<li>b',
  '<form><form><input></form>', '<b><p>x</b>y</p>', '<nobr>a<nobr>b', '<a><table><a>x</table>', '<frameset><frame></frameset>', '', '\n',
  '<div><p.note#top class="wide">x</p.note></div>', '<div>\n<template.x><b>hi</b></template.x>\n</div>', '<div><template#x>a</template#x></div>',
  // A break and an empty line where only a part of the text is markup.
  'a <math><mi>x  \ny</mi><annotation-xml encoding="text/html">x  \ny</annotation-xml><mo>  \nz</mo></math>', '```\n\nx\n```', 'x <title></b></i></p> y </title> z', 'x <title></font></i></p> y </title> z', 'x <title></b></h1></p> y </title> z', 'x <title></div></b></p> y </title> z',
  '<table><tr><td><select><option>a</th>b</td><td>c</table>', '<table><tr><td><select><option>a</table>b', '<select><option>a</td>b</select>',
  // One in an SVG is no such list, also where a real one came before.
  '<svg><select><tr><td>a</td></tr><input></select></svg>b', '<select><option>a</select><svg><select><tr><td>b</td></tr><input></select></svg>c',
  // Parts of a table that end each other, in a table and in none.
  '<tr></thead>a', '<tr></tbody>a', '<thead></table>a', '<tbody></table>a', '<table><tr></thead>a<td>b</table>', '<table><tr><td>a</thead>b<td>c</table>', '<table><thead><tr><td>a<caption>b</table>', '<svg><a xmlns="x" xml:lang="y">a</a></svg>', '<table><thead><tr></tfoot>a</thead><tr><td>b</table>', '<thead><tr><td>a<tbody>b</td>c</tbody>d', '<table><tr><td>x</td><b></thead><td>c</table>', '<table><tr><td>x</td><b></tbody><tr><td>c</table>',
  '<thead><caption>a</caption>b', '<thead><col>a<tr>b</tr>', '<table><thead><caption>a</caption><tr><td>b</table>', '<thead><tr><tfoot>a</tfoot>b', '<tr>a<thead>b',
  '<div><p..a>two dots</p..a><p.#a>both</p.#a><.a>none</.a><p.>one</p.></div>', '> <!-- c --> [!NOTE]\n> x', '<blockquote>\n<!-- c -->\n<p>[!NOTE]\nx</p></blockquote>',
  '<svg><path stroke-dasharray="1, 2 3"/></svg>', '<p datafoo-bar="1" dataFoo="2" data-1a="3" data-a-1-b="4" data-="5" data-é="6">x</p>',
  '<div><svg><template.x><desc>hi</desc></template.x></svg></div>', '<pre><!doctype html>\nx</pre>', '<ol start="0x200000000000011"><li>a</ol>',
  // What MathML and SVG take as HTML again. Only there is `<![CDATA[` a comment.
  '<math><annotation-xml encoding="text/html"><![CDATA[a]]></annotation-xml></math>b', '<math><annotation-xml encoding="Application/XHTML+xml"><![CDATA[a]]></annotation-xml></math>b', '<math><annotation-xml encoding="text/plain"><![CDATA[a]]></annotation-xml></math>b',
  '<math><annotation-xml name="text/html"><![CDATA[a]]></annotation-xml></math>b', '<math><semantics encoding="text/html"><![CDATA[a]]></semantics></math>b', '<svg><annotation-xml encoding="text/html"><![CDATA[a]]></annotation-xml></svg>b', '<svg><textarea>\na</textarea></svg>b',
  // Names that are nearly those of data.
  '<section abcd-footnotes data-é class="footnotes">a</section>', '<section dataéfootnotes>a</section>', '<a href="x" download hidden>a</a>',
];

/** Nodes no markdown becomes, but a plugin could make. */
const handMade = [
  [{ type: 'raw', value: '\ufeff<b>x</b>' }],
  [{ type: 'raw', value: '<math>' }, { type: 'element', tagName: 'svg', properties: { strokeDashArray: 1 }, children: [{ type: 'element', tagName: 'a', properties: { xLinkHref: 'x', tabIndex: 1 }, children: [] }] }],
  [{ type: 'raw', value: '<textarea>' }, { type: 'text', value: 'a' }, { type: 'comment', value: 'c' }, { type: 'text', value: 'b' }, { type: 'raw', value: '</textarea>' }],
  [{ type: 'element', tagName: 'p', properties: { accept: ['a', ''] }, children: [] }],
  [
    { type: 'element', tagName: 'input', properties: { checked: 0, multiple: 1, disabled: false, value: 0 }, children: [] },
    { type: 'element', tagName: 'td', properties: { colSpan: 2, coords: [1, 2.5], headers: [], id: 7 }, children: [] },
    { type: 'element', tagName: 'p', properties: { coords: [1, 2.5], checked: '', open: 'x', id: 7, ariaDescribedBy: [3, 'b'], accept: [4, 'b'] }, children: [] },
  ],
];

const tags = ['a', 'b', 'i', 'em', 'code', 'strong', 'p', 'div', 'span', 'h1', 'h2', 'h3', 'ul', 'ol', 'li', 'table', 'tbody', 'tr', 'td', 'th',
  'thead', 'caption', 'blockquote', 'pre', 'br', 'hr', 'img', 'input', 'select', 'option', 'optgroup', 'svg', 'math', 'mi', 'desc', 'title',
  'foreignObject', 'textarea', 'template', 'details', 'summary', 'section', 'dl', 'dt', 'dd', 'button', 'nobr', 'font', 'ruby', 'rt', 'kbd'];
const values = ['', 'x', '5', '-1', '0', '1.5', 'a b', 'a, b', 'checkbox', 'true', '#a', 'https://a.example', 'java:x', 'language-ts', 'TOP'];
const attributes = Object.values(html.property).map((info) => info.attribute);
const texts = ['text', ' ', '\n', '\n\n', 'a&amp;b', '&lt', '*it*', '**b**', '`c`', '# H\n\n', '- item\n', '> quote\n', '[l](u)', '  \n', '| a |\n|-|\n| b |\n',
  '\n\n> [!NOTE]\n> ', '```\nx\n```\n', '日本', '1. n\n', '<!-- c -->', '~~s~~'];

function piece(random: Random): string {
  const kind = random.below(10);
  if (kind < 4) return random.pick(texts);
  const tag = random.pick(tags);
  if (kind < 6) return `</${tag}>`;
  const count = random.below(3);
  const written = Array.from({ length: count }, () => ` ${random.pick(attributes)}="${random.pick(values)}"`).join('');
  return `<${tag}${written}${random.below(12) === 0 ? '/' : ''}>`;
}

const kinds = [...MARKDOWN_ALERT_KINDS, 'NOTE', '', 'other'];

export default {
  'markdown-tables': { call: (table: string) => table === 'slug' ? droppedFromSlugs() : propertyTable(table as 'html'), inputs: [['html'], ['svg'], ['slug']] },
  'markdown-alert-kinds': { call: isMarkdownAlertKind, inputs: kinds.map((kind) => [kind]) },
  'markdown-document-nodes': { call: documentNodes, inputs: [...written.map(toNodes), ...handMade].map((nodes) => [nodes]) },
  'markdown-document-nodes-random': {
    call: documentNodes,
    inputs: randomTexts(21, Number(process.env.PORT_SAMPLES ?? 250), 14, piece).map((markdown) => [toNodes(markdown)]),
  },
};
