import { describe, it, expect, vi } from 'vitest';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { chosen, chosenCommands, groupSteps, linuxPackages, longestFirst, play, recordingPart, run, rustVersion } from '../../scripts/port-ci.mjs';
import { annotate, annotation } from '../../scripts/port-ci/annotate.mjs';
import { dropUnused, makeFront } from '../../scripts/port-ci/before-sccache.mjs';
import { conflictsIn } from '../../scripts/port-ci/desktop.mjs';
import { judge, main as endGate, ONLY_CHOSEN, ONLY_ON_MAIN, PLAN } from '../../scripts/port-ci/gate.mjs';
import { brokenLibraries, librarySteps, ownSteps } from '../../scripts/port-ci/libraries.mjs';
import { brokenCrates } from '../../scripts/port-ci/ours.mjs';
import { groupMemory, openMeter } from '../../scripts/port-ci/meter.mjs';
import { installPackages, keepPackages } from '../../scripts/port-ci/packages.mjs';
import { JOBS as PLANNED } from '../../scripts/port-ci/plan.mjs';
import { BUILD, keepPrograms, programFiles, putPageInside } from '../../scripts/port-ci/programs.mjs';
import { BUILDS_ITS_PAGE, isLeftOutCaseByCase, programShards, programSpecs, screenShards, screenSpecs, secondsFrom, secondsFromLog } from '../../scripts/port-ci/screens.mjs';
import { buildEnvironment, checkSteps, clippySteps, cratesIn, cratesInPart, cratesOf, GROUPS, groupOf, groupsOf, namedCrates, partOf, PROGRAMS, recordingSteps, testSteps, TOOLS_GROUP } from '../../scripts/port-ci/steps.mjs';
import { DX_VERSION, SCCACHE, TAILWIND_VERSION } from '../../scripts/port-ci/tools.mjs';
import { hasIgnored, LEFT_OUT, testsOfPart } from '../../scripts/port-box/inside.mjs';
import { EMPTY_PAGE } from '../../scripts/port-spec/build-page.mjs';
import { allSpecs, readGroups, readLeftOut, specsNamed } from '../../scripts/port-spec/files.mjs';
import { readWorkflow } from './helpers/read-workflow';

// The jobs of rust-ci.yml, and the scripts that hold what each one does. The YAML is read as text, because no YAML parser is a
// direct dependency. Tier: Unit.

const ROOT = path.resolve(__dirname, '../..');
const read = (file: string): string => fs.readFileSync(path.join(ROOT, file), 'utf8').replace(/\r\n/g, '\n');
const workflow = readWorkflow('rust-ci.yml');
const setupAction = read('.github/actions/rust-setup/action.yml');
const treeAction = read('.github/actions/tested-tree/action.yml');

interface Job { id: string; body: string; needs: string[]; condition: string }

const jobs: Job[] = workflow.slice(workflow.indexOf('\njobs:\n') + '\njobs:\n'.length)
  .replace(/^ *#.*\n/gm, '')
  .split(/\n(?= {2}[a-z][\w-]*:\n)/)
  .map((body) => ({
    id: /^\s*([\w-]+):/.exec(body)![1],
    body,
    needs: (/^ {4}needs: \[(.*)\]$/m.exec(body)?.[1] ?? '').split(', ').filter(Boolean),
    condition: /^ {4}if: (.*)$/m.exec(body)?.[1] ?? '',
  }));
const jobOf = (id: string): Job => jobs.find((job) => job.id === id)!;

/** How many jobs a matrix makes of one. */
function copiesOf({ body }: Job): number {
  const matrix = /^ {6}matrix:\n((?: {8}.*\n?)+)/m.exec(body)?.[1] ?? '';
  const listed = matrix.match(/^ {10}- /gm);
  if (listed) return listed.length;
  return [...matrix.matchAll(/^ {8}\w+: \[(.*)\]$/gm)].reduce((total, [, values]) => total * values.split(',').length, 1);
}

const setup = read('scripts/port-box/setup.sh');

const crate = (folder: string, more: Partial<ReturnType<typeof cratesOf>[number]> = {}) => ({
  name: `kangentic-${folder.split('/').slice(1).join('-')}`, folder, drawsScreens: false, runsInPage: false, hasLibrary: true, testPrograms: 1, examples: [] as string[], dependsOn: [] as string[], pageIsBuiltFrom: [] as string[], ...more,
});
const CRATES = [
  crate('crates/app', { drawsScreens: true, examples: ['page'] }),
  crate('crates/renderer/board', { drawsScreens: true }),
  crate('crates/main/git/core', { examples: ['helper'] }),
  crate('crates/shared/types', { runsInPage: true }),
  crate('crates/new-part'),
];

describe('the answers of the compiler', () => {
  const since = Date.now() - 60_000;
  function folderWith(answers: Record<string, number>): string {
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-ci-answers-'));
    for (const [name, time] of Object.entries(answers)) {
      fs.mkdirSync(path.join(folder, name[0]), { recursive: true });
      fs.writeFileSync(path.join(folder, name[0], name), name);
      fs.utimesSync(path.join(folder, name[0], name), new Date(time), new Date(time));
    }
    return folder;
  }

  it('that no build of this job used are not saved again', () => {
    const folder = folderWith({ used: since + 1000, old: since - 1000, older: since - 90_000 });
    expect(dropUnused(folder, since)).toEqual({ kept: 1, dropped: 2 });
    expect(fs.existsSync(path.join(folder, 'u', 'used'))).toBe(true);
    expect(fs.existsSync(path.join(folder, 'o', 'old'))).toBe(false);
    fs.rmSync(folder, { recursive: true, force: true });
  });

  it('stay when none was used or nobody knows the time, and the job fails', () => {
    const folder = folderWith({ old: since - 1000 });
    expect(() => dropUnused(folder, since)).toThrow('No answer was used');
    expect(() => dropUnused(folder, Number(undefined))).toThrow('since when');
    expect(fs.existsSync(path.join(folder, 'o', 'old'))).toBe(true);
    fs.rmSync(folder, { recursive: true, force: true });
  });

  it('are asked for without what says only how Cargo was called, and not at all when the words are in a file', () => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'port-ci-front-'));
    fs.mkdirSync(path.join(root, 'scripts', 'port-ci'), { recursive: true });
    fs.copyFileSync(path.join(ROOT, 'scripts/port-ci/before-sccache.rs'), path.join(root, 'scripts', 'port-ci', 'before-sccache.rs'));
    const front = makeFront(root);
    const says = path.join(root, 'says.mjs');
    fs.writeFileSync(says, 'console.log(JSON.stringify([process.argv.slice(2), Object.keys(process.env).filter((name) => name.startsWith("CARGO_T"))]));');
    const cargo = { CARGO_TERM_COLOR: 'always', CARGO_TARGET_TMPDIR: 'x' };
    const ask = (keeper: string, words: string[]) => spawnSync(front, words, { encoding: 'utf8', env: { ...process.env, ...cargo, PORT_CI_SCCACHE: keeper } });
    // Node stands for sccache, and then for the compiler.
    expect(JSON.parse(ask(process.execPath, [says, '--test']).stdout)).toEqual([['--test'], ['CARGO_TARGET_TMPDIR']]);
    const noKeeper = path.join(root, 'no-such-program');
    expect(JSON.parse(ask(noKeeper, [process.execPath, says, '@words']).stdout)[0]).toEqual(['@words']);
    expect(ask(noKeeper, [process.execPath, says, 'words']).status).not.toBe(0);
    fs.rmSync(root, { recursive: true, force: true });
  }, 60_000);

  it('are looked through before each save', () => {
    const saves = jobs.filter(({ body }) => /cache\/save@[\s\S]*path: dist\/port-ci\/sccache/.test(body));
    expect(saves.map(({ id }) => id)).toEqual(['libraries', 'kept-pages']);
    for (const { body } of saves) expect(body).toMatch(/run: node scripts\/port-ci\.mjs drop-unused\n {6}- name: Save what the compiler answered\n/);
  });
});

