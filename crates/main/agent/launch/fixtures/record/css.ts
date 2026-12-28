import { closedCssText, cssPieces, cssText, withImportsRead } from '../../../../../../src/main/agent/shared/css-pieces';

const sheets = [
  '', 'a{b:c}', '/**/', '/* a */b/*c', '/*', '/', '/*/', '"x"', "'x\\'y'", '"open', '"a\\', '"a\\"b"c', '\\"not a string"', '\\', 'a\\/*b*/',
  'a{background:url(x.png)}', 'url(x)', 'URL( x )', 'Url("a b")', "url('a\\'b')", 'url( "x" )', 'url("x" junk)', 'url(x', 'url("x"', 'url("x', 'url(', 'url()', 'url("")', 'url(a\\)b)', 'url(a\\', 'curl(x)', '-url(x)', '_url(x)', '9url(x)', 'éurl(x)', 'a url(x)', 'url (x)', 'ur', 'url',
  'url("\\41 b")', 'url(\\41b)', 'url(\\000041b)', 'url(\\0)', 'url(\\110000)', 'url(\\d83d)', 'url(\\1F680 x)', 'url("a\\\nb")', 'url("a\\\r\nb")', 'url("a\\\rb")', 'url("\\41\r\nb")', 'url("\\zq")', 'url("\\🚀x")', 'url(\\41\u00A0b)', 'url("🚀é")', 'url(\uFEFFx\u00A0)', 'url("a\\"b\\\\c")',
  'a{b:url(x);c:"d"}/* e */f{', '}}a{{', 'a{"}"}', 'a{b{url(})', '@import "a.css";b{}', '@import url(a.css) screen;b{}',
  'url(\\d83d\\de00)', 'url("a\\d83d \\de00 b\\de00\\d83d")',
];
const imports = [
  'a{}', '@import "a.css";', '@import "a.css"', "@import 'a.css' screen and (min-width: 1px) ;b{}", '@IMPORT url(a.css);@import "b.css";c{}', '@import url("a.css") layer(x);', '@import"a.css";', '@import /* why */ "a.css";', '@import x "a.css";',
  '@charset "utf-8";a{}', '@Charset "utf-8"', '@charset url(x);', '@char\u017Fet "utf-8";', '@import "";', '@import "a\\"b.css";', '@import "open', '@import "a.css" supports("x");b', '@import "a.css""b.css";c', 'x@import "a.css";y', '@import "a.css";@import "missing.css";', '@import', '@import "a.css";;z', '@import\u00A0"a.css";',
];

export default {
  'css-pieces': { call: (css: string) => ({ pieces: cssPieces(css), text: cssText(cssPieces(css)), closed: closedCssText(cssPieces(css)) }), inputs: sheets.map((sheet) => [sheet]) },
  'with-imports-read': {
    call: async (css: string) => {
      const asked: [string, string][] = [];
      const pieces = await withImportsRead(cssPieces(css), async (address, condition) => {
        asked.push([address, condition]);
        if (address === 'missing.css') throw new Error('No such sheet');
        return `[${address}]`;
      });
      return { asked, pieces };
    },
    inputs: imports.map((sheet) => [sheet]),
  },
};
