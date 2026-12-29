// Records zod's JSON schemas and argument checks, the app's own tools among them, and what the server
// answers to a request. A schema travels as a plain tree, which both sides build with their own library.
import './no-builtin-modules';
import { z } from 'zod/v4';
import { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js';
import { WebStandardStreamableHTTPServerTransport } from '@modelcontextprotocol/sdk/server/webStandardStreamableHttp.js';
import { getParseErrorMessage, safeParse } from '@modelcontextprotocol/sdk/server/zod-compat.js';
import { toJsonSchemaCompat } from '@modelcontextprotocol/sdk/server/zod-json-schema-compat.js';
import {
  buildAllowedHosts,
  buildAnswerMcpServer,
  buildConfiguredMcpServer,
  buildWorkflowAgentMcpServer,
  handleHttpRequest,
  parseMcpRequestPath,
} from '../../../../src/main/agent/mcp-http-server';
import { RequestResolver } from '../../../../src/main/agent/mcp-http/project-resolver';
import { Random, brokenBytes, brokenText, changed, headerFrom, nearValue, randomObject, randomTree } from './random';

export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
export type Check = { check: string; value?: number | string; flags?: string; message?: string };
export type Tree = { description?: string; message?: string } & (
  | { kind: 'string' | 'number'; checks?: Check[] }
  | { kind: 'boolean' | 'unknown' }
  | { kind: 'enum' | 'literal'; values: Json[] }
  | { kind: 'array'; element: Tree; checks?: Check[] }
  | { kind: 'object'; shape: Record<string, Tree>; rest?: 'strict' | Tree }
  | { kind: 'record'; key: Tree; element: Tree }
  | { kind: 'union'; options: Tree[] }
  | { kind: 'optional' | 'nullable'; inner: Tree }
  | { kind: 'default' | 'catch'; inner: Tree; value: Json }
);

// Tree to zod.

function withChecks(start: z.ZodType, checks: Check[] = []): z.ZodType {
  return checks.reduce((schema, { check, value, flags, message }) => {
    const methods = schema as unknown as Record<string, (...values: unknown[]) => z.ZodType>;
    const values = value === undefined ? [] : [check === 'regex' ? new RegExp(String(value), flags) : value];
    return methods[check](...values, ...(message === undefined ? [] : [message]));
  }, start);
}

function build(tree: Tree): z.ZodType {
  const schema = buildPlain(tree);
  return tree.description === undefined ? schema : schema.describe(tree.description);
}

function buildPlain(tree: Tree): z.ZodType {
  switch (tree.kind) {
    case 'string': return withChecks(z.string(tree.message), tree.checks);
    case 'number': return withChecks(z.number(tree.message), tree.checks);
    case 'boolean': return z.boolean(tree.message);
    case 'unknown': return z.unknown();
    case 'enum': return z.enum(tree.values as string[], tree.message);
    case 'literal': return z.literal(tree.values as string[], tree.message);
    case 'array': return withChecks(z.array(build(tree.element), tree.message), tree.checks);
    case 'record': return z.record(build(tree.key) as z.ZodString, build(tree.element), tree.message);
    case 'union': return z.union(tree.options.map(build), tree.message);
    case 'optional': return build(tree.inner).optional();
    case 'nullable': return build(tree.inner).nullable();
    case 'default': return build(tree.inner).default(tree.value);
    case 'catch': return build(tree.inner).catch(tree.value);
    case 'object': {
      const object = z.object(Object.fromEntries(Object.entries(tree.shape).map(([key, member]) => [key, build(member)])), tree.message);
      if (tree.rest === undefined) return object;
      return tree.rest === 'strict' ? object.strict() : object.catchall(build(tree.rest));
    }
  }
}

// Zod to tree, for the app's own tools. Anything it does not know stops the recording.

interface Definition {
  type: string; checks?: { _zod: { def: CheckDefinition } }[]; error?: () => string; entries?: Record<string, string>; values?: Json[];
  element?: z.ZodType; shape?: Record<string, z.ZodType>; catchall?: z.ZodType; keyType?: z.ZodType; valueType?: z.ZodType;
  options?: z.ZodType[]; innerType?: z.ZodType; defaultValue?: Json;
}
interface CheckDefinition {
  check: string; value?: number; inclusive?: boolean; minimum?: number; maximum?: number; length?: number; format?: string;
  pattern?: RegExp; prefix?: string; suffix?: string; tx?: (text: string) => string; error?: (issue: unknown) => string;
}

function checkTree(definition: CheckDefinition): Check {
  const message = definition.error?.({});
  const named = (check: string, value?: number | string, flags?: string): Check => ({ check, ...(value === undefined ? {} : { value }), ...(flags ? { flags } : {}), ...(message === undefined ? {} : { message }) });
  switch (definition.check) {
    case 'min_length': return named('min', definition.minimum);
    case 'max_length': return named('max', definition.maximum);
    case 'length_equals': return named('length', definition.length);
    case 'greater_than': return definition.value === 0 && !definition.inclusive ? named('positive') : named(definition.inclusive ? 'min' : 'gt', definition.value);
    case 'less_than': return named(definition.inclusive ? 'max' : 'lt', definition.value);
    case 'number_format': if (definition.format === 'safeint') return named('int'); break;
    case 'overwrite': if (definition.tx?.(' a ') === 'a') return named('trim'); break;
    case 'string_format':
      if (definition.format === 'url') return named('url');
      if (definition.format === 'regex' && definition.pattern) return named('regex', definition.pattern.source, definition.pattern.flags);
      if (definition.format === 'starts_with') return named('startsWith', definition.prefix);
      if (definition.format === 'ends_with') return named('endsWith', definition.suffix);
  }
  throw new Error(`no tree for the check ${definition.check} ${definition.format ?? ''}`);
}

function treeOf(schema: z.ZodType): Tree {
  const description = z.globalRegistry.get(schema)?.description;
  const message = (schema._zod.def as unknown as Definition).error?.();
  return { ...plainTreeOf(schema), ...(message === undefined ? {} : { message }), ...(description === undefined ? {} : { description }) } as Tree;
}

function plainTreeOf(schema: z.ZodType): Tree {
  const definition = schema._zod.def as unknown as Definition;
  const checks = definition.checks?.length ? { checks: definition.checks.map((check) => checkTree(check._zod.def)) } : {};
  const inner = () => treeOf(definition.innerType as z.ZodType);
  switch (definition.type) {
    case 'string': return { kind: 'string', ...checks };
    case 'number': return { kind: 'number', ...checks };
    case 'boolean': return { kind: 'boolean' };
    case 'unknown': return { kind: 'unknown' };
    case 'enum': return { kind: 'enum', values: Object.values(definition.entries ?? {}) };
    case 'literal': return { kind: 'literal', values: definition.values ?? [] };
    case 'array': return { kind: 'array', element: treeOf(definition.element as z.ZodType), ...checks };
    case 'record': return { kind: 'record', key: treeOf(definition.keyType as z.ZodType), element: treeOf(definition.valueType as z.ZodType) };
    case 'union': return { kind: 'union', options: (definition.options ?? []).map(treeOf) };
    case 'optional': return { kind: 'optional', inner: inner() };
    case 'nullable': return { kind: 'nullable', inner: inner() };
    case 'default': return { kind: 'default', inner: inner(), value: definition.defaultValue as Json };
    case 'object': {
      if (definition.checks?.length) throw new Error('no tree for a check on an object');
      const shape = Object.fromEntries(Object.entries(definition.shape ?? {}).map(([key, member]) => [key, treeOf(member)]));
      if (!definition.catchall) return { kind: 'object', shape };
      const catchall = definition.catchall._zod.def.type as string;
      return { kind: 'object', shape, rest: catchall === 'never' ? 'strict' : treeOf(definition.catchall) };
    }
  }
  throw new Error(`no tree for ${definition.type}`);
}

// What is recorded about a schema.

function jsonSchema(schema: z.ZodType): unknown {
  return toJsonSchemaCompat(schema as z.ZodObject, { strictUnions: true, pipeStrategy: 'input' });
}

/** The cleaned value, or the words the agent reads. `issues` is the text of the whole zod error. */
function answer(schema: z.ZodType, value: Json, withIssues: boolean): unknown {
  const result = safeParse(schema, value);
  if (result.success) return { value: result.data };
  const error = (result as unknown as { error: Error }).error;
  return { text: getParseErrorMessage(error), ...(withIssues ? { issues: error.message } : {}) };
}

const text = (...checks: Check[]): Tree => (checks.length ? { kind: 'string', checks } : { kind: 'string' });
const number = (...checks: Check[]): Tree => (checks.length ? { kind: 'number', checks } : { kind: 'number' });
const list = (element: Tree, ...checks: Check[]): Tree => (checks.length ? { kind: 'array', element, checks } : { kind: 'array', element });
const object = (shape: Record<string, Tree>, rest?: 'strict' | Tree): Tree => ({ kind: 'object', shape, ...(rest ? { rest } : {}) });
const optional = (inner: Tree): Tree => ({ kind: 'optional', inner });
const nullable = (inner: Tree): Tree => ({ kind: 'nullable', inner });
const fallback = (inner: Tree, value: Json): Tree => ({ kind: 'default', inner, value });
const rescue = (inner: Tree, value: Json): Tree => ({ kind: 'catch', inner, value });
const union = (...options: Tree[]): Tree => ({ kind: 'union', options });
const record = (key: Tree, element: Tree): Tree => ({ kind: 'record', key, element });
const choice = (...values: string[]): Tree => ({ kind: 'enum', values });
const literal = (...values: Json[]): Tree => ({ kind: 'literal', values });
const unknown: Tree = { kind: 'unknown' };
const boolean: Tree = { kind: 'boolean' };
const worded = (tree: Tree, message: string): Tree => ({ ...tree, message });
const describe = (tree: Tree, description: string): Tree => ({ ...tree, description });
const min = (value: number, message?: string): Check => ({ check: 'min', value, ...(message ? { message } : {}) });
const max = (value: number, message?: string): Check => ({ check: 'max', value, ...(message ? { message } : {}) });
const is = (check: string, value?: number | string): Check => ({ check, ...(value === undefined ? {} : { value }) });

const WRONG: Json[] = [null, true, 1.5, 'x', [], {}];
const HEX: Check = { check: 'regex', value: '^#[0-9a-f]{6}$', flags: 'i' };
/** Each member is tried alone in `{ a }`, plus the object with no member. */
const MEMBERS: [Tree, Json[]][] = [
  [text(), ['', ...WRONG]],
  [text(min(2), max(4)), ['a', 'ab', 'abcde', '\u{1F600}', '\u{1F600}\u{1F600}', '\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}', 5]],
  [text(max(2), HEX), ['#aabbcc', 'zzz', '#A']],
  [text(min(2, 'Say more')), ['a', 3]],
  [text(is('length', 3)), ['ab', 'abc', 'abcd']],
  [text(is('trim'), min(1)), ['  ', ' \uFEFF\u00A0a\t\n', '\u0085']],
  [text(min(3), is('trim')), [' a ', 'a']],
  [text(is('url')), ['https://example.com/a?b=1', '  http://a.test \n', 'http://a.t\nest/', 'example.com', 'mailto:a@b.test', 'http://', 'http:a', '', 'C:\\a', 'file:///a', 'http://[::1', 'http://a b/', 'http://\u00e9.test/', 'x:y', 4]],
  [text(is('url'), max(12)), ['https://example.com', 'nope but long enough']],
  [text(HEX), ['#AABBCC', '#aabbcg', 'x']],
  [text({ check: 'regex', value: '^a/b\\d+$' }), ['a/b1', 'a/b1\n', 'a']],
  [text({ ...HEX, message: 'Use a colour such as #aabbcc' }), ['x', 1]],
  [text(is('startsWith', 'a.b'), is('endsWith', '"z"')), ['a.b"z"', 'q', 'a.b']],
  [number(), [0, -0.5, 1e21, ...WRONG]],
  [number(min(1), max(3)), [0, 1, 3, 3.5, 1e21]],
  [number(is('gt', 1), is('lt', 3)), [1, 2, 3]],
  [number(is('positive')), [0, -1, 0.1]],
  [number(is('int')), [1, 1.5, -2, 1e3, 9007199254740991, 9007199254740992, -9007199254740992, 1e300, 'x']],
  [number(is('int'), is('positive'), max(600)), [0, 1, 1.5, -1.5, 601, 9007199254740992]],
  [number(is('int'), min(0), max(5)), [-1, 9]],
  [number(min(0.1), is('gt', 0)), [0]],
  [number(min(3), is('gt', 3), max(9), is('lt', 9)), [3, 9]],
  [number(is('multipleOf', 0.1)), [0.3, 0.35]],
  [boolean, [false, ...WRONG]],
  [unknown, [null, { b: [1] }]],
  [choice('a', 'b'), ['a', 'c', null, 1]],
  [choice('only'), ['only', 'c']],
  [literal('x'), ['x', 'y']],
  [literal('say "hi"\n'), ['y']],
  [literal(4), [4, 5, '4']],
  [literal(true), [true, false]],
  [literal(null), [null, 0]],
  [literal('x', 2, null, false), ['x', 2, null, false, 'y']],
  [list(text()), [[], ['a'], ['a', 1, null], ...WRONG]],
  [list(text(), min(1), max(2)), [[], ['a', 'b', 'c'], [1, 2, 3], [1]]],
  [list(text(min(2)), min(2)), [['a'], [1], []]],
  [list(number(), is('length', 2)), [[1], [1, 2], [1, 2, 3]]],
  [list(list(number())), [[[1], [2, 'x']], [1]]],
  [list(object({ b: text(), c: optional(number()) })), [[{ b: 'x', d: 1 }], [{ b: 1 }, {}, null, { b: 'x', c: 'y' }]]],
  [list(unknown), [[1, null, {}], {}]],
  [object({ b: text(), c: optional(text()) }), [{ c: 'y', b: 'x', z: 1 }, {}, { b: null, c: null }, ...WRONG]],
  [object({ b: text() }, 'strict'), [{ b: 'x' }, { b: 'x', c: 1 }, { c: 1, d: 2, b: 4 }]],
  [object({ b: text() }, unknown), [{ d: 1, b: 'x', c: [2] }, { d: 1 }]],
  [object({ b: text() }, number()), [{ d: 1, b: 'x' }, { d: 'x', e: 'y', b: 2 }]],
  [object({ b: object({ c: object({ d: choice('p', 'q') }) }) }), [{ b: { c: { d: 'z' } } }, { b: { c: {} } }, { b: {} }]],
  [object({}), [{ x: 1 }, []]],
  [record(text(), unknown), [{ z: 1, a: null }, { b: 1, 10: 2, 9: 3 }, ...WRONG]],
  [record(text(), number()), [{ a: 1, 'b.c': 'x', d: null }, {}]],
  [record(text(max(2)), text()), [{ abc: 'x', ab: 1 }]],
  [record(choice('p', 'q'), number()), [{ p: 1, q: 2 }, { p: 1 }, { p: 1, q: 2, r: 3 }, { p: 'x', q: 2 }]],
  [union(text(), number()), ['a', 1, ...WRONG]],
  [union(text(max(2)), object({ b: text() })), ['abc', 4, { b: 1 }, { b: 'x', c: 1 }]],
  [union(object({ b: text() }), object({ b: text(), c: number() })), [{ b: 'x', c: 1 }, {}]],
  [union(text(max(2)), text(HEX)), ['abc']],
  [union(text()), [1]],
  [union(literal('x'), list(union(boolean, literal('y')))), ['x', ['y', true], ['z'], 4]],
  [union(number(min(5)), list(text(max(1)), max(1))), [1, ['aa'], ['a', 'b'], ['aa', 'bb']]],
  [nullable(text()), [null, 'x', 1]],
  [nullable(unknown), [null, 1]],
  [nullable(choice('a', 'b')), [null, 'c']],
  [nullable(union(text(), number())), [null, 'c', true]],
  [optional(text(min(2))), ['a', null]],
  [optional(nullable(number(is('int')))), [null, 1.5, 'x']],
  [nullable(optional(text())), [null, 1]],
  [optional(unknown), [null]],
  [optional(union(text(max(3)), record(text(), unknown))), ['abcd', { a: 1 }, [], 5]],
  [fallback(text(max(3)), 'much longer'), ['ab', 'abcd', null]],
  [fallback(list(text()), ['q']), [[], [1]]],
  [fallback(object({ b: optional(text()) }), {}), [{ b: 'x' }, 4]],
  [optional(fallback(number(), 5)), [6, 'x', null]],
  [fallback(optional(number()), 5), [6, null]],
  [nullable(fallback(number(), 5)), [null, 'x']],
  [rescue(text(max(3)), 'saved'), ['ab', 'abcd', 4, null]],
  [rescue(optional(number()), 1), [2, 'x']],
  [rescue(fallback(number(), 5), 1), [2, 'x']],
  [rescue(list(number(min(2))), [0]), [[1], [3]]],
  [optional(rescue(number(), 1)), [2, 'x']],
  [worded(choice('a', 'b'), 'Say a or b'), ['c', 1]],
  [worded(text(max(2), min(1, 'Not empty')), 'Give a short text'), ['abc', '', 1]],
  [worded(number(is('int')), 'Give a number'), [1.5, 'x', 1e300]],
  [worded(list(worded(text(), 'Each is a text'), max(1)), 'Give a list'), [1, [1], ['a', 'b']]],
  [worded(object({ b: text() }, 'strict'), 'Give an object'), [1, { b: 1, c: 2 }]],
  [worded(record(text(max(1)), text()), 'Give a record'), [1, { ab: 'x', c: 1 }]],
  [worded(union(text(), number()), 'Give a text or a number'), [true]],
  [worded(literal(1, 2), 'One or two'), [3]],
  [worded(boolean, 'Yes or no'), [3]],
  [describe(text(), 'Plain'), ['x']],
  [describe(text(max(5), HEX), 'With checks'), ['abcdef']],
  [optional(describe(text(), 'Inside')), [1]],
  [describe(optional(text()), 'Outside'), [1]],
  [describe(optional(describe(text(), 'Inside')), 'Outside'), [1]],
  [describe(optional(nullable(text())), 'Outside'), [1]],
  [describe(nullable(text(max(3))), 'Outside'), ['abcd']],
  [describe(fallback(choice('a', 'b'), 'a'), 'Outside'), ['c']],
  [fallback(describe(choice('a', 'b'), 'Inside'), 'a'), ['c']],
  [describe(optional(union(text(), number())), 'Outside'), [true]],
  [describe(union(text(), describe(number(), 'Inside')), 'Outside'), [true]],
  [describe(union(text(), text()), 'Outside'), [true]],
  [describe(list(describe(text(), 'Inside')), 'Outside'), [[1]]],
  [describe(rescue(text(), 'x'), 'Outside'), [1]],
  [union(optional(text()), number()), ['x', 1, null]],
  [union(fallback(text(), 'x'), number()), ['y', 1, null]],
  [record(choice('p', 'q'), optional(number())), [{ p: 1, q: 2 }, { p: 'x', r: 1 }]],
  [record(choice('p', 'q'), fallback(number(), 5)), [{ p: 1 }, {}]],
  [record(choice('p', 'q'), rescue(number(), 5)), [{ p: 'x' }, {}]],
  [record(choice('p', 'q'), rescue(optional(number()), 5)), [{ p: 'x', q: 1 }]],
  [text(max(2), max(5), min(1), min(2)), ['abc', 'a']],
  [text(is('startsWith', 'a+(b)')), ['a+(b)c', 'aab']],
  [text({ check: 'regex', value: '^[/]a\\/b/$' }), ['/a/b/', 'x']],
  [number(is('multipleOf', 2), is('multipleOf', 3)), [6, 4, 9]],
  [number(max(4611686018427387904)), [9e18, 1e19]],
  [describe(object({ b: describe(text(), 'Inside') }), 'Outside'), [{}]],
  [describe(record(text(), describe(unknown, 'Inside')), 'Outside'), [1]],
  [describe(unknown, 'Outside'), [1]],
  [describe(optional(unknown), 'Outside'), [1]],
];

const several = object({ first: text(), second: optional(number(is('int'))), third: fallback(choice('a', 'b'), 'a'), fourth: list(object({ name: text(min(1)) })), fifth: unknown }, undefined);
const SCHEMAS: [Tree, Json[]][] = [
  ...MEMBERS.map(([member, values]): [Tree, Json[]] => [object({ a: member }), [{}, ...values.map((value) => ({ a: value }))]]),
  [several, [{}, { fifth: 1, fourth: [], third: 'b', second: 2, first: 'x', sixth: 6 }, { second: 1.5, third: 'c', fourth: [{ name: '' }, {}], fifth: null }, null, [], 'x', 4]],
  [object({}), [{}, { a: 1 }, null]],
  [object({ a: text() }, 'strict'), [{ b: 1 }, { a: 'x', b: 1, c: 2 }]],
  [describe(object({ a: text() }, unknown), 'The root'), [{ b: 1, a: 'x' }]],
  [object({ '1': text(), b: text(), __proto__x: optional(text()) }), [{}, { b: 'x', 1: 'y' }]],
  ...[object({ b: text() }), object({ b: text() }, 'strict'), object({ b: text() }, unknown), record(text(), text())]
    .map((tree): [Tree, Json[]] => [tree, [JSON.parse('{"b":"x","__proto__":"y"}'), JSON.parse('{"b":"x","__proto__":1}')]]),
  // A list at the root, whose issues begin with a number.
  [list(text()), [['a'], [1, 'a', {}], 4]],
  [list(list(text())), [[['a'], [1]]]],
  // One step more than once, and one below zero.
  [object({ a: number(is('multipleOf', 2), is('multipleOf', 2), is('multipleOf', -2)) }), [{ a: 4 }, { a: 3 }]],
  [object({ a: number(is('multipleOf', 2), is('multipleOf', 2), is('multipleOf', 0.5)) }), [{ a: 4 }, { a: 0.7 }]],
  // Nothing to choose from.
  [object({ a: choice() }), [{ a: 'x' }, {}]],
  [object({ a: literal() }), [{ a: 'x' }, {}]],
  // A list or an object as the only value. No answers, because zod compares them by identity.
  [object({ a: literal([1]), b: literal({ c: 1 }), c: literal([1], 'x') }), []],
  // Letters outside of ASCII, in names, values and words.
  [object({ '\u6f22\u5b57': text(min(2), max(3)), '\u00e9t\u00e9': choice('\u00e4', '\u{1F600}') }, 'strict'), [{ '\u6f22\u5b57': '\u6f22', '\u00e9t\u00e9': 'a', '\u{1F600}"': 1 }, { '\u6f22\u5b57': '\u00e9\u6f22\u{1F600}', '\u00e9t\u00e9': '\u{1F600}' }]],
  // Very long and very deep.
  [object({ a: list(text(max(1))) }), [{ a: Array.from({ length: 30 }, () => 'ab') }]],
  [object({ a: text(max(9)) }), [{ a: '\u00e9'.repeat(5000) }]],
  [Array.from({ length: 40 }).reduce((inner: Tree, _, index) => (index % 2 ? list(inner) : object({ b: inner })), number()), [Array.from({ length: 40 }).reduce((inner: Json, _, index) => (index % 2 ? [inner] : { b: inner }), 'x')]],
  // From test/server/mcp.test.ts of the SDK: "should validate tool args", "should accept omitted arguments for
  // tools with optional args" and "should reject omitted arguments for tools with a required arg".
  [object({ name: text(), value: number() }), [{ name: 'test', value: 'not a number' }]],
  [object({ limit: optional(number()), offset: optional(number()) }), [{}]],
  [object({ limit: number() }), [{}]],
];

/** Each with values that nearly fit. A tool's arguments are an object, so most are. */
const schemaRandom = new Random(20261229);
const RANDOM_SCHEMAS = Array.from({ length: 110 }, (): [Tree, Json[]] => {
  const tree = schemaRandom.chance(75) ? randomObject(schemaRandom, 2) : randomTree(schemaRandom, 2);
  return [tree, Array.from({ length: 5 }, () => nearValue(schemaRandom, tree))];
});

// The app's own tools.

interface Registered { inputSchema?: z.ZodType; annotations?: unknown; _meta?: unknown; description?: string }
const resolver = new RequestResolver({
  ipcContext: { projectRepo: { list: () => [] } }, defaultContext: {}, defaultProjectId: 'project', defaultProjectName: 'Project',
} as unknown as ConstructorParameters<typeof RequestResolver>[0]);
const counter = { tryReserve: () => true, limit: () => 1 };
const browserOn = () => ({ enabled: true, allowInteraction: true, allowNavigation: true, allowEval: true, restrictNavigationToLocalhost: false });
const loose = <T>(value: unknown) => value as T;
type Builder = Parameters<typeof buildConfiguredMcpServer>;
const servers = {
  full: () => buildConfiguredMcpServer(resolver, counter, browserOn, loose<Builder[3]>({ designRole: 'unset', engine: {} }), { projectId: 'project' } as Builder[4], undefined, loose<Builder[6]>({}), loose<Builder[7]>({})),
  answer: () => buildAnswerMcpServer(resolver),
  workflow: () => buildWorkflowAgentMcpServer(resolver, counter, 'workflow-1'),
};
const registered = (server: McpServer): Record<string, Registered> => loose<{ _registeredTools: Record<string, Registered> }>(server)._registeredTools;

/** A value of the tree's own shape, with every end replaced by `leaf` when one is given. */
function sample(tree: Tree, leaf?: { value: Json }): Json {
  switch (tree.kind) {
    case 'array': return [sample(tree.element, leaf)];
    case 'object': return Object.fromEntries(Object.entries(tree.shape).map(([key, member]) => [key, sample(member, leaf)]));
    case 'record': return { key: sample(tree.element, leaf) };
    case 'union': return sample(tree.options[tree.options.length - 1], leaf);
    case 'optional': case 'nullable': case 'default': case 'catch': return sample(tree.inner, leaf);
    default: break;
  }
  if (leaf) return leaf.value;
  if (tree.kind === 'enum' || tree.kind === 'literal') return tree.values[0];
  if (tree.kind === 'number') return tree.checks?.find(({ check }) => check === 'min')?.value ?? 1;
  return tree.kind === 'boolean' ? true : tree.kind === 'string' && tree.checks?.some(({ check }) => check === 'url') ? 'https://example.test/a' : '#aabbcc';
}

const shapes = new Map<string, Tree>();
for (const server of [servers.full(), servers.answer(), servers.workflow()]) {
  for (const { inputSchema } of Object.values(registered(server))) {
    if (!inputSchema) continue;
    const tree = treeOf(inputSchema);
    shapes.set(JSON.stringify(tree), tree);
  }
}
const TOOL_CASES = [...shapes.values()].map((tree): [Tree, Json[]] => {
  const keys = tree.kind === 'object' ? Object.keys(tree.shape) : [];
  const each = [null, 4.5, '', true, [], {}, ['x', null, {}]].map((value: Json) => Object.fromEntries(keys.map((key) => [key, value])));
  const deep = [null, -1, 1.5, '', ' x '].map((value) => sample(tree, { value }));
  return [tree, [...new Map([{}, sample(tree), ...each, ...deep].map((value) => [JSON.stringify(value), value])).values()]];
});

// The server's answers.

interface Exchange { method?: string; path?: string; headers?: Record<string, string>; body?: string }
const TOKEN = 'the-token';
const JSON_HEADERS = { host: '127.0.0.1:4000', 'content-type': 'application/json', accept: 'application/json, text/event-stream' };

/** The checks of the app's own, which come before the library sees the request. */
async function refusal({ method = 'POST', path = '/mcp/project', headers = {}, body = '' }: Exchange): Promise<unknown> {
  const written: { status?: number; headers?: Record<string, string>; body?: string } = {};
  const response = {
    headersSent: false,
    on: () => response, once: () => response,
    writeHead: (status: number, sent?: Record<string, string>) => { written.status = status; written.headers = sent ?? {}; return response; },
    setHeader: (name: string, value: string) => { written.headers = { ...written.headers, [name]: value }; },
    end: (sent?: string) => { written.body = sent ?? ''; },
    set statusCode(status: number) { written.status = status; },
  };
  // The body comes once the app listens for its end, as it does from a socket.
  const listeners: Record<string, (part?: Buffer) => void> = {};
  const request = {
    method, url: path, headers, socket: { localPort: 4000 },
    on: (event: string, listener: (part?: Buffer) => void) => {
      listeners[event] = listener;
      if (event === 'end') queueMicrotask(() => { listeners.data(Buffer.from(body)); listeners.end(); });
      return request;
    },
  };
  type Handler = Parameters<typeof handleHttpRequest>;
  await handleHttpRequest(
    loose<Handler[0]>(request), loose<Handler[1]>(response), Buffer.from(TOKEN), (project: string) => (project === 'project' ? resolver : null), counter, browserOn,
    { bindAddress: '127.0.0.1', callbackHost: '127.0.0.1' }, () => null, (project: string) => ({ projectId: project }) as Builder[4], () => null, () => null,
  );
  return written;
}

const failure = (message: string) => { throw new Error(message); };
/** Mirrored by examples/test_tools/tools.rs. */
function testServer(): McpServer {
  const server = new McpServer({ name: 'kangentic', version: '1.0.0' }, { instructions: 'Test tools.' });
  const input = { text: z.string().describe('Any text.'), count: z.number().int().min(0).max(5).optional(), kind: z.enum(['a', 'b']).default('a') };
  type Result = { content: { type: 'text'; text: string }[] };
  const results: Record<string, unknown> = {
    text: { content: [{ type: 'text', text: 'hello' }] },
    failed: { content: [{ type: 'text', text: 'no' }], isError: true },
    not_failed: { isError: false, content: [{ text: 'yes', type: 'text' }] },
    image: { content: [{ data: 'aGk=', mimeType: 'image/png', type: 'image' }] },
    link: { content: [{ type: 'resource_link', uri: 'file:///a.png', mimeType: 'image/png', name: 'a.png', title: 'A', description: 'A file.' }] },
    structured: { structuredContent: { b: 1, a: [true, null] }, content: [{ type: 'text', text: '{}' }] },
    meta: { content: [{ type: 'text', text: 'x' }], _meta: { note: 'n' } },
    empty: { content: [] },
    big: { content: [{ type: 'text', text: '\u00e9'.repeat(2000) }] },
  };
  for (const [name, result] of Object.entries(results)) {
    server.registerTool(name, { description: `Answers with ${name}.`, inputSchema: z.object(input), annotations: { readOnlyHint: true, idempotentHint: true } }, async () => result as Result);
  }
  server.registerTool('throws', { description: 'Throws.', inputSchema: z.object({}), annotations: { readOnlyHint: false, idempotentHint: false } }, async () => failure('the tool broke'));
  server.registerTool('bare', { title: 'Bare', _meta: { 'anthropic/alwaysLoad': true } }, async () => ({ content: [{ type: 'text', text: 'bare' }] }));
  server.registerTool('echo', { description: 'Echo.', inputSchema: z.object(input) }, async (values) => ({ content: [{ type: 'text', text: JSON.stringify(values) }] }));
  return server;
}

/** The library's part of a request, with the options the app passes. */
async function exchange({ method = 'POST', headers = {}, body }: Exchange): Promise<unknown> {
  const server = testServer();
  const transport = new WebStandardStreamableHTTPServerTransport({
    sessionIdGenerator: undefined, enableJsonResponse: true, enableDnsRebindingProtection: true,
    allowedHosts: buildAllowedHosts(4000, { bindAddress: '127.0.0.1', callbackHost: '127.0.0.1' }),
  });
  await server.connect(transport);
  const request = new Request('http://127.0.0.1:4000/mcp/project', { method, headers });
  const response = await transport.handleRequest(request, method === 'POST' ? { parsedBody: JSON.parse(body ?? '') } : undefined);
  const isStream = response.headers.get('content-type') === 'text/event-stream';
  if (isStream) await response.body?.cancel();
  return { status: response.status, headers: Object.fromEntries(response.headers), body: isStream ? null : await response.text() };
}

const call = (method: string, params?: Json, id: Json = 7): { [key: string]: Json } => ({ jsonrpc: '2.0', id, method, ...(params === undefined ? {} : { params }) });
const post = (body: Json, headers: Record<string, string> = {}): [Exchange] => [{ headers: { ...JSON_HEADERS, ...headers }, body: JSON.stringify(body) }];
const without = (name: string): [Exchange] => [{ headers: Object.fromEntries(Object.entries(JSON_HEADERS).filter(([key]) => key !== name)), body: JSON.stringify(call('ping')) }];
const hello = { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'trial', version: '1' } };
const tool = (name: Json, values: Json = { text: 'a' }): Json => call('tools/call', { name, arguments: values });
/** An `initialize` with no id, so a notification. */
const opening = (params: Json = hello): Json => ({ jsonrpc: '2.0', method: 'initialize', params });
const bare = (method: string, headers: Record<string, string>): [Exchange] => [{ method, headers: { host: 'localhost', ...headers } }];

