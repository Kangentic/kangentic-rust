import '../../mcp-server/fixtures/no-builtin-modules';
import path from 'node:path';
// The minimatch that Node 24 carries is not handed out. This one is of the same version 10.2.
import { AST, Minimatch } from '../../../../node_modules/app-builder-lib/node_modules/minimatch/dist/esm/index.js';

/** The paths a glob matches, or what Node says of a glob it refuses. */
const matching = (glob: string, paths: string[]): string[] => {
  try {
    return paths.filter((candidate) => path.matchesGlob(candidate, glob));
  } catch (error) {
    return [(error as Error).message];
  }
};

/** The same where letters have to be as large, as Node does on Linux. The options are those Node hands to minimatch. */
const matchingWithCase = (glob: string, paths: string[]): string[] => {
  const made = new Minimatch(glob, { nocase: false, nonegate: true, nocomment: true, optimizationLevel: 2, platform: 'linux', nocaseMagicOnly: true });
  return paths.filter((candidate) => made.match(candidate));
};

/** The parts of each pattern a glob becomes. Two patterns that stay apart match as one that covers both, so the matches do not tell. */
const patternsOf = (glob: string): string[][] =>
  new Minimatch(glob, { nocase: true, nonegate: true, nocomment: true, optimizationLevel: 2, platform: 'linux' }).globParts;

