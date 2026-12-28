import * as objects from '../../../../../src/shared/config/object-utils';
import { DEFAULT_CONFIG } from '../../../../../src/shared/types';
import { pairs } from './helpers';

const nested = {
  a: { b: { c: 1, d: null }, empty: {}, list: [10, { x: 'y' }], text: 'abc' },
  z: 0,
  '': { '': 'blank' },
  m: { only: { child: true } },
};
const paths = ['a', 'a.b', 'a.b.c', 'a.b.d', 'a.b.d.e', 'a.b.missing', 'a.missing.c', 'a.missing.c.d', 'a.empty', 'a.empty.x', 'a.list', 'a.list.0', 'a.list.1.x', 'a.list.2', 'a.list.00', 'a.text.0', 'z', 'z.a', '', '.', 'm.only.child', 'm.only', 'missing', 'a.empty.x.y'];

const merges: [object, object][] = [
  [{}, {}],
  [{ a: 1, b: 2, c: 3 }, { b: 5, d: 6 }],
  [{ a: { x: 1, y: 2 } }, { a: { x: 3 } }],
  [{ a: { x: 1, deep: { y: 2, z: 3 } } }, { a: { deep: { y: 4 } } }],
  [{ a: null }, { a: { b: { c: 1 } } }],
  [{ a: [1, { q: 1 }] }, { a: { b: 1 } }],
  [{ a: [1, 2] }, { a: [3] }],
  [{ a: { b: 1 } }, { a: [3] }],
  [{ a: { b: 1 } }, { a: null }],
  [{ a: { b: 1 } }, { a: 'text' }],
  [{ a: 'text' }, { a: { b: 1 } }],
  [{ a: {} }, { a: { b: { c: 1 } } }],
  [{ a: { b: { c: 1 } } }, { a: {} }],
  [{ a: { b: 1 } }, { a: {} }],
  [{ labels: { bug: 'red', 10: 'x' } }, { labels: { 2: 'blue', feature: { deep: 1 } } }],
  [{ workspaceByProject: { p1: { layout: { a: 1 } } } }, { workspaceByProject: { p2: { layout: { b: 1 } } } }],
  [{ boardPrompts: { one: { a: 1 }, two: { b: 1 } }, x: { boardPrompts: { one: { a: 1 } } } }, { boardPrompts: { one: { c: 1 } }, x: { boardPrompts: { two: { b: 1 } } } }],
  [{ 'a.b': 1, é: { '🚀': 1 } }, { é: { '🚀': { x: 2 } } }],
  [{ a: { list: [1], keep: 1 } }, { a: { keep: 2 } }],
  [{}, JSON.parse('{"__proto__":{"a":1},"b":{"__proto__":{"c":1}}}')],
  [{ b: { d: 1 } }, JSON.parse('{"b":{"__proto__":{"c":1},"e":{"f":1}}}')],
  [DEFAULT_CONFIG, { theme: 'moon', terminal: { fontSize: 11 }, agent: { cliPaths: { claude: '/bin/claude' }, accounts: { orderMode: 'manual' } }, unknownKey: { kept: [1] } }],
];

const values = [null, true, false, 0, 1, 1.5, '', 'a', [], [1], [1, 2], [2, 1], [[1]], {}, { a: 1 }, { a: 1, b: 2 }, { b: 2, a: 1 }, { a: null }, { b: null }, { 0: 1 }, { a: { b: [1, { c: null }] } }, { a: { b: [1, { c: 0 }] } }, { 0: 1, 1: 2 }];

export default {
  // The tag keeps `undefined` apart from `null`.
  'nested-values': {
    call: (object: object, path: string) => [objects.hasNestedKey(object, path), objects.getNestedValue(object, path) !== undefined, objects.getNestedValue(object, path) ?? null],
    inputs: paths.map((path) => [nested, path]),
  },
  'remove-nested-key': {
    call: (object: object, path: string) => {
      const copy = structuredClone(object);
      objects.removeNestedKey(copy, path);
      // A hole in a list is `null` in JSON.
      return JSON.parse(JSON.stringify(copy));
    },
    inputs: [
      ...paths.map((path): [object, string] => [nested, path]),
      ...['a.list.0', 'a.list.1', 'a.list.x', 'a.list.0.b', 'a.list.0.b.c'].flatMap((path) => [[], [1], [1, 2], [{ b: 1 }], [{ b: 1 }, 2]].map((list): [object, string] => [{ a: { list } }, path])),
      [{ a: { b: { c: { d: 1 } } } }, 'a.b.c.d'],
      [{ a: { b: { c: { d: 1 } }, keep: 1 } }, 'a.b.c.d'],
      [{ a: { b: { c: {} } } }, 'a.b.c.d'],
      [{ a: { b: {} } }, 'a.b.c.d'],
      [{ one: 1, two: 2, three: 3, four: 4 }, 'two'],
      [{ a: { one: 1, two: 2, three: 3 } }, 'a.one'],
    ],
  },
  'deep-merge': { call: (target: object, source: object) => objects.deepMerge(target, source), inputs: merges },
  'deep-merge-options': {
    call: (target: object, source: object) => [
      objects.deepMerge(target, source, { replaceFlatMaps: false }),
      objects.deepMerge(target, source, { dictionaryPaths: ['a.deep', 'x.boardPrompts'] }),
    ],
    inputs: merges,
  },
  'deep-merge-config': { call: (target: object, source: object) => JSON.stringify(objects.deepMergeConfig(target, source), null, 2), inputs: merges },
  'deep-equal': { call: objects.deepEqual, inputs: pairs<unknown, unknown>(values, values) },
};
