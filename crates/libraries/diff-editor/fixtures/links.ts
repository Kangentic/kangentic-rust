// The links monaco-editor finds in a text: those of any text, and in HTML also those of its attributes.
import './monaco-languages';
import { samplesFor } from './samples';
// @ts-expect-error monaco has no types for its own modules
import { computeLinks } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/languages/linkComputer.js';
// @ts-expect-error the same
import { LinksList } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/links/browser/getLinks.js';
// @ts-expect-error the same
import { getLanguageService } from '../../../../node_modules/monaco-editor/esm/external/vscode-html-languageservice/lib/esm/htmlLanguageService.js';
// @ts-expect-error the same
import { TextDocument } from '../../../../node_modules/monaco-editor/esm/external/vscode-languageserver-textdocument/lib/esm/main.js';

interface Place { line: number; character: number }

const ADDRESS = 'inmemory://model/1';

/** What `htmlMode.js` answers with, after `DocumentLinkAdapter`. */
function inHtml(text: string, language: string) {
  const document = TextDocument.create(ADDRESS, language, 1, text);
  return getLanguageService().findDocumentLinks(document, null).map(({ range, target }: { range: { start: Place; end: Place }; target: string }) => ({
    range: { startLineNumber: range.start.line + 1, startColumn: range.start.character + 1, endLineNumber: range.end.line + 1, endColumn: range.end.character + 1 }, url: target,
  }));
}

/** `getLinks` */
function links(text: string, language: string) {
  const lines = text.split('\n');
  const inAny = computeLinks({ getLineCount: () => lines.length, getLineContent: (line: number) => lines[line - 1] });
  const lists = [[{ links: inAny }, {}]];
  if (['html', 'handlebars', 'razor'].includes(language)) lists.push([{ links: inHtml(text, language) }, {}]);
  return new LinksList(lists).links.map(({ range, url }: { range: { startLineNumber: number; startColumn: number; endColumn: number }; url: string }) => [range.startLineNumber, range.startColumn, range.endColumn, url]);
}

const PLAIN = `see http://a.example/b, https://a.example/c. and HTTPS://A.EXAMPLE/d; file:///c:/x y
(http://a.example/(b)) (http://a.example/b) [http://a.example/b] {http://a.example/b} [http://a.example/[b c] d] http://[::1]/x
'http://a.example/"b' "http://a.example/'b" \`http://a.example/'b\` *http://a.example/*b* http://a.example/*b*
http:// http://. http://.. http:///x httpx://a http:/a xhttp://a.example hhttp://a.example http//a http://<b
日本http://a.example/日本、語 <http://a.example/\u{1F600}> http://a.example/…b http://a.example/b|c
http://a.example/{b}c http://a.example/b}c http://a.example/b]c\thttp://a.example/?a=1&b=2#c:: https://a.example/b:,;.
httphttp://a.example http://http://a.example ftp://a.example file://a FILE://b`;
const HTML = `<!doctype html><html manifest="x.appcache"><head><base href="https://a.example/base/"><link href=style.css rel=stylesheet>
<script src="./a.js?x=1#y"></script><script>"<a href='no.html'>" <!-- <script> <a href="no"> </script> <a href="no"> --> </script><style>a[href="x"] {}</style>
<script type="text/html"><a href="in-template.html">x</a></script></head><body background='b.png' id=top>
<a href="#top">up</a> <A HREF="#Gone">gone</A> <a href="">none</a> <a href="  spaced.html">s</a> <a href="javascript:void(0)">j</a> <a href="mailto:dev@a.example">m</a>
<img src="//a.example/x.png" longdesc="long.html" alt="alt.png"><a href=http://a.example/b/>c</a><a href="https://a.example/c d">e</a><a
 href = 'two
lines.html'>f</a><form action="/go?x=y"><button formaction=other.html><input src=i.png formaction="f.html"><video poster="p.jpg" src="v.mp4">
<!-- <a href="comment.html"> --> <a href="???">p</a> <a href="{{url}}">h</a> <a title="href='t.html'" data-x="y" href="last.html#here">l</a> <a/href="slash.html"> <a b"c href="after.html">
<object data="file:///C:/a%20b.svg?q#z"> <q cite="{{a}}.html"> <a href="ü.html"> <a href="日本"> <p id="late" href="p.html"> <a href="#late"> </a href="end.html"> <a href="open.html`;

const inputs = [
  [PLAIN, 'plaintext'], [PLAIN, 'html'], [HTML, 'html'], [HTML, 'handlebars'], [HTML, 'typescript'], ['', 'html'], ['<', 'html'], ['<a href', 'html'], ['<a href=', 'html'], ['</', 'html'], ['< a href="x.html">', 'html'], ['<!-- x', 'html'],
  ...['</ a href="x.html">', '<script type=text/html><a href="x.html">x</a></script>', '<script type=module><a href="x.html">x</a></script>', '<a href=/>x', '<a href=>x', '<a href="', "<a href='", '<a href="a.html?">b</a><a href="a.html#">c</a><a href="a.html?#">d</a><a href="a.html?#e">e</a>'].map((text) => [text, 'html']),
  ...['html', 'typescript', 'markdown', 'json', 'handlebars', 'razor'].flatMap((id) => samplesFor(id, null).map((lines) => [lines.join('\n'), id])),
] as [string, string][];

export default {
  links: { call: links, inputs },
};
