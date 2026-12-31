// Writes down what the npm package `@kangentic/protocol` says a message holds, so the crate can be held against it.
//
//   node scripts/port-protocol-types.mjs           write crates/protocol/fixtures/package-types.json
//   node scripts/port-protocol-types.mjs --check   fail when it is out of date
//
// The recordings of crates/protocol/fixtures show what the package's functions answer. They miss a member that no function reads, and a
// new one that no sample has. The TypeScript types have them all, so this asks the TypeScript compiler. crates/protocol/tests/package.rs
// reads the file. This script reads packages/protocol and nothing of the frozen src/.
//
// A type is a name ("text", "number", "flag", "true", "null", "bytes", "anything") or one of { texts }, { list }, { map }, { type }, { either }.
// A member with "?" behind its name can be missing.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import esbuild from 'esbuild';
import ts from 'typescript';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const PACKAGE = path.join(root, 'packages', 'protocol');
export const WRITTEN = path.join(root, 'crates', 'protocol', 'fixtures', 'package-types.json');

/** What the package exports for use on one side, and what no message holds. A new exported type is taken for part of a message until it stands here. */
const NOT_SENT = new Set([
  'X25519KeyPair', 'Ed25519KeyPair', 'HandshakeStateOptions', 'HandshakeWriteResult', 'HandshakeReadResult', 'NoisePattern', 'NoiseToken', 'KKHandshakeOptions',
  'PairingInitiatorOptions', 'PairingResponderOptions', 'SecretstreamDirectionPair', 'ShortAuthenticationString', 'CapabilitySet', 'JsonValue', 'Transport', 'TransportState',
  'Unsubscribe', 'CapabilityRequestPayloadMap', 'CapabilityResponsePayloadMap',
  'CipherState', 'HandshakeState', 'SecretstreamState', 'UnsupportedVerbError',
]);