const EXCHANGES: [Exchange][] = [
  ...['2024-10-07', '2024-11-05', '2025-03-26', '2025-06-18', '2025-11-25', '2026-07-28', '1999-01-01'].map((protocolVersion) => post(call('initialize', { ...hello, protocolVersion }))),
  post(call('initialize', hello), { 'mcp-protocol-version': '1999-01-01' }),
  post([call('initialize', hello)]),
  post([call('initialize', hello), call('ping')]),
  post(opening()), post(opening(), { 'mcp-protocol-version': '1999-01-01' }), post(opening({}), { 'mcp-protocol-version': '1999-01-01' }), post([opening(), call('ping')]), post([opening({}), call('ping')]),
  post(call('initialize', { ...hello, capabilities: { experimental: { a: {}, b: [] }, sampling: { context: {}, tools: {} }, elicitation: {}, roots: { listChanged: true }, tasks: { list: {}, cancel: {}, requests: { sampling: { createMessage: {} }, elicitation: { create: {} } } }, extensions: { x: {} } } })),
  post(call('initialize', { ...hello, capabilities: { elicitation: { form: { applyDefaults: true, other: 1 }, url: {}, more: 1 } }, clientInfo: { name: 'a', title: 'A', version: '1', websiteUrl: 'x', description: 'd', icons: [{ src: 'a', mimeType: 'b', sizes: ['any'], theme: 'dark' }] }, _meta: { progressToken: 1 } })),
  post(call('initialize', { ...hello, capabilities: { experimental: { a: 1 }, sampling: { context: 1, tools: 'x' }, elicitation: 'x', roots: { listChanged: 1 }, tasks: { list: 1, requests: { sampling: { createMessage: 1 }, elicitation: 4 } }, extensions: 4 } })),
  post(call('initialize', { ...hello, capabilities: { elicitation: { form: { applyDefaults: 1 }, url: 1 } } })),
  post(call('initialize', { ...hello, capabilities: { elicitation: { form: 4 } } })),
  post(call('initialize', { ...hello, capabilities: { elicitation: null, sampling: [], tasks: null } })),
  post(call('initialize', { clientInfo: { icons: [{ src: 1, sizes: [1], theme: 'blue' }, 4] } })),
  post(call('initialize', { ...hello, capabilities: { experimental: Object.fromEntries(Array.from({ length: 12 }, (_, index) => [`k${index}`, 1])) } })),
  post(call('initialize', { ...hello, clientInfo: { name: 'a', version: '1', icons: Array.from({ length: 12 }, () => 1) } })),
  post(call('initialize')), post(call('initialize', {})),
  post(call('tools/list')), post(call('tools/list', {})), post(call('tools/list', { cursor: 'x', other: 1 })), post(call('tools/list', { cursor: 4 })),
  post(call('ping', undefined, 'abc')), post(call('ping')), post(call('ping', { other: 1 })), post(call('ping', undefined, 0)), post(call('ping', undefined, '')), post(call('ping', undefined, -5)), post(call('ping', undefined, 1.5)), post(call('ping', undefined, null)),
  post(call('ping', { _meta: { progressToken: 'x', 'io.modelcontextprotocol/related-task': { taskId: 't' }, other: 1 } })), post(call('ping', { _meta: { progressToken: 1.5 } })), post(call('ping', { _meta: 1 })), post(call('ping', [])),
  post(call('ping', { task: {} })), post(call('ping', { task: { ttl: 'x' } })), post(call('nope/nope', { task: {} })),
  ...['text', 'failed', 'not_failed', 'image', 'link', 'structured', 'meta', 'empty', 'big', 'throws', 'bare', 'echo', 'nope', ...Object.getOwnPropertyNames(Object.prototype), ''].map((name) => post(tool(name))),
  post(tool('text', {})), post(tool('text', { text: 4, count: 9, kind: 'c' })), post(tool('echo', { other: 1, kind: 'b', text: 'x' })), post(tool('bare', { any: 1 })), post(tool('throws', { any: 1 })),
  post(call('tools/call', { name: 'text' })), post(call('tools/call', { name: 'bare' })), post(call('tools/call', { arguments: {} })), post(call('tools/call')), post(tool(4)), post(tool('text', [])), post(tool('text', 'x')), post(tool('text', null)),
  post(call('tools/call', { name: 'text', arguments: { text: 'a' }, task: {} })), post(call('tools/call', { name: 'text', arguments: { text: 'a' }, task: { ttl: 5 } })), post(call('tools/call', { name: 'text', arguments: { text: 'a' }, task: { ttl: 'x' } })), post(call('tools/call', { name: 'text', arguments: { text: 'a' }, task: 4 })),
  ...['nope/nope', 'resources/list', 'prompts/list', 'tasks/get', 'logging/setLevel', 'completion/complete', 'notifications/initialized', ''].map((name) => post(call(name, {}))),
  post({ jsonrpc: '2.0', method: 'notifications/initialized' }), post({ jsonrpc: '2.0', method: 'notifications/cancelled', params: { requestId: 3, reason: 'x' } }), post({ jsonrpc: '2.0', method: 'ping' }), post({ jsonrpc: '2.0', method: 'x', params: { _meta: 4 } }), post({ jsonrpc: '2.0', method: 'x', more: 1 }),
  post({ jsonrpc: '2.0', id: 1, result: {} }), post({ jsonrpc: '2.0', id: 1, result: 4 }), post({ jsonrpc: '2.0', result: {} }), post({ jsonrpc: '2.0', id: 1, error: { code: 1, message: 'x', data: 1, more: 1 } }), post({ jsonrpc: '2.0', error: { code: 1, message: 'x' } }), post({ jsonrpc: '2.0', error: { code: 1.5, message: 'x' } }),
  post({ hello: 1 }), post({ ...call('ping'), jsonrpc: '1.0' }), post({ ...call('ping'), more: 1 }), post({ id: 1, method: 'ping' }), post(null), post(4), post('x'), post([]), post([[]]), post([null]), post([call('ping'), {}]),
  post([call('ping', undefined, 1), call('ping', undefined, 2)]), post([call('ping', undefined, 1)]), post([call('nope', undefined, 'b'), { jsonrpc: '2.0', method: 'x' }, tool('text')]), post([call('ping', undefined, 1), call('ping', undefined, 1)]), post([call('ping', undefined, 1), call('ping', undefined, '1')]), post([tool('text'), call('nope', undefined, 1), call('ping', undefined, 3)]), post([{ jsonrpc: '2.0', method: 'x' }, { jsonrpc: '2.0', id: 1, result: {} }]),
  post(Array.from({ length: 100 }, (_, index) => call('ping', undefined, index))), post(Array.from({ length: 101 }, () => ({}))),
  bare('GET', { accept: 'application/json, text/event-stream' }), bare('GET', { accept: 'text/event-stream' }), bare('GET', { accept: 'application/json' }), bare('GET', { accept: '*/*' }), bare('GET', {}), bare('GET', { accept: 'text/event-stream', 'mcp-protocol-version': '1' }), bare('GET', { accept: 'text/event-stream', host: 'evil.example' }),
  bare('DELETE', {}), bare('DELETE', { 'mcp-protocol-version': '1' }), bare('DELETE', { 'mcp-protocol-version': '2025-06-18' }), bare('DELETE', { host: 'evil.example' }), bare('PUT', {}), bare('PATCH', {}), bare('OPTIONS', {}), bare('HEAD', {}), bare('PUT', { host: 'evil.example' }),
  ...['application/json', 'text/event-stream', '*/*', 'text/event-stream;q=0.5,application/json;q=0.1', 'APPLICATION/JSON, TEXT/EVENT-STREAM', ''].map((accept) => post(call('ping'), { accept })),
  ...['text/plain', 'application/json; charset=utf-8', 'APPLICATION/JSON', 'application/json;', 'application/json; charset', 'application/json; charset="utf-8"', 'application/json; charset="a', 'application/json, text/plain', 'application/json; a=1, text/plain', 'application/json;charset=utf-8;', 'application/jsonx', 'x/y; a=application/json', 'application/json ; a=b', ';', '', 'application/json; charset=utf-8, x', 'application/json;;', 'application/json; a="b,c"', 'application/json; a="b,c'].map((type) => post(call('ping'), { 'content-type': type })),
  ...['127.0.0.1', '127.0.0.1:4000', '127.0.0.1:4001', 'localhost', 'localhost:4000', 'LOCALHOST', '[::1]', '[::1]:4000', 'evil.example'].map((host) => post(call('ping'), { host })),
  without('host'), without('accept'), without('content-type'),
  post(call('ping'), { origin: 'https://evil.example' }),
  ...['2025-06-18', '2024-10-07', '2026-07-28', '1999-01-01', '', 'x"y', '\u00e9'].map((version) => post(call('ping'), { 'mcp-protocol-version': version })),
  // From test/server/streamableHttp.test.ts of the SDK: "should handle JSON-RPC batch notification messages with
  // 202 response", "should return JSON response for batch requests" and "should return 400 error for invalid
  // JSON-RPC messages".
  post([{ jsonrpc: '2.0', method: 'someNotification1', params: {} }, { jsonrpc: '2.0', method: 'someNotification2', params: {} }]),
  post([call('tools/list', {}, 'batch-1'), call('tools/call', { name: 'echo', arguments: { text: 'JSON' } }, 'batch-2')]),
  post([{ method: 'tools/list', id: 1 }, call('ping')]),
  post(tool('echo', { text: '\u6f22\u5b57 \u{1F600} \u0000 "\\', count: 5 })), post(call('ping', undefined, '\u{1F600}')), post(call('ping', undefined, 'x'.repeat(5000))),
  post(call('ping', undefined, 9007199254740991)), post(call('ping', undefined, 9007199254740992)), post(call('ping', undefined, 1e21)),
  post({ jsonrpc: '2.0', method: 'x' }, { 'mcp-protocol-version': '1' }), post({ hello: 1 }, { 'mcp-protocol-version': '1' }), post({ hello: 1 }, { accept: 'x', host: 'evil.example' }), post({ hello: 1 }, { accept: 'x', 'content-type': 'x' }),
];

