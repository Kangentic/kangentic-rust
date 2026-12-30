import { describe as group, expect, it } from 'vitest';
import {
  buildsOf, carrierText, cratesOf, describe as lines, differing, featuresFor, fits, holds, LINUX, NATIVE, PAGE, readGraph, wantedFeatures, without,
} from '../../scripts/port-check-features.mjs';

const WINDOWS = { triple: NATIVE, conditions: new Set(['windows', 'target_os="windows"', 'target_family="windows"']) };
const ON_LINUX = { triple: LINUX, conditions: new Set(['unix', 'target_os="linux"', 'target_family="unix"']) };
const WASM = { triple: PAGE, conditions: new Set(['target_family="wasm"']) };

interface Wanted {
  to: string;
  kind?: 'dev' | 'build';
  features?: string[];
  optional?: boolean;
  target?: string;
  bare?: boolean;
}
interface Crate {
  features?: Record<string, string[]>;
  uses?: Wanted[];
  folder?: string;
  macro?: boolean;
}

/** What `cargo metadata` says of these crates. The ones with a folder are ours. */
function workspace(crates: Record<string, Crate>, target = WINDOWS) {
  const entries = Object.entries(crates);
  return {
    packages: entries.map(([name, { features = {}, uses = [], folder, macro }]) => ({
      id: name,
      name,
      version: '1.0.0',
      source: folder ? null : 'registry',
      manifest_path: `/work/crates/${folder ?? 'registry'}/Cargo.toml`,
      features,
      targets: [{ kind: [macro ? 'proc-macro' : 'lib'] }],
      dependencies: uses.map((one) => ({
        name: one.to,
        rename: null,
        req: '^1',
        kind: one.kind ?? null,
        optional: one.optional ?? false,
        uses_default_features: !one.bare,
        features: one.features ?? [],
        target: one.target ?? null,
      })),
    })),
    resolve: {
      nodes: entries.map(([name, { uses = [] }]) => ({
        id: name,
        deps: uses.map((one) => ({ name: one.to, pkg: one.to, dep_kinds: [{ kind: one.kind ?? null, target: one.target ?? null }] })),
      })),
    },
    workspace_members: entries.filter(([, { folder }]) => folder).map(([name]) => name),
    systems: { target, host: WINDOWS },
  };
}

const CARRIER = 'kangentic-library-features';
const carried = { to: CARRIER };
const forTests = { to: CARRIER, kind: 'dev' as const, features: ['tests'] };

