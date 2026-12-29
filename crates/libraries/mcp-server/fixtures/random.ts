// Schemas, values, messages and broken texts drawn from a fixed seed. Each run draws the same ones, so a
// recording of them stays as it is.
//
// Left out, because the port answers them another way and says so where it does: an object with a `length` key
// under a length check, a number too large for a double, half of a surrogate pair, and text nested more than 127
// levels deep. A literal or a bound from 2^64 on is left out too, because the words name it with other digits.
import type { Check, Json, Tree } from './record';

type Members = { [key: string]: Json };

export class Random {
  constructor(private state: number) {}

  /** The next step of mulberry32, a generator of 32 bits. */
  private next(): number {
    this.state = (this.state + 0x6d2b79f5) >>> 0;
    let mixed = this.state;
    mixed = Math.imul(mixed ^ (mixed >>> 15), mixed | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return (mixed ^ (mixed >>> 14)) >>> 0;
  }

  below(limit: number): number { return this.next() % limit; }
  chance(percent: number): boolean { return this.below(100) < percent; }
  pick<Item>(items: readonly Item[]): Item { return items[this.below(items.length)]; }
  times<Item>(limit: number, make: () => Item): Item[] { return Array.from({ length: this.below(limit + 1) }, make); }
}

const TEXTS = ['', 'a', 'ab', 'abc', 'abcdef', ' a ', '\u00e9t\u00e9', '\u6f22\u5b57', '\u{1F600}', '#aabbcc', '#AABBCC', 'https://example.test/a?b=1', 'mailto:a', 'say "hi"', 'p'];
const NUMBERS = [0, -1, 1, 2, 3, 6, 0.5, -2.5, 0.3, 1e21, 9007199254740991, 9007199254740992];
const KEYS = ['a', 'b', 'c', 'p', 'q', '1', '10', '\u00e9', 'a b', '__proto__'];

/** An object with these members, `__proto__` among them as a plain key. */
const objectOf = (members: [string, Json][]): Members => Object.fromEntries(members);

function leaf(random: Random): Json {
  return random.pick<() => Json>([() => null, () => random.chance(50), () => random.pick(NUMBERS), () => random.pick(TEXTS), () => random.pick(TEXTS)])();
}

export function randomJson(random: Random, depth: number): Json {
  if (depth === 0 || random.chance(50)) return leaf(random);
  if (random.chance(40)) return random.times(3, () => randomJson(random, depth - 1));
  return objectOf(random.times(3, () => [random.pick(KEYS), randomJson(random, depth - 1)]));
}

// Schemas.

const worded = (random: Random, check: Check): Check => (random.chance(15) ? { ...check, message: 'Say it another way' } : check);

function textCheck(random: Random): Check {
  return worded(random, random.pick<() => Check>([
    () => ({ check: 'min', value: random.below(4) }), () => ({ check: 'max', value: random.below(5) }), () => ({ check: 'length', value: random.below(4) }),
    () => ({ check: 'trim' }), () => ({ check: 'url' }),
    () => ({ check: 'regex', value: random.pick(['^#[0-9a-f]{6}$', '^\\w+$', 'b|c', '^(?:a|ab){1,2}$', '/']), ...(random.chance(50) ? { flags: 'i' } : {}) }),
    () => ({ check: 'startsWith', value: random.pick(['a', '#', 'https://', '']) }), () => ({ check: 'endsWith', value: random.pick(['c', '"', '\u00e9', '.a']) }),
  ])());
}

function numberCheck(random: Random): Check {
  const check = random.pick(['min', 'max', 'gt', 'lt', 'positive', 'int', 'multipleOf']);
  if (check === 'positive' || check === 'int') return worded(random, { check });
  return worded(random, { check, value: random.pick(check === 'multipleOf' ? [1, 2, 3, 0.5, 0.1, -2] : [-1, 0, 0.5, 1, 2, 5, 9007199254740992]) });
}

function plainTree(random: Random, depth: number): Tree {
  const checked = (checks: Check[]) => (checks.length ? { checks } : {});
  const inner = () => randomTree(random, depth - 1);
  const leaves: (() => Tree)[] = [
    () => ({ kind: 'string', ...checked(random.times(3, () => textCheck(random))) }),
    () => ({ kind: 'number', ...checked(random.times(3, () => numberCheck(random))) }),
    () => ({ kind: random.pick(['boolean', 'unknown'] as const) }),
    () => ({ kind: 'enum', values: [...new Set([random.pick(TEXTS), ...random.times(2, () => random.pick(TEXTS))])] }),
    () => ({ kind: 'literal', values: [...new Set([leaf(random), ...random.times(2, () => leaf(random))].map((value) => (value === 1e21 ? 7 : value)))] }),
  ];
  if (depth === 0 || random.chance(30)) return random.pick(leaves)();
  return random.pick<() => Tree>([
    () => ({ kind: 'array', element: inner(), ...checked(random.times(2, () => worded(random, { check: random.pick(['min', 'max', 'length']), value: random.below(4) }))) }),
    () => randomObject(random, depth),
    () => randomObject(random, depth),
    () => ({ kind: 'record', key: random.chance(50) ? { kind: 'enum', values: ['a', 'p'] } : { kind: 'string', ...checked(random.times(2, () => textCheck(random))) }, element: inner() }),
    () => ({ kind: 'union', options: [inner(), ...random.times(2, inner)] }),
    () => ({ kind: random.pick(['optional', 'nullable'] as const), inner: inner() }),
    () => ({ kind: random.pick(['default', 'catch'] as const), inner: inner(), value: leaf(random) }),
  ])();
}

export function randomObject(random: Random, depth: number): Tree {
  const shape = Object.fromEntries(random.times(3, () => [random.pick(KEYS.filter((key) => key !== '__proto__')), randomTree(random, depth - 1)]));
  const rest = random.pick<() => { rest?: 'strict' | Tree }>([() => ({}), () => ({}), () => ({ rest: 'strict' }), () => ({ rest: randomTree(random, 0) })])();
  return { kind: 'object', shape, ...rest };
}

const TAKES_WORDS = ['string', 'number', 'boolean', 'enum', 'literal', 'array', 'object', 'record', 'union'];

export function randomTree(random: Random, depth: number): Tree {
  const tree = plainTree(random, depth);
  return {
    ...tree,
    ...(TAKES_WORDS.includes(tree.kind) && random.chance(10) ? { message: 'Not like this' } : {}),
    ...(random.chance(15) ? { description: random.pick(['What it is.', 'With "quotes" and \u00e9.']) } : {}),
  };
}

/** A value that is near to what the tree asks for, and wrong here and there. */
export function nearValue(random: Random, tree: Tree): Json {
  if (random.chance(12)) return randomJson(random, 1);
  switch (tree.kind) {
    case 'string': return random.pick(TEXTS);
    case 'number': return random.pick(NUMBERS);
    case 'boolean': return random.chance(50);
    case 'unknown': return randomJson(random, 1);
    case 'enum': case 'literal': return random.pick(tree.values);
    case 'array': return random.times(3, () => nearValue(random, tree.element));
    case 'record': return objectOf(random.times(3, () => [random.pick(KEYS), nearValue(random, tree.element)]));
    case 'union': return nearValue(random, random.pick(tree.options));
    case 'object': {
      const named = Object.entries(tree.shape).filter(() => random.chance(85)).map(([key, member]): [string, Json] => [key, nearValue(random, member)]);
      const others = random.chance(25) ? random.times(2, (): [string, Json] => [random.pick(KEYS), leaf(random)]) : [];
      return objectOf([...others.filter(([key]) => !(key in tree.shape)), ...named]);
    }
    default: return nearValue(random, tree.inner);
  }
}

// Messages.

/** The same value with one place in it changed. */
export function changed(random: Random, value: Json): Json {
  if (value === null || typeof value !== 'object' || random.chance(10)) return randomJson(random, 2);
  if (Array.isArray(value)) {
    if (value.length === 0 || random.chance(20)) return [...value, randomJson(random, 1)];
    const place = random.below(value.length);
    return value.map((item, index) => (index === place ? changed(random, item) : item));
  }
  const members = Object.entries(value);
  if (members.length === 0 || random.chance(15)) return { ...value, [random.pick(['_meta', 'task', 'more', 'cursor', 'arguments', 'id'])]: randomJson(random, 1) };
  // The last member of a request is its `params`, where nearly all there is to check lies.
  const place = random.chance(50) ? members.length - 1 : random.below(members.length);
  if (random.chance(15)) return objectOf(members.filter((_, index) => index !== place));
  return objectOf(members.map(([key, member], index) => [key, index === place ? changed(random, member) : member]));
}

// Texts.

const EDITS = [...'{}[]",:\\/ \t\n0123456789.-+eEutrfnabl', '\u00e9', '\u0000', '\u00a0', '\u{1F600}', '\uFEFF'];

/** A JSON text with up to three characters of it taken away, added or replaced. */
export function brokenText(random: Random): string {
  const characters = Array.from(JSON.stringify(randomJson(random, 3), null, random.pick([0, 0, 1])));
  for (let edits = random.below(4); edits > 0; edits -= 1) {
    characters.splice(random.below(characters.length + 1), random.below(2), ...(random.chance(70) ? [random.pick(EDITS)] : []));
  }
  const text = characters.join('');
  return /[eE]\+?\d{3}|\\u[dD]/.test(text) ? '[' : text;
}

/** The bytes of a text, some of them replaced by any other byte. */
export function brokenBytes(random: Random): number[] {
  const text = JSON.stringify([random.pick(TEXTS), random.pick(TEXTS), { [random.pick(['\u00e9', '\u{1F600}'])]: random.pick(TEXTS) }]);
  return [...Buffer.from(text)].map((byte) => (byte >= 0x80 && random.chance(40) ? 0x80 + random.below(0x80) : byte));
}

/** A header put together from parts of a good one. Most begin as a good one does. */
export function headerFrom(random: Random, start: string, parts: readonly string[]): string {
  const rest = Array.from({ length: 1 + random.below(5) }, () => random.pick(parts)).join('');
  return ((random.chance(75) ? start : '') + rest).replace(/^[\t ]+|[\t ]+$/g, '');
}