/** Requests one HTTP request takes back, and requests that share an id. Null when no answer ever comes. */
async function batch(messages: Json[]): Promise<string | null> {
  return (await outcome(messages))?.body ?? null;
}
async function outcome(message: Json): Promise<{ status: number; body: string } | null> {
  const answers: { status: number; body: string }[] = [];
  void exchange({ headers: JSON_HEADERS, body: JSON.stringify(message) }).then((sent) => {
    const { status, body } = loose<{ status: number; body: string }>(sent);
    answers.push({ status, body });
  });
  // Nothing here waits for anything but a promise, so an answer that is coming has come by then.
  for (let turn = 0; turn < 5000; turn += 1) await Promise.resolve();
  return answers[0] ?? null;
}
const takeBack = (requestId: Json, more: { [key: string]: Json } = {}): Json => ({ jsonrpc: '2.0', method: 'notifications/cancelled', params: { requestId, ...more } });
const numbered = (method: string, id: Json): Json => call(method, method === 'tools/call' ? { name: 'bare' } : {}, id);
const BATCHES: [Json[]][] = [
  [numbered('tools/call', 1), takeBack(1)], [takeBack(1), numbered('ping', 1)], [numbered('ping', 1), takeBack(2)], [numbered('ping', 1), takeBack('1')], [numbered('ping', 'a'), takeBack('a')],
  [numbered('ping', 0), takeBack(0)], [numbered('ping', ''), takeBack('')], [numbered('ping', 1), takeBack(1, { reason: 4 })], [numbered('ping', 1), { jsonrpc: '2.0', method: 'notifications/cancelled' }],
  [numbered('ping', 1), { jsonrpc: '2.0', method: 'notifications/progress', params: { requestId: 1, progressToken: 1, progress: 1 } }],
  [numbered('nope', 1), takeBack(1)], [numbered('tools/list', 1), numbered('ping', 2), takeBack(1)], [call('initialize', {}, 1), takeBack(1)],
  [numbered('tools/call', 1), numbered('ping', 1), takeBack(1)], [numbered('ping', 1), numbered('tools/call', 1), takeBack(1)], [numbered('ping', 1), numbered('nope', 1), takeBack(1)],
  [numbered('tools/call', 1), numbered('nope', 1)], [numbered('ping', 1), numbered('nope', 1)], [numbered('tools/call', 1), numbered('ping', 1)], [numbered('ping', 1), numbered('tools/list', 1), numbered('nope', 2)], [numbered('tools/call', 2), numbered('ping', 1), numbered('nope', 1)],
].map((messages) => [messages]);