group('what a crate asks for', () => {
  it('reads the conditions of Cargo', () => {
    expect(holds(null, WINDOWS)).toBe(true);
    expect(holds('cfg(windows)', WINDOWS)).toBe(true);
    expect(holds('cfg(all(windows, not(target_os = "linux")))', WINDOWS)).toBe(true);
    expect(holds('cfg(any(unix, target_family = "wasm"))', WINDOWS)).toBe(false);
    expect(holds(PAGE, WASM)).toBe(true);
    expect(holds(NATIVE, WASM)).toBe(false);
  });

  it('tells apart two versions that one crate uses', () => {
    expect(fits('0.61.2', '0.61')).toBe(true);
    expect(fits('0.61.2', '>=0.59, <0.62')).toBe(true);
    expect(fits('0.101.0', '0.61')).toBe(false);
    expect(fits('2.0.119', '3')).toBe(false);
    expect(fits('1.2.3', '=1.2.4')).toBe(false);
  });

  it('follows a feature to an optional library, and a weak one only when that library is there', () => {
    const library = {
      features: { full: ['dep:inner', 'inner/fast'], quiet: ['inner?/slow'] },
      uses: [{ to: 'inner', optional: true, bare: true }],
    };
    const inner = { features: { fast: [], slow: [] } };
    const features = (asked: string[]) => {
      const graph = readGraph(workspace({ ours: { folder: 'main/ours', uses: [{ to: 'library', features: asked }] }, library, inner }));
      return featuresFor(graph, ['ours']).get('inner target');
    };
    expect(features(['quiet'])).toBeUndefined();
    expect(features(['full'])).toBe('fast');
    expect(features(['full', 'quiet'])).toBe('fast,slow');
  });

  it('keeps what a macro uses apart, and counts dev-dependencies only for the crates that are named', () => {
    const graph = readGraph(workspace({
      top: { folder: 'main/top', uses: [{ to: 'low' }] },
      low: { folder: 'main/low', uses: [{ to: 'library' }, { to: 'macros' }, { to: 'library', kind: 'dev', features: ['test'] }] },
      macros: { macro: true, uses: [{ to: 'library', features: ['parse'] }] },
      library: { features: { parse: [], test: [] } },
    }));
    expect(featuresFor(graph, ['top'], { tests: true }).get('library target')).toBe('');
    expect(featuresFor(graph, ['low'], { tests: true }).get('library target')).toBe('test');
    expect(featuresFor(graph, ['low'], { tests: true }).get('library host')).toBe('parse');
  });

  it('reads the condition of a build script for the computer that builds, for a page too', () => {
    const graph = readGraph(workspace({
      ours: {
        folder: 'main/ours',
        uses: [
          { to: 'library', kind: 'build', features: ['windows'], target: 'cfg(windows)' },
          { to: 'library', kind: 'build', features: ['page'], target: 'cfg(target_family = "wasm")' },
          { to: 'library', features: ['page'], target: 'cfg(target_family = "wasm")' },
          { to: 'library', features: ['windows'], target: 'cfg(windows)' },
        ],
      },
      library: { features: { windows: [], page: [] } },
    }, WASM));
    const all = featuresFor(graph, ['ours']);
    expect(all.get('library host')).toBe('windows');
    expect(all.get('library target')).toBe('page');
  });
});

