import { describe, it, expect, vi } from 'vitest';
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { appPagesSteps, chosen, chosenCommands, crateSteps, FROZEN_STEP, groupSteps, linuxPackages, newLines, ownPartsSteps, play, run, rustVersion, startSccache } from '../../scripts/port-ci.mjs';
import { annotate, annotation } from '../../scripts/port-ci/annotate.mjs';
import { dropUnused, makeFront } from '../../scripts/port-ci/before-sccache.mjs';
import { conflictsIn } from '../../scripts/port-ci/desktop.mjs';
import { judge, main as endGate, PLAN } from '../../scripts/port-ci/gate.mjs';
import { brokenLibraries, librarySteps, ownSteps } from '../../scripts/port-ci/libraries.mjs';
import { brokenCrates } from '../../scripts/port-ci/ours.mjs';
import { groupMemory, openMeter } from '../../scripts/port-ci/meter.mjs';
import { installPackages, keepPackages } from '../../scripts/port-ci/packages.mjs';
import { JOBS as PLANNED } from '../../scripts/port-ci/plan.mjs';
import { BUILD, keepPrograms, programFiles } from '../../scripts/port-ci/programs.mjs';
import { isLeftOutCaseByCase, programShards, programSpecs, proofShards, screenShards, screenSpecs, secondsFrom, secondsFromLog } from '../../scripts/port-ci/screens.mjs';
import { buildEnvironment, checkSteps, clippySteps, cratesIn, cratesInPart, cratesOf, GROUPS, groupOf, groupsOf, namedCrates, partOf, PROGRAMS, recordingSteps, testSteps, TOOLS_GROUP } from '../../scripts/port-ci/steps.mjs';
import { addedLines, callsBrowser, chooseFiles, holdsInContainer, isInContainer, judge as judgeBreaks, shareOfNight } from '../../scripts/port-ci/mutants.mjs';
import { decide, WHOLE_RUNS } from '../../scripts/port-ci/may-ship.mjs';
import { WINDOW_PARTS, windowSteps } from '../../scripts/port-ci/window.mjs';
import { BINARYEN, BINDGEN, BINDGEN_VERSION, BUNDLER, BUNDLER_VERSION, ChangedFile, DX_VERSION, fetchBundler, fetched, fetchTools, LLVM_COV, LLVM_COV_VERSION, SCCACHE, TAILWIND_VERSION } from '../../scripts/port-ci/tools.mjs';
import { readArguments as readBoxArguments } from '../../scripts/port-box.mjs';
import { hasIgnored, LEFT_OUT, programArguments, testsOfPart } from '../../scripts/port-box/inside.mjs';
import { EMPTY_PAGE } from '../../scripts/port-spec/build-page.mjs';
import { CANVAS_SPECS, allSpecs, readGroups, readLeftOut, specsNamed } from '../../scripts/port-spec/files.mjs';
import { ARTIFACT, LIST } from '../../scripts/port-spec/proof.mjs';
import { readWorkflow } from './helpers/read-workflow';

// The jobs of rust-ci.yml, of the caches it reads and of a part by hand, and the scripts that hold what each one does. The YAML is read as text, because no YAML parser is a
// direct dependency. Tier: Unit.

const ROOT = path.resolve(__dirname, '../..');
const read = (file: string): string => fs.readFileSync(path.join(ROOT, file), 'utf8').replace(/\r\n/g, '\n');
const workflow = readWorkflow('rust-ci.yml');
const cacheWorkflow = readWorkflow('rust-cache.yml');
const partWorkflow = readWorkflow('rust-part.yml');
const nightlyWorkflow = readWorkflow('rust-nightly.yml');
const installerWorkflow = readWorkflow('rust-installers.yml');
const workflows = [workflow, cacheWorkflow, partWorkflow, nightlyWorkflow, installerWorkflow];
const setupAction = read('.github/actions/rust-setup/action.yml');
const treeAction = read('.github/actions/tested-tree/action.yml');

interface Job { id: string; body: string; needs: string[]; condition: string }