// Requests as they should be, with up to three places changed. Some go out as a batch. Its ids differ, because
// which of two requests with one id gets the answer depends on how many steps a promise takes. BATCHES has those.
const messageRandom = new Random(7);
const GOOD_MESSAGES: Json[] = [
  call('initialize', hello), call('initialize', { ...hello, capabilities: { experimental: { a: {} }, sampling: { tools: {} }, elicitation: { form: { applyDefaults: true }, url: {} }, roots: { listChanged: true }, tasks: { list: {}, requests: { sampling: { createMessage: {} } } } } }),
  call('initialize', { ...hello, clientInfo: { name: 'a', version: '1', icons: [{ src: 'a', mimeType: 'b', sizes: ['any'], theme: 'dark' }] } }),
  call('ping'), call('ping', { _meta: { progressToken: 1 } }), call('tools/list', {}), call('tools/list', { cursor: 'x' }), call('nope/nope', {}),
  tool('echo', { text: 'a', count: 2, kind: 'b' }), tool('echo', { text: 'a', count: 2, kind: 'b' }), tool('echo', { text: 'a' }), tool('bare', {}), tool('throws', {}), tool('image'), tool('nope'),
  call('tools/call', { _meta: { progressToken: 'x' }, name: 'echo', arguments: { text: 'a' } }), call('tools/call', { name: 'echo', task: { ttl: 5 }, arguments: { text: 'a' } }),
  { jsonrpc: '2.0', method: 'notifications/initialized' }, takeBack(1), takeBack('a', { reason: 'x' }), { jsonrpc: '2.0', id: 1, result: {} }, { jsonrpc: '2.0', id: 1, error: { code: 1, message: 'x' } },
];
const randomMessage = (): Json => {
  let message = messageRandom.pick(GOOD_MESSAGES);
  for (let changes = messageRandom.below(4); changes > 0; changes -= 1) message = changed(messageRandom, message);
  return message;
};
const RANDOM_MESSAGES = Array.from({ length: 240 }, (_, index): [Json] => {
  if (index % 4) return [randomMessage()];
  const ids: Json[] = [1, 2, '1', 'a', 0, ''];
  return [Array.from({ length: 2 + messageRandom.below(4) }, () => {
    const message = messageRandom.pick(GOOD_MESSAGES.slice(3));
    return loose<{ id?: Json }>(message).id === undefined ? message : { ...loose<{ [key: string]: Json }>(message), id: ids.splice(messageRandom.below(ids.length), 1)[0] };
  })];
});

