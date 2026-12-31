import { describe, expect, it } from 'vitest';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { reachesEveryCrate, reachesProtocol } from '../../scripts/port-check-scope.mjs';

const real = fs.readFileSync(path.resolve(__dirname, '../../Cargo.toml'), 'utf8').replaceAll('\r\n', '\n');

function changed(from: string, to: string): string {
  expect(real).toContain(from);
  return real.replace(from, to);
}

describe('the steps for the package of the phone app', () => {
  it.each([
    'packages/protocol/src/index.ts', 'crates/protocol/src/version.rs', 'crates/protocol/fixtures/package-types.json', 'tests/unit/protocol/board-column-role-parity.test.ts',
    'scripts/port-protocol-types.mjs', 'scripts/port-record.mjs', 'scripts/port-record-standins.mjs', 'scripts/port-originals.mjs', 'scripts/port-ci/steps.mjs',
    'crates/shared/types/src/swimlanes.rs', 'package-lock.json',
  ])('run after a change of %s, which has to be there', (file) => {
    expect(fs.existsSync(path.resolve(__dirname, '../..', file))).toBe(true);
    expect(reachesProtocol(file)).toBe(true);
  });

  it.each(['packages/launcher/package.json', 'crates/shared/types/src/tasks.rs', 'crates/main/mobile-bridge/bridge/src/lib.rs', 'scripts/port-check.mjs'])('do not after one of %s', (file) => {
    expect(reachesProtocol(file)).toBe(false);
  });
});

describe('a change of the root Cargo.toml', () => {
  it.each([
    ['the same text', real],
    ['Windows line ends', real.replaceAll('\n', '\r\n')],
    ['a comment', `${real}\n# One more word.\n`],
    ['a new profile for a program that is built on its own', `${real}\n[profile.ship]\ninherits = "release"\nlto = true\n`],
    ['another value in such a profile', changed('opt-level = "s"', 'opt-level = "z"')],
    ['a new shared dependency', changed('url = "2"', 'url = "2"\nurlencoding = "2"')],
    ['a new crate', changed('    "crates/main/accounts",\n', '    "crates/main/accounts",\n    "crates/main/accounts-of-a-team",\n')],
  ])('checks only the changed crates after %s', (_name, after) => {
    expect(reachesEveryCrate(real, after)).toBe(false);
  });

  it.each([
    ['the profile the tests are built with', changed('debug = "line-tables-only"', 'debug = true')],
    ['a part of that profile', changed('[profile.dev.package."*"]\ndebug = false', '[profile.dev.package."*"]\ndebug = true')],
    ['a profile of the tests that was not there', `${real}\n[profile.test]\nopt-level = 1\n`],
    ['another version of a shared dependency', changed('regex = "1"', 'regex = "2"')],
    ['a shared dependency that is gone', changed('url = "2"\n', '')],
    ['a crate that is gone', changed('    "crates/main/accounts",\n', '')],
    ['another resolver', changed('resolver = "3"', 'resolver = "2"')],
    ['a lint', changed('todo = "deny"', 'todo = "allow"')],
    ['the edition', changed('edition = "2024"', 'edition = "2027"')],
  ])('checks every crate after %s', (_name, after) => {
    expect(reachesEveryCrate(real, after)).toBe(true);
  });
});
