import { describe as group, expect, it } from 'vitest';
import {
  cratesOf, describe as lines, differing, featuresFor, fits, holds, NATIVE, PAGE, readGraph, wantedFeatures, without,
} from '../../scripts/port-check-features.mjs';

const WINDOWS = { triple: NATIVE, conditions: new Set(['windows', 'target_os="windows"', 'target_family="windows"']) };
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
});

group('one set of features for each library', () => {
  const library = { features: { default: ['std'], std: [], extra: [] } };
  const two = (features: string[], carrier: Crate = {}) => workspace({
    [CARRIER]: { folder: 'port-tools/library-features', ...carrier },
    first: { folder: 'main/first', uses: [carried, { to: 'library' }] },
    second: { folder: 'main/second', uses: [carried, { to: 'library', features }] },
    library,
  });
  const differ = (metadata: ReturnType<typeof workspace>) => {
    const graph = readGraph(metadata);
    return lines(graph, differing(graph, cratesOf(graph, NATIVE)));
  };

  it('is content when all of our crates come to the same', () => {
    expect(differ(two([]))).toEqual([]);
  });

  it('names the library and a crate when one asks for more', () => {
    expect(differ(two(['extra']))).toEqual([expect.stringMatching(/^library 1\.0\.0: 2 sets\. Not as most: /)]);
  });

  it('is content again when library-features asks for what it works out', () => {
    const wanted = wantedFeatures(two(['extra']), NATIVE);
    expect([...wanted].map(([key, { features }]) => [key, features])).toEqual([['library target', ['default', 'extra', 'std']]]);
    expect(differ(two(['extra'], { uses: [{ to: 'library', bare: true, features: ['default', 'extra'] }] }))).toEqual([]);
  });

  it('allows a second set for what only tests may ask for', () => {
    const metadata = workspace({
      [CARRIER]: { folder: 'port-tools/library-features' },
      first: { folder: 'main/first', uses: [carried, { to: 'tokio' }] },
      second: { folder: 'main/second', uses: [carried, { to: 'tokio' }, { to: 'tokio', kind: 'dev', features: ['test-util'] }] },
      tokio: { features: { 'test-util': [] } },
    });
    expect(differ(metadata)).toEqual([]);
  });

  it('wants every crate to come to library-features, but for those in crates/libraries', () => {
    const metadata = workspace({
      [CARRIER]: { folder: 'port-tools/library-features' },
      first: { folder: 'main/first', uses: [carried] },
      above: { folder: 'main/above', uses: [{ to: 'first' }] },
      forgotten: { folder: 'main/forgotten' },
      drag: { folder: 'libraries/drag' },
    });
    expect(without(readGraph(metadata))).toEqual(['forgotten']);
  });
});