// Headers put together from parts of good ones, and the status each request gets.
const headerRandom = new Random(3);
const TYPE_PARTS = ['application/json', 'application/json', 'Application/JSON', 'text/plain', ';', ';', '; ', ' ', ',', 'charset', '=', 'utf-8', '"', '\\', 'a=b', '\u00e9', '\t'];
const BEARER_PARTS = ['Bearer ', 'Bearer', 'bearer ', ' ', '\t', '\u00a0', TOKEN, TOKEN, 'x', ','];
const RANDOM_HEADERS: [string, string][] = [
  ...Array.from({ length: 160 }, (): [string, string] => ['content-type', headerFrom(headerRandom, 'application/json', TYPE_PARTS)]),
  ...Array.from({ length: 60 }, (): [string, string] => ['authorization', headerFrom(headerRandom, 'Bearer ', BEARER_PARTS)]),
];
/** A body that is no JSON gets the 400 of a request that got past its token. */
async function headerStatus(name: string, value: string): Promise<unknown> {
  const sent = name === 'authorization'
    ? await refusal({ headers: { authorization: value }, body: '{' })
    : await exchange({ headers: { ...JSON_HEADERS, [name]: value }, body: JSON.stringify(call('ping')) });
  return loose<{ status: number }>(sent).status;
}