/** The expression of one part with whether it has the flag `u`, or its text when it is only a name. Nothing when it is refused. */
const expressionOf = (part: string): [string, boolean] | string | null => {
  try {
    const made = AST.fromGlob(part, { nocase: true, nocaseMagicOnly: true }).toMMPattern();
    return typeof made === 'string' ? made : [(made as RegExp & { _src: string })._src, made.unicode];
  } catch {
    return null;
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

/**
 * Texts and folders in a place of their own: `$` before a brace in a brace, a step that is no number, `.` and `..`, and two
 * choices of which one covers the other.
 */
const MORE_GLOBS = [
  '{${a,b}}', '{1..3..x}', 'a/./b', 'a//b', '../../b', '../a', '**/../b', '**/../a/b', '{a,**/a}/b', '{**/a,a}/b', '{*/b,a/*}', '{a/*,*/b}', '{*/b,a/b}', '', '/', './', './.',
  '{{{a,b},c}', '{**/a/b,a/**/b}', '{a/**/b,**/a/b}', 'a/../**', 'a/../**/b', 'c/a/../**', '**/./../a/b', '**/.././b',
  // A bracket right at the start of a class does not end it, so what looks like a group behind it is letters.
  '[]+(a)]b', '[!]+(a)]b', '[^]@(a|b)]', '[!a]+(b)', '[a]+(b)', '[a!]+(b)',
];

/** One letter that another has as its capital or its small form in some rules and not in those of an expression. */
const SAME_LETTERS = [
  's', 'S', '\u017f', 'k', 'K', '\u212a', '\u00e5', '\u00c5', '\u212b', '\u03c9', '\u03a9', '\u2126', '\u00df', '\u1e9e', '\u03b8', '\u0398',
  '\u03d1', '\u03f4', '\u03c2', '\u03c3', '\u03a3', '\u00b5', '\u03bc', '\u0131', '\u0130', 'i', 'I',
];

/** So many `**`, each with a folder after it. */
const deepGlob = (count: number): string => `${'**/a/'.repeat(count)}**/b`;
const deepPath = (count: number): string => `${'a/'.repeat(count)}b`;

/** The same numbers in every run. */
let state = 20_251_228;
const below = (limit: number): number => {
  state = (Math.imul(state, 1_103_515_245) + 12_345) >>> 0;
  return Math.floor((state / 2 ** 32) * limit);
};
const pick = <Item>(items: Item[]): Item => items[below(items.length)];

const LETTERS = ['a', 'b', 'c', '.', 'A', '-', '😀', 'é'];
/** Marks that mean something in a glob, often where they mean nothing. A step of zero would keep Node busy for seconds. */
const MARKS = ['*', '**', '?', '[', ']', '!', '^', '{', '}', ',', '(', ')', '|', '@(', '!(', '+(', '*(', '?(', '/', '/', '/**/', '..', './', '../', '$', '{1..3}', '{a,b}', '[a-c]', '[[:alpha:]]'];
const randomGlob = (): string => Array.from({ length: 1 + below(9) }, () => pick(below(2) === 0 ? LETTERS : MARKS)).join('');
/** A glob with no loose ends: its groups and braces close. */
const madeGlob = (depth: number): string => {
  const inner = () => (depth > 0 ? madeGlob(depth - 1) : pick(LETTERS));
  return Array.from({ length: 1 + below(3) }, () => pick([
    () => pick(LETTERS), () => pick(['*', '?', '**']), () => '/', () => `${pick(['@', '!', '+', '*', '?'])}(${inner()}|${inner()})`,
    () => `${pick(['@', '!', '+', '*', '?'])}(${inner()})`, () => `{${inner()},${inner()}}`, () => `[${pick(['', '!'])}${pick(LETTERS)}${pick(LETTERS)}]`,
  ])()).join('');
};
const KINDS = ['@', '!', '+', '*', '?'];
/** Groups in groups, also with choices that are empty, and with what a group has around it. */
const randomPart = (depth: number): string => Array.from({ length: pick([0, 1, 1, 1, 2, 2, 3]) }, () => {
  if (depth > 0 && below(2) === 0) return `${pick(KINDS)}(${Array.from({ length: pick([1, 1, 2, 3]) }, () => randomPart(depth - 1)).join('|')}${pick([')', ')', ')', ')', ')', ')', ')', ''])}`;
  return pick(['a', 'b', '.', '..', '.a', '*', '**', '?', '[ab]', '[a]', '[!.]', '[.a]', '[[:digit:]]', '[', ')', '|', '&', '~']);
}).join('');
const PARTS = ['a', 'a', 'b', 'b', '*', '*', '**', '**', '.a', '..', '.', ''];
/** Two or three patterns that are often alike. */
const randomBraces = (): string => {
  const first = Array.from({ length: 1 + below(4) }, () => pick(PARTS));
  const other = () => (below(4) === 0 ? Array.from({ length: 1 + below(4) }, () => pick(PARTS)) : first.flatMap((part) => pick([[part], [part], [pick(PARTS)], ['**', part]])));
  return `{${[first, ...Array.from({ length: 1 + below(2) }, other)].map((parts) => parts.join('/')).join(',')}}`;
};
const randomPath = (): string => Array.from({ length: 1 + below(5) }, () => pick(['a', 'b', 'c', 'ab', '.a', 'a.b', '😀', 'A', 'é', '@(a'])).join('/');

/**
 * A long run: PORT_SAMPLES=20000 node scripts/port-record.mjs crates/libraries/glob/fixtures/record.ts, then the tests of the crate, then
 * record without it, because only the small sample is committed.
 */
const SAMPLES = Number(process.env.PORT_SAMPLES ?? 300);

/** Without the empty glob and those that are refused. */
const TAKEN = [...GLOBS, ...MORE_GLOBS].filter((glob) => glob !== '' && !matching(glob, ['a'])[0]?.startsWith('Invalid'));

export default {
  patterns: { call: patternsOf, inputs: TAKEN.map((glob) => [glob]) },
  'matches-glob-with-case': {
    call: matchingWithCase,
    inputs: [...TAKEN.map((glob) => [glob, PATHS]), ...SAME_LETTERS.flatMap((letter) => [[`${letter}*`, SAME_LETTERS], [`[${letter}]`, SAME_LETTERS]])],
  },
  'random-globs': {
    call: matching,
    inputs: Array.from({ length: SAMPLES }, (_, index) => [index % 2 === 0 ? randomGlob() : madeGlob(2), Array.from({ length: 12 }, randomPath)]),
  },
  'matches-glob': {
    call: matching,
    inputs: [
      ...GLOBS.map((glob) => [glob, PATHS]),
      ...SAME_LETTERS.flatMap((letter) => [[`${letter}*`, SAME_LETTERS], [`[${letter}]`, SAME_LETTERS]]),
      ...MORE_GLOBS.map((glob) => [glob, [...PATHS, '../../b', '../a', '${a,b}', '{${a,b}}', '{1..3..x}', '', '/']]),
      ['{1..3..-1}', ['1', '2', '3', '4']],
      ['{2..2}', ['0', '1', '2', '3', '4']],
      ['{-1..1}', ['-1', '-0', '0', '1']],
      ['{-01..1}', ['-01', '-1', '000', '00', '0', '001', '01', '1']],
      // An empty choice: at the top it is none, but for the backslash of a sequence, and further in it is one.
      ...['{,a}', '{Z..a}', '{,}', 'x{{,a},b}', '{{,a},b}'].map((glob) => [glob, ['', 'a', 'b', 'Z', 'x', 'xa', 'xb']]),
      // Braces that never close. The widest pair counts.
      ...['{{a,b}{b,c}', '{{{a,b}}', '{{{a,b}}{b,c}', '{{a,b},c'].map((glob) => [glob, ['{ab', '{ac', '{bb', '{bc', '{{a}', '{{b}', '{{a}b', '{{b}c', '{a', '{b', '{{a,b}b', '{a,c', '{b,c']]),
      ['a{0..2..0}', ['a0']],
      // More `**` than Node goes through.
      ...[199, 200, 201].map((count) => [deepGlob(count), [deepPath(count - 1), deepPath(count), deepPath(count + 1)]]),
    ],
  },
  'random-patterns': { call: patternsOf, inputs: Array.from({ length: SAMPLES }, () => [randomBraces()]) },
  // The path of a glob that is refused is in `matches-glob`.
  expressions: {
    call: expressionOf,
    inputs: [...new Set([...[...GLOBS, ...MORE_GLOBS].flatMap((glob) => glob.split('/')), ...Array.from({ length: SAMPLES * 2 }, () => randomPart(3))])]
      .filter((part) => expressionOf(part) !== null).map((part) => [part]),
  },
};
