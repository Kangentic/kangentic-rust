import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';

// The stand-in core is in two places. The screen specs load the one in tests/app/screens. The example pages of the Rust
// crates, the web demo, the captures and the unit tests load the one in tests/ui, where 0.74.0 has it. When they differ,
// a screen is looked at with one core and tested with another. What only the Rust app needs goes into a file of its own.

const ROOT = path.resolve(__dirname, '..', '..');

describe('the stand-in core', () => {
  it('is the same in both places', () => {
    const read = (file: string) => fs.readFileSync(path.join(ROOT, file), 'utf8').replace(/\r\n/g, '\n');
    const isSame = read('tests/app/screens/mock-electron-api.js') === read('tests/ui/mock-electron-api.js');
    expect(isSame, 'Copy the one you changed over the other: tests/app/screens/mock-electron-api.js and tests/ui/mock-electron-api.js').toBe(true);
  });
});