// Bodies: a text, or its bytes where they are no text.
const bodyRandom = new Random(11);
const BODIES: (string | number[])[] = [
  '', ' ', ' \t\n\r1 ', '\u00a01', '\u000b1', '\uFEFF1', '1 2', 'tru', 'True', 'undefined', '-', '+1', '.5', '5.', '1e', '1e+', '-01', '0x1', '1_0', 'Infinity', "'a'", '[1,]', '{"a":1,}', '{a:1}', '{"a"}', '[', ']', '{"a":1]', '/**/1', '"a', '"\n"', '"\\x"', '"\\u12"',
  // From test/server/streamableHttp.test.ts of the SDK, the tests about invalid JSON.
  'This is not valid JSON', '{ invalid json }',
  '-0', '1E5', '1e-7', '1e-400', '5e-324', '1.7976931348623157e308', '0.1', '0.30000000000000004', '123456789012345678901234567890', '18446744073709551615', '18446744073709551616', '-9223372036854775809', '1e30', '-1e30', '9007199254740993', '4.35', '1.0000000000000002',
  '"\\u0000\\b\\f\\/\\u00E9\\ud83d\\ude00"', '{"":1," ":2}', '{"a":1,"a":{"b":2},"a":3}', '{"2":1,"1":2,"-1":3,"1.5":4,"01":5}', '{"__proto__":{"a":1},"constructor":2}', `${'['.repeat(120)}${']'.repeat(120)}`, `"${'\u00e9'.repeat(3000)}"`, `[${'1,'.repeat(2000)}1]`,
  [0x22, 0xff, 0x22], [0x22, 0xe2, 0x82, 0x22], [0x22, 0xf0, 0x9f, 0x98, 0x22], [0x22, 0xed, 0xa0, 0x80, 0x22], [0x22, 0xc0, 0xaf, 0x22], [0x22, 0xf0, 0x80, 0x80, 0x80, 0x22], [0x22, 0xf4, 0x90, 0x80, 0x80, 0x22], [0xef, 0xbb, 0xbf, 0x31], [0xff, 0xfe, 0x31, 0x00],
  ...Array.from({ length: 220 }, () => brokenText(bodyRandom)),
  ...Array.from({ length: 60 }, () => brokenBytes(bodyRandom)),
];
/** What the app makes of a body, or null where that throws. */
function bodyValue(body: string | number[]): unknown {
  try {
    return { value: JSON.parse(Buffer.from(body as string).toString('utf-8')) as unknown };
  } catch {
    return null;
  }
}

