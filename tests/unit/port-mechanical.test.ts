/**
 * scripts/port-mechanical.mjs changes every crate at once, and nobody reads each line of what it did. A dependency that lost a
 * feature, or a comment that went to another row, would not be seen.
 */
import { describe, expect, it } from 'vitest';
import {
  dependenciesOf, formManifest, goTogether, movedModule, rewriteModulePaths, sharedDependencies, sortRows, takeFromWorkspace, versionOrder, withShared,
} from '../../scripts/port-mechanical.mjs';

describe('modules', () => {
  it('names a module by its folder, but no crate and no helper of a test', () => {
    expect(movedModule('crates/main/pty/host/src/core/mod.rs')).toBe('crates/main/pty/host/src/core.rs');
    expect(movedModule('crates/main/core/src/tests/mod.rs')).toBe('crates/main/core/src/tests.rs');
    for (const stays of ['crates/app/src/main.rs', 'crates/app/tests/shared/mod.rs', 'crates/app/examples/pages/mod.rs', 'src/main/mod.rs']) expect(movedModule(stays)).toBeUndefined();
  });

  it('keeps each path that Rust reads from the folder of the file', () => {
    const text = '#[path = "../../../a/x.rs"]\nmod x;\nmod y;\nconst S: &str = include_str!("styles.css");\nlet other = "../z";\n';
    expect(rewriteModulePaths('crates/b/src/tests/mod.rs', 'crates/b/src/tests.rs', text))
      .toBe('#[path = "../../a/x.rs"]\nmod x;\nmod y;\nconst S: &str = include_str!("tests/styles.css");\nlet other = "../z";\n');
  });
});

describe('dependencies', () => {
  const one = '[package]\nname = "kangentic-one"\n\n[dependencies]\nbytes = "1"\nkangentic-two = { path = "../two" }\nserde.workspace = true\nwindows = { version = "0.62", features = ["A"] }\n';
  const two = '[package]\nname = "kangentic-two"\n\n[dependencies]\nalone = "3"\nbytes = { version = "1.2", default-features = false, features = [\n    "std",\n] }\n\n[target.\'cfg(windows)\'.dependencies.windows]\nversion = "0.101"\noptional = true\nfeatures = ["B"]\n';
  const three = '[dev-dependencies]\nkangentic-two = { path = "../two", default-features = false }\nwindows = "0.101"\n';
  const { shared, apart } = sharedDependencies([{ name: 'serde', isWorkspace: false, version: '1', path: undefined, isBare: false }], [['crates/one', one], ['crates/two', two], ['crates/three', three]]);

  it('reads every form a dependency has', () => {
    expect(dependenciesOf(two)).toEqual([
      { name: 'alone', isWorkspace: false, version: '3', path: undefined, isBare: false },
      { name: 'bytes', isWorkspace: false, version: '1.2', path: undefined, isBare: true },
      { name: 'windows', isWorkspace: false, version: '0.101', path: undefined, isBare: false },
    ]);
    expect(dependenciesOf(one)[2]).toMatchObject({ name: 'serde', isWorkspace: true });
  });

  it('puts into the root what more than one crate takes, at the narrower version, and leaves the rest', () => {
    expect(apart).toEqual([]);
    expect(shared.has('alone')).toBe(false);
    expect(shared.get('bytes')).toMatchObject({ version: '1.2', isBare: true });
    expect(shared.get('windows')).toMatchObject({ version: '0.101' });
    expect(withShared('[workspace.dependencies]\nkangentic-a = { path = "crates/a" }\n\nserde = "1"\nurl = "2"\n\n# Tests only.\nx = "1"\n', shared))
      .toBe('[workspace.dependencies]\nkangentic-a = { path = "crates/a" }\nkangentic-two = { path = "crates/two", default-features = false }\n\nbytes = { version = "1.2", default-features = false }\nserde = "1"\nurl = "2"\nwindows = "0.101"\n\n# Tests only.\nx = "1"\n');
  });

  it('gives each crate the features it had, the default ones too', () => {
    expect(takeFromWorkspace(one, shared)).toContain('bytes = { workspace = true, features = ["default"] }\nkangentic-two = { workspace = true, features = ["default"] }\nserde.workspace = true\nwindows = { version = "0.62", features = ["A"] }\n');
    expect(takeFromWorkspace(two, shared)).toBe('[package]\nname = "kangentic-two"\n\n[dependencies]\nalone = "3"\nbytes = { workspace = true, features = [\n    "std",\n] }\n\n[target.\'cfg(windows)\'.dependencies.windows]\nworkspace = true\noptional = true\nfeatures = ["B"]\n');
    expect(takeFromWorkspace(three, shared)).toBe('[dev-dependencies]\nkangentic-two.workspace = true\nwindows.workspace = true\n');
  });

  it('leaves a row that asks for a newer version, or for no default features, when the root does not', () => {
    const rows = ['serde = "1.5"', 'serde = "=1.0.9"', 'serde = { version = "1", default-features = false }'];
    for (const row of rows) expect(takeFromWorkspace(`[dependencies]\n${row}\n`, shared)).toBe(`[dependencies]\n${row}\n`);
  });

  it('knows which versions go together', () => {
    expect([goTogether('1', '1.2.3'), goTogether('=0.3.97', '0.3'), goTogether('0.62', '0.101'), goTogether('1', '2')]).toEqual([true, true, false, false]);
  });
});

describe('manifests', () => {
  it('sorts rows with the comments above them, and leaves a group whose head would move', () => {
    expect(['b10', 'b9', 'serde_json', 'serde-x', 'serde', 'a'].sort(versionOrder)).toEqual(['a', 'b9', 'b10', 'serde', 'serde_json', 'serde-x']);
    expect(sortRows(['b = "1"', '# about a', 'a = "1"'])).toEqual({ lines: ['# about a', 'a = "1"', 'b = "1"'], isLeft: false });
    expect(sortRows(['# about both', 'b = "1"', 'a = "1"'])).toEqual({ lines: ['# about both', 'b = "1"', 'a = "1"'], isLeft: true });
    expect(sortRows(['# about all', 'a = "1"', 'c = "1"', 'b = "1"']).lines).toEqual(['# about all', 'a = "1"', 'b = "1"', 'c = "1"']);
  });

  it('gives a manifest the order and form of the Style Guide, and a second time changes nothing', () => {
    const long = Array.from({ length: 6 }, (unused, index) => `"Win32_System_Something${index}"`);
    const text = `[package]\nname = "x"\ndescription = "y"\nversion.workspace = true\nbuild = "build.rs"\n\n# The page.\n[dependencies]\nb = { version = "1", features = [\n  "one",\n  "two",\n] }\na = "1"\n\n[target.'cfg(windows)'.dependencies]\nwindows = { version = "0.101", features = [${long.join(', ')}] }\n`;
    const formed = formManifest(text);
    expect(formed).toBe(`[package]\nname = "x"\nversion.workspace = true\nbuild = "build.rs"\ndescription = "y"\n\n# The page.\n[dependencies]\na = "1"\nb = { version = "1", features = ["one", "two"] }\n\n[target.'cfg(windows)'.dependencies.windows]\nversion = "0.101"\nfeatures = [\n${long.map((word) => `    ${word},\n`).join('')}]\n`);
    expect(formManifest(formed)).toBe(formed);
  });
});