group('one set of features for each library', () => {
  const library = { features: { default: ['std'], std: [], extra: [] } };
  const two = (features: string[], carrier: Crate = {}) => workspace({
    [CARRIER]: { folder: 'port-tools/library-features', features: { tests: [] }, ...carrier },
    first: { folder: 'main/first', uses: [carried, { to: 'library' }] },
    second: { folder: 'main/second', uses: [carried, { to: 'library' }] },
    third: { folder: 'main/third', uses: [carried, { to: 'library', features }] },
    above: { folder: 'main/above', uses: [{ to: 'third' }] },
    library,
  });
  const differ = (metadata: ReturnType<typeof workspace>) => {
    const graph = readGraph(metadata);
    return lines(graph, differing(graph, buildsOf(graph, cratesOf(graph, NATIVE), NATIVE)));
  };

  it('is content when all of our crates come to the same', () => {
    expect(differ(two([]))).toEqual([]);
  });

  it('names the library and a crate when one asks for more', () => {
    expect(differ(two(['extra']))).toEqual(['library 1.0.0: 2 sets. Other features are asked for by: third']);
  });

  it('is content again when library-features asks for what it works out', () => {
    const wanted = wantedFeatures(two(['extra']), NATIVE);
    expect([...wanted].map(([key, { features }]) => [key, features])).toEqual([['library target', ['default', 'extra', 'std']]]);
    expect(differ(two(['extra'], { uses: [{ to: 'library', bare: true, features: ['default', 'extra'] }] }))).toEqual([]);
  });

  it('allows a second set for tests, when all tests have it', () => {
    const tested = (first: Wanted[]) => workspace({
      [CARRIER]: { folder: 'port-tools/library-features', features: { tests: ['tokio/test-util'] }, uses: [{ to: 'tokio' }] },
      first: { folder: 'main/first', uses: [carried, forTests, { to: 'tokio' }, ...first] },
      second: { folder: 'main/second', uses: [carried, forTests, { to: 'tokio' }] },
      tokio: { features: { 'test-util': [], 'other-test': [] } },
    });
    expect(differ(tested([]))).toEqual([]);
    expect(differ(tested([{ to: 'tokio', kind: 'dev', features: ['other-test'] }]))).toHaveLength(1);
    // Where only tests differ, --write leaves out what the program must not have.
    const without = tested([]);
    without.packages[0].features = { tests: [] };
    without.packages[1].dependencies.push({ ...without.packages[1].dependencies[2], kind: 'dev', features: ['test-util'] });
    without.resolve.nodes[1].deps[2].dep_kinds.push({ kind: 'dev', target: null });
    expect(differ(without)).toHaveLength(1);
    expect(wantedFeatures(without, NATIVE).size).toBe(0);
    expect(differ(without)[0]).toContain('only some tests have test-util. Ask for it under [dev-dependencies]');
  });

  it('looks at the app with its tools for developers, and at the tests of crates/libraries beside the app', () => {
    const withApp = (devtools: string[], drag: Wanted[]) => workspace({
      [CARRIER]: { folder: 'port-tools/library-features', features: { tests: ['tokio/test-util'] }, uses: [{ to: 'tokio' }] },
      'kangentic-app': { folder: 'app', features: { devtools }, uses: [carried, forTests, { to: 'tokio' }] },
      first: { folder: 'main/first', uses: [carried, forTests, { to: 'tokio' }] },
      drag: { folder: 'libraries/drag', uses: drag },
      tokio: { features: { 'test-util': [], tracing: [] } },
    });
    const tests = `${CARRIER}/tests`;
    expect(differ(withApp([tests], []))).toEqual([]);
    // A preview without what the tests have, and one with more.
    expect(differ(withApp([tests, 'tokio/tracing'], []))).toHaveLength(1);
    expect(differ(withApp(['tokio/tracing'], []))).toHaveLength(1);
    expect(differ(withApp([tests], [{ to: 'tokio', kind: 'dev', features: ['tracing'] }]))).toHaveLength(1);
  });

  it('never gives the app on Linux the WebKit that an example of another crate has', () => {
    const withExample = (system: typeof WINDOWS, feature: string) => workspace({
      [CARRIER]: { folder: 'port-tools/library-features', features: { tests: [] } },
      'kangentic-app': { folder: 'app', uses: [carried, forTests, { to: 'tauri' }] },
      panes: { folder: 'main/panes', uses: [carried, forTests, { to: 'tauri', kind: 'dev', features: [feature] }] },
      tauri: { features: { wry: ['webkit2gtk'], webkit2gtk: [], tracing: [] } },
    }, system);
    expect([...wantedFeatures(withExample(ON_LINUX, 'wry'), LINUX).keys()]).toEqual([]);
    // Any other feature is still held, and so is this one where the app itself has it.
    expect(wantedFeatures(withExample(ON_LINUX, 'tracing'), LINUX).get('tauri target')?.features).toEqual(['tracing']);
    expect(wantedFeatures(withExample(WINDOWS, 'wry'), NATIVE).get('tauri target')?.features).toEqual(['webkit2gtk', 'wry']);
  });

  it('works the lists out from nothing, and says what only tests asked for', () => {
    // The list of an earlier --write makes all crates the same. It is still needed, so a second --write keeps it.
    const written = two(['extra'], { uses: [{ to: 'library', bare: true, features: ['default', 'extra'], target: 'cfg(windows)' }] });
    expect(differ(written)).toEqual([]);
    expect(wantedFeatures(written, NATIVE).get('library target')?.features).toEqual(['default', 'extra', 'std']);
    const inTests = two([]);
    inTests.packages[1].dependencies.push({ ...inTests.packages[1].dependencies[1], kind: 'dev', features: ['extra'] });
    inTests.resolve.nodes[1].deps[1].dep_kinds.push({ kind: 'dev', target: null });
    expect(wantedFeatures(inTests, NATIVE).get('library target')?.onlyInTests).toEqual(['extra']);
    expect(wantedFeatures(two(['extra']), NATIVE).get('library target')?.onlyInTests).toEqual([]);
  });

  it('wants every crate to come to library-features, but for those in crates/libraries and the tools of the repo', () => {
    const metadata = workspace({
      [CARRIER]: { folder: 'port-tools/library-features', features: { tests: [] } },
      first: { folder: 'main/first', uses: [carried, forTests] },
      above: { folder: 'main/above', uses: [{ to: 'first' }] },
      forgotten: { folder: 'main/forgotten' },
      drag: { folder: 'libraries/drag' },
      'kangentic-repo-tools': { folder: 'port-tools/repo-tools' },
    });
    expect(without(readGraph(metadata))).toEqual({ all: ['forgotten'], tests: ['above'] });
  });

  it('wants a crate of the page to come to it in the page as well', () => {
    const metadata = workspace({
      [CARRIER]: { folder: 'port-tools/library-features', features: { tests: [] } },
      screen: { folder: 'renderer/screen', uses: [{ to: 'dioxus' }, { ...carried, target: 'cfg(windows)' }, forTests] },
      core: { folder: 'main/core', uses: [{ ...carried, target: 'cfg(windows)' }, forTests] },
      dioxus: {},
    }, WASM);
    expect(without(readGraph(metadata), PAGE).all).toEqual(['screen']);
  });
});