/** What an agent that connects to one of the app's own servers reads first. */
async function listing(server: McpServer): Promise<unknown> {
  const transport = (): WebStandardStreamableHTTPServerTransport => new WebStandardStreamableHTTPServerTransport({ sessionIdGenerator: undefined, enableJsonResponse: true });
  const ask = async (method: string, params?: Json): Promise<unknown> => {
    const own = transport();
    await server.connect(own);
    const request = new Request('http://127.0.0.1:4000/mcp/project', { method: 'POST', headers: JSON_HEADERS });
    const response = await own.handleRequest(request, { parsedBody: call(method, params) });
    const answer = loose<{ result: unknown }>(await response.json()).result;
    await server.close();
    return answer;
  };
  return { initialize: await ask('initialize', hello), list: await ask('tools/list') };
}
/** Each server as its parts: the port declares the same tools and has to list them the same. */
const APP_SERVERS = (Object.keys(servers) as (keyof typeof servers)[]).map((name) => {
  const server = servers[name]();
  const tools = Object.entries(registered(server)).map(([tool, { description: words, annotations, _meta, inputSchema }]) => ({
    name: tool, description: words, isReadOnly: loose<{ readOnlyHint: boolean }>(annotations).readOnlyHint, isAlwaysLoaded: _meta !== undefined, ...(inputSchema ? { arguments: treeOf(inputSchema) } : {}),
  }));
  return [name, loose<{ server: { _instructions?: string } }>(server).server._instructions, tools];
});

