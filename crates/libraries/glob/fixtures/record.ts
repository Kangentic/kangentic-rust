import '../../mcp-server/fixtures/no-builtin-modules';
import path from 'node:path';

/** The paths a glob matches, or what Node says of a glob it refuses. */
const matching = (glob: string, paths: string[]): string[] => {
  try {
    return paths.filter((candidate) => path.matchesGlob(candidate, glob));
  } catch (error) {
    return [(error as Error).message];
  }
};

const PATHS = [
  '.env', '.env.local', '.a', 'a', 'b', 'c', 'd', 'ab', 'abc', 'aa', 'A', 'x', '1', '2', '10', '01', '-', 'a-b', 'a b', 'a+b',
  'a.js', 'B.JS', 'a.b.js', '.js', 'a.ts', 'a.json', 'app.local.json', 'app.dev.json', '[a]', '{a}', '{a,b}', 'a,b', 'a{b}c',
  '$a', '${a}', 'é', '😀', '😀.txt', '(a)', '!a', '@(a', 'a(b)', '^a', 'a]', 'ß', '_',
  'a/b', 'a/c', 'a/b/c', 'a/b/c/d', 'a/x/b', 'a/.b', 'a/.b/c', '.a/b', 'x/a/b', 'x/a/.env', 'x/y/a/b/c', 'A/b', 'a/B',
  'packages/one/dist', 'packages/two/dist/nested', 'src/app/[id]/page.tsx', 'src/app/i/page.tsx', 'a/b/a/b', 'c/a/b/c/x/c',
];

