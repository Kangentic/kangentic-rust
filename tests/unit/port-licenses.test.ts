import { describe, expect, it } from 'vitest';
import { isCleared } from '../../scripts/port-licenses.mjs';

describe('port-licenses', () => {
  it.each([
    ['MIT', true],
    ['MIT/Apache-2.0', true],
    ['GPL-3.0-only OR MIT', true],
    ['(MIT OR Apache-2.0) AND Unicode-3.0', true],
    ['Apache-2.0 WITH LLVM-exception OR GPL-2.0-only', true],
    ['MIT AND GPL-3.0-only', false],
    ['(MIT AND GPL-3.0-only) OR AGPL-3.0-only', false],
    ['GPL-3.0-only', false],
    ['Apache-2.0 WITH Unknown-exception', false],
    ['', false],
  ])('%s', (license, cleared) => {
    expect(isCleared(license)).toBe(cleared);
  });
});
