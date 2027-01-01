import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import vm from 'node:vm';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { chosenSpecs, didNodeEnd, isEndedByNode, judge, readArguments, resultsFolder, screensLeft, summary } from '../../scripts/port-spec.mjs';
import { buildFeatures, buildSettings, filesWithTestStores, isFresh } from '../../scripts/port-spec/build-page.mjs';
import { causeOf, drawnIds, withSetupErrors } from '../../scripts/port-spec/causes.mjs';
import { isVirtualMachine, mayRunHere, refuseOutsideVm, RUNS_HERE, VM_MARK } from '../../scripts/port-spec/end-to-end.mjs';
import { CANVAS_SPECS, allSpecs, fileOf, leftOutProblems, readGroups, readLeftOut, specOf, specsForTexts, specsNamed } from '../../scripts/port-spec/files.mjs';
import { moveDate, shiftTo } from '../../scripts/port-spec/clock';
import { coreScript } from '../../scripts/port-spec/page-core.mjs';
import { bridgeScript } from '../../scripts/port-spec/page-bridge.mjs';
import { asSavedNow, rewriteOlderSettings, withNewsShown } from '../../scripts/port-spec/older-settings.mjs';
import { buildPortProgram } from '../../scripts/port-spec/programs.mjs';
import PortSpecReporter, { countedIn, read as readCase } from '../../scripts/port-spec/reporter.mjs';
import { buildKey, listCases, openResults, runKey, takeTurn, textKey } from '../../scripts/port-spec/results.mjs';
import { buildShapes, MISSING_IS_ON } from '../../scripts/port-spec/shapes.mjs';
import { startServer } from '../../scripts/port-spec/serve.mjs';
import { readTable } from '../../scripts/port-spec/table.mjs';
import { COPIED } from '../../scripts/port-spec/vm-folder.mjs';

const ROOT = path.resolve(__dirname, '..', '..');

/** Built once: it reads all types of the original, which takes seconds. */
let shapes: ReturnType<typeof buildShapes> | undefined;
function shapesOfTheOriginal() {
  shapes ??= buildShapes(ROOT, readTable(ROOT));
  return shapes;
}

const NO_SHAPES = { types: {}, takes: {}, answers: {}, pushes: {}, missing: {}, stores: {} };

function failure(about: Partial<{ errors: string[]; notes: string[]; console: string[]; pageErrors: string[] }>) {
  return { status: 'failed', errors: [], notes: [], console: [], pageErrors: [], ...about };
}