group('the file of library-features', () => {
  const MARK = '# Everything below is written by `node scripts/port-check-features.mjs --write`.';
  const one = (name: string, version: string, features: string[], known: string[] = features) => ({
    library: { name, version, features: Object.fromEntries(known.map((feature) => [feature, []])) },
    features,
    onlyInTests: [],
  });
  const wanted = [
    {
      target: 'cfg(windows)',
      libraries: new Map([
        ['sys 0.101 target', one('sys', '0.101.0', ['io'])],
        ['sys 0.61 target', one('sys', '0.61.2', ['io'])],
        ['serde target', one('serde', '1.0.5', ['derive', 'rc'])],
        ['syn host', one('syn', '2.0.1', ['full'])],
      ]),
    },
    {
      target: 'cfg(target_os = "linux")',
      libraries: new Map([
        ['serde target', one('serde', '1.0.5', ['derive'])],
        ['syn host', one('syn', '2.0.1', ['fold'], ['fold', 'full'])],
      ]),
    },
    {
      target: 'cfg(target_family = "wasm")',
      libraries: new Map([
        ['serde target', one('serde', '1.0.5', ['derive'])],
        ['syn host', one('syn', '2.0.1', ['visit'], ['full', 'visit'])],
      ]),
    },
  ];
  const inRoot = new Map([['serde', { version: '1', features: ['derive'] }]]);

  it('has the lower version first, what the root says already left out, and what builds a page in the list of Windows', () => {
    expect(carrierText(`by hand\n${MARK}\nold\n`, wanted, inRoot)).toBe(`by hand
${MARK}

[target.'cfg(windows)'.dependencies]
serde = { workspace = true, features = ["rc"] }
sys-0-61 = { package = "sys", version = "0.61", default-features = false, features = ["io"] }
sys-0-101 = { package = "sys", version = "0.101", default-features = false, features = ["io"] }

[target.'cfg(windows)'.build-dependencies]
syn = { version = "2", default-features = false, features = ["full", "visit"] }

[target.'cfg(target_os = "linux")'.dependencies]
serde.workspace = true

[target.'cfg(target_os = "linux")'.build-dependencies]
syn = { version = "2", default-features = false, features = ["fold"] }

[target.'cfg(target_family = "wasm")'.dependencies]
serde.workspace = true
`);
  });

  it('gives the same text when it is written again', () => {
    const text = carrierText(`by hand\n${MARK}\n`, wanted, inRoot);
    expect(carrierText(text, wanted, inRoot)).toBe(text);
  });

  it('stops when it cannot tell what is written by hand', () => {
    expect(() => carrierText('by hand\n', wanted, inRoot)).toThrow('has to have this line once');
  });
});