const GLOBS = [
  '*', '**', '***', '?', '??', '???', '*.js', '*.JS', '?.js', '??.js', '*.*', '.*', '.?*', '*.', '**.js', 'a*', '*a', '*b*', 'a**b',
  'a?b', '**/*', '**/.env', '*/*', '*/**', 'a/**', '**/b', '**/b/**', 'a/**/c', 'a/*/c', 'a/**/b/**/c', '**/a/**/.env',
  '**/a/b/**/c/**', '**/b/**/c/x/**', '**/a/**/b/**/c', 'packages/*/dist', 'packages/**', '**/dist', '**/page.tsx', '*/.b', '*/.*',
  // Classes.
  '[ab]', '[!a]', '[^a]', '[a-c]', '[c-a]', '[a-]', '[-a]', '[]]', '[]a]', '[!]a]', '[a', '[]', '[!]', '[a-a]', '[A-C]', '[.]env',
  '[.a]', '[a]', '[a][b]', '[*]', '[?]', '[a&&b]', '[~]', '[ab]*', 'a[ -]b', '[!.]*', '[^^]a', '[[]a]', 'src/app/[id]/page.tsx',
  '[[:alpha:]]', '[[:digit:]]*', '[![:digit:]]', '[[:alnum:]_]', '[[:graph:]]', '[![:graph:]]', '[[:graph:]a]', '[[:graph:]^]',
  '[[:graph:]^a]', '[[:print:]]', '[[:xdigit:]]', '[[:ascii:]]', '[[:upper:]]', '[[:lower:]]', '[[:space:]]', '[[:punct:]]a',
  '[[:nope:]]', '[a-[:digit:]]', '[[:alpha:]]-*', '[[:alpha:]] *', '[[:alpha:]].*', '[[:alpha:]],b', '[[:word:]]?', '[[:blank:]-]',
  '[[:cntrl:]]', '[[:alpha:]',
  // Braces.
  '{a,b}', '{a}', '{}', '{},a', '{,a}b', 'a{,b}', 'a{b}c', '{a,b}{b,c}', '{a,b/c}', '{a,{b,c}}', '{{a,b}}', '{{a,b},c}', '{a,b', 'a,b}',
  '{a},b}', '{a},,b}', '${a}', '${a,b}', '{1..3}', '{3..1}', '{01..10}', '{1..10..9}', '{a..c}', '{a..c..2}', '{c..a}', '{Z..a}', '{1..a}',
  '{1..3', '{-1..1}', '{a,b}/**', '**/{b,c}', '*.{js,ts}', '*.{local,dev}.json', '{*,.*}', '{*,@(.a)}', '{a,*}', '{a/*,a/b}', '{a/**,a}',
  '{a/**/b,a/b}', '{./a,b}', 'a/{.,b}', 'a/{..,b}', 'a/b/{..,c}', 'x/{..,y}/a/b', '**/{..,x}/a/b', '{..,a}/b', '{,a}/b', 'a/{,b}/c',
  'a/{,b}', '{.,a}/{.,b}', '**/{**,a}/b', '{a//b,c}', '{a,b}}', '{{a}', '{a,}', '{,}', '*{a,b}*', '{*.js,.env}', '{a..c}{1..2}',
  // Groups.
  '@(a|b)', '?(a)b', '*(a)', '+(a)', '+(a|b)', '!(a)', '!(a|b)', '!(*.js)', '*.!(js)', '!(a).js', '!(a)b', 'a!(b)', '!(a)*', '!(a|)',
  '!()', '@()', '?()', '*()', '+()', '@(|a)', 'a@()', '@()a', '!(@(a))', '!(!(a))', '!(?(a))', '!(+(a))', '!(+())', '@(@(a))',
  '@(+(a|b))', '@(!(a))', '@(?(a)|b)', '+(+(a))', '+(?(a))', '+(*(a))', '?(+(a))', '?(*(a))', '*(+(a)|b)', '+(@(a|b)|c)', '?(a|b)*',
  '*(.a|b)', '+(*|.a)', '@(.env|a)', '@(.env*|a)', '@(*)', '@(.*)', '!(.env)', '!(.*)', '.!(env)', '@(a', '+(a', '!(a', '@(a|b', 'a(b)',
  '(a)', '@(a/b)', '@([ab])', '!([ab])', '+([ab])', '+([[:alpha:]])', '@(a)@(b)', '!(a)!(b)', '!(a)@(b|c)', '*(a|b)c', '*(a)*(b)*(c)',
  '@(a|b)/*', '**/@(b|c)', '!(a)/b', 'a/!(b)', 'a/!(b)/c', '@(a|{b,c})', '{@(a),b}', '+(a|+(b|+(c|+(d))))', '!(a|!(b|!(c|!(d))))',
  '@(a|!(b|@(c|*(d))))', '*(a|!(b))', '@(!(a)b|c)', '!(a@(b))', '!(*(a)b)', '!(a)?(b)', '+(.a)', '?(.a)b', '[!a]@(b)', '!(a)[b]',
  '@([)])', '@([|]|a)', '@([a)', '*(*)', '+(?)', '+(?)b', '@(a|*(b)c)', '!(?)', '!(??)*', '@(?|??)', '!(a*)', '*!(a)', '!(a)*(b)c',
  // Text that is special to an expression.
  'a+*', 'a.?', '^*', '$*', '(*', '*)', '*|', '*]', '*}', '😀*', '?.txt', '??.txt', '[😀]*', 'É', '[é]', 'é*', 'ß*', 'a *', '* b', '#*',
];

/** One letter that another has as its capital or its small form in some rules and not in those of an expression. */
const SAME_LETTERS = [
  's', 'S', '\u017f', 'k', 'K', '\u212a', '\u00e5', '\u00c5', '\u212b', '\u03c9', '\u03a9', '\u2126', '\u00df', '\u1e9e', '\u03b8', '\u0398',
  '\u03d1', '\u03f4', '\u03c2', '\u03c3', '\u03a3', '\u00b5', '\u03bc', '\u0131', '\u0130', 'i', 'I',
];

/** So many `**`, each with a folder after it. */
const deepGlob = (count: number): string => `${'**/a/'.repeat(count)}**/b`;
const deepPath = (count: number): string => `${'a/'.repeat(count)}b`;

export default {
  'matches-glob': {
    call: matching,
    inputs: [
      ...GLOBS.map((glob) => [glob, PATHS]),
      ...SAME_LETTERS.flatMap((letter) => [[`${letter}*`, SAME_LETTERS], [`[${letter}]`, SAME_LETTERS]]),
      ['{1..3..-1}', ['1', '2', '3', '4']],
      ['a{0..2..0}', ['a0']],
      // More `**` than Node goes through.
      ...[199, 200, 201].map((count) => [deepGlob(count), [deepPath(count - 1), deepPath(count), deepPath(count + 1)]]),
    ],
  },
};