describe('the Linux packages', () => {
  const withFolder = (names: string[], look: (folder: string) => void): void => {
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-ci-packages-'));
    for (const name of names) fs.writeFileSync(path.join(folder, name), name);
    look(folder);
    fs.rmSync(folder, { recursive: true, force: true });
  };
  /** Answers each command by what is in it, and remembers them. */
  const answering = (fails: (text: string) => boolean) => {
    const asked: string[] = [];
    return { asked, run: (command: string[]): number => (asked.push(command.join(' ')), fails(command.join(' ')) ? 1 : 0) };
  };

  it('come from the cache, and then nothing is fetched', () => withFolder(['xvfb.deb', 'notes.txt'], (folder) => {
    const { asked, run: answer } = answering(() => false);
    expect(installPackages(['xvfb'], folder, answer)).toBe('1 from the cache');
    expect(asked).toHaveLength(1);
    // It may ask no server and has a limit, because one job stood there for half an hour.
    expect(asked[0]).toMatch(/^timeout -k 5 \d+ apt-get install .*--no-download .*xvfb\.deb$/);
  }));

  it('are tried once more when they took too long, and what was cut off is finished first', () => withFolder(['xvfb.deb'], (folder) => {
    let tries = 0;
    const { asked, run: answer } = answering((text) => text.startsWith('timeout ') && ++tries === 1);
    expect(installPackages(['xvfb'], folder, answer)).toBe('1 from the cache');
    expect(asked[1]).toBe('dpkg --configure -a');
    expect(asked[2]).toBe(asked[0]);
    expect(asked).toHaveLength(3);
  }));

  it('are fetched when none is kept or the kept ones do not fit, and leave out a server that is slow', () => withFolder(['old.deb'], (folder) => {
    let isSlow = true;
    const { asked, run: answer } = answering((text) => {
      if (text.startsWith('sed ')) isSlow = false;
      return text.includes('old.deb') || (text.startsWith('timeout ') && isSlow);
    });
    expect(installPackages(['xvfb'], folder, answer)).toBe('fetched');
    expect(asked.find((text) => text.startsWith('timeout ') && !text.includes('old.deb'))).toContain('apt-get update');
    expect(asked.filter((text) => text.startsWith('sed '))).toEqual(['sed -i /azure/d /etc/apt/apt-mirrors.txt']);
    expect(asked.at(-1)).toMatch(/^apt-get install .* xvfb$/);
  }));

  it('fail the job when no server gives them, and an empty folder is never kept', () => withFolder([], (folder) => {
    const nothing = answering((text) => text.startsWith('timeout '));
    expect(() => installPackages(['xvfb'], folder, nothing.run)).toThrow('failed 3 times');
    expect(() => keepPackages(['xvfb'], folder, () => 0, path.join(folder, 'none'))).toThrow('empty cache');
  }));

  it('are kept with all that was fetched for them', () => withFolder(['xvfb.deb', 'libx.deb', 'lock'], (fetched) => {
    const folder = path.join(fetched, 'kept');
    expect(keepPackages(['xvfb'], folder, () => 0, fetched)).toBe(2);
    expect(fs.readdirSync(folder).sort()).toEqual(['libx.deb', 'xvfb.deb']);
  }));
});