describe('port-spec', () => {
  let folder: string;

  beforeEach(() => {
    folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-spec-test-'));
  });

  afterEach(() => {
    fs.rmSync(folder, { recursive: true, force: true });
  });

  describe('settings in the older form', () => {
    const older = { claude: { cliPath: '/mock/claude.js', permissionMode: 'default', maxConcurrentSessions: 5 }, git: { worktreesEnabled: false } };

    it('gets the form that 0.74.0 saves', () => {
      expect(asSavedNow(older)).toEqual({
        git: { worktreesEnabled: false },
        agent: { cliPaths: { claude: '/mock/claude.js' }, permissionMode: 'default', maxConcurrentSessions: 5 },
      });
      expect(asSavedNow({ claude: { cliPath: null } })).toEqual({ agent: { cliPaths: {} } });
      const both = { claude: { maxConcurrentSessions: 8 }, agent: { maxConcurrentSessions: 20 } };
      expect(asSavedNow(both)).toEqual({ agent: { maxConcurrentSessions: 20 } });
    });

    it('names the version of the port where a spec wrote the one of Electron', () => {
      const versions = { electron: '45.0.1', app: '0.74.0' };
      const shown = (version: string) => withNewsShown({ lastWhatsNewShownVersion: version }, versions).lastWhatsNewShownVersion;
      expect(shown('45.0.1')).toBe('0.74.0');
      // A spec about the Updates page names an earlier one on purpose.
      expect(shown('0.73.0')).toBe('0.73.0');
      expect(withNewsShown({}, versions)).toEqual({});
    });

    it('leaves a new file and a broken one as they are', () => {
      const file = path.join(folder, 'config.json');
      for (const text of ['{"agent":{}}', '{ broken', '[]']) {
        fs.writeFileSync(file, text);
        rewriteOlderSettings(folder);
        expect(fs.readFileSync(file, 'utf8')).toBe(text);
      }
      fs.writeFileSync(file, JSON.stringify(older));
      rewriteOlderSettings(folder);
      expect(JSON.parse(fs.readFileSync(file, 'utf8'))).toEqual(asSavedNow(older));
    });
  });

  it('moves the date of a page, and leaves a date that somebody names', () => {
    const wanted = '2027-01-02T10:30';
    const read = (code: string) => vm.runInNewContext(`(${moveDate})(${shiftTo(wanted)}); ${code}`) as unknown;
    const start = new Date(wanted).getTime();
    for (const code of ['Date.now()', 'new Date().getTime()', 'Date.parse(Date())', 'class Late extends Date {} new Late().getTime()']) {
      const now = Number(read(code));
      expect(now, code).toBeGreaterThanOrEqual(start - 1000);
      expect(now, code).toBeLessThan(start + 60_000);
    }
    expect(read('new Date(2020, 1, 3).getFullYear()')).toBe(2020);
    expect(read('Date.UTC(2020, 0, 1)')).toBe(Date.UTC(2020, 0, 1));
    expect(read('new Date() instanceof Date && new Date().constructor === Date')).toBe(true);
  });

  describe('what a run plays', () => {
    const specs = ['ui/toast-behavior.spec.ts', 'ui/toast.spec.ts', 'e2e/session-exit.spec.ts'];
    const groups = new Map([['check-board', ['ui/toast.spec.ts']], ['check-tools', []]]);
    const chosen = (words: string[]) => chosenSpecs(readArguments(words), { specs, groups, changed: () => [specs[2]] });

    it('takes a group, a folder, and a file with or without its folder and ending', () => {
      expect(chosen(['check-board'])).toEqual(['ui/toast.spec.ts']);
      expect(chosen(['ui'])).toEqual(specs.slice(0, 2));
      expect(chosen(['screens'])).toEqual(specs.slice(0, 2));
      expect(chosen(['end-to-end'])).toEqual([specs[2]]);
      for (const name of ['toast-behavior', 'ui/toast-behavior.spec.ts', 'tests\\app\\screens\\toast-behavior.spec.ts']) {
        expect(chosen([name])).toEqual(['ui/toast-behavior.spec.ts']);
      }
      expect(chosen(['toast', 'check-board', '--changed'])).toEqual(['ui/toast.spec.ts', 'e2e/session-exit.spec.ts']);
    });

    it('refuses a name nobody has, an empty group, and more than three workers', () => {
      expect(() => chosen(['no-such'])).toThrow('no-such');
      expect(() => chosen(['check-tools'])).toThrow('no specs');
      expect(() => chosen([])).toThrow('Name a group');
      expect(() => readArguments(['ui', '--workers', '4'])).toThrow('1, 2 or 3');
      expect(() => readArguments(['ui', '--date', 'someday'])).toThrow('--date is a date');
      for (const date of ['2027-01-02T10:30', '2027-01-02']) expect(readArguments(['ui', '--date', date]).date).toBe('2027-01-02T10:30');
      expect(() => readArguments(['--headed'])).toThrow('no option');
    });

    it('passes over a file of the port alone for the original, and says so when nothing is left', () => {
      const files = ['e2e/two-programs.rust.spec.ts', 'e2e/session-exit.spec.ts'];
      const chosenOf = (...words: string[]) => chosenSpecs(readArguments(words), { specs: files, groups, changed: () => files.slice(0, 1) });
      for (const words of [['--all'], ['end-to-end'], ['two-programs.rust', 'session-exit']]) {
        expect(chosenOf(...words, '--original')).toEqual(files.slice(1));
      }
      expect(chosenOf('two-programs.rust')).toEqual(files.slice(0, 1));
      expect(() => chosenOf('two-programs.rust', '--original')).toThrow('Only the port plays');
      expect(chosenOf('--changed', '--original')).toEqual([]);
    });

    it('keeps the results of each browser and of the original apart', () => {
      const folders = [[], ['--webkit'], ['--original'], ['--original', '--webkit']].map((words) => resultsFolder(readArguments(['ui', ...words])));
      expect(folders).toEqual(['port', 'port-webkit', 'original', 'original-webkit']);
    });

    it('finds the specs that look at what changed', () => {
      const read = (spec: string) => (spec.includes('behavior')
        ? "page.getByTestId('toast-close')"
        : `page.locator('[data-testid="task-card"]')`);
      const text = 'button { "data-testid": "toast-close" }';
      expect(specsForTexts([text], { specs: specs.slice(0, 2), read })).toEqual(['ui/toast-behavior.spec.ts']);
    });

    it('has every file of the groups on the disk', () => {
      const all = allSpecs(ROOT);
      const grouped = [...readGroups(ROOT).values()].flat();
      expect(grouped.filter((spec) => !all.includes(spec))).toEqual([]);
      for (const spec of all) expect(specOf(path.join(ROOT, fileOf(spec)))).toBe(spec);
    });

    it('finds a case in every file of the whole app', () => {
      const endToEnd = allSpecs(ROOT).filter((spec) => spec.startsWith('e2e/'));
      expect(endToEnd).toContain('e2e/board_prompt_runs_once.rs');
      const cases = listCases(ROOT, endToEnd);
      expect(endToEnd.filter((spec) => !cases.get(spec)?.length)).toEqual([]);
    }, 60_000);
  });

  describe('files that start agents or shells', () => {
    const agentSpec = 'e2e/session-exit.spec.ts';
    const asVm = () => 'Microsoft Corporation Virtual Machine';
    const asDesktop = () => 'ASUS System Product Name';

    it('are refused here, and a flag or the mark alone does not lift it', () => {
      expect(() => refuseOutsideVm(folder, agentSpec, asVm)).toThrow('needs the VM');
      fs.writeFileSync(path.join(folder, VM_MARK), '{}');
      expect(() => refuseOutsideVm(folder, agentSpec, asDesktop)).toThrow('needs the VM');
      expect(isVirtualMachine(folder, asVm)).toBe(true);
      expect(() => refuseOutsideVm(folder, agentSpec, asVm)).not.toThrow();
    });

    it('are all but the ones on the list', () => {
      const endToEnd = allSpecs(ROOT).filter((spec) => spec.startsWith('e2e/'));
      expect(endToEnd.filter((spec) => mayRunHere(spec, { isVm: false })).sort()).toEqual([...RUNS_HERE].sort());
      expect(endToEnd.length).toBeGreaterThan(RUNS_HERE.size);
    });

    it('take a file in Rust for the test container alone, which a virtual machine is not', () => {
      const inRust = 'e2e/session_exit.rs';
      expect(mayRunHere(inRust, { isVm: true, isBox: false })).toBe(false);
      expect(mayRunHere(inRust, { isVm: true, isBox: true })).toBe(true);
      expect(mayRunHere(agentSpec, { isVm: true, isBox: false })).toBe(true);
    });

    it('are refused by the launcher too, which Playwright reaches without the script', async () => {
      const { launchProgram } = await import('../../scripts/port-spec/electron-launcher');
      await expect(launchProgram({}, agentSpec, {})).rejects.toThrow('needs the VM');
    });

    it('get the program that lies beside them in the folder of the VM, where there is no cargo', () => {
      fs.writeFileSync(path.join(folder, VM_MARK), '{}');
      const cargo = () => { throw new Error('there is no cargo'); };
      expect(path.dirname(buildPortProgram(folder, cargo))).toBe(path.join(folder, 'port-program'));
    });

    it('have no way in through a file on the list that names an agent or a shell', () => {
      for (const spec of RUNS_HERE) {
        const text = fs.readFileSync(path.join(ROOT, fileOf(spec)), 'utf8');
        expect(text, spec).not.toMatch(/shared-app|mockAgentPath|resolveMockAgentPath|createTask\(|moveTaskIpc|child_process|taskkill/);
      }
    });
  });

  it('takes all that its scripts load into the folder for a Windows machine', () => {
    const isCopied = (file: string) => COPIED.some((name) => file === name || file.startsWith(`${name}/`));
    const scripts = ['scripts/port-spec', 'scripts/port-bench'].flatMap((folder) => (
      fs.readdirSync(path.join(ROOT, folder)).filter((name) => /\.(mjs|ts)$/.test(name)).map((name) => `${folder}/${name}`)
    ));
    const loaded = ['scripts/port-spec.mjs', ...scripts].flatMap((script) => (
      [...fs.readFileSync(path.join(ROOT, script), 'utf8').matchAll(/(?:from |import\()'(\.[^']+)'/g)]
        .map((match) => path.posix.join(path.posix.dirname(script), match[1]))
    ));
    expect(loaded).toContain('scripts/lib/build-environment.mjs');
    expect(loaded.filter((file) => !isCopied(file))).toEqual([]);
  });

  describe('the cases left out', () => {
    it('each have a reason and a proof, and name a case that is there', () => {
      const leftOut = readLeftOut(ROOT);
      const all = allSpecs(ROOT);
      const named = [...new Set(leftOut.filter((entry: { case: string }) => entry.case !== '*').map((entry: { file: string }) => entry.file))];
      const cases = listCases(ROOT, named.filter((file) => all.includes(file as string)));
      expect(leftOutProblems(leftOut, (file: string) => (all.includes(file) ? cases.get(file) ?? [] : null))).toEqual([]);
      // Playwright reads the files, which takes longer than the 5 seconds of a test while the computer is busy.
    }, 60_000);

    it('are refused without a reason, with "fails" as one, and for a case or a file nobody has', () => {
      const entry = { file: 'ui/a.spec.ts', case: 'one', reason: "It reads React's own tree", proof: 'a walk' };
      const problems = (changed: object) => leftOutProblems([{ ...entry, ...changed }], (file: string) => (file === entry.file ? ['one'] : null));
      expect(problems({})).toEqual([]);
      expect(problems({ proof: ' ' })).toEqual(['ui/a.spec.ts: one has no proof']);
      expect(problems({ reason: 'Fails' })).toEqual(['ui/a.spec.ts: one: that it fails is no reason']);
      expect(problems({ case: 'two' })).toEqual(['ui/a.spec.ts: two is no case of that file']);
      expect(problems({ page: 'shipping' })).toEqual(['ui/a.spec.ts: one names a page nobody builds']);
      expect(problems({ file: 'ui/b.spec.ts' })).toEqual(['ui/b.spec.ts does not exist']);
      expect(leftOutProblems([entry, entry], () => ['one'])).toEqual(['ui/a.spec.ts: one stands there twice']);
    });

    it('count on a development page when only the page of the app that ships cannot play them', () => {
      fs.mkdirSync(path.join(folder, 'tests', 'app'), { recursive: true });
      const entries = [{ file: 'ui/a.spec.ts' }, { file: 'ui/b.spec.ts', page: 'ship' }];
      fs.writeFileSync(path.join(folder, 'tests', 'app', 'specs-left-out.json'), JSON.stringify(entries));
      expect(readLeftOut(folder, {})).toEqual(entries);
      expect(readLeftOut(folder, { CARGO_PROFILE_WASM_CHECK_DEBUG_ASSERTIONS: 'true' })).toEqual([entries[0]]);
    });

    it('count as left out for the port, and are played for the original', () => {
      const leftOut = [{ file: 'ui/a.spec.ts', case: '*', reason: 'why', proof: 'a walk' }];
      const one = { ...failure({}), spec: 'ui/a.spec.ts', name: 'one' };
      expect(judge(one, { leftOut, isOriginal: false, isDrawn: () => true })).toEqual({ status: 'left out', about: 'why' });
      expect(judge(one, { leftOut, isOriginal: true, isDrawn: () => true })).toMatchObject({ status: 'failed', cause: 'original' });
    });
  });

  describe('results', () => {
    const line = (spec: string, status: string) => `${JSON.stringify({ spec, cases: [{ name: 'one', status }] })}\n`;

    it('go on where a run stopped, and the later line of a file counts', () => {
      openResults(folder).useBuild('ui', 'first');
      fs.appendFileSync(path.join(folder, 'cases.jsonl'), line('ui/a.spec.ts', 'failed') + line('ui/a.spec.ts', 'passed'));
      const results = openResults(folder);
      results.useBuild('ui', 'first');
      expect(results.has('ui/a.spec.ts')).toBe(true);
      expect(results.casesOf('ui/a.spec.ts')).toEqual([{ name: 'one', status: 'passed' }]);
      expect(results.casesOf('ui/b.spec.ts')).toBeNull();
    });

    it('of a spec that changed since then do not count', () => {
      const file = path.join(folder, 'tests', 'app', 'screens', 'a.spec.ts');
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, 'one');
      fs.writeFileSync(path.join(folder, 'cases.jsonl'), `${JSON.stringify({ spec: 'ui/a.spec.ts', text: textKey(file), cases: [] })}\n`);
      expect(openResults(folder).isPlayed(folder, 'ui/a.spec.ts')).toBe(true);
      fs.writeFileSync(file, 'another');
      expect(openResults(folder).isPlayed(folder, 'ui/a.spec.ts')).toBe(false);
    });

    it('of the page for canvases never stand for the next run, because no key knows that page', () => {
      const screens = ['ui/a.spec.ts', ...CANVAS_SPECS];
      const left = (...words: string[]) => screensLeft(screens, { wishes: readArguments(['ui', ...words]), isPlayed: () => true });
      expect(allSpecs(ROOT)).toEqual(expect.arrayContaining(CANVAS_SPECS));
      expect(left()).toEqual(CANVAS_SPECS);
      expect(left('--original')).toEqual([]);
      expect(left('--whole')).toEqual(screens);
    });

    it('of a page do not count when its files or what the rig puts around it changed', () => {
      const page = path.join(folder, 'page', 'index.html');
      const screens = path.join(folder, 'tests', 'app', 'screens');
      for (const made of [path.dirname(page), screens]) fs.mkdirSync(made, { recursive: true });
      fs.writeFileSync(page, 'one');
      fs.cpSync(path.join(ROOT, 'scripts', 'port-spec'), path.join(folder, 'scripts', 'port-spec'), { recursive: true });
      const keys = () => [true, false].map((isOriginal) => buildKey(folder, path.dirname(page), isOriginal));
      const rig = (name: string) => path.join(folder, 'scripts', 'port-spec', name);
      for (const file of [page, path.join(screens, 'helpers.ts'), ...['playwright-shim.ts', 'clock.ts', 'playwright.config.ts'].map(rig)]) {
        const before = keys();
        fs.appendFileSync(file, ' ');
        expect(keys().filter((key, place) => key === before[place]), file).toEqual([]);
      }
      const [original, port] = keys();
      fs.appendFileSync(rig('page-core.mjs'), ' ');
      expect(keys()[0]).toBe(original);
      expect(keys()[1]).not.toBe(port);
    });

    it('of another build are forgotten, and the other folder keeps its own', () => {
      openResults(folder).useBuild('ui', 'first');
      fs.appendFileSync(path.join(folder, 'cases.jsonl'), line('ui/a.spec.ts', 'passed') + line('e2e/b.spec.ts', 'passed'));
      openResults(folder).useBuild('ui', 'second');
      const results = openResults(folder);
      expect([results.has('ui/a.spec.ts'), results.has('e2e/b.spec.ts')]).toEqual([false, true]);
    });

    it('of a run without the name or with quick steps never stand for a whole run', () => {
      const keys = [{}, { PORT_SPEC_QUICK: '1' }, { PORT_SPEC_WITHOUT_NAME: '1' }, { PORT_SPEC_WITHOUT_NAME: '1', PORT_SPEC_QUICK: '1' }]
        .map((settings) => runKey('build', settings));
      expect(new Set(keys).size).toBe(4);
      expect(runKey('build', { PORT_SPEC_QUICK: '1', PORT_SPEC_WITHOUT_NAME: '1' })).toBe(keys[3]);
    });

    it('survive a line that was cut off, and a file that is played again starts from nothing', () => {
      fs.writeFileSync(path.join(folder, 'cases.jsonl'), `${line('ui/a.spec.ts', 'passed')}${line('ui/b.spec.ts', 'passed')}{"spec":"ui/c.sp`);
      const results = openResults(folder);
      expect(['ui/a.spec.ts', 'ui/b.spec.ts', 'ui/c.spec.ts'].map(results.has)).toEqual([true, true, false]);
      results.forget(['ui/a.spec.ts']);
      expect(['ui/a.spec.ts', 'ui/b.spec.ts'].map(openResults(folder).has)).toEqual([false, true]);
    });

    it('are written by one run at a time, and a run that was ended holds nobody up', () => {
      const endTurn = takeTurn(folder);
      expect(() => takeTurn(folder)).toThrow('Another run');
      endTurn();
      // No process has this number, and a file can also be cut off before it.
      for (const left of ['2147483646', '']) {
        fs.writeFileSync(path.join(folder, 'running.txt'), left);
        takeTurn(folder)();
      }
      expect(fs.readdirSync(folder)).toEqual([]);
    });

    interface FakeCase { annotations?: { type: string }[]; expectedStatus?: string; status?: string }
    const played = ({ annotations = [], expectedStatus = 'passed', status }: FakeCase) => ({
      titlePath: () => ['', 'ui', 'a.spec.ts', 'group', 'one'],
      location: { file: '/tests/app/screens/a.spec.ts' },
      annotations,
      expectedStatus,
      results: status ? [{ status, errors: [], steps: [], annotations: [] }] : [],
    });

    it('tell a case that never ran from one the spec skips, and turn round one that has to fail', () => {
      const status = (about: FakeCase) => {
        const test = played(about);
        return readCase(test, test.results.at(-1)).status;
      };
      expect(status({ status: 'passed' })).toBe('passed');
      expect(status({ status: 'timedOut' })).toBe('timedOut');
      expect(status({ status: 'skipped', annotations: [{ type: 'skip' }] })).toBe('skipped');
      expect(status({ status: 'skipped' })).toBe('not-run');
      expect(status({})).toBe('not-run');
      expect(status({ status: 'failed', expectedStatus: 'failed' })).toBe('passed');
      expect(status({ status: 'passed', expectedStatus: 'failed' })).toBe('failed');
    });

    interface FakeStep { category: string; title: string; steps: FakeStep[] }
    const step = (title: string, category = 'expect', steps: FakeStep[] = []): FakeStep => ({ category, title, steps });

    it('count what a case looks at by its kind, and a wait once however often it tries', () => {
      expect(countedIn([
        step('Expect "toBeVisible"'), step('Expect "not toBeVisible"'), step('Expect "soft toBeVisible"'), step('Expect "toHaveCount"'),
        step('Expect "toBe"'), step('Expect "not toBeNull"'), step('Expect "soft toBeLessThan"'), step('Expect "toHaveLength"'),
        step('Expect "poll toBe"', 'expect', [step('Expect "toBe"'), step('Expect "toBe"')]),
        step('Expect "poll not toEqual"'),
        step('Expect "toPass"', 'expect', [step('Expect "poll toBe"'), step('Expect "toBeVisible"')]),
      ])).toEqual({ toBeVisible: 2, 'not toBeVisible': 1, toHaveCount: 1, value: 4, poll: 2, toPass: 1 });
    });

    it('count inside of steps and of what runs around each case, and not in what runs once for a file', () => {
      const one = [step('Expect "toBeVisible"')];
      expect(countedIn([
        step('Before Hooks', 'hook', [step('beforeAll hook', 'hook', one), step('beforeEach hook', 'hook', one)]),
        step('a step of the case', 'test.step', one),
        step('After Hooks', 'hook', [step('afterEach hook', 'hook', one), step('afterAll hook', 'hook', one)]),
      ])).toEqual({ toBeVisible: 3 });
    });

    it('never count one with a title of its own as another kind', () => {
      expect(countedIn([step('the count is right')])).toEqual({ 'the count is right': 1 });
    });

    it('have the names that the tests in Rust count by', () => {
      const names = [...fs.readFileSync(path.join(ROOT, 'crates', 'port-tools', 'screen-tests', 'tests', 'expect.rs'), 'utf8').matchAll(/=> "(to\w+)",/g)].map((match) => match[1]);
      expect(names.length).toBeGreaterThan(15);
      for (const name of names) expect(countedIn([step(`Expect "${name}"`)])).toEqual({ [name]: 1 });
    });

    it('leave out a file that somebody stopped in its last case', () => {
      const file = path.join(folder, 'cases.jsonl');
      const play = (status: string) => {
        const reporter = new PortSpecReporter({ results: file });
        const test = played({ status });
        reporter.onBegin({}, { allTests: () => [test] });
        reporter.onTestEnd(test);
        reporter.onEnd({ status });
      };
      play('interrupted');
      expect(fs.existsSync(file)).toBe(false);
      play('passed');
      expect(openResults(folder).casesOf('ui/a.spec.ts')).toMatchObject([{ name: 'group > one', status: 'passed' }]);
    });
  });

  it('sees that Node ended also beside a case that failed, for a page that is broken on purpose', () => {
    const ended = { name: 'a', status: 'failed', errors: ['Error: worker process exited unexpectedly (code=3221226505, signal=null)'] };
    const failed = { name: 'b', status: 'failed', errors: ['wrong'] };
    expect(didNodeEnd([ended, failed])).toBe(true);
    expect(isEndedByNode([ended, failed])).toBe(false);
    expect(didNodeEnd([failed])).toBe(false);
    expect(didNodeEnd(undefined)).toBe(false);
  });

  it('plays a file again when Node ended by itself, and never for a case that failed', () => {
    const passed = { status: 'passed', errors: [] };
    const ended = { status: 'failed', errors: ['Error: worker process exited unexpectedly (code=3221226505, signal=null)'] };
    const failed = { status: 'failed', errors: ['Error: expect(received).toBe(expected)'] };
    expect(isEndedByNode([passed, ended])).toBe(true);
    expect(isEndedByNode([passed, ended, failed])).toBe(false);
    expect(isEndedByNode([passed, failed])).toBe(false);
    expect(isEndedByNode([{ status: 'failed', errors: ['Error: worker process exited unexpectedly (code=1, signal=null)'] }])).toBe(false);
    // One that had to fail and passed has no message, and a page can end in a case that passes.
    expect(isEndedByNode([ended, { status: 'failed', errors: [] }])).toBe(false);
    expect(isEndedByNode([ended, { ...passed, pageErrors: ['RuntimeError: unreachable'] }])).toBe(false);
    expect(isEndedByNode([ended, { status: 'skipped', errors: [] }, { status: 'not-run', errors: [] }])).toBe(true);
    expect(isEndedByNode([passed])).toBe(false);
    expect(isEndedByNode(null)).toBe(false);
  });

  it('gives a development page a line for its live updates, on which nothing comes', async () => {
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-spec-serve-'));
    fs.writeFileSync(path.join(folder, 'index.html'), '<head></head>');
    const server = await startServer({ folder });
    try {
      const line = new WebSocket(`ws://localhost:${server.port}/_dioxus?build_id=0`);
      await new Promise((resolve, reject) => {
        line.addEventListener('open', resolve);
        line.addEventListener('error', () => reject(new Error('The line was refused')));
      });
      line.close();
    } finally {
      await server.close();
      fs.rmSync(folder, { recursive: true, force: true });
    }
  });

  describe('why a case failed', () => {
    const isDrawn = drawnIds('task-card\nswimlane-7\n');
    const cause = (about: Parameters<typeof failure>[0]) => causeOf(failure(about), { isDrawn }).cause;

    it('is told from its words', () => {
      expect(cause({ errors: ["waiting for locator('text=Kangentic') to be visible"] })).toBe('app name');
      expect(cause({ errors: ['Error: rig: the app has no browser store yet'] })).toBe('rig');
      expect(cause({ errors: ['Error: the canvas carries no React fiber, so'] })).toBe('rig');
      expect(cause({ errors: ['Error: x'], console: ['LinkError: missing field `position`'] })).toBe('refused');
      expect(cause({ errors: ['Error: x'], notes: ['{"kind":"no-mock","about":"a.b"}'] })).toBe('rig');
      expect(cause({ errors: [`waiting for locator('[data-testid="task-detail-dialog"]')`] })).toBe('waiting');
      expect(cause({ errors: [`waiting for locator('[data-testid="task-card"]')`] })).toBe('port');
      expect(cause({ errors: [`waiting for locator('[data-testid^="swimlane-"]')`] })).toBe('port');
      // What stood there is cut off in the middle, so its last test id can be half of one.
      expect(cause({ errors: ['waiting for locator(\'[data-testid="task-card"]\')\nit found {"first":["<div data-testid=\\"task-c"]}'] })).toBe('port');
    });

    it('is the one of the setup for a case that never ran', () => {
      const cases = withSetupErrors([
        { name: 'one', ...failure({ errors: ['Error: rig: no'] }) },
        { name: 'two', ...failure({}), status: 'not-run' },
      ]);
      expect(cases[1]).toMatchObject({ name: 'two', status: 'not-run', errors: ['Error: rig: no'] });
    });

    it('is the port for a case that passed on a page whose program had ended', () => {
      const one = { ...failure({ pageErrors: ['RuntimeError: unreachable\n    at wasm'] }), status: 'passed', spec: 'ui/a.spec.ts', name: 'one' };
      const judged = (isOriginal: boolean) => judge(one, { leftOut: [], isOriginal, isDrawn });
      expect(judged(false)).toMatchObject({ status: 'failed', cause: 'port' });
      expect(judged(true)).toMatchObject({ status: 'passed' });
      expect(judge({ ...one, pageErrors: ['Error: a listener of the spec'] }, { leftOut: [], isOriginal: false, isDrawn })).toMatchObject({ status: 'passed' });
    });

    it('is counted in the summary', () => {
      const lines = summary([
        { status: 'passed' }, { status: 'failed', cause: 'waiting', about: 'toast' },
        { status: 'failed', cause: 'waiting', about: 'toast' }, { status: 'needs the VM' },
      ]);
      expect(lines.slice(0, 3)).toEqual(['1 passed (25%)', '2 failed (50%)', '1 needs the VM (25%)']);
      expect(lines.at(-1)).toBe('    2 toast');
    });
  });

  describe('the two ends of the bridge', () => {
    const table = readTable(ROOT);

    /** A page with a mock of every method, the stand-in core before it, and the real window's bridge on that core. */
    function page(shapes: object = NO_SHAPES) {
      const calls: Array<{ method: string; values: unknown[] }> = [];
      const listeners = new Map<string, (...values: unknown[]) => void>();
      const mock: Record<string, unknown> = {};
      const put = (method: string, run: unknown) => {
        const names = method.split('.');
        const last = names.pop() as string;
        const group = names.reduce<Record<string, unknown>>((inner, name) => {
          inner[name] ??= {};
          return inner[name] as Record<string, unknown>;
        }, mock);
        group[last] = run;
      };
      for (const { method } of Object.values(table.calls)) {
        put(method, async (...values: unknown[]) => {
          calls.push({ method, values });
          return { answered: method };
        });
      }
      for (const method of Object.keys(table.pushes)) {
        put(method, (listener: (...values: unknown[]) => void) => {
          listeners.set(method, listener);
          return () => listeners.delete(method);
        });
      }
      const window: Record<string, unknown> = { electronAPI: mock };
      class MutationObserver {
        observe() {}
      }
      const context = vm.createContext({
        window, document: { addEventListener() {} }, MutationObserver, console: { debug() {}, error() {} }, setTimeout, btoa, atob, TextEncoder,
        EventTarget, MessageEvent: Event, MouseEvent: Event,
      });
      vm.runInContext(coreScript(table, NO_SHAPES), context);
      // The specs keep the mock as `electronAPI`. The bridge makes its own, as it does in the real window.
      const behind = Object.defineProperty({ __TAURI__: window.__TAURI__ } as Record<string, unknown>, 'electronAPI', {
        value: undefined, writable: true,
      });
      vm.runInContext(bridgeScript({ ...table, platform: 'win32' }, shapes), vm.createContext({
        window: behind, console: { error() {} }, btoa, atob, ArrayBuffer, TextDecoder,
      }));
      const at = (method: string) => method.split('.')
        .reduce<unknown>((group, name) => (group as Record<string, unknown>)[name], behind.electronAPI) as (...values: unknown[]) => unknown;
      return { at, calls, listeners, window };
    }

    it('reach every method of the original by its name, with its values in their order', async () => {
      const { at, calls } = page();
      const reached = Object.values(table.calls).filter(({ method, takes }) => (
        // It closes the window itself. The four pop-out calls and bytes have cases of their own below.
        method !== 'window.close' && !method.startsWith('popOut.') && !takes.some(({ bytes }) => bytes)
      ));
      expect(reached.length).toBeGreaterThan(300);
      for (const { method, takes, waits } of reached) {
        const values = takes.map(({ name }) => `the ${name}`);
        const answer = at(method)(...values);
        if (waits) expect(await answer, method).toEqual({ answered: method });
        await new Promise((resolve) => setImmediate(resolve));
        expect(calls.at(-1), method).toEqual({ method, values });
      }
    });

    it('carry bytes', async () => {
      const { at, calls } = page();
      await at('clipboard.saveImage')(new Uint8Array([0, 200, 255]));
      expect(Array.from(calls.at(-1)?.values[0] as Uint8Array)).toEqual([0, 200, 255]);
    });

    it('put in what a spec left out of a row, as the original reads it', async () => {
      const { at, calls } = page(buildShapes(ROOT, table));
      const row = { name: 'Hand off', type: 'move_to_column', trigger: 'turn_end', enabled: true, config: { targetColumn: 'Done' } };
      await at('automations.replaceForColumn')('lane', [row], 'project');
      expect(calls.at(-1)?.values).toEqual(['lane', [{ ...row, final_line: null, text_match_source: 'agent', filter: null }], 'project']);
    }, 60_000);

    it('type into the terminal of a session, one text after the other', async () => {
      const asked: unknown[] = [];
      const window: Record<string, unknown> = { __TAURI__: { core: {
        Channel: class {},
        invoke: async (command: string, members: Record<string, unknown>) => {
          if (command === 'core_request') return JSON.stringify({ data: '', place: { terminal: 4, offset: 9 } });
          asked.push([command, members.text ?? members.offset ?? members.number]);
          return 7;
        },
      } } };
      vm.runInContext(bridgeScript({ ...table, platform: 'win32' }, NO_SHAPES), vm.createContext({ window, console, btoa, atob, ArrayBuffer }));
      const { sessions } = window.electronAPI as { sessions: { write: (sessionId: string, text: string) => void } };
      sessions.write('one', 'first');
      sessions.write('one', 'second');
      await new Promise((resolve) => setImmediate(resolve));
      const typed = (text: string) => [['terminal_join', 9], ['terminal_type', text], ['terminal_leave', 7]];
      expect(asked).toEqual([...typed('first'), ...typed('second')]);
    });

    it('hear what a terminal prints that the page has joined, and not what the bridge joined to type', async () => {
      const joined: Array<{ onmessage?: (update: unknown) => void }> = [];
      const core = {
        Channel: class { onmessage() {} },
        invoke: async (command: string, members: Record<string, unknown>) => {
          if (command === 'core_request') return JSON.stringify({ data: '', place: { terminal: 4, offset: 9 } });
          if (command === 'terminal_join') joined.push(members.updates as object);
          return 7;
        },
      };
      const window: Record<string, unknown> = { __TAURI__: { core } };
      vm.runInContext(bridgeScript({ ...table, platform: 'win32' }, NO_SHAPES), vm.createContext({
        window, console, btoa, atob, ArrayBuffer, TextDecoder,
      }));
      const { sessions } = window.electronAPI as { sessions: {
        write: (sessionId: string, text: string) => void;
        onData: (listener: (...values: unknown[]) => void) => () => void;
      } };
      const heard: unknown[][] = [];
      const stop = sessions.onData((...values) => heard.push(values));
      // The page looks at the session, as its terminal does.
      await core.invoke('core_request', { name: 'pty-host:snapshot', params: JSON.stringify({ sessionId: 'one' }) });
      const drawn: unknown[] = [];
      await core.invoke('terminal_join', { terminal: 4, offset: 9, updates: { onmessage: (update: unknown) => drawn.push(update) } });
      sessions.write('one', 'typed');
      await new Promise((resolve) => setImmediate(resolve));
      expect(joined).toHaveLength(2);
      const [first, second] = [new Uint8Array([0xc3]).buffer, new Uint8Array([0xa9, 0x21]).buffer];
      for (const { onmessage } of joined) for (const update of [first, 'gap', second]) onmessage?.(update);
      expect(drawn).toEqual([first, 'gap', second]);
      expect(heard.map(([sessionId]) => sessionId)).toEqual(['one', 'one']);
      expect(heard.map(([, text]) => text).join('')).toBe('\u00e9!');
      stop();
      joined[0].onmessage?.(second);
      expect(heard).toHaveLength(2);
    });

    it('make one descriptor of the two values of a pop-out', async () => {
      const { at, calls } = page();
      await at('popOut.open')('stats', { a: 1 });
      expect(calls.at(-1)).toEqual({ method: 'popOut.open', values: ['stats', { a: 1 }] });
    });

    it('hand a push on with its values in their order, and hear no more after the end', async () => {
      const { at, listeners } = page();
      const heard: unknown[][] = [];
      const stop = at('sessions.onActivity')((...values: unknown[]) => heard.push(values)) as () => void;
      const names = table.pushes['sessions.onActivity'];
      const values = names.map((name) => `the ${name}`);
      await new Promise((resolve) => setImmediate(resolve));
      listeners.get('sessions.onActivity')?.(...values);
      stop();
      listeners.get('sessions.onActivity')?.(...values);
      expect(heard).toEqual([values]);
    });

    it('sends the page a push with everything it reads one by', async () => {
      const messages = fs.readFileSync(path.join(ROOT, 'crates', 'shared', 'app-link', 'src', 'messages.rs'), 'utf8');
      const [, fields] = /pub struct SentPush \{([\s\S]*?)\n\}/.exec(messages) ?? [];
      const names = [...(fields ?? '').matchAll(/pub (\w+):/g)].map(([, name]) => name);
      const { listeners, window } = page();
      const { core } = window.__TAURI__ as {
        core: { invoke: (command: string, members: object) => Promise<unknown> };
      };
      const heard: Array<{ change?: { change: Record<string, unknown> } }> = [];
      const updates = { onmessage: (text: string) => heard.push(JSON.parse(text)) };
      await core.invoke('core_follow', { topic: 'app.push', updates });
      listeners.get('tasks.onAutoMoved')?.('the task');
      const push = heard.at(-1)?.change?.change;
      expect(Object.keys(push ?? {}).sort()).toEqual(names.sort());
      expect(push).toMatchObject({ channel: 'task:autoMoved', method: 'tasks.onAutoMoved' });
    });

    describe('give the page what the mock left out or JSON has no word for', () => {
      type Core = { invoke: (command: string, members: object) => Promise<string> };
      /** The stand-in core on a mock that answers `method` with `answer`, with the types of the original. */
      function core(method: string, answer: unknown) {
        const [group, name] = method.split('.');
        const listeners: Array<(...values: unknown[]) => void> = [];
        const removals: Array<(...values: unknown[]) => void> = [];
        const prints: Array<(...values: unknown[]) => void> = [];
        const taken: unknown[][] = [];
        const window: Record<string, unknown> = {
          electronAPI: {
            [group]: { [name]: async () => answer, onDiffChanged: (listener: () => void) => listeners.push(listener) },
            sessions: {
              [name]: async () => answer,
              onData: (listener: () => void) => prints.push(listener),
              onRemoved: (listener: () => void) => removals.push(listener),
              ackData: (...values: unknown[]) => taken.push(values),
              getScrollback: async () => '',
            },
          },
        };
        class MutationObserver {
          observe() {}
        }
        vm.runInContext(coreScript(table, shapesOfTheOriginal()), vm.createContext({
          window, document: { addEventListener() {} }, MutationObserver, console: { debug() {} }, setTimeout, btoa, atob, TextEncoder, ArrayBuffer,
          EventTarget, MessageEvent: Event, MouseEvent: Event,
        }));
        const { core: made } = window.__TAURI__ as { core: Core };
        const channel = Object.entries(table.calls).find(([, call]) => call.method === method)?.[0];
        return { listeners, removals, prints, taken, core: made, ask: async () => JSON.parse(await made.invoke('core_request', { name: channel, params: '{}' })) };
      }

      it('a member of the one answer whose fixed values fit', async () => {
        const whole = { sessionId: 'one', entries: [], revision: 1 };
        expect(await core('transcripts.get', whole).ask()).toMatchObject({ ...whole, sessionStatus: null, taskId: null });
        expect(await core('transcripts.get', { unchanged: true, revision: 1 }).ask()).toEqual({ unchanged: true, revision: 1 });
        const later = await core('transcripts.get', { delta: true, baseRevision: 1, revision: 2 }).ask();
        expect(later).toMatchObject({ delta: true, baseRevision: 1, sessionStatus: null });
        expect(later).not.toHaveProperty('entries');
      }, 60_000);

      it('bytes inside an answer', async () => {
        const picture = { kind: 'image', bytes: new Uint8Array([0, 200, 255]) };
        expect(await core('git.fileImage', { original: null, modified: picture }).ask())
          .toMatchObject({ original: null, modified: { bytes: 'AMj/' } });
      }, 60_000);

      it('a value of a push that has to be there', async () => {
        const { core: made, listeners } = core('git.fileImage', null);
        const heard: Array<{ change?: { change: { params: unknown } } }> = [];
        await made.invoke('core_follow', { topic: 'app.push', updates: { onmessage: (text: string) => heard.push(JSON.parse(text)) } });
        listeners[0]();
        listeners[0]('/the/folder');
        expect(heard.map((one) => one.change?.change.params)).toEqual([{ worktreePath: '' }, { worktreePath: '/the/folder' }]);
      }, 60_000);

      it('the status of a session that a spec removes', async () => {
        const { core: made, removals } = core('git.fileImage', null);
        const heard: Array<{ change?: { change: { params: { session: unknown } } } }> = [];
        await made.invoke('core_follow', { topic: 'app.push', updates: { onmessage: (text: string) => heard.push(JSON.parse(text)) } });
        removals[0]('one', { id: 'one' }, 'the project');
        expect(heard[0].change?.change.params.session).toMatchObject({ id: 'one', status: 'exited' });
      }, 60_000);

      it('no status of a session that a spec lists, because the original reads one without as running', async () => {
        const { ask } = core('sessions.list', [{ id: 'one' }]);
        const [session] = await ask() as Array<Record<string, unknown>>;
        expect(session.id).toBe('one');
        expect(session).not.toHaveProperty('status');
      }, 60_000);

      it('an ear for what sessions print, before a terminal joins', async () => {
        const { core: made, prints } = core('git.fileImage', null);
        expect(prints).toHaveLength(0);
        await made.invoke('core_follow', { topic: 'app.push', updates: { onmessage: () => undefined } });
        expect(prints).toHaveLength(1);
      }, 60_000);

      it('how much of what a session printed was taken', async () => {
        const { core: made, prints, taken } = core('git.fileImage', null);
        const shown: ArrayBuffer[] = [];
        await made.invoke('core_follow', { topic: 'app.push', updates: { onmessage: () => undefined } });
        prints[0]('one', 'nobody draws this');
        expect(taken).toEqual([['one', 17]]);
        const { place } = JSON.parse(await made.invoke('core_request', { name: 'pty-host:snapshot', params: '{"sessionId":"one"}' }));
        const updates = { onmessage: (text: ArrayBuffer) => shown.push(text) };
        const number = await made.invoke('terminal_join', { terminal: place.terminal, updates });
        prints[0]('one', 'drawn');
        expect(shown).toHaveLength(1);
        expect(taken).toHaveLength(1);
        await made.invoke('terminal_drawn', { number });
        expect(taken).toEqual([['one', 17], ['one', 5]]);
      }, 60_000);
    });

    // A spec that meets a message the stand-in lacks fails, and `causes.mjs` files that as a fault of the rig.
    it('answer every message that only the port sends', async () => {
      const messages = fs.readFileSync(path.join(ROOT, 'crates', 'shared', 'app-link', 'src', 'messages.rs'), 'utf8');
      const names = [...messages.matchAll(/const NAME: &'static str\s*=\s*"(firstApp\.\w+)"/g)].map(([, name]) => name);
      expect(names.length).toBeGreaterThan(0);

      const { window } = page();
      // `firstApp.openTerminal` asks for the sessions of a task, and refuses a task that has none.
      (window.electronAPI as { sessions: Record<string, unknown> }).sessions.list = async () => (
        [{ id: 'the session', taskId: 'the task' }]
      );
      const { core } = window.__TAURI__ as { core: { invoke: (command: string, members: object) => Promise<string> } };
      const unanswered: string[] = [];
      for (const name of names) {
        await core.invoke('core_request', { name, params: JSON.stringify({ taskId: 'the task' }) })
          .catch((failure: string) => unanswered.push(`${name}: ${failure}`));
      }
      expect(unanswered).toEqual([]);
    });
  });

  it('puts in what a row lacks, and gives a whole row back as the same object', () => {
    const table = readTable(ROOT);
    const window: Record<string, unknown> = {};
    class MutationObserver {
      observe() {}
    }
    vm.runInContext(coreScript(table, shapesOfTheOriginal()), vm.createContext({
      window, document: { addEventListener() {} }, MutationObserver, console: { debug() {} }, setTimeout, btoa, atob, TextEncoder,
        EventTarget, MessageEvent: Event, MouseEvent: Event,
    }));
    const { field } = window.__portSpecFill as { field: (store: string, name: string, value: unknown) => unknown };
    const [task] = field('board', 'tasks', [{ id: 'one', position: 3 }]) as Array<Record<string, unknown>>;
    expect(task).toMatchObject({ id: 'one', position: 3, title: '', labels: [], session_id: null, run_mode: 'column_settings' });
    const whole = [task];
    expect(field('board', 'tasks', whole)).toBe(whole);
    expect(field('board', 'noSuchField', whole)).toBe(whole);
    // What a spec wrote in another type, where the page of the original reads both the same.
    const written = { ...task, description: null, pr_maintainer_can_push: 0, pr_url: null };
    expect(field('board', 'tasks', [written])).toEqual([{ ...task, description: '', pr_maintainer_can_push: false, pr_url: null }]);
    // Nothing in the place of a list stays: a page of the original breaks on it, and a spec can want that.
    const listless = [{ ...task, labels: null }];
    expect(field('board', 'tasks', listless)).toBe(listless);
  }, 60_000);

  it('gives a switch a spec left out the value the original reads there', () => {
    const { types } = shapesOfTheOriginal() as { types: Array<Array<[string, unknown, string?]>> };
    const empties = (name: string) => new Set(types.flat().filter(([member, , empty]) => member === name && empty).map(([, , empty]) => empty));
    for (const name of MISSING_IS_ON) expect([...empties(name)], name).toEqual(['true']);

    const renderer = path.join(ROOT, 'src', 'renderer');
    const compared = new Set(fs.readdirSync(renderer, { recursive: true, encoding: 'utf8' })
      .filter((file) => /\.tsx?$/.test(file))
      .flatMap((file) => [...fs.readFileSync(path.join(renderer, file), 'utf8').matchAll(/\b(\w+)\s*(?:[!=]== false|\?\? true)\b/g)])
      .map(([, name]) => name));
    // The first two are read as off in other places. The rest are compared on a type that may leave them out, or in
    // a local variable, and the type that requires them is another one.
    const others = ['authenticated', 'hasTimestamps', 'browserEnabled', 'enabled', 'indexingEnabled', 'ok'];
    const forgotten = [...compared].filter((name) => empties(name).has('false') && !others.includes(name));
    expect(forgotten).toEqual([]);
  }, 60_000);

  it('is in no build of the app: nothing depends on the test page, and no other crate asks for its hook', () => {
    const { stdout } = spawnSync('cargo', ['metadata', '--no-deps', '--offline', '--format-version', '1'], {
      cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, windowsHide: true,
    });
    interface Dependency { name: string; features: string[] }
    const { packages } = JSON.parse(stdout) as {
      packages: Array<{ name: string; dependencies: Dependency[]; features: Record<string, string[]> }>;
    };
    const app = packages.find(({ name }) => name === 'kangentic-app');
    expect(app?.features['spec-page']).toEqual([]);
    expect(app?.features.default ?? []).not.toContain('spec-page');
    const asks = packages.filter(({ dependencies }) => dependencies.some(({ name, features }) => (
      name === 'kangentic-spec-page' || (['kangentic-app', 'kangentic-ui-changes'].includes(name) && features.includes('spec-page'))
    )));
    expect(asks.map(({ name }) => name)).toEqual(['kangentic-spec-page']);
    // A feature can turn on another one, in its own crate or in the app.
    const turnsOn = packages.flatMap(({ name, features }) => Object.entries(features)
      .filter(([, others]) => others.some((other) => /(^|\/)spec-page$/.test(other)))
      .map(([feature]) => `${name}/${feature}`));
    expect(turnsOn).toEqual([]);
  });

  it('shares no feature of the pages in a browser with a build of the app', () => {
    const { stdout } = spawnSync('cargo', ['metadata', '--no-deps', '--offline', '--format-version', '1'], {
      cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, windowsHide: true,
    });
    const { packages } = JSON.parse(stdout) as {
      packages: Array<{ name: string; dependencies: Array<{ name: string; features: string[] }>; features: Record<string, string[]> }>;
    };
    // `element-panes` draws a Browser pane in the page, and `texts-apart` leaves the languages out of the program.
    for (const [feature, owner, pages] of [
      ['element-panes', 'kangentic-app', ['kangentic-demo-page', 'kangentic-spec-page']],
      ['texts-apart', 'kangentic-i18n', ['kangentic-demo-page']],
    ] as const) {
      expect(packages.find(({ name }) => name === owner)?.features[feature]).toBeDefined();
      const asks = packages.filter(({ dependencies }) => dependencies.some(({ features }) => features.includes(feature)));
      expect(asks.map(({ name }) => name).sort()).toEqual(pages);
      const turnsOn = packages.flatMap(({ name, features }) => Object.entries(features)
        .filter(([, others]) => others.some((other) => other === feature || other.endsWith(`/${feature}`)))
        .map(([other]) => `${name}/${other}`));
      expect(turnsOn).toEqual([]);
    }
  });

  it('is built again when the last build had other settings, as a development page has', () => {
    const [page, builtWith] = [path.join(folder, 'index.html'), path.join(folder, 'built-with.txt')];
    for (const name of ['Cargo.lock', 'Cargo.toml']) fs.writeFileSync(path.join(folder, name), '');
    fs.mkdirSync(path.join(folder, 'crates'));
    fs.writeFileSync(page, '');
    const later = new Date(Date.now() + 60_000);
    fs.utimesSync(page, later, later);
    const shipped = buildSettings({ PATH: 'tools' });
    const development = buildSettings({ PATH: 'tools', CARGO_PROFILE_WASM_CHECK_DEBUG_ASSERTIONS: 'true' });
    expect([shipped, development]).toEqual(['', 'CARGO_PROFILE_WASM_CHECK_DEBUG_ASSERTIONS=true\n']);
    // The page is a release build, so its tools for developers come from a feature and not from the setting alone.
    expect(buildFeatures({ PATH: 'tools' })).toEqual([]);
    expect(buildFeatures({ CARGO_PROFILE_WASM_CHECK_DEBUG_ASSERTIONS: 'true' })).toEqual(['--features', 'devtools']);
    // A page of before this file was written says nothing about itself.
    expect(isFresh(folder, page, builtWith, shipped)).toBe(false);
    fs.writeFileSync(builtWith, development);
    expect([shipped, development].map((settings) => isFresh(folder, page, builtWith, settings))).toEqual([false, true]);
    fs.writeFileSync(builtWith, shipped);
    expect([shipped, development].map((settings) => isFresh(folder, page, builtWith, settings))).toEqual([true, false]);
  });

  it('finds the stores of the test page inside a built program', () => {
    fs.mkdirSync(path.join(folder, 'assets'));
    fs.writeFileSync(path.join(folder, 'index.html'), '<title>Kangentic Port</title>');
    const program = path.join(folder, 'assets', 'app.wasm');
    fs.writeFileSync(program, Buffer.from([0x00, 0x61, 0x73, 0x6d, 0xff]));
    expect(filesWithTestStores(folder)).toEqual([]);
    fs.appendFileSync(program, Buffer.concat([Buffer.from([0xfe]), Buffer.from('__zustandStores'), Buffer.from([0x80])]));
    expect(filesWithTestStores(folder)).toEqual([program]);
  });

  // Git ignores the built screens, so a worktree that never built them has nothing to look at.
  const screens = path.join(ROOT, 'crates', 'app', 'screens');
  it.skipIf(!fs.existsSync(path.join(screens, 'index.html')))('has no store of the test page in the built screens of the app', () => {
    expect(filesWithTestStores(screens)).toEqual([]);
  });
});
