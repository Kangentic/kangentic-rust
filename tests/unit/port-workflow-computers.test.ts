import { describe, it, expect } from 'vitest';
import fs from 'node:fs';
import { WORKFLOWS_DIR, readWorkflow } from './helpers/read-workflow';

// Every job runs on a standard computer of GitHub, which costs nothing in a public repo. A larger one has a name of its own and is
// billed from its first minute, also there. So a workflow writes the name out, and only a name of this list passes.
//
// The YAML is read line by line, because no YAML parser is a direct dependency. A shape the reader does not know fails, so nothing
// passes unread. Tier: Unit.

/** To add one, look in GitHub's list of the standard runners for public repositories. `-large` and `-xlarge` are never in it. */
const STANDARD = ['ubuntu-24.04', 'ubuntu-24.04-arm', 'windows-latest', 'windows-2025', 'macos-latest', 'macos-15', 'macos-26-intel'];

const workflowNames = (): string[] => fs.readdirSync(WORKFLOWS_DIR).filter((name) => /\.ya?ml$/.test(name)).sort();

interface Job { id: string; lines: string[] }

function jobsOf(source: string): Job[] {
  const lines = source.split('\n').filter((line) => !/^\s*(#.*)?$/.test(line)).map((line) => line.replace(/\s+#.*$/, ''));
  const start = lines.findIndex((line) => /^["']?jobs["']?\s*:/.test(line));
  if (start === -1 || lines[start] !== 'jobs:') throw new Error('jobs: is not written in a shape this test can read');
  const jobs: Job[] = [];
  for (const line of lines.slice(start + 1)) {
    if (/^\S/.test(line)) break;
    const header = /^ {2}(\S.*)$/.exec(line);
    if (!header) jobs.at(-1)!.lines.push(line);
    else if (/^[\w-]+:$/.test(header[1])) jobs.push({ id: header[1].slice(0, -1), lines: [] });
    else throw new Error(`${line} is no job in a shape this test can read`);
  }
  return jobs;
}

const unquoted = (text: string): string => text.trim().replace(/^(['"])(.*)\1$/, '$2');
const valuesOf = (text: string): string[] => (/^\[.*\]$/.test(text.trim()) ? text.trim().slice(1, -1).split(',') : [text]).map(unquoted);

/** What a job may run on: one name, or `matrix.os` with all its values written out in the same job. */
function computersOf({ id, lines }: Job): string[] {
  const keys = lines.flatMap((line) => { const found = /^ {4}["']?runs-on["']?\s*:(.*)$/.exec(line); return found ? [found[1].trim()] : []; });
  // A job that calls another workflow has none. Its computers are in that file, which has to be one of ours.
  const calls = lines.flatMap((line) => { const found = /^ {4}uses: (.*)$/.exec(line); return found ? [found[1]] : []; });
  if (keys.length === 0 && calls.length === 1) return calls[0].startsWith('./.github/workflows/') ? [] : [calls[0]];
  if (keys.length !== 1) return [`${id} has ${keys.length} runs-on`];
  if (keys[0] !== '${{ matrix.os }}') return [unquoted(keys[0])];
  const at = lines.indexOf('      matrix:');
  if (at === -1) return [`${id} has a matrix that is not written out`];
  const block: string[] = [];
  let isExclude = false;
  for (const line of lines.slice(at + 1)) {
    if (!/^ {8}/.test(line)) break;
    // What `exclude` names is taken away, so it brings no computer in.
    if (/^ {8}\S/.test(line)) isExclude = line === '        exclude:';
    if (!isExclude) block.push(line);
  }
  // `*name` brings in what stands somewhere else in the file.
  if (block.some((line) => line.includes('{') || /[:-]\s+\*/.test(line))) return [`${id} has a matrix that is filled in, in braces or a reference`];
  const values = block.flatMap((line) => { const found = /^ {8,}(?:-\s+)?["']?os["']?\s*:(.*)$/.exec(line); return found ? valuesOf(found[1]) : []; });
  return values.length > 0 ? values : [`${id} has no os in its matrix`];
}

const notStandard = (source: string): string[] => jobsOf(source).flatMap(computersOf).filter((name) => !STANDARD.includes(name));

describe('every workflow runs on standard computers', () => {
  it.each(workflowNames())('%s', (name) => {
    expect(notStandard(readWorkflow(name)), 'This name is not in the list of computers that cost nothing.').toEqual([]);
  });

  it('reads the names, so an empty answer means something', () => {
    const all = workflowNames().flatMap((name) => jobsOf(readWorkflow(name)).flatMap(computersOf));
    expect(all.length).toBeGreaterThan(50);
    expect([...new Set(all)].sort()).toEqual([...STANDARD].sort());
  });

  const job = (body: string): string => `on: workflow_dispatch\njobs:\n  a:\n${body}\n    steps:\n      - run: true\n`;
  const matrix = (body: string): string => job(`    runs-on: \${{ matrix.os }}\n    strategy:\n      matrix:\n${body}`);

  it.each([
    ['a larger computer', job('    runs-on: ubuntu-24.04-16core')],
    ['a larger Mac', job('    runs-on: macos-latest-xlarge')],
    ['a computer of somebody else', job('    runs-on: blacksmith-4vcpu-ubuntu-2404')],
    ['one of a list', job('    runs-on: [self-hosted, linux]')],
    ['a group of computers', job('    runs-on:\n      group: large')],
    ['a variable', job('    runs-on: ${{ vars.RUNNER }}')],
    ['an input', job("    runs-on: ${{ inputs.large && 'ubuntu-24.04-16core' || 'ubuntu-24.04' }}")],
    ['another key of the matrix', job('    runs-on: ${{ matrix.runner }}')],
    ['one more in a matrix', matrix('        os: [ubuntu-24.04, windows-2025-8core]')],
    ['one more in an include', matrix('        os: [ubuntu-24.04]\n        include:\n          - os: ubuntu-24.04-8core')],
    ['an include with more spaces', matrix('        os: [ubuntu-24.04]\n        include:\n          -   os: ubuntu-24.04-8core')],
    ['an include that is a reference', matrix('        os: [ubuntu-24.04]\n        include: *more')],
    ['an include in braces', matrix('        os: [ubuntu-24.04]\n        include:\n          - { os: ubuntu-24.04-8core }')],
    ['an include that is filled in', matrix('        os: [ubuntu-24.04]\n        include: ${{ fromJSON(inputs.more) }}')],
    ['a matrix that is filled in', job('    runs-on: ${{ matrix.os }}\n    strategy:\n      matrix: ${{ fromJSON(inputs.matrix) }}')],
    ['no computer at all', job('    timeout-minutes: 5')],
    ['a workflow of somebody else', 'on: workflow_dispatch\njobs:\n  a:\n    uses: somebody/else/.github/workflows/x.yml@main\n'],
  ])('fails on %s', (_what, source) => {
    expect(notStandard(source)).not.toEqual([]);
  });

  it.each([
    job('    runs-on: ubuntu-24.04'),
    job('    runs-on: "windows-latest" # a note'),
    matrix('        os: [ubuntu-24.04, windows-2025]\n        group: [a, b]'),
    matrix('        include:\n          - os: macos-latest\n            arch: arm64'),
  ])('takes %j', (source) => {
    expect(notStandard(source)).toEqual([]);
  });
});
