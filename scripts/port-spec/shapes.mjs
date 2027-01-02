/**
 * What the original's own types say about the values that cross into the port: what the methods take, the answers and the pushes of
 * `ElectronAPI`, and the fields and actions of the stores.
 *
 * A spec often seeds a row without members its type calls required. JavaScript reads those as `undefined`. The real
 * core always sends them, so the port's types refuse such a row. `page-core.mjs` puts the missing members in, by
 * these shapes, with the empty value that reads the same.
 *
 * A shape is one of these, and `types` holds the objects by number, because a type can contain itself:
 * - `0`: nothing to look into
 * - `{ object: n }`, `{ list: shape }`, `{ values: shape }` (a record, a `Map`), `{ any: [shape, ...] }`
 *
 * An object of `types` lists its members as `[name, shape, empty]`. `empty` is there for a required member only, and
 * is the JSON to put in. `null` in its place says that no empty value reads as `undefined` does. A member with a
 * fixed value has a fourth place, the list of what it can be: that tells the members of a union apart. The fifth is
 * `true` for a switch.
 */
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';

const TYPES = path.join('src', 'shared', 'types.ts');
const APP = path.join('src', 'renderer', 'App.tsx');

/**
 * A word a type requires has no empty value. These are the words the original itself takes for a missing one, each
 * with the place that says so.
 */
const MISSING_WORDS = {
  // `DEFAULT_RUN_SETTINGS` of `src/shared/workflows/workflow-run-settings.ts`.
  run_mode: 'column_settings',
  // `textMatchSourceOf` of `src/shared/automations/final-line-match.ts`.
  text_match_source: 'agent',
  // `DEFAULT_CONFIG` of `src/shared/types.ts`, and the `??` of `src/renderer/stores/usage-dashboard-store.ts`.
  statusBarPeriod: 'live',
  usageStatsPeriod: 'live',
  usageStatsScope: 'project',
  // A new column in `src/renderer/components/dialogs/BoardManagerDialog.tsx`, and `swimlanes.create` of the mock.
  auto_command_mode: 'immediate',
  plan_approval: 'manual',
  session_target: 'main',
  session_spawn_strategy: 'create_or_resume',
  // `ShortcutsTab.tsx`: a shortcut that is not `local` is the team's.
  source: 'team',
};

/**
 * The switches the original compares with `false`, so that a missing one reads as on. A test looks for them in
 * `src/renderer`. `hasTimestamps` and `authenticated` are not here: other places read a missing one as off.
 */
export const MISSING_IS_ON = new Set([
  'autoUpdate', 'closeIdleBrowsers', 'first_message_enabled', 'maxConcurrentSessionsEnabled', 'modelReported',
  'showTaskArtifacts', 'showTaskIssues', 'showTaskLabels', 'showTaskPriority', 'showTaskPullRequests', 'sidebarVisible',
  'statusBarVisible', 'stayAwake', 'stopLeftoverProcesses', 'terminalPanelVisible', 'webglAvailable',
]);