const jobsIn = (text: string): Job[] => text.slice(text.indexOf('\njobs:\n') + '\njobs:\n'.length)
  .replace(/^ *#.*\n/gm, '')
  .split(/\n(?= {2}[a-z][\w-]*:\n)/)
  .map((body) => ({
    id: /^\s*([\w-]+):/.exec(body)![1],
    body,
    needs: (/^ {4}needs: \[(.*)\]$/m.exec(body)?.[1] ?? '').split(', ').filter(Boolean),
    condition: /^ {4}if: (.*)$/m.exec(body)?.[1] ?? '',
  }));
const jobs = jobsIn(workflow);
const cacheJobs = jobsIn(cacheWorkflow);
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
  name: `kangentic-${folder.split('/').slice(1).join('-')}`, folder, drawsScreens: false, runsInPage: false, hasDocTests: true, testPrograms: 1, examples: [] as string[], dependsOn: [] as string[], pageIsBuiltFrom: [] as string[], ...more,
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
    const cargo = { CARGO_TERM_COLOR: 'always', CARGO_TARGET_DIR: 'x', CARGO_TARGET_TMPDIR: 'x' };
    const ask = (keeper: string, words: string[]) => spawnSync(front, words, { encoding: 'utf8', env: { ...process.env, ...cargo, PORT_CI_SCCACHE: keeper } });
    // Node stands for sccache, and then for the compiler.
    expect(JSON.parse(ask(process.execPath, [says, '--test']).stdout)).toEqual([['--test'], ['CARGO_TARGET_TMPDIR']]);
    const noKeeper = path.join(root, 'no-such-program');
    expect(JSON.parse(ask(noKeeper, [process.execPath, says, '@words']).stdout)[0]).toEqual(['@words']);
    expect(ask(noKeeper, [process.execPath, says, 'words']).status).not.toBe(0);
    // By this word sccache starts the compiler itself when its server is gone.
    fs.writeFileSync(says, 'console.log(process.env.SCCACHE_IGNORE_SERVER_IO_ERROR);');
    expect(ask(process.execPath, [says]).stdout.trim()).toBe('1');
    fs.rmSync(root, { recursive: true, force: true });
  }, 60_000);

  it('are done without when the cache cannot be had, and the job goes on and says so', async () => {
    const folder = folderWith({});
    const environmentFile = path.join(folder, 'environment');
    fs.writeFileSync(environmentFile, '');
    const starting = async (fetchProgram: () => Promise<string>, status: number | null) => {
      const said: string[] = [];
      const ended = await startSccache({ fetchProgram, start: () => status, environmentFile, say: (text: string) => said.push(text) });
      return { ended, said: said.join('\n'), environment: fs.readFileSync(environmentFile, 'utf8') };
    };
    const noAnswer = await starting(async () => { throw new Error('the server answered 503'); }, 0);
    expect(noAnswer).toMatchObject({ ended: 0, environment: '' });
    expect(noAnswer.said).toMatch(/^::warning title=.*the server answered 503$/);
    // A file that somebody changed is no reason to go on.
    await expect(starting(async () => { throw new ChangedFile('another hash'); }, 0)).rejects.toThrow('another hash');
    for (const status of [1, null]) {
      const notStarted = await starting(async () => 'sccache', status);
      expect(notStarted).toMatchObject({ ended: 0, environment: '' });
      expect(notStarted.said).toContain('did not start');
    }
    const works = await starting(async () => 'sccache', 0);
    expect(works.said).toBe('sccache runs: sccache');
    expect(works.environment).toMatch(/^RUSTC_WRAPPER=.*\nPORT_CI_SCCACHE=sccache\n/);
    fs.rmSync(folder, { recursive: true, force: true });
  }, 60_000);

  it('come with a second and a third try, but never as another file', async () => {
    const good = { url: 'https://example.com/tool', sha256: createHash('sha256').update('the tool').digest('hex') };
    const asking = (answers: (Response | Error)[]) => {
      const said: string[] = [];
      let asked = 0;
      const ask = async (): Promise<Response> => {
        const answer = answers[asked];
        asked += 1;
        if (answer instanceof Error) throw answer;
        return answer;
      };
      return { came: fetched(good, { ask, pause: 0, say: (text: string) => said.push(text) }), said, count: () => asked };
    };
    const broken = asking([new Error('the line broke'), new Response('', { status: 503 }), new Response('the tool')]);
    expect(String(await broken.came)).toBe('the tool');
    expect(broken.said).toEqual(['https://example.com/tool, try 1 of 3: the line broke', 'https://example.com/tool, try 2 of 3: it answered 503']);

    const gone = asking([new Error('one'), new Error('two'), new Error('three'), new Response('the tool')]);
    await expect(gone.came).rejects.toThrow('did not come in 3 tries: three');

    const other = asking([new Response('another file'), new Response('the tool')]);
    await expect(other.came).rejects.toThrow(ChangedFile);
    expect(other.count()).toBe(1);
  });

  it('are looked through before each save', () => {
    const saves = cacheJobs.filter(({ body }) => /cache\/save@[\s\S]*path: dist\/port-ci\/sccache/.test(body));
    expect(saves.map(({ id }) => id)).toEqual(['compiled', 'compiled-pages']);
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
    expect(asked).toHaveLength(2);
    expect(asked[0]).toBe('rm -f /var/lib/man-db/auto-update');
    // It reaches no server and has a limit, because one job stood there for half an hour.
    expect(asked[1]).toMatch(/^timeout -k 5 \d+ apt-get install .*Acquire::http::Proxy=http:\/\/127\.0\.0\.1:9 .*xvfb\.deb$/);
    // With this word apt refuses the files too.
    expect(asked[1]).not.toContain('--no-download');
    // With the lists of the computer apt asked a server for most of them, and every job fetched all once more. Only its log said so.
    const lists = / Dir::State::Lists=(\S+) /.exec(asked[1])![1];
    expect(fs.readdirSync(lists)).toEqual([]);
  }));

  it('are not cut off by a slow disk, and are fetched when apt refuses the kept ones', () => withFolder(['xvfb.deb'], (folder) => {
    const { asked, run: answer } = answering((text) => text.includes('xvfb.deb'));
    expect(installPackages(['xvfb'], folder, answer)).toBe('fetched');
    // One cut off in the middle leaves packages that no later try can mend. It takes a minute, and three beside a disk at work.
    expect(Number(/^timeout -k 5 (\d+) /.exec(asked[1])![1])).toBeGreaterThanOrEqual(300);
    expect(asked[2]).toBe('dpkg --configure -a');
    expect(asked[3]).toContain('apt-get update');
    expect(asked.filter((text) => text.includes('xvfb.deb'))).toHaveLength(1);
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
      'plan', 'checks', 'lint', 'unit-tests-linux', 'unit-tests-windows', 'new-lines', 'macos-check', 'build-ui-page', 'build-ui-tests', 'build-app', 'build-app-pages', 'ui-tests', 'agent-tests', 'e2e-tests', 'rust-app',
    ]);
    expect([copiesOf(jobOf('unit-tests-linux')), copiesOf(jobOf('unit-tests-windows'))]).toEqual([5, 10]);
    expect(copiesOf(jobOf('lint'))).toBe(2);
    expect(cacheJobs.map(({ id }) => id)).toEqual(['compiled', 'compiled-pages', 'image', 'chromium']);
    expect(jobsIn(partWorkflow).map(({ id }) => id)).toEqual(['linux', 'window', 'windows', 'macos', 'window-page', 'window-windows', 'proof-pages', 'proof-app', 'proof-program', 'proof-parts', 'proof']);
    expect(jobsIn(nightlyWorkflow).map(({ id }) => id)).toEqual(['unit-tests-macos', 'lines-linux', 'lines-windows', 'lines', 'breaks', 'own-parts', 'electron-unit-tests', 'electron-ui-tests', 'electron-e2e-tests', 'web-demo', 'window-page', 'window-windows', 'chromium-age']);
    expect(jobsIn(installerWorkflow).map(({ id }) => id)).toEqual(['allowed', 'pages', 'linux', 'others', 'old-app', 'moves-linux', 'home-linux', 'moves-windows', 'moves-macos', 'starts-seed', 'starts-windows']);
  });

  it('names each action of others by its full hash', () => {
    const used = [...workflows, setupAction, treeAction].flatMap((text) => [...text.matchAll(/uses: (\S+)/g)].map((match) => match[1]));
    expect(used.length).toBeGreaterThan(15);
    expect(used.filter((name) => !name.startsWith('./') && !/^[\w-]+\/[\w./-]+@[0-9a-f]{40}$/.test(name))).toEqual([]);
  });

  it('has a token that only reads, and no secret', () => {
    // Whatever it is that somebody may write.
    expect(`${workflows.join('')}${setupAction}${treeAction}`).not.toMatch(/: *["']?write(-all)?["']?\s*$/m);
    for (const text of workflows) expect(text).toMatch(/^permissions:\n {2}contents: read\n\S*\n?/m);
    expect(`${workflows.join('')}${setupAction}`).not.toMatch(/\bsecrets\b/);
    // The comment says why it is never used, so only a key counts.
    for (const text of workflows) expect(text).not.toMatch(/^\s*pull_request_target:/m);
  });

  it('hands what a person typed to a command as a variable, never as its text', () => {
    const commands = [...workflows, setupAction].flatMap((text) => [...text.matchAll(/^ *(?:- )?run: (?:[|>][+-]?\n((?: {8,}.*\n)+)|(.*))$/gm)].map((match) => match[1] ?? match[2]));
    expect(commands.length).toBeGreaterThan(15);
    expect(commands.filter((command) => /\$\{\{(?! matrix\.)/.test(command))).toEqual([]);
  });

  it('gives each job a time limit and a fixed system', () => {
    for (const { id, body } of workflows.flatMap(jobsIn)) {
      expect(body, `${id} has no time limit`).toMatch(/^ {4}timeout-minutes: \d+$/m);
      expect(body, `${id} runs on a system that changes by itself`).toMatch(/^ {4}runs-on: (ubuntu-24\.04|windows-2025|macos-15|\$\{\{ matrix\.os \}\})$/m);
    }
  });

  it('gives the setup only inputs that it has, and each of them once', () => {
    // GitHub refuses the whole action when a name is there twice, and only says so when a job runs.
    const names = [...setupAction.slice(0, setupAction.indexOf('\nruns:')).matchAll(/^ {2}([\w-]+):$/gm)].map((match) => match[1]);
    expect(names.length).toBeGreaterThan(7);
    expect(new Set(names).size).toBe(names.length);
    const given = [...workflows.join('\n').matchAll(/uses: \.\/\.github\/actions\/rust-setup\n +with:\n((?: {10}.*\n)+)/g)].flatMap((match) => [...match[1].matchAll(/^ {10}([\w-]+):/gm)].map((one) => one[1]));
    expect(given.length).toBeGreaterThan(20);
    expect(given.filter((name) => !names.includes(name))).toEqual([]);
  });

  it('says in its head how many jobs run at once', () => {
    const onPullRequest = jobs.filter(({ id }) => ![PLAN, 'rust-app'].includes(id));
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
      if (id === 'rust-app') continue;
      expect(condition, id).toContain(`contains(needs.plan.outputs.jobs, '"${id}"')`);
      for (const other of needs.filter((name) => name !== PLAN)) expect(condition, id).toContain(`needs.${other}.result == 'success'`);
    }
  });

  it('has a job for each name that the first one can ask for, and no other', () => {
    expect([...PLANNED].sort()).toEqual(jobs.map(({ id }) => id).filter((id) => ![PLAN, 'rust-app'].includes(id)).sort());
  });

  it('hands the chosen crates to the jobs that take them', () => {
    for (const id of ['lint', 'unit-tests-linux', 'unit-tests-windows', 'macos-check']) expect(jobOf(id).body, id).toContain('CRATES: ${{ needs.plan.outputs.crates }}');
    expect(workflow.match(/CRATES: /g)).toHaveLength(4);
  });

  it('reads the cache under the name that main saved it with', () => {
    for (const [kind, times, taken] of [['rust-libraries', 1, 1], ['rust-ours', 2, 1], ['port-box-image', 1, 1]] as const) {
      const files = (text: string): string[] => [...text.matchAll(new RegExp(`^ *key: ${kind}-.*?(hashFiles\\(.*\\))`, 'gm'))].map((match) => match[1]);
      expect(files(cacheWorkflow), kind).toHaveLength(times);
      expect(files(workflow), kind).toHaveLength(0);
      expect(files(setupAction), kind).toHaveLength(taken);
      expect(new Set([...files(cacheWorkflow), ...files(setupAction)]).size, kind).toBe(1);
      for (const [, name] of files(setupAction)[0].matchAll(/'([^']+)'/g)) expect(fs.existsSync(path.join(ROOT, name.replace(/\*.*$/, ''))), name).toBe(true);
    }
    // And of the same folders, which are part of the name for GitHub.
    const folders = [...`${cacheWorkflow}\n${setupAction}`.matchAll(/^ *path: \|\n((?: +[~/\w].*\n)+?)(?= +(?:key|restore-keys):)/gm)].map((match) => match[1].replace(/^ +/gm, ''));
    expect(folders).toHaveLength(3);
    expect(new Set(folders).size).toBe(1);
    const ofOurs = [...`${cacheWorkflow}\n${setupAction}`.matchAll(/^ *path: (\S+)\n *key: (?:rust-ours|\$\{\{ steps\.ours)/gm)].map((match) => match[1]);
    expect(ofOurs).toHaveLength(5);
    expect(new Set(ofOurs).size).toBe(1);
  });

  it('takes the frozen Electron code of main only when all that it is built from is the same', () => {
    const entries = [...`${workflow}\n${cacheWorkflow}`.matchAll(/^ {10}path: (\S+)\n {10}key: electron-code-\$\{\{ hashFiles\((.*)\) \}\}$/gm)].map((match) => [match[1], match[2]]);
    expect(entries).toHaveLength(2);
    expect(entries[0]).toEqual(entries[1]);
    const names = [...entries[0][1].matchAll(/'([^']+)'/g)].map((match) => match[1]);
    // What the build reads: its sources, the packages it bundles, its settings, and the scripts that these and the build name. Not all of
    // scripts/, because a change of another one would have it built anew.
    const scripts = new Set(['scripts/build.js']);
    for (const file of ['vite.config.mts', ...scripts]) follow(file);
    function follow(file: string): void {
      const text = fs.readFileSync(path.join(ROOT, file), 'utf8');
      for (const [, name] of text.matchAll(/(?:from |require\w*\()'(\.[^']+)'/g)) {
        const place = path.posix.join(path.posix.dirname(file), name);
        const found = [place, `${place}.js`].find((one) => one.startsWith('scripts/') && fs.existsSync(path.join(ROOT, one)));
        if (!found || scripts.has(found)) continue;
        scripts.add(found);
        follow(found);
      }
    }
    expect(names.filter((name) => name.startsWith('scripts/')).sort()).toEqual([...scripts].sort());
    expect(names).toEqual(expect.arrayContaining(['src/**', 'packages/**', 'package.json', 'package-lock.json', 'tsconfig.json', 'vite.config.mts', 'lingui.config.ts']));
    for (const name of names) expect(fs.existsSync(path.join(ROOT, name.replace(/\*.*$/, ''))), name).toBe(true);
    // An older one could be of other code, so nothing but the very one counts, and without it the job builds.
    expect(workflow).not.toContain('restore-keys');
    expect(jobOf('build-app').body).toContain("if: steps.original.outputs.cache-hit != 'true'\n        run: node scripts/port-ci.mjs original\n");
  });

  it('takes under each name only what a job of main keeps under it', () => {
    const kept = ['ubuntu-24.04', 'windows-2025', 'pages', '$' + '{{ matrix.os }}'];
    const taken = [...workflows.join('\n').matchAll(/^ {10}(?:ours|libraries): (.*)$/gm)].map((match) => match[1]).filter((name) => !name.includes('steps.cache') && !name.includes('inputs.'));
    expect(taken.length).toBeGreaterThan(8);
    expect(taken.filter((name) => !kept.includes(name))).toEqual([]);
  });

  it('gives the container a folder without the token of GitHub', () => {
    for (const id of ['agent-tests', 'e2e-tests']) expect(jobOf(id).body, id).toContain('persist-credentials: false');
  });

  it('saves a cache on main only', () => {
    const saves = /cache\/save@|uses: actions\/cache@/;
    for (const text of [workflow, partWorkflow, nightlyWorkflow, setupAction]) expect(text).not.toMatch(saves);
    for (const { id, body } of cacheJobs) expect(body, id).toMatch(saves);
    // And on no pull request, because no other branch could read it there.
    expect(/^on:\n((?: .*\n)+)/m.exec(cacheWorkflow)![1].match(/^ {2}\w+:/gm)).toEqual(['  push:', '  workflow_dispatch:']);
    expect(cacheWorkflow).toMatch(/^ {2}push:\n {4}branches: \[main\]$/m);
  });
});

describe('the check that a merge needs', () => {
  const gate = jobOf('rust-app');

  it('waits for every other job', () => {
    expect([...gate.needs].sort()).toEqual(jobs.map(({ id }) => id).filter((id) => id !== 'rust-app').sort());
    expect(gate.condition).toBe('${{ always() }}');
  });

  // It fetches no other file, so one import more would end it, and with it every merge.
  it('fetches the script and all that it imports', () => {
    const fetched = /^ {10}sparse-checkout: \|\n((?: {12}.*\n)+)/m.exec(gate.body)![1].trim().split(/\s+/);
    const reached = new Set<string>();
    const follow = (file: string): void => {
      if (reached.has(file)) return;
      reached.add(file);
      for (const [, target] of read(file).matchAll(/(?:from|import)\s*\(?\s*'(\.[^']+)'/g)) follow(path.posix.join(path.posix.dirname(file), target));
    };
    follow('scripts/port-ci/gate.mjs');
    expect(fetched.sort()).toEqual([...reached].sort());
    expect(gate.body).toContain('sparse-checkout-cone-mode: false');
  });

  it('has the name that tested-tree looks for, and another one for a run by hand', () => {
    expect(gate.body).toContain("name: ${{ github.event_name == 'workflow_dispatch' && 'Result' || 'Complete' }}");
    // No job of the other two may have it either.
    for (const { body } of [...cacheJobs, ...jobsIn(partWorkflow)]) expect(body).not.toMatch(/^ {4}name: Complete$/m);
    expect(/^ {10}required: (.*)$/m.exec(jobOf(PLAN).body)?.[1]).toBe('Complete');
  });

  type Results = Record<string, { result: string; outputs?: { jobs?: string } }>;
  /** A run that was asked for these jobs, in which each ended as it should but for `changed`. */
  const results = (changed: Record<string, string> = {}, planned: string[] = PLANNED): Results => ({
    ...Object.fromEntries(gate.needs.map((id) => [id, { result: changed[id] ?? (planned.includes(id) ? 'success' : 'skipped') }])),
    [PLAN]: { result: changed[PLAN] ?? 'success', outputs: { jobs: JSON.stringify(planned) } },
  });
  const isGreen = (needs: Results): boolean => judge(needs).isGreen;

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
    expect(isGreen(results({ lint: 'failure' }, ['checks']))).toBe(false);
    expect(isGreen(results({}, ['checks', 'no-such-job']))).toBe(false);
  });

  it.each([undefined, '', '{}', 'lint'])('is red when the first job answered %j', (answer) => {
    expect(isGreen({ ...results(), [PLAN]: { result: 'success', outputs: { jobs: answer } } })).toBe(false);
  });

  it('ends on the status that GitHub reads', () => {
    const print = vi.spyOn(console, 'log').mockImplementation(() => undefined);
    try {
      const status = (needs: Results): number => endGate({ NEEDS: JSON.stringify(needs) });
      expect(status(results())).toBe(0);
      expect(status(results({ lint: 'failure' }))).toBe(1);
      expect(endGate({})).toBe(1);
    } finally {
      print.mockRestore();
    }
    expect(gate.body).toContain('NEEDS: ${{ toJSON(needs) }}');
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
    expect(screen).toMatchObject({ name: 'board', folder: 'crates/board', drawsScreens: true, hasDocTests: true, examples: ['page'] });
    expect(tool).toMatchObject({ folder: 'crates/tool', drawsScreens: false, hasDocTests: false, examples: ['helper'], otherExamples: ['bench'] });
  });

  it('are those of the workflow', () => {
    for (const [id, system] of [['unit-tests-linux', 'ubuntu-24.04'], ['unit-tests-windows', 'windows-2025']]) {
      const { body } = jobOf(id);
      expect(body).toContain(`runs-on: ${system}\n`);
      expect(body).toContain(`libraries: ${system}\n          ours: ${system}\n`);
      const played = [...body.matchAll(/^ {10}- group: (\w+)\n {12}part: (\d+)\/(\d+)$/gm)].map((match) => match.slice(1));
      expect(played).toHaveLength(copiesOf(jobOf(id)));
      for (const group of [...Object.keys(GROUPS), TOOLS_GROUP]) {
        // Each part once, and all of them. A part that no job plays is a crate that nobody tests.
        const parts = played.filter(([name]) => name === group);
        expect(parts.map(([, index]) => Number(index)), `${system} ${group}`).toEqual(Array.from({ length: Number(parts[0]?.[2] ?? 1) }, (_, index) => index + 1));
        expect(new Set(parts.map((one) => one[2])).size).toBe(1);
      }
      // The names on GitHub count through all groups.
      const numbers = [...body.matchAll(/^ {12}number: (\d+)$/gm)].map(([, number]) => Number(number));
      expect(numbers, id).toEqual(Array.from(played, (_, index) => index + 1));
      expect(body, id).toContain(`matrix.number }}/${played.length})\n`);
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
    // The app is compiled when all others are, so it weighs more than its tests and stands alone.
    const [app] = CRATES.filter(({ name }) => name === 'kangentic-app');
    const same = [app, { ...app, name: 'kangentic-ui-one' }, { ...app, name: 'kangentic-ui-other' }];
    const commands = groupSteps('screens', [], same, { part: '1/2', known: Object.fromEntries(same.map(({ name }) => [name, 10])) }).map(({ args }) => args.join(' ')).join('\n');
    expect(commands).toContain('-p kangentic-app');
    expect(commands).not.toContain('-p kangentic-ui-');
    // So does its core.
    const [git] = CRATES.filter(({ name }) => name === 'kangentic-main-git-core');
    const beside = [{ ...git, name: 'kangentic-core' }, git, { ...git, name: 'kangentic-other' }];
    const known = Object.fromEntries(beside.map(({ name }) => [name, 10]));
    for (const steps of [groupSteps('core', [], beside, { part: '1/2', known }), crateSteps(beside, { part: '1/2', known, hasRecorderFor: () => false })]) {
      const [{ args }] = steps.filter(({ label }) => label === 'tests');
      expect(args.filter((word) => word.startsWith('kangentic-'))).toEqual(['kangentic-core']);
    }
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

  it('fail on any difference in the frozen code, whoever made it', () => {
    const { command, args } = FROZEN_STEP;
    const answer = (words: string[]) => spawnSync(command, words, { cwd: ROOT, encoding: 'utf8' });
    expect(answer(args)).toMatchObject({ status: 0, stdout: '' });
    // Another folder in its place stands for a changed one.
    expect(answer(args.map((word) => word.replace('HEAD:src', 'HEAD:src/shared'))).status).toBe(1);
    expect(read('scripts/port-ci.mjs')).toContain('checks: () => play([FROZEN_STEP, ...checkSteps(');
  });

  it('take the tests of the scripts and the workflows, and none of the frozen app', () => {
    const steps = checkSteps(CRATES, ['port-ci.test.ts', 'ci-workflow-hygiene.test.ts', 'board-store.test.ts', 'port-notes.md']);
    const tests = steps.at(-1)!.args.filter((word: string) => word.startsWith('tests/'));
    expect(tests).toEqual(['tests/unit/port-ci.test.ts', 'tests/unit/ci-workflow-hygiene.test.ts']);
  });

  it('hold the package of the phone app against the crate, on the computer that plays the checks', () => {
    const steps = checkSteps(CRATES, ['port-ci.test.ts']).map(words).join('\n');
    expect(steps).toContain('crates/protocol/fixtures/record.ts --check');
    expect(steps).toContain('port-protocol-types.mjs --check');
    expect(steps).toContain('packages/protocol/tsconfig.build.json');
    expect(steps).toContain('tests/unit/protocol/');
  });

  // Tests take copies for what 0.74.0 has, and these two files compare them with it. This case goes with them and with src/.
  it('play the tests that hold the copies against the original', () => {
    const copies = ['original-copies.test.ts', 'original-canvas-parts.test.ts'];
    const onDisk = fs.readdirSync(path.join(ROOT, 'tests', 'unit'));
    expect(onDisk).toEqual(expect.arrayContaining(copies));
    expect(checkSteps(CRATES, copies).at(-1)!.args).toEqual(expect.arrayContaining(copies.map((name) => `tests/unit/${name}`)));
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
    const parts = /part: \[(.*)\]/.exec(jobOf('lint').body)![1].split(', ');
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
    expect(chosenCommands({ RUN: 'crates', NAMES: ' git-core  app ' })).toEqual([['scripts/port-ci.mjs', 'crates', '1/1', 'git-core', 'app']]);
    expect(chosenCommands({ RUN: 'crates', NAMES: 'app', PART: '2/3' })).toEqual([['scripts/port-ci.mjs', 'crates', '2/3', 'app']]);
    expect(chosenCommands({ RUN: 'container', NAMES: 'a b' })).toEqual([['scripts/port-box.mjs', 'ignored', 'a'], ['scripts/port-box.mjs', 'ignored', 'b']]);
    expect(chosenCommands({ RUN: 'end-to-end' })).toEqual([['scripts/port-box.mjs', 'specs', 'end-to-end']]);
    const both = (...files: string[]) => [['scripts/port-box.mjs', 'specs', ...files], ['scripts/port-box.mjs', 'specs', ...files, '--original']];
    expect(chosenCommands({ RUN: 'end-to-end', NAMES: 'original e2e/a.rs b' })).toEqual(both('e2e/a.rs', 'b'));
    expect(chosenCommands({ RUN: 'end-to-end', NAMES: 'original' })).toEqual(both('end-to-end'));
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
    expect(/description: '(Crates or files.*)'/.exec(partWorkflow)![1]).toContain('Crates and screens need at least one');
    expect(chosenCommands({ RUN: what })[0]).toHaveLength(what === 'crates' ? 3 : 2);
  });

  it('plays each choice of a system on that system alone, and says so when a Mac is asked for anything but crates', () => {
    const asked = /system:[\s\S]*?options: \[(.*)\]/.exec(partWorkflow)![1].split(', ');
    const conditionOf = (id: string): string => jobsIn(partWorkflow).find((job) => job.id === id)!.condition;
    const starts = (id: string, run: string, system: string): boolean =>
      new Function('inputs', `return ${conditionOf(id)}`)({ run, system, names: 'one' }) as boolean;
    const started = (run: string) => Object.fromEntries(asked.map((system) => [system, ['linux', 'windows', 'macos', 'window', 'window-page'].filter((id) => starts(id, run, system))]));
    expect(started('crates')).toEqual({ both: ['linux', 'windows'], linux: ['linux'], windows: ['windows'], macos: ['macos'] });
    expect(started('window')).toEqual({ both: ['window', 'window-page'], linux: ['window'], windows: ['window-page'], macos: ['macos'] });
    expect(jobsIn(partWorkflow).find(({ id }) => id === 'macos')!.body).toMatch(/if: inputs\.run != 'crates'\n {8}run: \|\n {10}echo "::error::.*\n {10}exit 1\n/);
  });

  it('plays each named crate in one part, whatever the number of parts', () => {
    const tested = (part: string): string[] => crateSteps(CRATES, { part, hasRecorderFor: () => false })
      .filter(({ label }) => label === 'compile').flatMap(({ args }) => args.filter((word) => word.startsWith('kangentic-')));
    const total = tested('1/1');
    expect(total.sort()).toEqual(CRATES.map(({ name }) => name).sort());
    for (const [, list] of partWorkflow.matchAll(/'(\["1\/.*?\])'/g)) expect((JSON.parse(list) as string[]).flatMap(tested).sort(), list).toEqual(total);
  });

  it('has the parts that the workflow can be asked for', () => {
    const asked = /parts:[\s\S]*?options: \[(.*)\]/.exec(partWorkflow)![1].split(', ').map((word) => Number(word.replaceAll("'", '')));
    const ofWindows = [...jobsIn(partWorkflow).find(({ id }) => id === 'windows')!.body.matchAll(/'(\["1\/.*?\])'/g)].map(([, list]) => (JSON.parse(list) as string[]));
    expect(ofWindows.map((parts) => parts.length).sort()).toEqual(asked);
    for (const parts of ofWindows) expect(parts).toEqual(parts.map((_, index) => `${index + 1}/${parts.length}`));
  });

  it('is offered by the workflow', () => {
    const options = /options: \[(crates.*)\]/.exec(partWorkflow)![1].split(', ');
    expect(options).toHaveLength(6);
    // The window has a job of its own, which starts the test container by itself.
    for (const run of options.filter((option) => option !== 'window')) expect(chosenCommands({ RUN: run, NAMES: 'one' }).length, run).toBeGreaterThan(0);
  });
});

describe('the real window by hand', () => {
  const jobOfWindow = jobsIn(partWorkflow).find(({ id }) => id === 'window')!;
  /** Each step with a command, with the condition it runs on. */
  const steps = [...jobOfWindow.body.matchAll(/ {6}- run: (.*)\n(?: {8}if: (.*)\n)?/g)].map((match) => ({ command: match[1], condition: match[2] ?? '' }));

  it('plays the window in the test container, and builds packages only when they are asked for', () => {
    expect(jobOfWindow.condition).toContain("inputs.run == 'window'");
    expect(jobOfWindow.body).toMatch(/^ {10}image: 'true'$/m);
    const forPackage = steps.filter(({ condition }) => condition.includes("inputs.names == 'package'")).map(({ command }) => command);
    expect(forPackage).toEqual(['node scripts/port-box.mjs package', 'node scripts/port-box.mjs install', 'node scripts/port-box.mjs window installed']);
    const others = steps.filter(({ condition }) => condition.includes("inputs.names != 'package'")).map(({ command }) => command);
    expect(others).toEqual(['node scripts/port-box/chromium.mjs lint basics', 'node scripts/port-box.mjs window $PARTS']);
    expect(steps).toHaveLength(5);
  });

  it('is played on Windows too, with a page that Linux built', () => {
    const [page, played] = ['window-page', 'window-windows'].map((id) => jobsIn(partWorkflow).find((job) => job.id === id)!);
    expect(page.condition).toContain("inputs.run == 'window'");
    // There is no package of Windows, and to ask for one is an error and no green run of nothing.
    expect(page.condition).toContain("(inputs.names != 'package' || inputs.system == 'windows')");
    expect(page.body).toMatch(/if: inputs\.names == 'package'\n {8}run: \|\n {10}echo "::error::.*\n {10}exit 1\n/);
    expect(played.needs).toEqual(['window-page']);
    expect(played.body).toContain('- run: node scripts/port-ci.mjs window $PARTS\n        shell: bash');
  });

  it('is played on Windows each night, with all parts that end in a few minutes', () => {
    const [page, played, age] = ['window-page', 'window-windows', 'chromium-age'].map((id) => jobsIn(nightlyWorkflow).find((job) => job.id === id)!);
    expect(played.needs).toEqual(['window-page']);
    expect(played.body).toContain('run: node scripts/port-ci.mjs window\n');
    expect(age.body).toContain('run: node scripts/port-chromium.mjs newest --at-most 7\n');
    // The head names what a night costs: a job of a matrix is one for each part.
    const computers = (isMac: boolean) => jobsIn(nightlyWorkflow).filter(({ body }) => /runs-on: macos/.test(body) === isMac).reduce((sum, job) => sum + copiesOf(job), 0);
    expect([computers(true), computers(false)]).toEqual([2, Number(/ and (\d+) others/.exec(nightlyWorkflow)![1])]);
  });

  it('names only crates that are there, also in what no pull request starts', () => {
    const listing = ['ls-files', '--cached', '--others', '--exclude-standard', '-z', '--', 'crates/**/Cargo.toml'];
    const manifests = execFileSync('git', listing, { cwd: ROOT, encoding: 'utf8' }).split('\0').filter((file) => fs.existsSync(path.join(ROOT, file)) && file !== '');
    const there = new Set(manifests.map((file) => /^name = "(.*)"$/m.exec(read(file))?.[1]));
    const named = workflows.flatMap((text) => [...text.matchAll(/ -p (kangentic-[\w-]+)/g)].map((match) => match[1]));
    expect(named.length).toBeGreaterThan(2);
    expect(named.filter((name) => !there.has(name))).toEqual([]);
  });

  it('gets its page without the program, which Linux would compile for minutes and nobody opens there', () => {
    for (const text of [partWorkflow, nightlyWorkflow]) {
      const { body } = jobsIn(text).find(({ id }) => id === 'window-page')!;
      const built = [...body.matchAll(/run: (.*(?:page\.mjs|build-page).*)$/gm)].map((match) => match[1]);
      expect(built).toEqual(['node scripts/port-ci/page.mjs app crates/app/screens', 'cargo run -p kangentic-artifact-page --example build-page -- target/debug/artifact-viewer']);
      expect(body).not.toContain('-p kangentic-app ');
      // Both folders go on to Windows, where the program looks for them.
      expect(body).toContain('            crates/app/screens\n            target/debug/artifact-viewer\n');
    }
  });

  it('takes Chromium where a job of main keeps it, and the script looks there', () => {
    const places = [cacheWorkflow, setupAction].map((text) => [...text.matchAll(/^ +path: (.*cef.*)\n +key: (chromium-.*)$/gm)].map((match) => [match[1], match[2]]));
    expect(places[1]).toHaveLength(1);
    expect(places[0]).toEqual(places[1]);
    expect(places[1][0][0]).toBe('~/AppData/Local/kangentic-port/tools/cef/archives');
    for (const text of [partWorkflow, nightlyWorkflow]) expect(jobsIn(text).find(({ id }) => id === 'window-windows')!.body).toContain("chromium: 'true'");
  });

  it('has a browser and an app built before the parts that need them', () => {
    const labels = (names: string[]) => windowSteps(names, 'there').map(({ label }) => label);
    expect(labels(['places'])).toEqual(['the browser', 'the app', 'places']);
    expect(labels(['soak'])).toEqual(['the browser', 'the checks of the browser', 'the browser, soak']);
    // Its row on memory is known to be red, so nobody gets it without asking.
    expect(labels([])).not.toContain('the browser, soak');
    expect(labels([])).toContain('the browser, sessions');
    // It takes the mouse and the keyboard of the computer.
    const usual = (isOnGitHub: boolean) => windowSteps([], 'there', { isOnGitHub }).map(({ label }) => label);
    expect([usual(true), usual(false)].map((all) => all.includes('the hand of a person'))).toEqual([true, false]);
    // Its windows come in front of all others, so on a person's computer it plays only when that person says so.
    expect([usual(true), usual(false)].map((all) => all.includes('under other windows'))).toEqual([true, false]);
    expect([true, false].map((isOnGitHub) => windowSteps(['covered'], 'there', { isOnGitHub }).at(-1)!.args.includes('--in-front'))).toEqual([true, false]);
    // Its program has the tools for developers and takes the place of the other one, which every other part needs.
    expect(labels(['front', 'places'])).toEqual(['the browser', 'the app', 'places', 'the app with its tools for developers', 'minimized']);
    expect(labels([])).not.toContain('minimized');
    expect(labels(['front'])).toEqual(['the browser', 'the app with its tools for developers', 'minimized']);
    // It clicks and changes a setting of Windows, so only where nobody sits.
    expect([true, false].map((isOnGitHub) => windowSteps(['front'], 'there', { isOnGitHub }).at(-1)!.args.includes('--alone'))).toEqual([true, false]);
    expect(() => windowSteps(['agent'], 'there')).toThrow('no part of the window');
    // Only there does a check get another screen and another program in front, and the hand brings its own.
    const ofADesk = (isOnGitHub: boolean) => windowSteps(['places', 'hand'], 'there', { isOnGitHub }).slice(-2).map(({ args }) => args[0].includes('at-a-desk'));
    expect([ofADesk(true), ofADesk(false)]).toEqual([[true, false], [false, false]]);
    for (const { command, args } of windowSteps(WINDOW_PARTS, 'there')) if (command === 'node') expect(fs.existsSync(path.join(ROOT, args[0])), args[0]).toBe(true);
  });

  it('keeps its pictures also after a check that failed', () => {
    expect(jobOfWindow.body).toMatch(/upload-artifact@.*\n {8}if: \$\{\{ !cancelled\(\) \}\}\n/);
  });
});

describe('the proof that files in Rust can take the place of others', () => {
  const partJob = (id: string): Job => jobsIn(partWorkflow).find((job) => job.id === id)!;
  const isProof = "inputs.run == 'proof'";

  it('has jobs of its own, and no other one plays with it', () => {
    for (const id of ['proof-pages', 'proof-app', 'proof-program', 'proof']) expect(partJob(id).condition, id).toContain(isProof);
    expect(partJob('linux').condition).toMatch(/^inputs\.run != 'proof' && inputs\.run != 'window' && \(.*\)$/);
    expect(partJob('windows').condition).toContain("inputs.run == 'crates'");
  });

  it('takes four computers at most, and each file is in one part', () => {
    expect(copiesOf(partJob('proof-parts'))).toBe(4);
    expect(partJob('proof-parts').body).toContain('PART: ${{ matrix.part }}/4\n');
    expect(partJob('proof-parts').needs).toEqual(['proof-pages', 'proof-app', 'proof-program']);
    // Any files do.
    const some = programSpecs(ROOT).slice(0, 11);
    const shards = proofShards(ROOT, [...some, some[0]], 4);
    expect(shards.flatMap(({ files }) => files).sort()).toEqual([...some].sort());
    expect(shards.every(({ files }) => files.length > 0)).toBe(true);
    // Fewer files than parts leave some with nothing to do.
    expect(proofShards(ROOT, some.slice(0, 1), 4).map(({ files }) => files.length)).toEqual([1, 0, 0, 0]);
  });

  it('makes its list also after a part that failed', () => {
    expect(partJob('proof').needs).toEqual(['proof-parts']);
    expect(partJob('proof').condition).toContain('!cancelled()');
    expect(chosenCommands({ RUN: 'proof', NAMES: 'a b', PART: 'list' })).toEqual([['scripts/port-ci.mjs', 'proof', 'list', 'a', 'b']]);
  });

  it('finds each page and the program where their jobs left them', () => {
    const placesOf = (body: string, action: string) => Object.fromEntries([...body.matchAll(new RegExp(`${action}-artifact@.*\\n(?: {8}if: .*\\n)? {8}with:\\n {10}name: (\\S+)\\n {10}path: (\\S+)`, 'g'))].map((match) => [match[1], match[2]]));
    const uploaded = Object.assign({}, ...['proof-pages', 'proof-app', 'proof-program'].map((id) => placesOf(partJob(id).body, 'upload')));
    expect(Object.keys(uploaded).sort()).toEqual(['app-page', 'canvas-page', 'original', 'programs', 'screen-program']);
    const { body } = partJob('proof-parts');
    expect(body).toContain(`PORT_BOX_PROGRAMS: ${uploaded.programs}\n`);
    expect(uploaded['app-page']).toBe(`${/PORT_BOX_PAGES: (.*)/.exec(body)![1]}/screens`);
    expect(uploaded['canvas-page']).toBe(`${/PORT_BOX_PAGES: (.*)/.exec(body)![1]}/viewer`);
    expect(placesOf(partJob('proof-parts').body, 'download')).toEqual(uploaded);
    expect(placesOf(partJob('proof').body, 'upload')).toEqual({ [ARTIFACT]: `dist/port-ci/proof/${LIST}` });
  });
});

describe('the new lines of a branch', () => {
  const members = new Map([['core', { folder: 'crates/core', dependsOn: [] }], ['window', { folder: 'crates/window', dependsOn: ['core'] }]]);
  type Steps = Parameters<typeof play>[0];
  /** Which crates were counted, and whether the lines were asked for at the end. */
  const playing = (failsAt = -1) => {
    const played: string[] = [];
    const playSteps = async (steps: Steps) => {
      played.push(steps.at(-1)!.args.slice(1).join(' '));
      return played.length - 1 === failsAt ? [{ label: 'x', text: '' }] : [];
    };
    return { played, playSteps };
  };
  const asked = '--changed origin/main';

  it('are counted in their crates, and then in those that use a crate with an open line', async () => {
    const { played, playSteps } = playing();
    expect(await newLines({ counted: ['core'], members, stillOpen: () => 'no test runs crates/core/src/lib.rs:4', playSteps })).toEqual([]);
    expect(played).toEqual(['run core', 'run window', asked]);
  });

  it('need no other crate when none is open', async () => {
    const { played, playSteps } = playing();
    await newLines({ counted: ['core'], members, stillOpen: () => '', playSteps });
    expect(played).toEqual(['run core', asked]);
  });

  it('are asked for also when no crate has to be counted', async () => {
    const { played, playSteps } = playing();
    await newLines({ counted: [], members, stillOpen: () => '', playSteps });
    expect(played).toEqual([asked]);
  });

  it.each([0, 1])('are not judged after a test failed (%i)', async (failsAt) => {
    const { played, playSteps } = playing(failsAt);
    expect(await newLines({ counted: ['core'], members, stillOpen: () => 'no test runs crates/core/src/lib.rs:4', playSteps })).toHaveLength(1);
    expect(played).not.toContain(asked);
  });

  it('are counted by the tool that the container has', () => {
    expect(setup).toContain(`\nLLVM_COV=${LLVM_COV_VERSION}`);
  });

  it('have the whole history, because Git says which are new', () => {
    expect(jobOf('new-lines').body).toContain('fetch-depth: 0');
  });
});

describe('an installer for users', () => {
  const commit = 'a'.repeat(40);
  const green = { id: 1, head_sha: commit, event: 'schedule', status: 'completed', conclusion: 'success', created_at: '2026-12-29T03:00:00Z' };
  type Run = typeof green;
  const asked = async (runs: Partial<Record<string, Partial<Run>[]>>, more: { whom?: string; system?: string; packagesOf?: string; starts?: string; ref?: string; commit?: string } = {}) => {
    const said: string[] = [];
    const ask = async (place: string) => {
      const name = /workflows\/([\w.-]+)\/runs\?head_sha=/.exec(place)![1];
      const found = runs[name];
      if (!found) throw new Error('answered 502');
      return { workflow_runs: found.map((run) => ({ ...green, ...run })) };
    };
    const status = await decide({ whom: 'users', ref: 'refs/heads/main', commit, ...more, ask, say: (text: string) => { said.push(text); } });
    return { status, said: said.join('\n') };
  };
  const both = Object.fromEntries(WHOLE_RUNS.map((name) => [name, [{}]]));

  it('never comes from another run, which only a trial may name', async () => {
    expect(await asked(both, { packagesOf: '123' })).toMatchObject({ status: 1, said: expect.stringContaining('only a trial takes the packages') });
    expect((await asked({}, { whom: 'trial', packagesOf: '123' })).status).toBe(0);
    expect((await asked({}, { whom: 'trial', packagesOf: 'the last one' })).status).toBe(1);
  });

  it('never leaves the updates out for a measurement', async () => {
    expect(await asked(both, { starts: 'pilot' })).toMatchObject({ status: 1, said: expect.stringContaining('only a trial measures starts') });
    expect((await asked(both, { starts: 'none' })).status).toBe(0);
    expect((await asked({}, { whom: 'trial', starts: 'all' })).status).toBe(0);
  });

  it('measures on Windows alone, and is no green run without a number', async () => {
    for (const system of ['linux', 'macos']) expect(await asked({}, { whom: 'trial', starts: 'pilot', system })).toMatchObject({ status: 1, said: expect.stringContaining('measured on Windows') });
    expect((await asked({}, { whom: 'trial', starts: 'pilot', system: 'windows' })).status).toBe(0);
    expect((await asked({}, { whom: 'trial', system: 'linux' })).status).toBe(0);
  });

  it('is built when both whole runs passed on its commit', async () => {
    expect((await asked(both)).status).toBe(0);
    expect((await asked({ ...both, 'rust-ci.yml': [{ conclusion: 'failure', created_at: '2026-12-28T03:00:00Z' }, { event: 'workflow_dispatch' }] })).status).toBe(0);
  });

  it.each([
    ['none ran', [], 'never ran whole'],
    ['only the check of a pull request or a push ran', [{ event: 'pull_request' }, { event: 'push' }], 'never ran whole'],
    ['it was another commit', [{ head_sha: 'b'.repeat(40) }], 'never ran whole'],
    ['it still runs', [{ status: 'in_progress' }], 'still runs'],
    ['it failed after one that passed', [{}, { conclusion: 'failure', created_at: '2026-12-29T09:00:00Z' }], 'ended with failure'],
    ['it was ended', [{ conclusion: 'cancelled' }], 'ended with cancelled'],
    ['GitHub does not say', undefined, 'could not be read'],
  ])('is not when %s', async (_, runs, reason) => {
    for (const name of WHOLE_RUNS) {
      const { status, said } = await asked({ ...both, [name]: runs });
      expect(status).toBe(1);
      expect(said).toContain(`${name} ${reason}`);
    }
  });

  it('is not from another branch, an unknown commit, or for nobody, and a trial says that it is one', async () => {
    expect((await asked(both, { ref: 'refs/heads/trial/one' })).status).toBe(1);
    expect((await asked(both, { commit: '' })).status).toBe(1);
    expect((await asked(both, { whom: '' })).status).toBe(1);
    expect(await asked({}, { whom: 'trial' })).toMatchObject({ status: 0, said: expect.stringContaining('not for users') });
  });

  it('waits for that answer in every job', () => {
    const [first, ...others] = jobsIn(installerWorkflow);
    expect(first.body).toContain('run: node scripts/port-ci/may-ship.mjs');
    // What it is not told it takes for a run that measures nothing, and then an installer for users could leave the updates out.
    for (const [name, input] of [['WHOM', 'whom'], ['SYSTEM', 'system'], ['PACKAGES_OF', 'packages_of'], ['STARTS', 'starts']]) expect(first.body).toContain(`${name}: \${{ inputs.${input} }}`);
    expect(first).toMatchObject({ needs: [], condition: '' });
    // A condition with a status function lets a job run after a no. So those that build have none, and those that update ask for the yes.
    const conditions = Object.fromEntries(others.map(({ id, condition }) => [id, condition]));
    const [two, one] = ["inputs.system != 'linux'", (system: string) => `inputs.system == 'all' || inputs.system == '${system}'`] as const;
    const either = (system: string) => `(inputs.whom == 'users' || ${system})`;
    const builds = "inputs.packages_of == ''";
    const areBuilt = (built: string) => `(inputs.packages_of != '' || (needs.${built}.result == 'success' && needs.old-app.result == 'success'))`;
    const allowed = "!cancelled() && needs.allowed.result == 'success'";
    const plays = (system: string, built: string) => `\${{ ${allowed} && ${built} && inputs.starts == 'none' && ${either(one(system))} }}`;
    const updates = (system: string, built: string) => plays(system, areBuilt(built));
    expect(conditions).toEqual({
      pages: builds, linux: `${builds} && ${either(one('linux'))}`, others: `${builds} && ${either(two)}`, 'old-app': builds,
      'moves-linux': updates('linux', 'linux'), 'home-linux': plays('linux', "(inputs.packages_of != '' || needs.linux.result == 'success')"), 'moves-windows': updates('windows', 'others'), 'moves-macos': updates('macos', 'others'),
      'starts-seed': `\${{ ${allowed} && inputs.starts != 'none' && ${areBuilt('others')} }}`, 'starts-windows': `\${{ ${allowed} && needs.starts-seed.result == 'success' }}`,
    });
    // All that a job updates comes from one run.
    for (const { body } of others.filter(({ id }) => /^(moves|home)-/.test(id))) {
      expect(body.match(/run-id: \$\{\{ inputs\.packages_of \|\| github\.run_id \}\}/g)).toHaveLength(body.match(/download-artifact@/g)!.length);
    }
    expect(others.every(({ needs }) => needs.includes('allowed'))).toBe(true);
    expect(installerWorkflow).not.toContain('continue-on-error');
    // Those of the night that hold the lines and the Mac have to be in the run it asks for.
    expect(jobsIn(nightlyWorkflow).every(({ condition }) => condition === '')).toBe(true);
  });

  it('leaves a system out only of a trial', () => {
    // These two are only built, so their next version is of no use to anybody.
    const onlyThis = [...installerWorkflow.matchAll(/^ {10}- os: ([\w.-]+)\n {12}version: next$/gm)].map(([, value]) => value);
    expect(onlyThis).toEqual(['ubuntu-24.04-arm', 'macos-26-intel']);
    const left = [...installerWorkflow.matchAll(/^ {10}- os: (.*)$/gm)].map(([, value]) => value).filter((value) => !onlyThis.includes(value));
    expect(left).toHaveLength(6);
    for (const value of left) expect(value).toMatch(/^\$\{\{ inputs\.whom != 'users' && .* && '[\w.-]+' \|\| 'none' \}\}$/);
    // Those that measure starts stand in place of the ones that update.
    const computers = jobsIn(installerWorkflow).filter(({ id }) => !id.startsWith('starts-')).map(({ body }) => {
      const matrix = /^ {6}matrix:\n((?: {8}.*\n)+)/m.exec(body)?.[1] ?? '';
      const lists = [...matrix.matchAll(/^ {8}\w+: \[(.*)\]$/gm)].map(([, values]) => values.split(', '));
      const every = lists.reduce((total, values) => total * values.length, 1);
      const systems = lists.find((values) => values.some((value) => /^(macos|ubuntu)-/.test(value))) ?? [];
      const without = systems.filter((system) => onlyThis.includes(system));
      const isMac = (system: string) => system.startsWith('macos-');
      const macs = /runs-on: macos/.test(body) ? 1 : (every / (systems.length || 1)) * systems.filter(isMac).length - without.filter(isMac).length;
      return { all: every - without.length, macs };
    });
    const sum = (of: 'all' | 'macs') => computers.reduce((total, one) => total + one[of], 0);
    expect([sum('all'), sum('macs')]).toEqual([18, 5]);
    expect(installerWorkflow).toContain('# It costs eighteen computers, and five of them are Macs, four at once.');
  });
});

describe('the breaks of the night', () => {
  const all = [{ name: 'git', folder: 'crates/main/git', drawsScreens: false }, { name: 'pty', folder: 'crates/main/pty', drawsScreens: false }, { name: 'board', folder: 'crates/renderer/board', drawsScreens: true }];
  const chosenFrom = (rows: string[]) => chooseFiles({ added: addedLines(rows.join('\n')), crates: all, canBreak: (file: string) => !file.includes('gone') });

  it('are in the crate that grew most, and in its largest files', () => {
    expect(chosenFrom([
      '5\t1\tcrates/main/git/src/a.rs', '9\t0\tcrates/main/pty/src/one.rs', '6\t0\tcrates/main/git/src/a.rs', '3\t0\tcrates/main/git/src/b.rs', '2\t0\tcrates/main/git/src/c.rs', '1\t9\tcrates/main/git/src/d.rs',
      '900\t0\tcrates/renderer/board/src/lib.rs', '',
    ])).toMatchObject({ name: 'git', files: ['a', 'b', 'c'].map((name) => `crates/main/git/src/${name}.rs`), left: ['crates/main/git/src/d.rs'] });
  });

  it('are in no test, no text, no file that is gone, and nowhere when only those landed', () => {
    expect(chosenFrom(['9\t0\tcrates/main/git/src/a_tests.rs', '9\t0\tcrates/main/git/src/a/tests.rs', '9\t0\tcrates/main/git/tests/main.rs', '9\t0\tcrates/main/git/src/a/tests/one.rs', '-\t-\tcrates/main/git/src/x.png', '9\t0\tcrates/main/git/src/gone.rs', '0\t4\tcrates/main/git/src/a.rs'])).toBeUndefined();
  });

  it('are never in the core, which takes minutes to compile for each of them', () => {
    const crates = [...all, { name: 'kangentic-core', folder: 'crates/main/core', drawsScreens: false }];
    const added = addedLines(['900\t0\tcrates/main/core/src/lib.rs', '5\t0\tcrates/main/git/src/a.rs'].join('\n'));
    expect(chooseFiles({ added, crates, canBreak: () => true })).toMatchObject({ name: 'git' });
  });

  it('are in no file that calls the browser, which only a page runs', () => {
    for (const text of ['use web_sys::MouseEvent;', 'use wasm_bindgen::JsCast;', 'let now = js_sys::Date::now();', 'use dioxus::prelude::*;']) expect(callsBrowser(text)).toBe(true);
    expect(callsBrowser('use crate::web_system::Row;\n// Like the original, without dioxusly words.')).toBe(false);
  });

  it('are in no file that another system compiles, by its mod line or one above it', () => {
    const files: Record<string, string> = {
      'a/src/lib.rs': 'mod system;\n#[cfg(target_os = "macos")]\npub mod mac;\n/// Both.\n#[cfg(any(windows, target_os = "linux"))]\n#[doc(hidden)]\npub(crate) mod shared;\n#[cfg(feature = "devtools")]\nmod tools;\n',
      'a/src/system.rs': '#[cfg(windows)]\nmod windows;\n#[cfg(not(windows))]\nmod other;\nmod windows_too;\n',
      'a/src/system/windows.rs': 'mod blur;\n',
      'a/src/mac.rs': 'mod dock;\n',
      'a/src/whole.rs': '//! Only there.\n#![cfg(windows)]\n',
      'a/src/inside.rs': 'use std::fs;\n#[cfg(windows)]\nfn one() {}\n',
    };
    const isThere = (name: string) => isInContainer(`a/src/${name}.rs`, (file: string) => files[file]);
    expect(['system/windows', 'system/windows/blur', 'mac', 'mac/dock', 'whole'].filter(isThere)).toEqual([]);
    const compiled = ['lib', 'system', 'system/other', 'system/windows_too', 'shared', 'tools', 'inside'];
    expect(compiled.filter(isThere)).toEqual(compiled);
    // The three files of the night of 31 December.
    const read = (file: string) => (fs.existsSync(path.join(ROOT, file)) ? fs.readFileSync(path.join(ROOT, file), 'utf8') : undefined);
    const windows = 'crates/main/browser/app-window/src/system/windows';
    const three = [`${windows}.rs`, ...fs.readdirSync(path.join(ROOT, windows)).map((name) => `${windows}/${name}`)].filter((file) => file.endsWith('.rs'));
    expect(three.length).toBeGreaterThan(2);
    for (const file of three) expect(isInContainer(file, read), file).toBe(false);
  });

  it.each([
    ['windows', false], ['unix', true], ['not(windows)', true], ['target_os = "macos"', false], ['any(windows, target_os = "linux")', true], ['all(unix, not(target_os = "macos"))', true],
    ['all(windows, feature = "devtools")', false], ['all(unix, feature = "devtools")', undefined], ['any(windows, feature = "devtools")', undefined], ['not(feature = "devtools")', undefined], ['target_family = "wasm"', false],
  ])('know whether cfg(%s) holds in the container', (condition, holds) => {
    expect(holdsInContainer(condition)).toBe(holds);
  });

  it('are about an hour of them, and another share the next night', () => {
    const day = 24 * 60 * 60 * 1000;
    expect(shareOfNight(800, day)).toEqual([]);
    expect(shareOfNight(0, day)).toEqual([]);
    const nights = [30, 31, 32, 33].map((night) => shareOfNight(1810, night * day + 1));
    expect(nights).toEqual([['--shard=0/3'], ['--shard=1/3'], ['--shard=2/3'], ['--shard=0/3']]);
    // The container refuses any other words.
    expect(readBoxArguments(['mutants', 'git', 'crates/main/git/src/a.rs', ...nights[1]])).toMatchObject({ inside: ['git', 'crates/main/git/src/a.rs', '--shard=1/3'] });
  });

  it('are red only when nothing could be broken', () => {
    const missed = 'Breaks: 3 noticed, 1 not noticed, 0 never ended, 0 do not compile\nnot noticed  a.rs: x\n';
    expect(judgeBreaks(2, missed)).toEqual({ passed: true, missed: ['not noticed  a.rs: x'] });
    expect(judgeBreaks(0, 'Breaks: 3 noticed, 0 not noticed')).toEqual({ passed: true, missed: [] });
    // Ten that nobody noticed, and not one that somebody did: the container did not compile them.
    const none = (count: number) => `Breaks: 0 noticed, ${count} not noticed, 0 never ended, 0 do not compile\n${'not noticed  a.rs: x\n'.repeat(count)}`;
    expect([none(9), none(10), none(10).replace(' 0 noticed', ' 1 noticed')].map((results) => judgeBreaks(2, results).passed)).toEqual([true, false, true]);
    // The tests failed without a break, the container never began, and it was ended.
    for (const [status, results] of [[4, 'Breaks: 0 noticed'], [2, ''], [2, 'Breaks: 0 noticed'], [null, missed]] as const) expect(judgeBreaks(status, results).passed).toBe(false);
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
    expect(programArguments([]).join(' ')).toContain(PROGRAMS.map((name) => `-p ${name}`).join(' '));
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

  it('are handed over whole or not at all, without what an earlier build left', () => inFolder((folder) => {
    written(path.join(folder, 'debug/app'), 'x'.repeat(2 * 1024 ** 2));
    written(path.join(folder, 'debug/app.d'), 'not a program');
    written(path.join(folder, 'kept/old'), 'old');
    expect(keepPrograms(['app'], path.join(folder, 'debug'), path.join(folder, 'kept'))).toBe(2);
    expect(fs.readdirSync(path.join(folder, 'kept'))).toEqual(['app']);
    expect(() => keepPrograms(['app', 'gone'], path.join(folder, 'debug'), path.join(folder, 'kept'))).toThrow('ENOENT');
  }));

  it('go where port-box.mjs looks for them', () => {
    const { body } = jobOf('e2e-tests');
    const variable = (name: string): string => new RegExp(`^ {6}${name}: (.*)$`, 'm').exec(body)![1];
    const downloads = Object.fromEntries([...body.matchAll(/download-artifact@.*\n {8}with:\n {10}name: (\S+)\n {10}path: (\S+)/g)].map((match) => [match[1], match[2]]));
    const uploaded = (id: string, name: string): string => new RegExp(`name: ${name}\\n {10}path: (\\S+)`).exec(jobOf(id).body)![1];
    expect([uploaded('build-app', 'programs'), downloads.programs]).toEqual(Array(2).fill(variable('PORT_BOX_PROGRAMS')));
    expect([uploaded('build-app-pages', 'app-page'), downloads['app-page']]).toEqual(Array(2).fill(`${variable('PORT_BOX_PAGES')}/screens`));
    expect(downloads['canvas-page']).toBe(`${variable('PORT_BOX_PAGES')}/viewer`);
    expect(jobOf('build-app').body).toMatch(/path: \.vite\/build\n {10}include-hidden-files: true/);
    expect(downloads.original).toBe('.vite/build');
  });
});

describe('the two pages of the app', () => {
  it('are built at once, each in a folder that no other build waits for', () => {
    const steps = appPagesSteps();
    expect(steps.map(({ besideOthers }) => besideOthers)).toEqual([true, true]);
    expect(new Set(steps.map((step) => ('environment' in step ? step.environment.CARGO_TARGET_DIR : 'target'))).size).toBe(2);
  });

  it('are built by main in the same words, so their answers are found', () => {
    for (const text of [jobOf('build-app-pages').body, cacheWorkflow]) expect(text).toContain('run: node scripts/port-ci.mjs app-pages\n');
  });
});

describe('the parts of the end to end tests', () => {
  const total = Number(/part: \[(.*)\]/.exec(jobOf('e2e-tests').body)![1].split(', ').length);

  it('hold each file once, and are as many as the job says', () => {
    const files = programShards(ROOT, total).flatMap((shard: { files: string[] }) => shard.files);
    expect(files.length).toBeGreaterThan(50);
    expect([...files].sort()).toEqual([...programSpecs(ROOT)].sort());
    expect(files.every((file) => file.startsWith('e2e/'))).toBe(true);
    expect(jobOf('e2e-tests').body).toContain(`matrix.part }}/${total}\n`);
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
  const total = Number(/part: \[(.*)\]/.exec(jobOf('agent-tests').body)![1].split(', ').length);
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
    expect(jobOf('agent-tests').body).toContain(`ignored ${'$'}{{ matrix.part }}/${total}\n`);
  });

  it('take a new test into exactly one of them, wherever it is in the list', () => {
    for (const added of ['a_new_one', 'zz::the_last_one']) expect(cut([...names, added]).filter((name) => name === added)).toEqual([added]);
  });
});

describe('the parts of the screen tests', () => {
  const total = Number(/shardIndex: \[(.*)\]/.exec(jobOf('ui-tests').body)![1].split(', ').length);

  it('hold each file once', () => {
    const files = screenShards(ROOT, total).flatMap((shard: { files: string[] }) => shard.files);
    expect(files.length).toBeGreaterThan(10);
    expect([...files].sort()).toEqual([...screenSpecs(ROOT)].sort());
    expect(files).toEqual(expect.arrayContaining(CANVAS_SPECS));
  });

  it('find the page for canvases and the tests in Rust where their own jobs build them', () => {
    for (const [name, job, taker] of [['canvas-page', 'build-app-pages', 'ui-tests'], ['screen-program', 'build-ui-tests', 'ui-tests'], ['screen-program', 'build-ui-tests', 'e2e-tests']]) {
      const { body } = jobOf(taker);
      const place = new RegExp(`name: ${name}\\n {10}path: (\\S+)`);
      expect(place.exec(body)![1], name).toBe(place.exec(jobOf(job).body)![1]);
    }
    expect(read('scripts/port-ci.mjs')).toContain("const TEST_PROGRAMS = path.join(ROOT, 'dist', 'port-ci', 'screen-program');");
  });

  it('are as many as the job says', () => {
    expect(jobOf('ui-tests').body).toContain(`matrix.shardIndex }}/${total}\n`);
  });

  it('are weighed by the last time of each file', () => {
    const line = (spec: string, ...times: number[]): string => JSON.stringify({ spec, cases: times.map((ms) => ({ ms })) });
    expect(secondsFrom([`${line('ui/b.spec.ts', 9000)}\n${line('e2e/c.spec.ts', 1)}\n`, `${line('ui/a.spec.ts', 1000, 250)}\n${line('ui/b.spec.ts', 2000)}`]))
      .toEqual({ files: { 'e2e/c.spec.ts': { seconds: 0, tests: 1 }, 'ui/a.spec.ts': { seconds: 1.3, tests: 2 }, 'ui/b.spec.ts': { seconds: 2, tests: 1 } } });
  });

  it('and the crates, from the log of a run', () => {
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
    ].join('\n');
    expect(secondsFromLog(log)).toEqual({ crates: { 'kangentic-git-core': 9.3 } });
  });
});

describe('what the computers of GitHub get', () => {
  it('is what the test container has', () => {
    expect(rustVersion(setup)).toMatch(/^1\.\d+\.\d+$/);
    const packages = linuxPackages(setup);
    expect(packages.length).toBeGreaterThan(5);
    expect(packages.filter((name: string) => !/^[a-z0-9][a-z0-9.+-]+$/.test(name))).toEqual([]);
    // The packages people install come from the compiler that everything was tested with.
    expect(rustVersion(read('scripts/port-box/setup-package.sh'))).toBe(rustVersion(setup));
    expect(() => rustVersion('')).toThrow();
    expect(() => linuxPackages('')).toThrow();
  });

  it('is the Node of the test container, but for the frozen app', () => {
    const inContainer = /^NODE=(.+)$/m.exec(read('scripts/port-box/setup.sh'))![1];
    expect(setupAction).toContain(`\n    default: ${inContainer}\n`);
    expect(workflows.join('').match(/^ +node: .+$/gm)).toEqual([expect.stringMatching(/node: 24\.\d+\.\d+$/)]);
  });

  it('are the page tools that the app asks for', () => {
    const live = read('crates/app/src/tooling/live.rs');
    expect(live).toContain(`const DX_VERSION: &str = "${DX_VERSION}";`);
    expect(live).toContain(`const TAILWIND_VERSION: &str = "${TAILWIND_VERSION}";`);
    // The page of the app is built here without the app, so what that adds to it is in both.
    expect(live).toContain(`const EMPTY_PAGE: &str = ${JSON.stringify(EMPTY_PAGE)};`);
    expect(read('scripts/port-box/setup.sh')).toContain(`\nLLVM_COV=${LLVM_COV_VERSION}\n`);
    // Another version refuses the page. So whoever takes a new one of the library changes it, with its hash.
    expect(read('Cargo.lock')).toContain(`name = "wasm-bindgen"\nversion = "${BINDGEN_VERSION}"`);
    expect(read('crates/app/src/tooling/package.rs')).toContain(`TAURI_VERSION: &str = "${BUNDLER_VERSION}"`);
    for (const { sha256 } of [...Object.values(SCCACHE), ...Object.values(BUNDLER), LLVM_COV, BINARYEN, BINDGEN]) expect(sha256).toMatch(/^[0-9a-f]{64}$/);
  });

  // Else `dx` fetches it by itself at the end of a build, with one try, and a pull request fails when that one does.
  it('has the optimizer where dx looks, before dx builds a page', async () => {
    const home = fs.mkdtempSync(path.join(os.tmpdir(), 'port-ci-tools-'));
    try {
      const put = (...place: string[]) => {
        const file = path.join(home, ...place);
        fs.mkdirSync(path.dirname(file), { recursive: true });
        fs.writeFileSync(file, 'a program');
      };
      put('kangentic-port', 'tools', 'bin', 'dx');
      put('kangentic-port', 'tools', `tailwindcss-${TAILWIND_VERSION}`, 'tailwindcss');
      put('packed', 'binaryen-version_127', 'bin', 'wasm-opt');
      spawnSync('tar', ['-czf', 'release.tar.gz', 'binaryen-version_127'], { cwd: path.join(home, 'packed') });
      const asked: string[] = [];
      const get = async ({ url }: { url: string }) => {
        asked.push(url);
        return fs.readFileSync(path.join(home, 'packed', 'release.tar.gz'));
      };
      for (let count = 0; count < 2; count += 1) await fetchTools({ XDG_DATA_HOME: home }, { get, platform: 'linux' });
      expect(fs.existsSync(path.join(home, '.dx', 'tools', 'binaryen-129', 'bin', 'wasm-opt'))).toBe(true);
      expect(asked).toEqual([BINARYEN.url]);
      // What this `dx` fetches itself, though its folder says 129. Else a page from GitHub is made by another program than one from here.
      // Another `dx` can want another one: look at both numbers in its `wasm_opt.rs`.
      expect(DX_VERSION).toBe('0.7.10');
      expect(BINARYEN.url).toContain('/version_127/binaryen-version_127-x86_64-linux.tar.gz');
    } finally {
      fs.rmSync(home, { recursive: true, force: true });
    }
  });
});

describe('the bundler', () => {
  it('is the one of the processor, and a computer without one is told so', async () => {
    expect(Object.entries(BUNDLER).map(([computer, { url }]) => [computer, /cargo-tauri-(.*)\.zip$/.exec(url)?.[1]])).toEqual([
      ['win32-x64', 'x86_64-pc-windows-msvc'], ['darwin-arm64', 'aarch64-apple-darwin'], ['darwin-x64', 'x86_64-apple-darwin'],
    ]);
    await expect(fetchBundler('nowhere', 'win32', 'arm64')).rejects.toThrow('no bundler for win32 on arm64');
  });
});

describe('the parts of our own by night', () => {
  it('are played one by one, so a part that fails hides none of the others', () => {
    const [tools, ...parts] = ownPartsSteps(['drag', 'charts']);
    expect(tools).toMatchObject({ command: 'rustup', stopsTheRest: true });
    expect(parts.map(({ label, args }) => [label, ...args])).toEqual([['drag', 'scripts/port-own-parts.mjs', 'drag'], ['charts', 'scripts/port-own-parts.mjs', 'charts']]);
    expect(parts.some((step) => 'stopsTheRest' in step)).toBe(false);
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