const allowed = { 'x-kangentic-token': TOKEN };
const REFUSALS: [Exchange][] = [
  [{}], [{ headers: { 'x-kangentic-token': 'the-tokeN' } }], [{ headers: { 'x-kangentic-token': '' } }], [{ headers: { 'x-kangentic-token': 'longer-than-the-token' } }],
  [{ headers: { 'x-kangentic-token': 'wrong', authorization: `Bearer ${TOKEN}` } }], [{ headers: { authorization: TOKEN } }], [{ headers: { authorization: 'Bearer wrong' } }], [{ headers: { authorization: `Bearer ${TOKEN} x` } }], [{ headers: { authorization: `Bearer${TOKEN}` } }],
  [{ path: '/nope' }],
  ...[`Bearer ${TOKEN}`, `bearer   ${TOKEN}  `, `BEARER\t${TOKEN}`].map((authorization): [Exchange] => [{ headers: { authorization }, body: '{' }]),
  ...['/', '/mcp', '/mcp/', '/nope/project', '/mcp/other', '/mcp/other/session', '/MCP/project', '/mcp/../mcp', 'http://[bad'].map((path): [Exchange] => [{ headers: allowed, path }]),
  ...['', '{"jsonrpc":', '{} x', '\uFEFF{}', "{'a':1}", '[1,]', 'NaN', '01', '"\t"'].map((body): [Exchange] => [{ headers: allowed, body }]),
  ...['/mcp/project/session', '//mcp//project', '/mcp/project?x=1', '/mcp/project/a/b'].map((path): [Exchange] => [{ headers: allowed, path, body: '{' }]),
  [{ headers: { ...allowed, host: 'evil.example', accept: 'x' }, body: '{' }],
];

export default {
  schemas: { call: (tree: Tree, values: Json[]) => { const schema = build(tree); return { schema: jsonSchema(schema), answers: values.map((value) => answer(schema, value, true)) }; }, inputs: SCHEMAS },
  'random-schemas': { call: (tree: Tree, values: Json[]) => { const schema = build(tree); return { schema: jsonSchema(schema), answers: values.map((value) => answer(schema, value, true)) }; }, inputs: RANDOM_SCHEMAS },
  'tool-schemas': { call: (tree: Tree, values: Json[]) => { const schema = build(tree); return { schema: jsonSchema(schema), answers: values.map((value) => answer(schema, value, false)) }; }, inputs: TOOL_CASES },
  'app-servers': { call: (name: keyof typeof servers) => listing(servers[name]()), inputs: APP_SERVERS },
  exchanges: { call: exchange, inputs: EXCHANGES },
  batches: { call: batch, inputs: BATCHES },
  'random-messages': { call: outcome, inputs: RANDOM_MESSAGES },
  'random-headers': { call: headerStatus, inputs: RANDOM_HEADERS },
  bodies: { call: bodyValue, inputs: BODIES.map((body) => [body]) },
  refusals: { call: refusal, inputs: REFUSALS },
  /** Three fields, one of them taken away and one replaced, as the workflow agent's tools are. */
  'replaced-fields': {
    call: ([first, second, third, omitted, replaced]: string[]) => jsonSchema(z.object({ [first]: z.string(), [second]: z.string(), [third]: z.string() }).omit({ [omitted]: true }).extend({ [replaced]: z.string().optional() })),
    inputs: [[['workflow', 'project', 'title', 'project', 'workflow']], [['workflow', 'project', 'title', 'workflow', 'added']]],
  },
  'request-paths': { call: parseMcpRequestPath, inputs: ['/', '', '/mcp', '/mcp/a', '/mcp/a/', '//mcp//a//b', '/mcp/a/b/c', '/x/a', '/mcp/a%20b', '/mcp/%2F'].map((path) => [path]) },
  'allowed-hosts': {
    call: buildAllowedHosts,
    inputs: [['127.0.0.1', '127.0.0.1'], ['0.0.0.0', 'host.test'], ['::', '[fe80::1]'], ['', ''], ['10.0.0.2', '10.0.0.2']].map(([bindAddress, callbackHost]) => [4000, { bindAddress, callbackHost }]),
  },
};