function makeReader(ts, checker) {
  const types = [];
  const numbers = new Map();
  const has = (type, flag) => (type.flags & flag) !== 0;
  const parts = (type) => (type.isUnion() ? type.types : [type]);
  const EMPTY = ts.TypeFlags.Null | ts.TypeFlags.Undefined | ts.TypeFlags.Void;

  function nameOf(type) {
    return type.aliasSymbol?.name ?? type.symbol?.name;
  }

  /** The JSON of an empty value, `undefined` when the member may be left out, `null` when there is none. */
  function emptyOf(type, depth = 0) {
    const all = parts(type);
    if (all.some((one) => has(one, ts.TypeFlags.Undefined | ts.TypeFlags.Void | ts.TypeFlags.Any | ts.TypeFlags.Unknown))) {
      return undefined;
    }
    if (all.some((one) => has(one, ts.TypeFlags.Null))) return 'null';
    if (all.every((one) => has(one, ts.TypeFlags.BooleanLike))) return 'false';
    if (all.some((one) => has(one, ts.TypeFlags.Number))) return '0';
    if (all.some((one) => has(one, ts.TypeFlags.String))) return '""';
    if (all.length > 1 || has(type, ts.TypeFlags.Literal) || depth > 4) return null;
    if (checker.isArrayType(type) || checker.isTupleType(type)) return '[]';
    if (['Map', 'Set', 'ReadonlyMap', 'ReadonlySet'].includes(nameOf(type))) return null;
    if (type.getCallSignatures().length > 0) return null;
    if (!has(type, ts.TypeFlags.Object)) return null;
    const members = [];
    for (const member of checker.getPropertiesOfType(type)) {
      const empty = emptyMember(member, depth + 1);
      if (empty === null) return null;
      if (empty !== undefined) members.push(`${JSON.stringify(member.name)}:${empty}`);
    }
    return `{${members.join(',')}}`;
  }

  function emptyMember(member, depth = 0) {
    const empty = emptyOf(checker.getTypeOfSymbol(member), depth);
    return empty === 'false' && MISSING_IS_ON.has(member.name) ? 'true' : empty;
  }

  function shapeOf(type) {
    const all = parts(type).filter((one) => !has(one, EMPTY));
    if (all.length > 1) {
      const shapes = all.map(shapeOf).filter((shape) => shape !== 0);
      if (shapes.length === 0) return 0;
      return shapes.length === 1 && all.length === 1 ? shapes[0] : { any: shapes };
    }
    const [one] = all;
    if (!one || !has(one, ts.TypeFlags.Object | ts.TypeFlags.Intersection)) return 0;
    if (checker.isArrayType(one) || nameOf(one) === 'ReadonlyArray') {
      return listOf(checker.getTypeArguments(one)[0]);
    }
    const name = nameOf(one);
    if (name === 'Set' || name === 'ReadonlySet') return listOf(checker.getTypeArguments(one)[0]);
    if (name === 'Map' || name === 'ReadonlyMap') return valuesOf(checker.getTypeArguments(one)[1]);
    if (checker.isTupleType(one) || one.getCallSignatures().length > 0) return 0;
    // `Uint8Array`, `Date` and an element of the page come from the language, not from the app.
    const declared = one.symbol?.declarations?.map((node) => node.getSourceFile().fileName) ?? [];
    if (declared.some((file) => file.includes('/node_modules/')) && name !== 'Record' && name !== '__type') return 0;
    const index = checker.getIndexTypeOfType(one, ts.IndexKind.String);
    if (index && checker.getPropertiesOfType(one).length === 0) return valuesOf(index);
    return objectOf(one);
  }

  function listOf(type) {
    const shape = type ? shapeOf(type) : 0;
    return shape === 0 ? 0 : { list: shape };
  }

  function valuesOf(type) {
    const shape = type ? shapeOf(type) : 0;
    return shape === 0 ? 0 : { values: shape };
  }

  function objectOf(type) {
    if (!numbers.has(type)) {
      const number = types.length;
      numbers.set(type, number);
      types.push([]);
      types[number] = checker.getPropertiesOfType(type).map((member) => {
        const memberType = checker.getTypeOfSymbol(member);
        const isOptional = (member.flags & ts.SymbolFlags.Optional) !== 0;
        let empty = isOptional ? undefined : emptyMember(member);
        const word = MISSING_WORDS[member.name];
        if (empty === null && word && parts(memberType).some((one) => one.value === word)) empty = JSON.stringify(word);
        const literals = parts(memberType).filter((one) => !has(one, EMPTY));
        // What tells the members of a union apart, such as `kind`, or `unchanged: true`.
        const isSwitch = !isOptional && literals.length === 1 && has(literals[0], ts.TypeFlags.BooleanLiteral);
        const isMark = isSwitch || (literals.length > 0 && literals.every((one) => has(one, ts.TypeFlags.StringLiteral)));
        const line = [member.name, shapeOf(memberType)];
        if (empty !== undefined || isMark) line.push(empty === undefined ? 0 : empty);
        if (isMark) line.push(isSwitch ? [checker.typeToString(literals[0]) === 'true'] : literals.map((one) => one.value));
        if (literals.length > 0 && literals.every((one) => has(one, ts.TypeFlags.BooleanLike))) {
          // Kept as JSON, where a hole would be `null`, which has a meaning in the third place.
          line[2] ??= 0;
          line[3] ??= null;
          line[4] = true;
        }
        return line;
      });
    }
    return { object: numbers.get(type) };
  }

  return { types, shapeOf, emptyOf };
}

function memberType(checker, type, name) {
  const member = checker.getPropertyOfType(type, name);
  if (!member) throw new Error(`The original's types have no ${name}`);
  return checker.getNonNullableType(checker.getTypeOfSymbol(member));
}

