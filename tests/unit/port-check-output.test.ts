import { describe, expect, it } from 'vitest';
import { testCount, whyItFailed } from '../../scripts/port-check-output.mjs';

const COMPILER_ERROR = `   Compiling kangentic-ui-kit v0.74.0 (/repo/crates/renderer/kit)
warning: output filename collision at /repo/target/debug/examples/pages
  |
  = note: the example target \`pages\` has the same output filename
  = help: consider changing their names to be unique

error[E0046]: not all trait items implemented, missing: \`join\`
   --> crates/renderer/stores/board/tests/parts.rs:198:1
    |
198 | impl CoreLink for FakeLink {
    | ^^^^^^^^^^^^^^^^^^^^^^^^^^ missing \`join\` in implementation

For more information about this error, try \`rustc --explain E0046\`.
error: could not compile \`kangentic-ui-stores-board\` (test "recorded") due to 1 previous error
warning: build failed, waiting for other jobs to finish...
`;

const FAILED_TEST = `     Running tests/recorded.rs (target/debug/deps/recorded-1.exe)

running 2 tests
test names ... ok
test places ... FAILED

failures:

---- places stdout ----

thread 'places' panicked at crates/renderer/kit/tests/recorded.rs:12:5:
assertion failed: ${'x'.repeat(5000)}

test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out
error: test failed, to rerun pass \`-p kangentic-ui-kit --test recorded\`
`;

const why = (failures: { label: string; text: string }[], most?: number): string => whyItFailed(failures, { most, log: 'target/port-check.log' }).join('\n');

describe('port-check output', () => {
  it('takes out the colours, and the dots of passed tests under them', () => {
    const escape = String.fromCharCode(27);
    const green = (text: string): string => `${escape}[32m${text}${escape}[39m`;
    const text = why([{ label: 'unit tests', text: `${green('·')}${green('·')}\n${escape}[31mAssertionError${escape}[39m: no\n` }]);
    expect(text).toBe('\n== why it failed: unit tests\nAssertionError: no');
  });

  it('gives the reason and leaves out what was built and what passed', () => {
    const text = why([{ label: 'tests', text: FAILED_TEST }]);
    expect(text).toContain('== why it failed: tests');
    expect(text).toContain("thread 'places' panicked at crates/renderer/kit/tests/recorded.rs:12:5:");
    expect(text).toContain('error: test failed, to rerun pass');
    expect(text).not.toContain('test names ... ok');
    expect(text).not.toContain('Running');
    expect(text.length).toBeLessThan(1200);
  });

  it('gives one compiler error once, however many steps stop at it', () => {
    const text = why([{ label: 'clippy', text: COMPILER_ERROR }, { label: 'tests', text: COMPILER_ERROR }, { label: 'other tests', text: FAILED_TEST }]);
    expect(text.split('not all trait items implemented')).toHaveLength(2);
    expect(text).toContain('== why it failed: tests\nThe same as above.');
    expect(text).toContain("thread 'places' panicked");
    expect(text).not.toContain('filename collision');
    expect(text).not.toContain('same output filename');
  });

  it('keeps both ends of a long reason, and says where the rest is', () => {
    const lines = Array.from({ length: 9 }, (_, index) => `line ${index}`);
    const text = why([{ label: 'format', text: lines.join('\n') }], 4);
    expect(text).toContain('line 0\nline 1\n[5 more lines in target/port-check.log]\nline 7\nline 8');
  });

  it('counts the tests of every program that ran', () => {
    expect(testCount('test result: ok. 12 passed; 0 failed; 1 ignored; 0 measured\ntest result: ok. 30 passed; 0 failed; 0 ignored; 0 measured\n')).toBe(', 42 tests passed, 1 ignored');
    expect(testCount('port-licenses: 748 packages, every license cleared\n')).toBe('');
  });
});