/** All the package says, read from its folder. */
export async function packageTypes(folder = PACKAGE) {
  const entry = path.join(folder, 'src', 'index.ts');
  const settings = path.join(folder, 'tsconfig.build.json');
  const { options } = ts.parseJsonConfigFileContent(ts.readConfigFile(settings, ts.sys.readFile).config, ts.sys, folder);
  const program = ts.createProgram([entry], options);
  const checker = program.getTypeChecker();
  const source = program.getSourceFile(entry);
  const has = (type, flag) => (type.flags & flag) !== 0;

  const types = {};
  const lists = {};
  const names = new Map();
  const listNames = new Map();

  /** Without those that are only named to say that they are not there: `action?: undefined`. */
  const membersOf = (type) => checker.getPropertiesOfType(type).filter((member) => !has(typeOf(member), ts.TypeFlags.Undefined | ts.TypeFlags.Never));
  /** The type as it is written, which has no `undefined` of an optional member in it. */
  const typeOf = (member) => {
    const written = member.valueDeclaration;
    return written && ts.isPropertySignature(written) && written.type ? checker.getTypeFromTypeNode(written.type) : checker.getTypeOfSymbol(member);
  };

  function textsOf(members, place) {
    const texts = members.map((member) => member.value).sort();
    const key = texts.join('\n');
    if (!listNames.has(key) && (texts.length > 1 || !place.includes('.'))) {
      listNames.set(key, place);
      lists[place] = texts;
    }
    return { texts };
  }

  function describe(type, place) {
    const alias = type.aliasSymbol?.name;
    if (alias === 'JsonValue' || has(type, ts.TypeFlags.Unknown)) return 'anything';
    if (has(type, ts.TypeFlags.StringLiteral)) return textsOf([type], alias ?? place);
    if (has(type, ts.TypeFlags.StringLike)) return 'text';
    // `string & {}` is any text, written so that an editor still offers the known ones beside it.
    if (type.isIntersection() && type.types.some((member) => has(member, ts.TypeFlags.String))) return 'text';
    if (has(type, ts.TypeFlags.NumberLike)) return 'number';
    if (has(type, ts.TypeFlags.BooleanLiteral)) return checker.typeToString(type);
    if (has(type, ts.TypeFlags.BooleanLike)) return 'flag';
    if (has(type, ts.TypeFlags.Null)) return 'null';
    if (type.isUnion()) return describeUnion(type.types.filter((member) => !has(member, ts.TypeFlags.Undefined)), alias ?? place);
    if (checker.isArrayType(type)) return { list: describe(checker.getTypeArguments(type)[0], place) };
    if (!has(type, ts.TypeFlags.Object)) throw new Error(`port-protocol-types: ${place} has a type this script cannot read: ${checker.typeToString(type)}`);
    if (type.symbol?.name === 'Uint8Array') return 'bytes';
    const inMap = checker.getIndexTypeOfType(type, ts.IndexKind.String);
    if (inMap) return { map: describe(inMap, place) };
    return { type: nameOf(type, alias, place) };
  }

  function describeUnion(members, place) {
    const texts = members.filter((member) => has(member, ts.TypeFlags.StringLiteral));
    const others = members.filter((member) => !texts.includes(member)).map((member) => describe(member, place));
    // The compiler takes `boolean` apart into its two values.
    const isFlag = others.includes('true') && others.includes('false');
    const whole = isFlag ? ['flag', ...others.filter((kind) => kind !== 'true' && kind !== 'false')] : others;
    const kinds = [...(texts.length > 0 ? [textsOf(texts, place)] : []), ...whole].map((kind) => JSON.stringify(kind));
    const each = [...new Set(kinds)].sort().map((kind) => JSON.parse(kind));
    return each.length === 1 ? each[0] : { either: each };
  }

  function nameOf(type, alias, place) {
    if (names.has(type)) return names.get(type);
    if (checker.getSignaturesOfType(type, ts.SignatureKind.Call).length > 0) throw new Error(`port-protocol-types: ${place} is a function, and no message holds one`);
    const isInterface = type.symbol && (type.symbol.flags & ts.SymbolFlags.Interface) !== 0;
    const own = isInterface ? type.symbol.name : alias;
    const members = membersOf(type);
    const kinds = members.map((member) => typeOf(member));
    // Several without a name of their own can stand at one place. The word that tells them apart is the first fixed text, or their first member.
    const mark = kinds.find((kind) => has(kind, ts.TypeFlags.StringLiteral))?.value ?? members[0].name;
    const name = own ?? (place.includes('.') ? place : `${place}(${mark})`);
    if (types[name]) throw new Error(`port-protocol-types: two types would be called ${name}`);
    names.set(type, name);
    types[name] = {};
    members.forEach((member, index) => {
      const isOptional = (member.flags & ts.SymbolFlags.Optional) !== 0;
      types[name][isOptional ? `${member.name}?` : member.name] = describe(kinds[index], `${name}.${member.name}`);
    });
    return name;
  }

  const exported = checker.getExportsOfModule(checker.getSymbolAtLocation(source))
    .map((symbol) => ((symbol.flags & ts.SymbolFlags.Alias) !== 0 ? checker.getAliasedSymbol(symbol) : symbol));
  const isType = (symbol) => (symbol.flags & (ts.SymbolFlags.TypeAlias | ts.SymbolFlags.Interface)) !== 0;
  const isFunction = (symbol) => (symbol.flags & ts.SymbolFlags.Function) !== 0;
  const isValue = (symbol) => (symbol.flags & ts.SymbolFlags.Variable) !== 0;
  const strange = exported.filter((each) => !isType(each) && !isFunction(each) && !isValue(each) && !NOT_SENT.has(each.name));
  if (strange.length > 0) throw new Error(`port-protocol-types: this script does not write down what these are: ${strange.map(({ name }) => name).join(', ')}`);
  const inMessages = exported.filter((each) => isType(each) && !NOT_SENT.has(each.name) && (each.flags & ts.SymbolFlags.Variable) === 0)
    .map((symbol) => [checker.getDeclaredTypeOfSymbol(symbol), symbol.name]);
  // The lists come first, so that each goes by its own name and not by that of a member that takes one of it.
  const isList = ([type]) => (type.isUnion() ? type.types : [type]).every((member) => has(member, ts.TypeFlags.StringLiteral));
  for (const [type, name] of [...inMessages.filter(isList), ...inMessages.filter((each) => !isList(each))]) describe(type, name);

  const inMap = (name) => {
    const map = exported.find((symbol) => symbol.name === name);
    return Object.fromEntries(membersOf(checker.getDeclaredTypeOfSymbol(map)).map((member) => [member.name, describe(typeOf(member), `${name}.${member.name}`)]));
  };
  const readers = {};
  for (const symbol of exported.filter(isFunction)) {
    const [signature] = checker.getSignaturesOfType(checker.getTypeOfSymbol(symbol), ts.SignatureKind.Call);
    const read = checker.getTypePredicateOfSignature(signature)?.type ?? (symbol.name.startsWith('parse') ? checker.getReturnTypeOfSignature(signature) : undefined);
    if (!read || signature.typeParameters || (read.symbol?.flags & ts.SymbolFlags.Class) || read.aliasSymbol?.name === 'JsonValue') continue;
    const kind = describe(read, `${symbol.name}.answer`);
    if (JSON.stringify(kind).includes('"type"')) readers[symbol.name] = kind;
  }

  const loaded = await load(entry);
  return {
    requests: inMap('CapabilityRequestPayloadMap'),
    responses: inMap('CapabilityResponsePayloadMap'),
    readers: inOrder(readers),
    types: inOrder(types),
    lists: inOrder(lists),
    values: inOrder(Object.fromEntries(exported.filter(isValue).map(({ name }) => [name, loaded[name]]))),
  };
}