/** The object `App.tsx` puts on `window.__zustandStores`. */
function storesLiteral(ts, source) {
  let found = null;
  const visit = (node) => {
    if (
      ts.isBinaryExpression(node)
      && ts.isPropertyAccessExpression(node.left)
      && node.left.name.text === '__zustandStores'
      && ts.isObjectLiteralExpression(node.right)
    ) found = node.right;
    ts.forEachChild(node, visit);
  };
  visit(source);
  if (!found) throw new Error('App.tsx no longer shows its stores');
  return found;
}

export function buildShapes(root, table) {
  const ts = createRequire(path.join(root, 'package.json'))('typescript');
  const { config } = ts.readConfigFile(path.join(root, 'tsconfig.json'), ts.sys.readFile);
  const { options } = ts.convertCompilerOptionsFromJson(config.compilerOptions, root);
  const program = ts.createProgram([path.join(root, TYPES), path.join(root, APP)], { ...options, noEmit: true });
  const checker = program.getTypeChecker();
  const { types, shapeOf, emptyOf } = makeReader(ts, checker);
  const parametersOf = (signature) => signature.getParameters()
    .map((parameter) => shapeOf(checker.getTypeOfSymbol(parameter)));

  const typesFile = program.getSourceFile(path.join(root, TYPES));
  const api = checker.getExportsOfModule(checker.getSymbolAtLocation(typesFile))
    .find((symbol) => symbol.name === 'ElectronAPI');
  const apiType = checker.getDeclaredTypeOfSymbol(api);
  const signatureOf = (method) => {
    const type = method.split('.').reduce((group, name) => memberType(checker, group, name), apiType);
    const [signature] = type.getCallSignatures();
    if (!signature) throw new Error(`${method} is no function in the types of the original`);
    return signature;
  };
  const answers = {};
  const takes = {};
  // The types here say nothing of a method that came later, so what is sent there stays as it is.
  const isDeclared = (method) => !table.newer.includes(method);
  for (const { method, waits } of Object.values(table.calls).filter((call) => isDeclared(call.method))) {
    takes[method] = parametersOf(signatureOf(method));
    if (!waits) continue;
    const given = checker.getAwaitedType(signatureOf(method).getReturnType());
    const shape = given ? shapeOf(given) : 0;
    if (shape !== 0) answers[method] = shape;
  }
  const pushes = {};
  // What a value of a push reads as when a spec sends none.
  const missing = {};
  for (const method of Object.keys(table.pushes).filter(isDeclared)) {
    const listener = checker.getTypeOfSymbol(signatureOf(method).getParameters()[0]);
    const signature = listener.getCallSignatures()[0];
    pushes[method] = parametersOf(signature);
    missing[method] = signature.getParameters().map((one) => emptyOf(checker.getTypeOfSymbol(one)) ?? null);
  }

  const stores = {};
  for (const property of storesLiteral(ts, program.getSourceFile(path.join(root, APP))).properties) {
    const store = checker.getTypeAtLocation(property.initializer);
    const state = memberType(checker, store, 'getState').getCallSignatures()[0].getReturnType();
    const fields = {};
    const actions = {};
    for (const member of checker.getPropertiesOfType(state)) {
      const type = checker.getNonNullableType(checker.getTypeOfSymbol(member));
      const [signature] = type.getCallSignatures();
      if (signature) actions[member.name] = parametersOf(signature);
      else fields[member.name] = shapeOf(type);
    }
    stores[property.name.getText()] = { fields, actions };
  }
  return { types, takes, answers, pushes, missing, stores };
}

/** The shapes, kept beside the built pages, because reading them takes some seconds and `src/` never changes. */
export function readShapes(root, table) {
  const hash = createHash('sha256');
  for (const file of [TYPES, APP, path.join('scripts', 'port-spec', 'shapes.mjs')]) {
    hash.update(fs.readFileSync(path.join(root, file)));
  }
  hash.update(JSON.stringify(table));
  const kept = path.join(root, 'dist', 'port-spec', `shapes-${hash.digest('hex').slice(0, 16)}.json`);
  if (fs.existsSync(kept)) return JSON.parse(fs.readFileSync(kept, 'utf8'));
  const shapes = buildShapes(root, table);
  fs.mkdirSync(path.dirname(kept), { recursive: true });
  // Two runs can come here at once.
  const written = `${kept}.${process.pid}`;
  fs.writeFileSync(written, JSON.stringify(shapes));
  fs.renameSync(written, kept);
  return shapes;
}