describe('the workflow file', () => {
  it('is read whole', () => {
    expect(jobs.map(({ id }) => id)).toEqual([
      'plan', 'libraries', 'kept-pages', 'kept-image', 'checks', 'clippy', 'tests', 'recordings', 'page', 'programs', 'canvas-page', 'canvases', 'screens', 'container', 'end-to-end',
      'chosen-linux', 'chosen-windows', 'gate',
    ]);
    expect(copiesOf(jobOf('tests'))).toBe(15);
    expect(copiesOf(jobOf('clippy'))).toBe(2);
  });

  it('names each action of others by its full hash', () => {
    const used = [workflow, setupAction, treeAction].flatMap((text) => [...text.matchAll(/uses: (\S+)/g)].map((match) => match[1]));
    expect(used.length).toBeGreaterThan(15);
    expect(used.filter((name) => !name.startsWith('./') && !/^[\w-]+\/[\w./-]+@[0-9a-f]{40}$/.test(name))).toEqual([]);
  });

  it('has a token that only reads, and no secret', () => {
    expect(workflow).toMatch(/^ *contents: read$/m);
    // Whatever it is that somebody may write.
    expect(`${workflow}${setupAction}${treeAction}`).not.toMatch(/: *["']?write(-all)?["']?\s*$/m);
    expect(workflow).toMatch(/^permissions:\n {2}contents: read\n\S*\n?/m);
    expect(`${workflow}${setupAction}`).not.toMatch(/\bsecrets\b/);
    // The comment says why it is never used, so only a key counts.
    expect(workflow).not.toMatch(/^\s*pull_request_target:/m);
  });

  it('hands what a person typed to a command as a variable, never as its text', () => {
    const commands = [workflow, setupAction].flatMap((text) => [...text.matchAll(/^ *(?:- )?run: (?:[|>][+-]?\n((?: {8,}.*\n)+)|(.*))$/gm)].map((match) => match[1] ?? match[2]));
    expect(commands.length).toBeGreaterThan(15);
    expect(commands.filter((command) => /\$\{\{(?! matrix\.)/.test(command))).toEqual([]);
  });

  it('gives each job a time limit and a fixed system', () => {
    for (const { id, body } of jobs) {
      expect(body, `${id} has no time limit`).toMatch(/^ {4}timeout-minutes: \d+$/m);
      expect(body, `${id} runs on a system that changes by itself`).toMatch(/^ {4}runs-on: (ubuntu-24\.04|windows-2025|\$\{\{ matrix\.os \}\})$/m);
    }
  });

  it('gives the setup only inputs that it has, and each of them once', () => {
    // GitHub refuses the whole action when a name is there twice, and only says so when a job runs.
    const names = [...setupAction.slice(0, setupAction.indexOf('\nruns:')).matchAll(/^ {2}([\w-]+):$/gm)].map((match) => match[1]);
    expect(names.length).toBeGreaterThan(7);
    expect(new Set(names).size).toBe(names.length);
    const given = [...workflow.matchAll(/uses: \.\/\.github\/actions\/rust-setup\n +with:\n((?: {10}.*\n)+)/g)].flatMap((match) => [...match[1].matchAll(/^ {10}([\w-]+):/gm)].map((one) => one[1]));
    expect(given.length).toBeGreaterThan(20);
    expect(given.filter((name) => !names.includes(name))).toEqual([]);
  });

  it('says in its head how many jobs run at once', () => {
    const onPullRequest = jobs.filter(({ id }) => ![PLAN, ...ONLY_ON_MAIN, ...ONLY_CHOSEN, 'gate'].includes(id));
    const count = (those: Job[]): number => those.reduce((total, job) => total + copiesOf(job), 0);
    const first = onPullRequest.filter(({ needs }) => needs.every((id) => id === PLAN));
    const [, together, later, account] = /^# Jobs at once: (\d+) start together, and (\d+) more wait .* The account has (\d+) /m.exec(workflow)!.map(Number);
    expect([count(first), count(onPullRequest) - count(first)]).toEqual([together, later]);
    // Those that wait for a page begin when the short ones of the others are over.
    expect(together * 2, 'the first jobs of two pull requests no longer fit').toBeLessThanOrEqual(account);
    expect(together + later, 'one pull request leaves no room for another').toBeLessThanOrEqual(50);
  });

  it('runs every job after a skipped one all the same', () => {
    // GitHub skips a job when any before it was skipped, unless its condition asks for a status.
    const after = jobs.filter(({ needs }) => needs.length > 0);
    expect(after.length).toBeGreaterThan(7);
    for (const { id, condition, needs } of after) {
      expect(condition, id).toMatch(/!cancelled\(\)|always\(\)/);
      if (id === 'gate') continue;
      expect(condition, id).toContain(`contains(needs.plan.outputs.jobs, '"${id}"')`);
      for (const other of needs.filter((name) => name !== PLAN)) expect(condition, id).toContain(`needs.${other}.result == 'success'`);
    }
  });

  it('has a job for each name that the first one can ask for, and no other', () => {
    expect([...PLANNED].sort()).toEqual(jobs.map(({ id }) => id).filter((id) => ![PLAN, ...ONLY_ON_MAIN, ...ONLY_CHOSEN, 'gate'].includes(id)).sort());
  });

  it('hands the chosen crates to the jobs that take them', () => {
    for (const id of ['clippy', 'tests', 'recordings']) expect(jobOf(id).body, id).toContain('CRATES: ${{ needs.plan.outputs.crates }}');
    expect(workflow.match(/CRATES: /g)).toHaveLength(3);
  });

  it('reads the cache under the name that main saved it with', () => {
    for (const [kind, times, taken] of [['rust-libraries', 1, 1], ['rust-ours', 2, 2], ['port-box-image', 1, 1]] as const) {
      const files = (text: string): string[] => [...text.matchAll(new RegExp(`^ *key: ${kind}-.*?(hashFiles\\(.*\\))`, 'gm'))].map((match) => match[1]);
      expect(files(workflow), kind).toHaveLength(times);
      expect(files(setupAction), kind).toHaveLength(taken);
      expect(new Set([...files(workflow), ...files(setupAction)]).size, kind).toBe(1);
      for (const [, name] of files(setupAction)[0].matchAll(/'([^']+)'/g)) expect(fs.existsSync(path.join(ROOT, name.replace(/\*.*$/, ''))), name).toBe(true);
    }
    // And of the same folders, which are part of the name for GitHub.
    const folders = [...`${workflow}\n${setupAction}`.matchAll(/^ *path: \|\n((?: +[~/\w].*\n)+?)(?= +(?:key|restore-keys):)/gm)].map((match) => match[1].replace(/^ +/gm, ''));
    expect(folders).toHaveLength(3);
    expect(new Set(folders).size).toBe(1);
    const ofOurs = [...`${workflow}\n${setupAction}`.matchAll(/^ *path: (\S+)\n *key: (?:rust-ours|\$\{\{ steps\.ours)/gm)].map((match) => match[1]);
    expect(ofOurs).toHaveLength(6);
    expect(new Set(ofOurs).size).toBe(1);
  });

  it('takes under each name only what a job of main keeps under it', () => {
    const kept = ['ubuntu-24.04', 'windows-2025', 'pages', '$' + '{{ matrix.os }}'];
    const taken = [...workflow.matchAll(/^ {10}(?:ours|ours-too|libraries): (.*)$/gm)].map((match) => match[1]).filter((name) => !name.includes('steps.cache') && !name.includes('inputs.'));
    expect(taken.length).toBeGreaterThan(8);
    expect(taken.filter((name) => !kept.includes(name))).toEqual([]);
  });

  it('gives the container a folder without the token of GitHub', () => {
    for (const id of ['container', 'end-to-end']) expect(jobOf(id).body, id).toContain('persist-credentials: false');
  });

  it('saves a cache on main only', () => {
    expect(jobs.filter(({ body }) => /cache\/save@|uses: actions\/cache@/.test(body)).map(({ id }) => id)).toEqual(ONLY_ON_MAIN);
    expect(setupAction).not.toContain('cache/save@');
  });
});

describe('the check that a merge needs', () => {
  const gate = jobOf('gate');

  it('waits for every other job', () => {
    expect([...gate.needs].sort()).toEqual(jobs.map(({ id }) => id).filter((id) => id !== 'gate').sort());
    expect(gate.condition).toBe('${{ always() }}');
  });

  it('has the name that tested-tree looks for, and another one for a run by hand', () => {
    expect(gate.body).toContain("name: ${{ github.event_name != 'workflow_dispatch' && 'Rust app' || inputs.run == 'everything' && 'Everything, by hand' || 'Chosen part only' }}");
    expect(/^ {10}required: (.*)$/m.exec(jobOf(PLAN).body)?.[1]).toBe('Rust app');
  });

  it('knows which jobs do not always run', () => {
    // By hand they fill the caches of that branch, which no other one sees.
    for (const id of ONLY_ON_MAIN) expect(jobOf(id).condition, id).toBe("github.event_name == 'push' || inputs.run == 'caches'");
    for (const id of ONLY_CHOSEN) expect(jobOf(id).condition).toContain("github.event_name == 'workflow_dispatch'");
  });

  type Results = Record<string, { result: string; outputs?: { jobs?: string } }>;
  /** A run that was asked for these jobs, in which each ended as it should but for `changed`. */
  const results = (changed: Record<string, string> = {}, planned: string[] = PLANNED): Results => ({
    ...Object.fromEntries(gate.needs.map((id) => [id, { result: changed[id] ?? (planned.includes(id) ? 'success' : 'skipped') }])),
    [PLAN]: { result: changed[PLAN] ?? 'success', outputs: { jobs: JSON.stringify(planned) } },
  });
  const isGreen = (needs: Results, isChosen = false): boolean => judge(needs, { isChosen }).isGreen;

  it('is green when all jobs of a pull request are', () => {
    expect(isGreen(results())).toBe(true);
  });

  it.each(['failure', 'cancelled', 'skipped'])('is red when a job ended as %s', (result) => {
    for (const id of [PLAN, ...PLANNED]) expect(isGreen(results({ [id]: result })), id).toBe(false);
  });

  it('takes a skipped job for a passed one only when the first job left it out', () => {
    expect(isGreen(results({}, ['checks']))).toBe(true);
    expect(isGreen(results({}, []))).toBe(true);
    expect(isGreen(results({ checks: 'skipped' }, ['checks']))).toBe(false);
    expect(isGreen(results({ clippy: 'failure' }, ['checks']))).toBe(false);
    expect(isGreen(results({}, ['checks', 'no-such-job']))).toBe(false);
  });

  it.each([undefined, '', '{}', 'clippy'])('is red when the first job answered %j', (answer) => {
    expect(isGreen({ ...results(), [PLAN]: { result: 'success', outputs: { jobs: answer } } })).toBe(false);
  });

  it('ends on the status that GitHub reads', () => {
    const print = vi.spyOn(console, 'log').mockImplementation(() => undefined);
    try {
      const status = (needs: Results, chosenPart = 'false'): number => endGate({ NEEDS: JSON.stringify(needs), CHOSEN: chosenPart });
      expect(status(results())).toBe(0);
      expect(status(results({ clippy: 'failure' }))).toBe(1);
      expect(status(results({}, []), 'true')).toBe(1);
      expect(status(results({ 'chosen-linux': 'success' }, []), 'true')).toBe(0);
      expect(endGate({})).toBe(1);
    } finally {
      print.mockRestore();
    }
    expect(gate.body).toContain('NEEDS: ${{ toJSON(needs) }}');
    expect(gate.body).toContain("CHOSEN: ${{ github.event_name == 'workflow_dispatch' && inputs.run != 'everything' }}");
  });

  it('judges a run for a part by that part', () => {
    expect(isGreen(results({}, []), true)).toBe(false);
    expect(isGreen(results({ 'chosen-linux': 'success' }, []), true)).toBe(true);
    expect(isGreen(results({ 'chosen-linux': 'success', 'chosen-windows': 'failure' }, []), true)).toBe(false);
    // Somebody asked for the caches.
    expect(isGreen(results(Object.fromEntries(ONLY_ON_MAIN.map((id) => [id, 'success'])), []), true)).toBe(true);
    expect(isGreen(results({ ...Object.fromEntries(ONLY_ON_MAIN.map((id) => [id, 'success'])), libraries: 'failure' }, []), true)).toBe(false);
  });

  it('leaves the name of the commit it was green on, for the next run of the pull request', () => {
    expect(gate.body).toMatch(/if: github\.event_name == 'pull_request'\n +uses: actions\/upload-artifact@.*\n +with:\n +name: tested-\$\{\{ github\.sha \}\}/);
    // A step after one that failed does not run, so a red check leaves no name.
    expect(gate.body.indexOf('run: node scripts/port-ci/gate.mjs')).toBeLessThan(gate.body.indexOf('name: tested-'));
    expect(gate.body.match(/ if: /g)).toHaveLength(2);
  });
});

describe('the groups of crates', () => {
  it('hold each crate once, a new one too', () => {
    expect(groupsOf(CRATES).flat().map(({ name }) => name).sort()).toEqual(CRATES.map(({ name }) => name).sort());
    expect(groupOf('crates/new-part')).toBe('core');
    expect(groupOf('crates/application')).toBe('core');
    expect(groupOf('crates/app')).toBe('screens');
  });

  it('know of each crate what its steps ask', () => {
    const target = (kind: string, name: string, more = {}) => ({ kind: [kind], name, ...more });
    const member = (folder: string, dependencies: string[], targets: object[]) => ({
      name: folder, manifest_path: `C:\\work\\crates\\${folder}\\Cargo.toml`, dependencies: dependencies.map((name) => ({ name })), targets,
    });
    const [screen, tool] = cratesOf([
      member('board', ['dioxus'], [target('lib', 'board'), target('example', 'page')]),
      member('tool', ['serde'], [target('bin', 'tool'), target('example', 'helper'), target('example', 'bench', { 'required-features': ['bench'] })]),
    ], 'C:\\work');
    expect(screen).toMatchObject({ name: 'board', folder: 'crates/board', drawsScreens: true, hasLibrary: true, examples: ['page'] });
    expect(tool).toMatchObject({ folder: 'crates/tool', drawsScreens: false, hasLibrary: false, examples: ['helper'], otherExamples: ['bench'] });
  });

  it('are those of the workflow', () => {
    const played = [...jobOf('tests').body.matchAll(/^ {10}- os: (\S+)\n {12}group: (\w+)\n {12}part: (\d+)\/(\d+)$/gm)].map((match) => match.slice(1));
    expect(played).toHaveLength(copiesOf(jobOf('tests')));
    for (const system of ['ubuntu-24.04', 'windows-2025']) {
      for (const group of [...Object.keys(GROUPS), TOOLS_GROUP]) {
        // Each part once, and all of them. A part that no job plays is a crate that nobody tests.
        const parts = played.filter(([os, name]) => os === system && name === group);
        expect(parts.map(([, , index]) => Number(index)), `${system} ${group}`).toEqual(Array.from({ length: Number(parts[0]?.[3] ?? 1) }, (_, index) => index + 1));
        expect(new Set(parts.map((one) => one[3])).size).toBe(1);
      }
    }
    expect(() => cratesIn('app', CRATES)).toThrow(/There are screens, core/);
  });

  it('are cut into parts that hold each crate once, the slow ones apart', () => {
    const names = (part: string, known = {}): string[] => cratesInPart(CRATES, part, known).map(({ name }) => name);
    const three = ['1/3', '2/3', '3/3'].flatMap((part) => names(part));
    expect([...three].sort()).toEqual(CRATES.map(({ name }) => name).sort());
    expect(names('1/1')).toHaveLength(CRATES.length);
    expect(names('1/2', { ...Object.fromEntries(CRATES.map(({ name }) => [name, 1])), 'kangentic-app': 100 })).toEqual(['kangentic-app']);
    expect(() => names('4/3')).toThrow('outside 1 to 3');
    // One that is not known weighs as much as the average, and not nothing.
    expect(partOf(['a', 'b', 'c'], '1/2', { a: 10, b: 10 })).toEqual(['a', 'c']);
  });

  it('name folders that are there', () => {
    for (const folder of Object.values(GROUPS).flat()) expect(fs.existsSync(path.join(ROOT, folder)), folder).toBe(true);
  });
});

describe('the commands of a job', () => {
  const words = ({ args }: { args: string[] }): string => args.join(' ');

  it('never start a test that starts agents or ends processes', () => {
    const all = [...groupsOf(CRATES).flatMap((group) => testSteps(group)), ...recordingSteps(CRATES, () => true, 'win32'), ...clippySteps(CRATES), ...checkSteps(CRATES, ['port-a.test.ts']), ...librarySteps(CRATES, 'linux')];
    expect(all.length).toBeGreaterThan(15);
    expect(all.map(words).filter((text) => /--(include-)?ignored/.test(text))).toEqual([]);
  });

  it('build the examples of a crate without screens, and stop when nothing compiles', () => {
    const steps = testSteps(CRATES);
    expect(steps[0].stopsTheRest).toBe(true);
    expect(steps.map(words).filter((text) => text.includes('--example '))).toEqual([expect.stringContaining('--example helper')]);
    expect(steps.map(words).join('\n')).not.toContain('--example page');
    // Two of one name would be written to the same file at the same time, which Windows refuses.
    const twins = [false, true].map((drawsScreens) => ['a', 'b'].map((name) => crate(`crates/libraries/${name}`, { examples: ['page', name], drawsScreens: drawsScreens && name === 'b' })));
    const asked = twins.map((those) => testSteps(those).map(words).find((text) => text.includes('--example ')));
    expect(asked[0]).toMatch(/ --example a --example b$/);
    expect(asked[1]).toMatch(/ --example a$/);
    // One of them can ask for a feature that its crate has by itself. Then Cargo builds that one too.
    const withFeature = [crate('crates/libraries/a', { examples: ['page', 'a'] }), crate('crates/libraries/b', { otherExamples: ['page'] })];
    expect(testSteps(withFeature).map(words).find((text) => text.includes('--example '))).toMatch(/ --example a$/);
    expect(() => testSteps([])).toThrow();
  });

  it('play the recordings where they were made, under a home that none of them names', () => {
    expect(recordingSteps(CRATES, () => true, 'linux')).toEqual([]);
    const recordings = recordingSteps([CRATES[2]], () => true, 'win32');
    expect(recordings).toHaveLength(1);
    expect(recordings[0].args).toEqual(['scripts/port-record.mjs', 'crates/main/git/core/fixtures/record.ts', '--check']);
    expect(recordings[0].environment.HOME).toBe(recordings[0].environment.USERPROFILE);
    expect(path.basename(recordings[0].environment.HOME)).toBe('port-ci-nobody');
  });

  it('play each recording in one part, and only those of the named crates', () => {
    const part = (which: string, names: string[] = []): string[] => recordingPart(which, names, CRATES, { hasRecorderFor: () => true, platform: 'win32' }).map(words);
    const both = [...part('1/2'), ...part('2/2')];
    expect([...both].sort()).toEqual(recordingSteps(CRATES, () => true, 'win32').map(words).sort());
    expect(new Set(both).size).toBe(CRATES.length);
    expect([...part('1/2', ['app']), ...part('2/2', ['app'])]).toEqual([expect.stringContaining('crates/app/fixtures/record.ts')]);
    expect(jobOf('recordings').body).toMatch(/part: \[1, 2, 3\][\s\S]*matrix\.part \}\}\/3\n/);
  });

  it('begin with the longest recording, and with one that nobody has timed', () => {
    const steps = ['a', 'b', 'c', 'd'].map((name) => ({ label: `recordings of ${name}` }));
    expect(longestFirst(steps, { a: 1, b: 200, d: 30 }).map(({ label }) => label.slice(-1))).toEqual(['c', 'b', 'd', 'a']);
  });

  it('take the tests of the scripts and the workflows, and none of the frozen app', () => {
    const steps = checkSteps(CRATES, ['port-ci.test.ts', 'ci-workflow-hygiene.test.ts', 'board-store.test.ts', 'port-notes.md']);
    const tests = steps.at(-1)!.args.filter((word: string) => word.startsWith('tests/'));
    expect(tests).toEqual(['tests/unit/port-ci.test.ts', 'tests/unit/ci-workflow-hygiene.test.ts']);
  });

  it('build without what only a quick rebuild needs, and let a caller change that', () => {
    expect(buildEnvironment({})).toMatchObject({ CARGO_INCREMENTAL: '0', CARGO_PROFILE_DEV_DEBUG: '0' });
    expect(buildEnvironment({ CARGO_BUILD_JOBS: '2' }).CARGO_BUILD_JOBS).toBe('2');
    expect(buildEnvironment({}, 'win32')).toHaveProperty('CARGO_PROFILE_DEV_STRIP', 'debuginfo');
    expect(buildEnvironment({}, 'linux')).not.toHaveProperty('CARGO_PROFILE_DEV_STRIP');
  });

  it('look with clippy at the chosen crates only, on the page too', () => {
    expect(clippySteps(CRATES).map(words)[0]).toContain('--workspace');
    const board = clippySteps(CRATES, [CRATES[1]]).map(words);
    expect(board).toHaveLength(3);
    expect(board.every((text) => text.includes('-p kangentic-renderer-board') && !text.includes('--workspace'))).toBe(true);
    expect(clippySteps(CRATES, [CRATES[2]])).toHaveLength(1);
    expect(clippySteps(CRATES, [CRATES[0]])).toHaveLength(5);
    const parts = /part: \[(.*)\]/.exec(jobOf('clippy').body)![1].split(', ');
    expect(parts.flatMap((part) => clippySteps(CRATES, CRATES, part)).map(words)).toEqual(clippySteps(CRATES).map(words));
    expect(clippySteps(CRATES, [CRATES[2]], 'page')).toEqual([]);
    expect(() => clippySteps(CRATES, CRATES, 'pages')).toThrow('programs and page');
  });

  it('leave out the crates that nobody named, and give a group without any of them nothing to do', () => {
    const named = (group: string, names: string[]): string[] => groupSteps(group, names, CRATES).map(words);
    expect(named('core', ['main-git-core'])[0]).toContain('-p kangentic-main-git-core');
    expect(named('core', ['main-git-core'])[0]).not.toContain('kangentic-app');
    expect(named('screens', ['main-git-core'])).toEqual([]);
    expect(named('screens', []).length).toBeGreaterThan(0);
    expect(() => named('core', ['nothing'])).toThrow('There is no crate nothing');
  });

  it('play the app with its tools for developers in a group of its own', () => {
    const named = (group: string, names: string[]): string[] => groupSteps(group, names, CRATES).map(words);
    expect(named('screens', []).join('\n')).not.toContain('devtools');
    expect(named(TOOLS_GROUP, [])).toEqual([expect.stringMatching(/^test .*devtools --tests/)]);
    expect(named(TOOLS_GROUP, ['app'])).toHaveLength(1);
    expect(named(TOOLS_GROUP, ['main-git-core'])).toEqual([]);
  });

  it('give a chosen crate to one part of its group', () => {
    const parts = ['1/2', '2/2'].map((part) => groupSteps('core', ['main-git-core'], CRATES, { part }));
    expect(parts.filter((steps) => steps.length > 0)).toHaveLength(1);
  });

  it('give Git a name for the commits of the tests', () => {
    expect(Object.keys(checkSteps(CRATES, ['port-ci.test.ts']).at(-1)!.environment)).toEqual(expect.arrayContaining(['GIT_AUTHOR_EMAIL', 'GIT_COMMITTER_EMAIL']));
  });

  it('find a crate by its name and by its folder', () => {
    expect(namedCrates(['main-git-core', 'crates/app', 'renderer/board'], CRATES).map(({ folder }) => folder)).toEqual(['crates/main/git/core', 'crates/app', 'crates/renderer/board']);
    expect(() => namedCrates(['nothing'], CRATES)).toThrow('There is no crate nothing');
    expect(() => namedCrates([], CRATES)).toThrow();
  });
});

describe('what a person asks for', () => {
  it('becomes a command', () => {
    expect(chosenCommands({ RUN: 'crates', NAMES: ' git-core  app ' })).toEqual([['scripts/port-ci.mjs', 'crates', 'git-core', 'app']]);
    expect(chosenCommands({ RUN: 'container', NAMES: 'a b' })).toEqual([['scripts/port-box.mjs', 'ignored', 'a'], ['scripts/port-box.mjs', 'ignored', 'b']]);
    expect(chosenCommands({ RUN: 'end-to-end' })).toEqual([['scripts/port-box.mjs', 'specs', 'end-to-end']]);
  });

  it.each(['--ignored', 'a;b', '$(id)', '-x', 'a --config=x'])('refuses %j, which is no name', (names) => {
    expect(() => chosenCommands({ RUN: 'crates', NAMES: names })).toThrow(/is no name/);
  });

  it('refuses a kind it does not know', () => {
    expect(() => chosenCommands({ RUN: 'everything' })).toThrow();
  });

  it('fails when any of its commands did, and runs them all', () => {
    const ran: string[] = [];
    const ending = (...statuses: (number | null)[]) => (args: string[]): number | null => {
      ran.push(args.at(-1)!);
      return statuses[ran.length - 1];
    };
    expect(chosen({ RUN: 'container', NAMES: 'a b' }, ending(1, 0))).toBe(1);
    expect(ran.splice(0)).toEqual(['a', 'b']);
    expect(chosen({ RUN: 'container', NAMES: 'a b' }, ending(0, null))).toBe(1);
    ran.length = 0;
    expect(chosen({ RUN: 'container', NAMES: 'a b' }, ending(0, 0))).toBe(0);
  });

  it.each(['crates', 'screens'])('says of %s that it needs a name', (what) => {
    expect(/description: '(Crates or files.*)'/.exec(workflow)![1]).toContain('Crates and screens need at least one');
    expect(chosenCommands({ RUN: what })[0]).toHaveLength(2);
  });

  it('is offered by the workflow', () => {
    const options = /options: \[(everything.*)\]/.exec(workflow)![1].split(', ').slice(1);
    // The jobs of main fill the caches, and no command here.
    expect(options).toContain('caches');
    for (const run of options.filter((name) => name !== 'caches')) expect(chosenCommands({ RUN: run, NAMES: 'one' }).length, run).toBeGreaterThan(0);
  });
});

describe('the outside libraries', () => {
  it('are built the way the jobs build them, and each build once', () => {
    const steps = librarySteps(CRATES, 'linux').map(({ args }) => args.join(' '));
    expect(new Set(steps).size).toBe(steps.length);
    expect(steps.every((text) => /^(build|check) .*--keep-going$/.test(text))).toBe(true);
    expect(steps.some((text) => text.startsWith('check --workspace --all-targets'))).toBe(true);
    expect(steps).toContain(`build ${PROGRAMS.map((name) => `-p ${name}`).join(' ')} --keep-going`);
    expect(librarySteps(CRATES, 'win32').every(({ args }) => args[0] === 'build')).toBe(true);
  });

  it('are broken when one does not compile, and not when ours are refused', () => {
    const ours = new Set(['kangentic-app']);
    const refused = 'error: could not compile `kangentic-app` (lib) due to 1 error\n';
    const broken = (text: string, status: number | null = 101): string[] => brokenLibraries({ status, text }, ours);
    expect(broken(refused)).toEqual([]);
    expect(broken(`${refused}error: could not compile \`serde\` (lib)\n`)).toEqual(['serde']);
    expect(broken(`error: failed to run custom build command for \`gtk-sys v0.18.0\`\n${refused}`)).toEqual(['gtk-sys']);
    expect(broken('error: failed to parse the lockfile\n')).toEqual(['the build itself']);
    // Somebody ended Cargo after the first refusal.
    expect(broken(refused, null)).toEqual(['the build itself']);
  });
});

describe('our own crates', () => {
  it('are compiled in the words of the jobs and of the container', () => {
    const built = (platform: string): string[] => ownSteps(CRATES, platform).map(({ args }) => args.join(' '));
    expect(built('linux').some((text) => CRATES.every(({ name }) => text.includes(`-p ${name}`)) && text.includes('--tests'))).toBe(true);
    expect(built('linux')).toContain(`build ${PROGRAMS.map((name) => `-p ${name}`).join(' ')} --keep-going`);
    expect([...built('linux'), ...built('win32')].every((text) => text.startsWith('build '))).toBe(true);
    const inside = read('scripts/port-box/inside.mjs');
    expect(inside).toContain("...PROGRAMS.flatMap((name) => ['-p', name])");
    expect(inside).toContain("args: ['build', ...selected, '--tests', '--keep-going']");
  });

  it('are broken when one of them does not compile, and not when a program is refused', () => {
    const refused = 'error: no program is built here\nerror: could not compile `kangentic-app` (bin "kangentic-app") due to 1 error\nerror: could not compile `kangentic-app` (lib test)\n';
    const broken = (text: string, status: number | null = 101): string[] => brokenCrates({ status, text });
    expect(broken(refused)).toEqual([]);
    expect(broken(`${refused}error: could not compile \`kangentic-app\` (lib) due to 2 errors\n`)).toEqual(['kangentic-app']);
    expect(broken(`${refused}error: failed to run custom build command for \`kangentic-i18n v0.74.0\`\n`)).toEqual(['kangentic-i18n']);
    expect(broken('error: failed to parse the lockfile\n')).toEqual(['the build itself']);
    // Cargo's first question was refused, so not one crate was compiled.
    expect(broken('error: failed to run `rustc` to learn about target-specific information\n  error: no program is built here\n')).toEqual(['the build itself']);
    expect(broken(refused, null)).toEqual(['the build itself']);
  });
});

describe('the programs of the end to end tests', () => {
  const inFolder = (look: (folder: string) => void): void => {
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-ci-programs-'));
    look(folder);
    fs.rmSync(folder, { recursive: true, force: true });
  };
  const written = (file: string, text: string): string => {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, text);
    return file;
  };

  it('are built in the words whose answers main keeps', () => {
    expect(ownSteps(CRATES, 'linux').map(({ args }) => args.join(' '))).toContain(`${BUILD.filter((word) => word !== '--locked').join(' ')} --keep-going`);
  });

  it('are all that Cargo makes of their crates, and no crate is without one', () => {
    const target = (kind: string, name: string, more = {}) => ({ kind: [kind], name, ...more });
    const packages = PROGRAMS.map((name) => ({ name, targets: [target('lib', name), target('bin', `${name}-program`), target('example', 'page')] }));
    packages[0].targets.push(target('bin', 'second'), target('bin', 'only-with-a-feature', { 'required-features': ['x'] }));
    expect(programFiles([...packages, { name: 'other', targets: [target('bin', 'other')] }])).toEqual([`${PROGRAMS[0]}-program`, 'second', ...PROGRAMS.slice(1).map((name) => `${name}-program`)]);
    expect(() => programFiles(packages.slice(1))).toThrow(`${PROGRAMS[0]} has no program`);
  });

  it('get the new page alone, beside the empty stylesheet that main compiled with', () => inFolder((root) => {
    written(path.join(root, 'crates/app/screens/old.js'), 'old');
    const stylesheet = written(path.join(root, 'crates/renderer/kit/styles/built.css'), '.of-the-page {}');
    written(path.join(root, 'page/assets/new.js'), 'new');
    putPageInside(root, path.join(root, 'page'));
    expect(fs.readdirSync(path.join(root, 'crates/app/screens'), { recursive: true }).map(String).sort()).toEqual(['assets', path.join('assets', 'new.js')]);
    expect(fs.readFileSync(stylesheet, 'utf8')).toBe('');
    // What stands there when no page was built, so both are the same for the compiler.
    expect(read('crates/renderer/kit/build.rs')).toContain('fs::write(built, "")?;');
  }));

  it('are handed over whole or not at all, without what an earlier build left', () => inFolder((folder) => {
    written(path.join(folder, 'debug/app'), 'x'.repeat(2 * 1024 ** 2));
    written(path.join(folder, 'debug/app.d'), 'not a program');
    written(path.join(folder, 'kept/old'), 'old');
    expect(keepPrograms(['app'], path.join(folder, 'debug'), path.join(folder, 'kept'))).toBe(2);
    expect(fs.readdirSync(path.join(folder, 'kept'))).toEqual(['app']);
    expect(() => keepPrograms(['app', 'gone'], path.join(folder, 'debug'), path.join(folder, 'kept'))).toThrow('ENOENT');
  }));

  it('go where port-box.mjs looks for them', () => {
    const { body } = jobOf('end-to-end');
    const variable = (name: string): string => new RegExp(`^ {6}${name}: (.*)$`, 'm').exec(body)![1];
    const downloads = Object.fromEntries([...body.matchAll(/download-artifact@.*\n {8}with:\n {10}name: (\S+)\n {10}path: (\S+)/g)].map((match) => [match[1], match[2]]));
    // GitHub takes the folder that all paths of an artifact share off their names.
    const uploaded = /name: programs\n {10}path: \|\n((?: {12}.*\n)+)/.exec(jobOf('programs').body)![1].trim().split(/\s+/);
    expect(uploaded).toEqual([variable('PORT_BOX_PROGRAMS'), `${variable('PORT_BOX_PAGES')}/screens`]);
    expect(uploaded.every((name) => path.posix.dirname(name).startsWith(downloads.programs))).toBe(true);
    expect(path.posix.dirname(uploaded[0])).toBe(downloads.programs);
    expect(downloads['canvas-page']).toBe(`${variable('PORT_BOX_PAGES')}/viewer`);
    expect(jobOf('canvas-page').body).toMatch(/path: \.vite\/build\n {10}include-hidden-files: true/);
    expect(downloads.original).toBe('.vite/build');
  });
});

describe('the parts of the end to end tests', () => {
  const total = Number(/part: \[(.*)\]/.exec(jobOf('end-to-end').body)![1].split(', ').length);

  it('hold each file once, and are as many as the job says', () => {
    const files = programShards(ROOT, total).flatMap((shard: { files: string[] }) => shard.files);
    expect(files.length).toBeGreaterThan(50);
    expect([...files].sort()).toEqual([...programSpecs(ROOT)].sort());
    expect(files.every((file) => file.startsWith('e2e/'))).toBe(true);
    expect(jobOf('end-to-end').body).toContain(`matrix.part }}/${total}\n`);
  });

  it('leave out a file only when the list has each of its cases, and when nobody can doubt it', () => {
    const list = ['one', "it's two"].map((name) => ({ file: 'e2e/a.spec.ts', case: `a part > ${name}` }));
    const isLeftOut = (source: string, spec = 'e2e/a.spec.ts'): boolean => isLeftOutCaseByCase(list, spec, source);
    const both = "test.describe('a part', () => {\n  test('one', async () => {});\n  test.fixme(\n    'it\\'s two', async () => {});\n";
    expect(isLeftOut(both)).toBe(true);
    expect(isLeftOut("test('one', async () => { test.skip(process.platform === 'win32', 'no'); });")).toBe(true);
    expect(isLeftOut(both, 'e2e/b.spec.ts')).toBe(false);
    expect(isLeftOut(`${both}  test("three", async () => {});\n`)).toBe(false);
    expect(isLeftOut(`${both}  for (const name of names) test(name, async () => {});\n`)).toBe(false);
    expect(isLeftOutCaseByCase([...list, { file: 'e2e/a.spec.ts', case: '${name}' }], 'e2e/a.spec.ts', 'test(`${name}`, async () => {});')).toBe(false);
    expect(isLeftOut('no case at all')).toBe(false);
  });

  it('leave out the files whose cases need what the window of the specs has not, and no other', () => {
    const known = { specs: allSpecs(ROOT), groups: readGroups(ROOT) };
    const wholeFiles = new Set(readLeftOut(ROOT).filter((entry) => entry.case === '*').map((entry) => entry.file));
    const played = new Set(programSpecs(ROOT));
    // A new name here is a file that no run plays any more.
    expect(specsNamed('end-to-end', known).filter((spec) => spec.startsWith('e2e/') && !played.has(spec) && !wholeFiles.has(spec)).sort()).toEqual([
      'e2e/browser-agent-key-focus.spec.ts', 'e2e/browser-parked-capture.spec.ts', 'e2e/browser-popup-window.spec.ts', 'e2e/os-reduced-motion.spec.ts',
    ]);
  });
});

describe('the parts of the tests that start agents', () => {
  const total = Number(/part: \[(.*)\]/.exec(jobOf('container').body)![1].split(', ').length);
  const parts = Array.from({ length: total }, (_, index) => `${index + 1}/${total}`);
  /** The names in the source. In the container the test programs say them, with their modules. */
  const names = fs.globSync('crates/**/*.rs', { cwd: ROOT }).map((file) => read(file)).filter((text) => /^\s*#\[ignore\b/m.test(text))
    .flatMap((text) => [...text.matchAll(/^\s*#\[ignore\b.*\n(?:\s*(?:#\[|\/\/).*\n)*\s*(?:pub )?(?:async )?fn (\w+)/gm)].map((match) => match[1]))
    .filter((name) => !LEFT_OUT.includes(name));
  const cut = (those: string[]): string[] => parts.flatMap((part) => testsOfPart(those, part));

  it('hold each test once, and are as many as the job says', () => {
    expect(hasIgnored(path.join(ROOT, 'crates/app'))).toBe(true);
    expect(names.length).toBeGreaterThan(80);
    expect(cut(names).sort()).toEqual([...new Set(names)].sort());
    expect(jobOf('container').body).toContain(`ignored ${'$'}{{ matrix.part }}/${total}\n`);
  });

  it('take a new test into exactly one of them, wherever it is in the list', () => {
    for (const added of ['a_new_one', 'zz::the_last_one']) expect(cut([...names, added]).filter((name) => name === added)).toEqual([added]);
  });
});

describe('the parts of the screen tests', () => {
  const total = Number(/shardIndex: \[(.*)\]/.exec(jobOf('screens').body)![1].split(', ').length);

  it('hold each file once', () => {
    const files = screenShards(ROOT, total).flatMap((shard: { files: string[] }) => shard.files);
    expect(files.length).toBeGreaterThan(10);
    expect([...files].sort()).toEqual([...screenSpecs(ROOT)].sort());
    expect(files).not.toContain(BUILDS_ITS_PAGE);
  });

  it('are as many as the job says', () => {
    expect(jobOf('screens').body).toContain(`matrix.shardIndex }}/${total}\n`);
  });

  it('are weighed by the last time of each file', () => {
    const line = (spec: string, ...times: number[]): string => JSON.stringify({ spec, cases: times.map((ms) => ({ ms })) });
    expect(secondsFrom([`${line('ui/b.spec.ts', 9000)}\n${line('e2e/c.spec.ts', 1)}\n`, `${line('ui/a.spec.ts', 1000, 250)}\n${line('ui/b.spec.ts', 2000)}`]))
      .toEqual({ files: { 'e2e/c.spec.ts': { seconds: 0, tests: 1 }, 'ui/a.spec.ts': { seconds: 1.3, tests: 2 }, 'ui/b.spec.ts': { seconds: 2, tests: 1 } } });
  });

  it('and the crates and recordings, from the log of a run', () => {
    const at = '2026-12-29T01:02:03.0000000Z';
    const line = (job: string, text: string): string => `${job}\tUNKNOWN STEP\t${at} ${text}`;
    const linux = 'Tests (core 1/2, ubuntu-24.04)';
    const windows = 'Tests (core 1/3, windows-2025)';
    const container = 'Container, tests that start agents (1/2)';
    const log = [
      line(linux, '     Running unittests src/lib.rs (target/debug/deps/kangentic_git_core-0123456789abcdef)'),
      line(linux, 'test result: ok. 3 passed; 0 failed; finished in 1.50s'),
      line(linux, '     Running tests/main.rs (target/debug/deps/main-0123456789abcdef)'),
      line(linux, 'test result: ok. 3 passed; 0 failed; finished in 2.00s'),
      line(windows, '     Running unittests src\\lib.rs (target\\debug\\deps\\kangentic_git_core-0123456789abcdef.exe)'),
      line(windows, 'test result: ok. 3 passed; 0 failed; finished in 9.25s'),
      line(windows, '== tests of the app with its tools for developers: 3 tests passed in 5 s'),
      line(windows, 'test result: ok. 3 passed; 0 failed; finished in 70.00s'),
      line(container, '     Running unittests src/lib.rs (target/debug/deps/kangentic_git_core-0123456789abcdef)'),
      line(container, 'test result: ok. 3 passed; 0 failed; finished in 99.00s'),
      line('Recordings (1/2)', '== recordings of kangentic-git-core: passed in 12 s'),
    ].join('\n');
    expect(secondsFromLog(log)).toEqual({ crates: { 'kangentic-git-core': 9.3 }, recordings: { 'kangentic-git-core': 12 } });
  });
});

describe('what the computers of GitHub get', () => {
  it('is what the test container has', () => {
    expect(rustVersion(setup)).toMatch(/^1\.\d+\.\d+$/);
    const packages = linuxPackages(setup);
    expect(packages.length).toBeGreaterThan(5);
    expect(packages.filter((name: string) => !/^[a-z0-9][a-z0-9.+-]+$/.test(name))).toEqual([]);
    expect(() => rustVersion('')).toThrow();
    expect(() => linuxPackages('')).toThrow();
  });

  it('are the page tools that the app asks for', () => {
    const live = read('crates/app/src/live.rs');
    expect(live).toContain(`const DX_VERSION: &str = "${DX_VERSION}";`);
    expect(live).toContain(`const TAILWIND_VERSION: &str = "${TAILWIND_VERSION}";`);
    // The page of the app is built here without the app, so what that adds to it is in both.
    expect(live).toContain(`const EMPTY_PAGE: &str = ${JSON.stringify(EMPTY_PAGE)};`);
    for (const { sha256 } of Object.values(SCCACHE)) expect(sha256).toMatch(/^[0-9a-f]{64}$/);
  });
});

describe('a job', () => {
  const quiet = { say: () => undefined, now: () => 0 };
  const step = (label: string, more = {}) => ({ label, command: 'x', args: [], ...more });
  const failing = (...labels: string[]) => async ({ label }: { label: string }) => ({ status: labels.includes(label) ? 1 : 0, text: label });

  it('goes on after a step that failed, and stops after a build that did', async () => {
    expect(await play([step('a'), step('b'), step('c')], { ...quiet, runStep: failing('a', 'c') })).toEqual([{ label: 'a', text: 'a' }, { label: 'c', text: 'c' }]);
    expect(await play([step('a', { stopsTheRest: true }), step('b')], { ...quiet, runStep: failing('a', 'b') })).toEqual([{ label: 'a', text: 'a' }]);
  });

  it('takes the status of a program as it is, and no program for a failure', async () => {
    const node = (code: string) => run({ command: 'node', args: ['-e', code] }, true);
    expect(await node('console.log("out"); console.error("err")')).toMatchObject({ status: 0, text: expect.stringMatching(/out[\s\S]*err|err[\s\S]*out/) });
    expect((await node('process.exit(3)')).status).toBe(3);
    expect((await node('process.kill(process.pid)')).status).not.toBe(0);
    expect((await run({ command: 'port-ci-no-such-program', args: [] }, true)).status).toBeNull();
  });

  it('runs neighbours at once, up to the number of processors', async () => {
    let running = 0;
    let most = 0;
    const runStep = async () => {
      running += 1;
      most = Math.max(most, running);
      await Promise.resolve();
      running -= 1;
      return { status: 0, text: '' };
    };
    expect(await play(Array.from({ length: 7 }, (_, index) => step(String(index), { besideOthers: true })), { ...quiet, atOnce: 3, runStep })).toEqual([]);
    expect(most).toBe(3);
  });

  it('says its highest memory and its least free disk', () => {
    const gigabyte = 1024 ** 3;
    const memory = [1, 5, 2];
    const disk = [10, 9, 4, 8];
    const times = [0, 120_000];
    const meter = openMeter('.', { memory: () => memory.shift()! * gigabyte, freeDisk: () => disk.shift()! * gigabyte, now: () => times.shift()!, every: 1_000_000 });
    meter.look();
    expect(meter.end()).toEqual({ minutes: 2, peakMemory: 5, usedDisk: 6, freeDisk: 4 });
  });

  it('counts what the programs of a container hold, and not the files Linux keeps', () => {
    const files: Record<string, string> = { '/sys/fs/cgroup/memory.max': '1\n', '/sys/fs/cgroup/memory.stat': 'anon 70\nfile 900\nshmem 5\nanon_thp 3\n' };
    expect(groupMemory((file: string) => files[file])).toBe(75);
    expect(groupMemory(() => { throw new Error('ENOENT'); })).toBeUndefined();
  });
});

describe('why a job failed', () => {
  it('is one line for GitHub, and says so when the middle is left out', () => {
    expect(annotation('tests core: a, b', 'one 5%\r\ntwo\n')).toBe('::error title=tests core%3A a%2C b::one 5%25%0D%0Atwo');
    const long = annotation('x', `first ${'.'.repeat(20_000)} last`);
    expect(long.length).toBeLessThan(6_200);
    expect(long).toMatch(/::first .*the middle is in the log.* last$/);
  });

  it('is said on GitHub only, and only when there is something to say', () => {
    const said: string[] = [];
    const say = (line: string): void => { said.push(line); };
    annotate('x', 'why', { environment: {}, say });
    annotate('x', ' \n', { environment: { GITHUB_ACTIONS: 'true' }, say });
    expect(said).toEqual([]);
    annotate('x', 'why', { environment: { GITHUB_ACTIONS: 'true' }, say });
    expect(said).toEqual(['::error title=x::why']);
  });
});

describe('the merge with the desktop repo', () => {
  it('names each file in conflict once', () => {
    expect(conflictsIn('4b825dc\nREADME.md\nsrc/a.ts\nsrc/a.ts\n\nAuto-merging README.md\nCONFLICT (content)')).toEqual(['README.md', 'src/a.ts']);
    expect(conflictsIn('4b825dc')).toEqual([]);
  });
});
