// What JavaScript's own regular expressions match, for the Rust that rewrites them.
const spaces = 'a \t\u00a0\u0085\ufeff\u2028\u2003b';
const letters = 'kK\u212a sS\u017f \u00e9\u00c9 \u0130i\u0131I \u00b5\u03bc\u039c \u00df\u1e9e \u01c4\u01c5\u01c6 _9\u0663';
const lines = 'one\ntwo\rthree\r\nfour\u2028five\u2029';
const texts = ['', 'a', spaces, letters, lines, 'a{b}c{2} [x]-^&&~~ $1 a.b \\ /', '%%1 %a% (a)(b)', 'aab aaab ab'];

const patterns: [string, string][] = [
  ['\\s+', 'g'], ['\\S+', 'g'], ['\\w+', 'g'], ['\\W+', 'g'], ['\\d', 'g'], ['\\D+', 'g'], ['[\\s&|(@]', 'g'], ['[^\\s"&|()]+', 'g'], ['[\\w.:-]+', 'g'], ['[\\S]+', 'g'],
  ['.+', 'g'], ['^.', 'g'], ['^.', 'gm'], ['.$', 'g'], ['.$', 'gm'], ['^', 'gm'], ['$', 'gm'], ['^two$', 'm'], ['\\bk', 'gi'], ['a\\b', 'g'], ['\\b', 'g'],
  ['k', 'gi'], ['s', 'gi'], ['\u00e9', 'gi'], ['i', 'gi'], ['\u00b5', 'gi'], ['\u00df', 'gi'], ['\u01c4', 'gi'], ['[a-z]+', 'gi'], ['[A-K]+', 'gi'], ['[W-c]+', 'gi'], ['[^a-z]+', 'gi'], ['[ks]', 'gi'], ['[^k]', 'gi'],
  ['a{2}', 'g'], ['a{1,2}b', 'g'], ['a{2,}', 'g'], ['a+?', 'g'], ['(a+)(b)?', 'g'], ['(?:a|ab)(b)?', 'g'], ['(a)|(b)', 'g'], ['(?<!%)%(\\d)', 'g'], ['a(?!b)', 'g'], ['(?<=a)b', 'g'], ['a(?=b)', 'g'], ['(?<name>a)b', 'g'], ['(a)\\1', 'g'],
  ['\\{b\\}', 'g'], ['c{2}', 'g'], ['c\\{2\\}', 'g'], ['}', 'g'], ['[&&~~^-]', 'g'], ['[\\[\\]]', 'g'], ['[$.]', 'g'], ['\\.', 'g'], ['\\/', 'g'], ['\\\\', 'g'], ['[\\\\/]', 'g'], ['\\x61', 'g'], ['\\u0061', 'g'], ['[\\u0061-\\u0062]+', 'g'], ['\\n', 'g'], ['[\\r\\n]+', 'g'], ['\\$1', 'g'], ['-', 'g'], ['&', 'g'],
  // A class escape at one end of a range makes no range: both ends and the dash are members.
  ['[a-\\d]+', 'g'], ['[a-\\D]+', 'g'], ['[a-\\s]+', 'g'], ['[\\w-z]+', 'g'], ['[\\d-a-z]+', 'g'], ['[\\s-z]+', 'g'], ['[\\d-]+', 'g'], ['[a-\\d]+', 'gi'],
];

export const recordings = {
  'js-regex': {
    call: (source: string, flags: string, inputs: string[]) => inputs.map((text) => [
      Array.from(text.matchAll(new RegExp(source, `g${flags.replace('g', '')}`)), (match) => Array.from(match, (group) => group ?? null)),
      text.replace(new RegExp(source, flags.replace('g', '')), () => '<$1>'),
      text.replace(new RegExp(source, `g${flags.replace('g', '')}`), () => '<$1>'),
    ]),
    inputs: patterns.map(([source, flags]) => [source, flags, texts]),
  },
};
