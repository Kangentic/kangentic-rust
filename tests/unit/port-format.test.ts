import { describe, expect, it } from 'vitest';
import { checkAll, formatAll, formatCommands } from '../../scripts/port-format.mjs';

const names = Array.from({ length: 41 }, (_, index) => `crate-${index}`);
const cratesOf = (args: string[]) => args.filter((_, index) => args[index - 1] === '-p');

describe('port-format', () => {
  it('names every crate once, at most 20 in one command', () => {
    const commands = formatCommands(names);
    expect(commands.map(({ args }) => cratesOf(args).length)).toEqual([20, 20, 1]);
    expect(commands.flatMap(({ args }) => cratesOf(args))).toEqual(names);
  });

  it('writes the files, and only looks when asked to check', () => {
    expect(formatCommands(['one'])[0].args).toEqual(['fmt', '-p', 'one']);
    expect(formatCommands(['one'], { check: true })[0].args).toEqual(['fmt', '--check', '-p', 'one']);
  });

  /** Stands in for `cargo`: `bad` is not formatted until a command without --check had it. */
  function cargo(bad: string) {
    const seen = { most: 0, written: [] as string[][] };
    let running = 0;
    let isBad = true;
    const start = async (args: string[]) => {
      running += 1;
      seen.most = Math.max(seen.most, running);
      await Promise.resolve();
      running -= 1;
      const isCheck = args.includes('--check');
      if (!isCheck) seen.written.push(cratesOf(args));
      if (!args.includes(bad) || !isBad) return { isGood: true, text: '' };
      if (!isCheck) isBad = false;
      return isCheck ? { isGood: false, text: `Diff in ${bad}\n` } : { isGood: true, text: '' };
    };
    return { seen, start };
  }

  it('looks at all groups at once, and names the one that is not formatted with what it said', async () => {
    const { seen, start } = cargo('crate-20');
    expect(await checkAll(names, start)).toEqual({ text: 'Diff in crate-20\n', failed: ['format, crates 21 to 40 of 41'] });
    expect(seen).toEqual({ most: 3, written: [] });
  });

  it('writes only the groups that need it, and never two at once', async () => {
    const { seen, start } = cargo('crate-20');
    expect(await formatAll(names, start)).toEqual({ text: '', failed: [] });
    expect(seen.written).toEqual([names.slice(20, 40)]);

    // Crates of two groups can share a file. So no write may begin while another runs.
    let writing = 0;
    let mostWriting = 0;
    const allBad = async (args: string[]) => {
      if (args.includes('--check')) return { isGood: false, text: '' };
      writing += 1;
      mostWriting = Math.max(mostWriting, writing);
      await Promise.resolve();
      writing -= 1;
      return { isGood: !args.includes('crate-40'), text: '' };
    };
    expect(await formatAll(names, allBad)).toEqual({ text: '', failed: ['format, crates 41 to 41 of 41'] });
    expect(mostWriting).toBe(1);
  });
});