const inOrder = (members) => Object.fromEntries(Object.entries(members).sort(([left], [right]) => (left < right ? -1 : 1)));

/** The package itself, for the values of what it exports. */
async function load(entry) {
  const { outputFiles } = await esbuild.build({ entryPoints: [entry], bundle: true, write: false, format: 'esm', platform: 'node', logLevel: 'error' });
  return import(`data:text/javascript;base64,${Buffer.from(outputFiles[0].contents).toString('base64')}`);
}

/** One line for each entry, so a change shows as the line it is in. */
export function asText(types) {
  const parts = Object.entries(types).map(([part, entries]) => {
    const isList = Array.isArray(entries);
    const lines = isList ? entries.map((entry) => JSON.stringify(entry)) : Object.entries(entries).map(([name, entry]) => `${JSON.stringify(name)}: ${JSON.stringify(entry)}`);
    const [open, close] = isList ? '[]' : '{}';
    return `  ${JSON.stringify(part)}: ${open}\n${lines.map((line) => `    ${line}`).join(',\n')}\n  ${close}`;
  });
  return `{\n${parts.join(',\n')}\n}\n`;
}

/** The lines that only one of two texts has. */
export function changedLines(before, after) {
  const [old, now] = [before, after].map((text) => new Set(text.split('\n').map((line) => line.replace(/,$/, ''))));
  return [...[...old].filter((line) => !now.has(line)).map((line) => `- ${line.trim()}`), ...[...now].filter((line) => !old.has(line)).map((line) => `+ ${line.trim()}`)];
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const text = asText(await packageTypes());
  const name = path.relative(root, WRITTEN).replaceAll('\\', '/');
  const before = fs.existsSync(WRITTEN) ? fs.readFileSync(WRITTEN, 'utf8') : '';
  if (!process.argv.includes('--check')) {
    fs.writeFileSync(WRITTEN, text);
    console.log(`${name}: written`);
  } else if (before === text) {
    console.log(`${name}: as the package is`);
  } else {
    console.error(`${name} is not what packages/protocol says now:\n${changedLines(before, text).join('\n')}`);
    console.error('The crate comes first: change crates/protocol, then the package, then run node scripts/port-protocol-types.mjs. See docs/integrations/mobile-bridge/changing-the-protocol.md');
    process.exitCode = 1;
  }
}
