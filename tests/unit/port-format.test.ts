import { describe, expect, it } from 'vitest';
import { formatCommands } from '../../scripts/port-format.mjs';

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
});
