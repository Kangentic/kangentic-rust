import { convertHtmlToMarkdown } from '../../../../../src/renderer/utils/markdown-paste-html';
import { randomTexts, type Random } from './random';

const github = [
  "<meta charset='utf-8'>", '<!--StartFragment-->', '<div class="markdown-body" style="box-sizing: border-box;">', '<p dir="auto" style="margin-top: 0px; margin-bottom: 16px;">',
  'The <a href="https://example.com/docs" rel="nofollow">resolver</a> drops the ', '<code class="notranslate" style="padding: 0.2em 0.4em;">cwd</code> argument.', '</p>',
  '<ul dir="auto" style="padding-left: 2em; margin-bottom: 16px;">', '<li style="margin-top: 0.25em;">Reproduces on <strong>Windows</strong> only.</li>',
  '<li style="margin-top: 0.25em;">Not reproducible under CI.</li>', '</ul>', '</div>', '<!--EndFragment-->',
].join('');
const written = [
  '<table><tfoot><tr><td>a</table>', '<table><tfoot><tr><td>a<tbody><tr><th>b</table>', '<svg><table><tr><th>a</table></svg>', '<noscript><b>bold</b> text</noscript> after', '<pre>x <b> y </b> z</pre>', '<pre>x <b> y</b><i>z </i> <u> w</u></pre>', '<pre>x<b> y </b>z</pre>', '<pre>x <b>\n y \n</b> z</pre>', github, '', ' ', '<strong></strong>', '<em></em>', '<pre></pre>', '<ul></ul>', '<b> </b>x', '<ul><li>one</li><li>two<ul><li>nested</li></ul></li></ul>', '<ul><li>a<ul><li>b</ul>c</li></ul>',
  '<pre><code>const x = 1;\nconsole.log(x);</code></pre>', '<pre><code class="x language-ts y">a\n\n</code></pre>', '<pre><code>```\nx\n`````y</code></pre>', '<pre>plain * text\n  two</pre>', '<pre> <code>x</code></pre>',
  '<table><thead><tr><th>A</th><th>B</th></tr></thead><tbody><tr><td>1</td><td>2</td></tr></tbody></table>', '<table><tr><td>a</td><td>b</td></tr></table>', '<table></table>', '<table><tr></tr></table>',
  '<table><tr><th align="LEFT">a<th align="right">b<th align="center">c<th align="x">d</tr><tr><td>1</table>', '<table><thead></thead><tbody><tr><th>a</th></tr></tbody></table>', '<table><thead> <tr><td>x</td></tr></thead></table>',
  '<table class="a&quot;<b>"><tr><td>&lt;&amp;&nbsp;<br><img src="x"> <b>b</b></td></tr></table>', '<table><tr><td><pre>a\n<!-- c --> b</pre></td></tr></table>', '<table><tr><th><p>a</p><p>b</p></th></tr></table>',
  '<table><tr><th>a</th> <!-- c --> <th>b</th></tr></table>', '<table><tbody><tr><td>a</td></tr></tbody><tbody><tr><th>b</th></tr></tbody></table>', '<table><caption>c</caption><tr><th>a</th></tr></table>',
  '<p>See <a href="https://example.com">the docs</a>.</p>', '<a href="a(b)<c> d" title="t &quot;x&quot;\n\n y">l</a> <a>none</a> <a href="">empty</a>', '<a href="x"></a>', '<a href="x"><img src="i.png" alt="a*b\n\nc" title="T"></a><img alt="none">',
  '<h1>One</h1><h2>Two <i>it</i></h2><h6>Six</h6>', '<blockquote><p>a</p><p>b</p></blockquote>', '<blockquote><blockquote>x</blockquote>y&#13;z</blockquote>', 'a<hr>b<br>c<br/>d',
  '<ol><li>a<li>b</ol>', '<ol start="5"><li>a</li> <li>b</li></ol>', '<ol start="x"><li>a</li></ol>', '<ol start="0"><li>a</li></ol>', '<ol start="1.5"><li>a</li></ol>', '<li>loose</li>', '<ol><p>x</p><li>a</li></ol>',
  '<ul><li><p>a</p></li><li><p>b</p><p>c</p></li></ul>', '<ul><li><input type="checkbox" checked>done</li><li><input type="CHECKBOX"> open</li></ul><input type="checkbox">', '<ul><li><label><input type="checkbox">x</label></li></ul>',
  '<del>a</del><s>b</s><strike>c</strike>', '<div class="highlight highlight-source-ts"><pre>const <b>a</b>\n</pre></div>', '<div class="highlight-text-x"><p>a</p></div>', '<div class="highlight-source-ts"> <pre>x</pre></div>',
  '<b>a </b>b', 'a<b> b</b>', 'a <b> b </b> c', '<b>\u00a0a\u00a0</b>b', 'a <b>\u00a0 a \u00a0</b> b', '<i>a</i><b>b</b>', '<b><i>x </i></b>y', '<span> a </span><span> b </span>', 'a<b> </b>c',
  '<code>a</code> <code>`</code> <code>a``b`c</code> <code> x </code> <code>  </code> <code>a\nb</code><code></code>', '<code>a*b_c</code> <code><b>x_y</b></code>', '<code> a\u2028b </code>',
  '\\ * - + = # ` ~~~ [ ] > _ 1. x', '<p>- a</p><p>+ b</p><p>+c</p><p>=== d</p><p># e</p><p>####### f</p><p>~~~g</p><p>&gt; h</p><p>12. i</p><p>1.j</p>', 'line one\n\n  line two\t\ttabs',
  '<p>a</p>\n\n<p>b</p>', '<p> a </p> b', '<div><div>a</div></div>b', '<script>var a = 1;</script><style>p{}</style>x', '<iframe src="x"></iframe>', '<video src="v"></video>', '<x-y>custom</x-y>', '<p>a<!-- c -->b</p>',
  '</x-turndown>after', '<html><body class="x">b</body></html>', '<frameset><frame></frameset>', '<svg><title>t</title><a href="x">s</a></svg>', '<p>😀 日本</p>', '<template><p>x</p></template>y', '<table><tr><td><template><b>x</b></template></td></tr></table>',
  '<dl><dt>a<dd>b</dl>', '<b><p>x</p></b>', '&lt;b&gt; &amp;amp;', '<textarea>\na *b*</textarea>', '<button> x </button> y', '<p>a <img src="x"> b</p>', '<p>a <input> b</p>', 'x<pre> a </pre> y',
  // A form feed is a space for the parser and none for turndown, so it stays between the cells.
  '<table><thead><tr><th>a</th>\f<th>b</th></tr></thead></table>', '<table><tr><td><style>a<b</style><xmp>&amp;</xmp></td></tr></table>',
  '<table><tr><td><svg><a xlink:href="x" xml:lang="y">s</a></svg></td></tr></table>', '<b>x <img src="i"></b> y', '<b>x\u00a0 <img src="i"></b> y', 'x <img src="i"> <b> <img src="j">z</b>',
  '<div>a <input></div> ', '<p>a</p> <b> </b> ', '<strong><video></video></strong>x', '<table><colgroup><col></colgroup><tr><th>a</th></tr></table>', '<table><thead><tr><td>x</td></tr></thead><tbody><tr><th>a</th></tr></tbody></table>', 'a <b>b</b><img src="i"> ', '<pre>a </pre><b> b </b><pre> c</pre>', '<pre>a </pre><b><img src="i"> x <img src="i"></b><pre> c</pre>',
];
const tags = ['a', 'b', 'i', 'em', 'strong', 'code', 'p', 'div', 'span', 'h1', 'h3', 'ul', 'ol', 'li', 'li', 'blockquote', 'pre', 'del', 's', 'table', 'thead', 'tbody', 'tr', 'tr', 'td', 'td', 'th', 'th', 'dl', 'dt', 'dd', 'section'];
const open = ['<a href="x y" title="t">', '<a href="u">', '<ol start="3">', '<br>', '<hr>', '<img src="i" alt="a">', '<input type="checkbox">', '<input type="checkbox" checked>', '<div class="highlight-source-js">',
  '<pre><code class="language-ts">', '</code></pre>', '<table><tr><th>', '<table><thead><tr><th align="left">', '</th></tr>', '</table>', '<!-- c -->'];
const texts = ['a', 'word', ' ', ' ', '\n', ' b ', '*x*', '_', '1. ', '- ', '# ', '`', '```\n', '&nbsp;', '&lt;', '[l]', '\n\n', '日本 ', '\\'];
function piece(random: Random): string {
  const kind = random.below(10);
  if (kind < 4) return random.pick(texts);
  if (kind < 6) return `</${random.pick(tags)}>`;
  return kind === 6 ? random.pick(open) : `<${random.pick(tags)}>`;
}

/** `null` where it fails. The app then pastes the plain text, whatever the error says. */
const convert = (html: string) => convertHtmlToMarkdown(html).catch(() => null);

/** A browser hands out the rows of a head first, wherever it stands in its table. The parser used here does not, so ours differs there. */
const lateHead = /<(?:t[bdr]|th\b|tfoot)(?:(?!<\/?table)[^])*<thead/;

export default {
  'convert-html-to-markdown': { call: convert, inputs: written.map((html) => [html]) },
  'convert-html-to-markdown-random': { call: convert, inputs: randomTexts(51, Number(process.env.PORT_SAMPLES ?? 250), 18, piece).filter((html) => !lateHead.test(html)).map((html) => [html]) },
};
